//! Annuler, fermer : rien ne reste ouvert, et rien ne part deux fois.

use super::bench::*;
use super::responses::stored;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use std::fs;
use std::sync::Arc;
use std::thread;
use tauri::async_runtime::block_on;

const CANCELLED: &str = "ui.cancelled";

fn stalled(start: &'static str) -> Server {
    Server::new(move |_| Reply::Stalled(start.to_owned()))
}

/// Les deux commandes se sont croisées : l'envoi arrive après son annulation.
#[test]
fn a_send_cancelled_before_it_arrives_never_leaves() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), ""))]);
    let doc = bench.doc(&collection, "r.yml");
    let shot = |send: &SendId| Shot {
        send: send.clone(),
        ..Shot::default()
    };
    let send = id();
    bench.shell.send_cancel(send.clone()).unwrap();
    assert_eq!(bench.shoot(&doc, shot(&send)).unwrap_err().code, CANCELLED);
    assert!(server.got_nothing());
    // Jamais parti, il se réemploie ; parti, jamais.
    bench.shoot(&doc, shot(&send)).unwrap();
    server.next();
    assert_eq!(
        bench.shoot(&doc, shot(&send)).unwrap_err().code,
        "ui.internal"
    );
    // Trop tard : la réponse est là, et le suivant n'est pas concerné.
    bench.shell.send_cancel(send.clone()).unwrap();
    assert_eq!(
        bench.shoot(&doc, shot(&send)).unwrap_err().code,
        "ui.internal"
    );
    assert!(server.got_nothing());

    // Une page qui en annulerait sans fin ne remplit pas la mémoire : les plus anciens s'oublient.
    let first = id();
    bench.shell.send_cancel(first.clone()).unwrap();
    (0..100).for_each(|_| bench.shell.send_cancel(id()).unwrap());
    bench.shoot(&doc, shot(&first)).unwrap();
}

/// À chaque phase où un serveur peut faire attendre : la connexion se ferme, et rien n'en reste. La résolution d'un nom et la
/// connexion elle-même ne se retiennent pas à coup sûr sur ce poste ; `net` les essaie seul.
#[test]
fn cancelling_in_any_phase_closes_the_connection_and_leaves_nothing() {
    let ([tls, proxy, upload], waiting) = ([mute(), mute(), mute()], stalled(""));
    let half = stalled("HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nmoitié");
    let bench = Bench::new();
    let body =
        "  body:\n    type: file\n    data:\n      - filePath: gros.bin\n        selected: true\n";
    let secure = format!("https://127.0.0.1:{}/", tls.port);
    let files = [
        ("tls.yml", &*request("GET", &secure, "")),
        ("proxy.yml", &*request("GET", "https://exemple.test/", "")),
        ("envoi.yml", &*request("POST", &upload.at("/"), body)),
        ("attente.yml", &*request("GET", &waiting.at("/"), "")),
        ("moitie.yml", &*request("GET", &half.at("/"), "")),
    ];
    let collection = bench.open_with(&files);
    // Plus que ce que le système garde d'une connexion que personne ne lit.
    let large = fs::File::create(bench.path("essai/gros.bin")).unwrap();
    large.set_len(64 << 20).unwrap();
    let through = ProxySettings {
        mode: ProxyMode::Manual,
        host: "127.0.0.1".to_owned(),
        port: Some(proxy.port),
        bypass: vec!["127.0.0.1".to_owned()],
        ..ProxySettings::default()
    };
    let settings = Settings {
        proxy: through,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    for (name, server, phase) in [
        ("tls.yml", &tls, Phase::Tls),
        ("proxy.yml", &proxy, Phase::Proxy),
        ("envoi.yml", &upload, Phase::Send),
        ("attente.yml", &waiting, Phase::Wait),
        ("moitie.yml", &half, Phase::Download),
    ] {
        let doc = bench.doc(&collection, name);
        let shot = Shot::default();
        let send = shot.send.clone();
        thread::scope(|scope| {
            let sent = scope.spawn(|| bench.shoot(&doc, shot));
            bench.wait_phase(&send, phase);
            bench.shell.send_cancel(send.clone()).unwrap();
            assert_eq!(sent.join().unwrap().unwrap_err().code, CANCELLED, "{name}");
        });
        server.wait_closed();
        bench.until(|| stored(&bench).is_empty());
    }
}

/// Fermer l'onglet, la collection ou la fenêtre arrête l'envoi, sans l'attendre.
#[test]
fn closing_stops_the_send_of_what_closes_and_no_other() {
    let bench = Bench::new();
    let servers = [stalled(""), stalled(""), stalled("")];
    let texts = servers
        .each_ref()
        .map(|server| request("GET", &server.at("/"), ""));
    let names = ["a.yml", "b.yml", "c.yml"];
    let files: Vec<_> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (*name, &**text))
        .collect();
    let collection = bench.open_with(&files);
    let docs = names.map(|name| bench.doc(&collection, name));
    let sends = docs.each_ref().map(|_| id());
    thread::scope(|scope| {
        let mut sent = docs.iter().zip(&sends).map(|(doc, send)| {
            let shot = Shot {
                send: send.clone(),
                ..Shot::default()
            };
            let sent = scope.spawn(|| bench.shoot(doc, shot));
            bench.wait_phase(send, Phase::Wait);
            sent
        });
        let [closed, trashed, quit] = [sent.next(), sent.next(), sent.next()].map(Option::unwrap);
        bench.shell.doc_close(docs[0].id.clone()).unwrap();
        assert_eq!(closed.join().unwrap().unwrap_err().code, CANCELLED);
        servers[0].wait_closed();
        assert!(!trashed.is_finished() && !quit.is_finished());

        let trash = (collection.id.clone(), path("b.yml"));
        bench.shell.item_trash(trash.0, trash.1, false).unwrap();
        assert_eq!(trashed.join().unwrap().unwrap_err().code, CANCELLED);
        assert!(!quit.is_finished());

        assert!(bench.shell.may_quit(true));
        assert_eq!(quit.join().unwrap().unwrap_err().code, CANCELLED);
        servers[2].wait_closed();
    });
}

/// Le trousseau attend l'utilisateur : annuler n'attend pas sa réponse, et ne contacte personne ensuite.
#[test]
fn cancelling_does_not_wait_for_the_keyring() {
    let server = Server::new(|_| ok("", ""));
    let ring = Ring::new();
    let bench = Bench::with(ring.clone());
    let auth = "  auth:\n    type: bearer\n    token: \"{{cle}}\"\n";
    let secret = "opencollection: 1.0.0\ninfo:\n  name: Essai\nrequest:\n  variables:\n    - name: cle\n      secret: true\n";
    let text = request("GET", &server.at("/"), auth);
    let collection = bench.open_with(&[("r.yml", &text), ("opencollection.yml", secret)]);
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, "", "cle", "sentinelle-cle");
    let question = ring.question();
    let asking = question.lock().unwrap();
    let bench = bench.restarted();
    let collection = bench.wait_collection(|found| found.state == CollectionState::Ready);
    let doc = bench.doc(&collection, "r.yml");
    let shot = Shot::default();
    let send = shot.send.clone();
    thread::scope(|scope| {
        let sent = scope.spawn(|| bench.shoot(&doc, shot));
        // L'aperçu, lui, n'attend personne.
        let shown = bench.preview(&doc, None).unwrap();
        assert_eq!((shown.missing.len(), shown.missing[0].secret), (1, true));
        bench.shell.send_cancel(send).unwrap();
        assert_eq!(sent.join().unwrap().unwrap_err().code, CANCELLED);
        drop(asking);
    });
    assert!(server.got_nothing());
}

/// Pendant l'attente du navigateur : l'écoute se ferme avec la demande, et son port redevient libre.
#[test]
fn cancelling_stops_listening_for_the_browser() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let port = {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        free.local_addr().unwrap().port()
    };
    let auth = format!(
        "  auth:\n    type: oauth2\n    flow: authorization_code\n    authorizationUrl: {0}/accord\n    accessTokenUrl: {0}/jeton\n    callbackUrl: http://127.0.0.1:{port}/retour\n    credentials:\n      clientId: essai\n",
        server.at("")
    );
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), &auth))]);
    let doc = bench.doc(&collection, "r.yml");
    let is_listening = || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
    let copy = |send: &SendId| bench.shell.authorization_copy(send.clone());
    for is_alone in [false, true] {
        let send = id();
        thread::scope(|scope| {
            let sent = scope.spawn(|| match is_alone {
                true => bench.fetch_token(&doc, None, send.clone()).map(drop),
                false => {
                    let shot = Shot {
                        send: send.clone(),
                        ..Shot::default()
                    };
                    bench.shoot(&doc, shot).map(drop)
                }
            });
            bench.wait_phase(&send, Phase::Authorize);
            bench.until(|| !bench.desk.opened.lock().unwrap().is_empty());
            assert!(is_listening());
            // L'adresse se copie, sans jamais passer par la webview.
            copy(&send).unwrap();
            let opened = bench.desk.opened.lock().unwrap().pop().unwrap();
            assert_eq!(
                bench.desk.copied.lock().unwrap().pop(),
                Some((opened, true))
            );
            bench.shell.send_cancel(send.clone()).unwrap();
            assert_eq!(sent.join().unwrap().unwrap_err().code, CANCELLED);
        });
        bench.until(|| !is_listening());
        assert_eq!(copy(&send).unwrap_err().code, CANCELLED);
    }
    assert!(server.got_nothing());
}

/// Le coffre est fermé : la webview pose la question, puis refait la même commande avec le même identifiant.
#[test]
fn a_send_refused_by_the_vault_is_sent_again_under_the_same_name() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::with(Ring::absent());
    let auth = "  auth:\n    type: bearer\n    token: \"{{cle}}\"\n";
    let secret = "opencollection: 1.0.0\ninfo:\n  name: Essai\nrequest:\n  variables:\n    - name: cle\n      secret: true\n";
    let text = request("GET", &server.at("/"), auth);
    bench.write("essai", &[("r.yml", &text), ("opencollection.yml", secret)]);
    let collection = bench.open(&bench.path("essai"));
    let phrase = "une phrase de passe";
    // Ouvert puis créé par la phrase de passe : ce poste n'a pas de trousseau.
    let doc = bench.doc(&collection, "r.yml");
    bench.save_secret(&doc, "cle", "x").unwrap_err();
    bench.shell.vault_unlock(phrase.to_owned()).unwrap();
    bench.fill(&doc, "", "cle", "sentinelle-cle");
    let bench = bench.restarted();
    let collection = bench.wait_collection(|found| found.state == CollectionState::Ready);
    let doc = bench.doc(&collection, "r.yml");

    let shown = bench.preview(&doc, None).unwrap();
    assert_eq!(
        (&*shown.missing[0].name, shown.missing[0].secret),
        ("cle", true)
    );
    let send = id();
    let shoot = || {
        let shot = Shot {
            send: send.clone(),
            ..Shot::default()
        };
        bench.shoot(&doc, shot)
    };
    for _ in 0..2 {
        assert_eq!(shoot().unwrap_err().code, "secrets.passphrase_required");
    }
    assert!(server.got_nothing());
    bench.shell.vault_unlock(phrase.to_owned()).unwrap();
    shoot().unwrap();
    assert!(
        server
            .next()
            .contains("\r\nAuthorization: Bearer sentinelle-cle\r\n")
    );
}

/// Une copie sans réponse n'a accès à aucun secret : l'aperçu le montre manquant, l'envoi pose la question.
#[test]
fn an_unanswered_copy_shows_its_secrets_missing_and_does_not_send() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let auth = "  auth:\n    type: bearer\n    token: \"{{cle}}\"\n";
    let secret = "opencollection: 1.0.0\ninfo:\n  name: Essai\nrequest:\n  variables:\n    - name: cle\n      secret: true\n";
    let text = request("GET", &server.at("/"), auth);
    let collection = bench.open_with(&[("r.yml", &text), ("opencollection.yml", secret)]);
    bench.fill(
        &bench.doc(&collection, "r.yml"),
        "",
        "cle",
        "sentinelle-cle",
    );
    copy(&bench.path("essai"), &bench.path("copie"));
    let copied = bench.open(&bench.path("copie"));
    bench.wait_collection(|found| matches!(found.state, CollectionState::Copied { .. }));
    let doc = bench.doc(&copied, "r.yml");
    let shown = bench.preview(&doc, None).unwrap();
    assert!(shown.missing[0].secret);
    assert_eq!(bench.send(&doc).unwrap_err().code, "secrets.copy");
    let reveal = bench.shell.secret_reveal(doc.id.clone(), "cle".to_owned());
    assert_eq!(reveal.unwrap_err().code, "secrets.copy");
    let answered = bench
        .shell
        .collection_identify(copied.id.clone(), CopyAnswer::Share);
    answered.unwrap();
    bench.send(&doc).unwrap();
    assert!(server.next().contains("Bearer sentinelle-cle"));
}

/// L'exécuteur reste libre : trente serveurs muets n'empêchent pas une réponse d'arriver.
#[test]
fn silent_servers_do_not_hold_the_others_back() {
    let (silent, server) = (stalled(""), Server::new(|_| ok("", "")));
    let bench = Bench::new();
    let files = [
        ("muet.yml", &*request("GET", &silent.at("/"), "")),
        ("r.yml", &*request("GET", &server.at("/"), "")),
    ];
    let collection = bench.open_with(&files);
    let mute = bench.doc(&collection, "muet.yml");
    let sends: Vec<_> = (0..30).map(|_| id()).collect();
    let sent = sends.iter().map(|send| {
        let call = Arc::clone(&bench.shell).request_send(
            mute.id.clone(),
            mute.revision,
            None,
            send.clone(),
            Vec::new(),
            false,
            false,
            false,
            Vec::new(),
        );
        tauri::async_runtime::spawn(call)
    });
    let sent: Vec<_> = sent.collect();
    sends
        .iter()
        .for_each(|send| bench.wait_phase(send, Phase::Wait));
    bench.send(&bench.doc(&collection, "r.yml")).unwrap();
    for (send, sent) in sends.iter().zip(sent) {
        bench.shell.send_cancel(send.clone()).unwrap();
        assert_eq!(block_on(sent).unwrap().unwrap_err().code, CANCELLED);
    }
}
