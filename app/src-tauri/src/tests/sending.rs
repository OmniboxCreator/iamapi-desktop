//! Envoyer, contre des serveurs locaux (docs/06, section 7).

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::thread;

const LOCAL: &str = "environments/local.yml";

/// Valeur d'un en-tête reçu, casse du nom indifférente.
fn header<'r>(request: &'r str, name: &str) -> Option<&'r str> {
    let lines = request.lines().take_while(|line| !line.is_empty());
    let mut headers = lines.filter_map(|line| line.split_once(": "));
    let found = headers.find(|(own, _)| own.eq_ignore_ascii_case(name));
    found.map(|(_, value)| value)
}

#[test]
fn prompts_only_fill_requested_names_once_for_this_send() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let text = request(
        "GET",
        &server.at("/{{?Compte}}"),
        "  headers:\n    - name: X-Id\n      value: '{{?Compte}}'\n",
    );
    let collection = bench.open_with(&[("r.yml", &text)]);
    let doc = bench.doc(&collection, "r.yml");
    let preview = bench.preview(&doc, None).unwrap();
    assert_eq!(preview.missing.len(), 1);
    let send = |name: &str| {
        bench.shoot(
            &doc,
            Shot {
                answers: vec![(name.into(), "active".into())],
                ..Shot::default()
            },
        )
    };
    assert_eq!(send("Compte").unwrap_err().code, "ui.doc_stale");
    send("?Compte").unwrap();
    let received = server.next();
    assert!(received.starts_with("GET /active "));
    assert_eq!(header(&received, "X-Id"), Some("active"));
    assert_eq!(
        bench.preview(&doc, None).unwrap().missing[0].name,
        "?Compte"
    );
    assert!(bench.send(&doc).is_err());
}

#[test]
fn a_draft_leaves_as_the_screen_shows_it_with_its_secret() {
    let server = Server::new(|_| ok("X-Id: a\r\n", "bonjour"));
    let bench = Bench::new();
    let text = request(
        "POST",
        "{{hote}}/clients?page=1",
        "  headers:\n    - name: X-Cle\n      value: \"{{cle}}\"\n  body:\n    type: json\n    data: '{\"a\": 1}'\n",
    );
    let environment = format!(
        "name: local\nvariables:\n  - name: hote\n    value: {}\n  - name: cle\n    secret: true\n",
        server.at("")
    );
    let collection = bench.open_with(&[("r.yml", &text), (LOCAL, &environment)]);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, LOCAL, "cle", "sentinelle-cle");
    // Pas encore enregistré.
    bench.edit(&doc, |value| {
        value["http"]["url"] = "{{hote}}/clients?page=2".into()
    });

    let exchange = bench.send_in(&doc, LOCAL).unwrap();

    let received = server.next();
    assert!(
        received.starts_with("POST /clients?page=2 HTTP/1.1\r\n"),
        "{received}"
    );
    assert_eq!(header(&received, "X-Cle"), Some("sentinelle-cle"));
    assert!(received.ends_with("\r\n\r\n{\"a\": 1}"));
    assert_eq!((exchange.status, exchange.size), (200, 7));
    assert_eq!(exchange.address, server.at("/clients?page=2"));
    assert_eq!(exchange.environment.unwrap().name, "local");
    assert_eq!(exchange.body, BodyKind::Text);
    let sent = exchange
        .sent
        .iter()
        .find(|one| one.name == "X-Cle")
        .unwrap();
    assert_eq!((&*sent.value, sent.masked), ("•••", true));
    let kept = bench.shell.kept(&exchange.response).unwrap();
    let body = fs::read_to_string(&kept.exchange.response.body.path).unwrap();
    assert_eq!(body, "bonjour");
    // Rien n'est écrit dans la collection : ni le brouillon, ni la valeur.
    assert_eq!(fs::read_to_string(bench.path("essai/r.yml")).unwrap(), text);
}

/// Un cookie reçu repart à la requête suivante de la même collection, et d'elle seule.
#[test]
fn a_cookie_received_goes_back_to_the_same_collection_only() {
    let server = Server::new(|_| ok("Set-Cookie: session=sentinelle-1; Path=/\r\n", ""));
    let bench = Bench::new();
    let text = request("GET", &server.at("/"), "");
    let collection = bench.open_with(&[("r.yml", &text)]);
    let doc = bench.doc(&collection, "r.yml");
    bench.write("autre", &[("r.yml", &text)]);
    let other = bench.open(&bench.path("autre"));
    let of_other = bench.doc(&other, "r.yml");

    let exchange = bench.send(&doc).unwrap();
    assert_eq!(header(&server.next(), "Cookie"), None);
    let received = exchange.headers.iter().find(|one| one.name == "set-cookie");
    assert_eq!(received.unwrap().value, "•••");

    let preview = bench.preview(&doc, None).unwrap();
    let shown = preview.headers.iter().find(|one| one.name == "Cookie");
    assert_eq!(shown.unwrap().value, "•••");
    bench.send(&doc).unwrap();
    assert_eq!(
        header(&server.next(), "Cookie"),
        Some("session=sentinelle-1")
    );
    bench.send(&of_other).unwrap();
    assert_eq!(header(&server.next(), "Cookie"), None);

    let list = |collection: &Collection| {
        let id = Some(collection.id.clone());
        bench.shell.cookies_list(id).unwrap()
    };
    assert_eq!(list(&collection).len(), 1);
    // Fermée puis rouverte, elle n'a plus rien.
    for id in [&doc.id, &of_other.id] {
        bench.shell.doc_close(id.clone()).unwrap();
    }
    bench.shell.collection_close(collection.id.clone()).unwrap();
    let again = bench.open(&bench.path("essai"));
    assert_eq!(list(&again), []);
    assert_eq!(list(&other).len(), 1);
}

/// `POST` devient `GET` sur un 303, et l'authentification ne suit pas chez un autre hôte.
#[test]
fn a_redirection_shows_each_step_and_what_it_did_not_carry() {
    let last = Server::new(|_| json("{}"));
    let to = format!("http://localhost:{}/fin", last.port);
    let first = Server::new(move |_| found(303, &to, ""));
    let bench = Bench::new();
    let auth = "  auth:\n    type: bearer\n    token: sentinelle-jeton\n";
    let text = request("POST", &first.at("/debut"), auth);
    let collection = bench.open_with(&[("r.yml", &text)]);
    let exchange = bench.send(&bench.doc(&collection, "r.yml")).unwrap();

    assert_eq!(
        header(&first.next(), "Authorization"),
        Some("Bearer sentinelle-jeton")
    );
    assert_eq!(header(&last.next(), "Authorization"), None);
    let end = format!("http://localhost:{}/fin", last.port);
    assert_eq!((&*exchange.method, &*exchange.address), ("GET", &*end));
    let expected = Redirect {
        status: 303,
        address: first.at("/debut"),
        removed: vec!["Authorization".to_owned()],
    };
    assert_eq!(exchange.redirects, [expected]);
    assert_eq!(exchange.body, BodyKind::Json);
}

/// La question citait une méthode et une adresse : si autre chose partirait, rien ne part.
#[test]
fn a_protected_environment_only_gets_what_was_confirmed() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let environment = format!(
        "name: local\nvariables:\n  - name: hote\n    value: {}\n",
        server.at("")
    );
    let files = [
        ("r.yml", &*request("delete", "{{hote}}/clients/1", "")),
        ("lire.yml", &*request("get", "{{hote}}/clients", "")),
        (LOCAL, &environment),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    let shell = &bench.shell;
    shell
        .environment_protect(collection.id.clone(), path(LOCAL), true)
        .unwrap();
    let doc = bench.doc(&collection, "r.yml");
    let shown = bench.preview(&doc, Some(LOCAL)).unwrap();
    let write = |method: &str, address: &str| Write {
        method: method.to_owned(),
        address: address.to_owned(),
    };
    assert_eq!(shown.writes, [write("DELETE", &shown.address)]);
    let shoot = |confirmed: Vec<Write>| {
        let environment = Some(path(LOCAL));
        let shot = Shot {
            confirmed,
            environment,
            ..Shot::default()
        };
        bench.shoot(&doc, shot)
    };
    let refused = shoot(Vec::new()).unwrap_err();
    assert_eq!(refused.code, "ui.environment_protected");
    for (method, address) in [("PUT", &*shown.address), ("DELETE", "http://ailleurs/")] {
        let refused = shoot(vec![write(method, address)]).unwrap_err();
        assert_eq!(refused.code, "ui.doc_stale");
    }
    assert!(server.got_nothing());
    shoot(shown.writes).unwrap();
    assert!(server.next().starts_with("DELETE /clients/1 "));
    // Lire ne demande rien.
    let reading = bench.doc(&collection, "lire.yml");
    assert_eq!(bench.preview(&reading, Some(LOCAL)).unwrap().writes, []);
    bench.send_in(&reading, LOCAL).unwrap();
    assert!(server.next().starts_with("GET /clients "));
}

#[test]
fn what_the_screen_no_longer_shows_does_not_leave() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let text = request("GET", &server.at("/{{rien}}"), "");
    let collection = bench.open_with(&[("r.yml", &text), (LOCAL, "name: local\nvariables: []\n")]);
    let doc = bench.doc(&collection, "r.yml");
    let refused = bench.send_in(&doc, LOCAL).unwrap_err();
    assert_eq!(refused.code, "ui.environment_changed");
    let missing = bench.send(&doc).unwrap_err();
    assert_eq!(missing.code, "request.missing_variables");
    assert_eq!(missing.params["names"], "rien");
    let stale = bench
        .shell
        .request_preview(doc.id.clone(), doc.revision + 1, None, Vec::new());
    assert_eq!(stale.unwrap_err().code, "ui.doc_stale");
    let empty = bench.shell.doc_new(None).unwrap();
    let refused = bench.send(&empty).unwrap_err();
    assert_eq!(
        (&*refused.code, refused.field.as_deref()),
        ("request.url_host", Some("/http/url"))
    );
    assert!(server.got_nothing());

    let shot = Shot {
        allow_missing: true,
        ..Shot::default()
    };
    bench.shoot(&doc, shot).unwrap();
    assert!(server.next().starts_with("GET /%7B%7Brien%7D%7D "));

    // Un repère n'est pas une variable : il ne part pas, même pour qui envoie quand même.
    let text = request("GET", &server.at("/{{$masked:/http/auth/token}}"), "");
    bench.write("essai", &[("perdu.yml", &text)]);
    let shot = Shot {
        allow_missing: true,
        ..Shot::default()
    };
    let refused = bench.shoot(&bench.doc(&collection, "perdu.yml"), shot);
    assert_eq!(refused.unwrap_err().code, "ui.secret_lost");
    assert!(server.got_nothing());
}

/// Un vieux serveur écrit en ISO-8859-1 : ses lettres se lisent, aucune n'est remplacée.
#[test]
fn a_header_in_an_old_charset_is_read_as_it_was_written() {
    let answer = b"HTTP/1.1 200 OK\r\nX-Nom: caf\xe9\r\nContent-Length: 0\r\n\r\n";
    let server = Server::new(|_| Reply::Raw(answer.to_vec()));
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), ""))]);
    let exchange = bench.send(&bench.doc(&collection, "r.yml")).unwrap();
    let name = exchange.headers.iter().find(|one| one.name == "x-nom");
    assert_eq!(name.unwrap().value, "café");
}

/// Un parent changé sans que personne ne l'annonce, comme sur un partage réseau : ce que l'écran ne montrait pas ne part pas. Celui
/// d'une autre requête, ou celui que l'on vient d'enregistrer ici, ne retient rien.
#[test]
fn a_parent_changed_unseen_stops_the_send_that_depends_on_it() {
    let [shown, other] = [(); 2].map(|()| Server::new(|_| ok("", "")));
    let bench = Bench::new();
    let environment = |server: &Server| {
        format!(
            "name: local\nvariables:\n  - name: hote\n    value: {}\n",
            server.at("")
        )
    };
    let folder = |v: &str| {
        format!(
            "info:\n  name: F\n  type: folder\nrequest:\n  auth: inherit\n  variables:\n    - name: v\n      value: {v}\n"
        )
    };
    let files = [
        ("r.yml", &*request("DELETE", "{{hote}}/clients/1", "")),
        ("F/r.yml", &*request("GET", "{{hote}}/{{v}}", "")),
        ("F/folder.yml", &folder("avant")),
        (LOCAL, &environment(&shown)),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    bench.unwatch(&collection);
    let [doc, inner] = ["r.yml", "F/r.yml"].map(|name| bench.doc(&collection, name));
    for doc in [&doc, &inner] {
        bench.preview(doc, Some(LOCAL)).unwrap();
    }

    bench.write("essai", &[(LOCAL, &environment(&other))]);
    bench.forget_events();
    let refused = bench.send_in(&doc, LOCAL).unwrap_err();
    assert_eq!(refused.code, "ui.doc_stale");
    assert!(shown.got_nothing() && other.got_nothing());
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    let now = bench.preview(&doc, Some(LOCAL)).unwrap();
    assert_eq!(now.address, other.at("/clients/1"));
    bench.send_in(&doc, LOCAL).unwrap();
    assert!(other.next().starts_with("DELETE /clients/1 "));

    bench.write("essai", &[("F/folder.yml", &folder("apres"))]);
    bench.send_in(&doc, LOCAL).unwrap();
    other.next();

    let parent = bench.doc(&collection, LOCAL);
    let (revision, _) = bench.edit(&parent, |value| {
        value["variables"][0]["value"] = shown.at("").into();
    });
    bench.save(&parent, revision).unwrap();
    bench.send_in(&doc, LOCAL).unwrap();
    assert!(shown.next().starts_with("DELETE /clients/1 "));
}

/// Certificat signé par lui-même : refusé, puis accepté une fois, pour ce seul serveur.
#[test]
fn a_refused_certificate_is_accepted_once_and_only_when_asked() {
    let server = distrusted(|_| ok("", "ok"));
    let bench = Bench::new();
    let url = format!("https://localhost:{}/", server.port);
    let collection = bench.open_with(&[("r.yml", &request("GET", &url, ""))]);
    let doc = bench.doc(&collection, "r.yml");
    let shoot = |insecure| {
        bench.shoot(
            &doc,
            Shot {
                insecure,
                ..Shot::default()
            },
        )
    };

    // Sans refus rendu à l'instant, demander à s'en passer ne vaut rien.
    let refused = shoot(true).unwrap_err();
    assert_eq!(refused.code, "net.tls_self_signed", "{refused:?}");
    let exchange = shoot(true).unwrap();
    server.next();
    let ignored = exchange.tls.unwrap().ignored.unwrap();
    assert_eq!(
        (&*ignored.code, &*ignored.params["host"]),
        ("net.tls_self_signed", "localhost")
    );
    // Une fois : ni l'envoi suivant, ni celui qui le redemande sans nouveau refus.
    assert_eq!(shoot(true).unwrap_err().code, "net.tls_self_signed");
    assert_eq!(shoot(false).unwrap_err().code, "net.tls_self_signed");

    // Choix de ce poste pour cette requête : il dure.
    bench.verify_tls(&doc, false).unwrap();
    for _ in 0..2 {
        shoot(false).unwrap();
        server.next();
    }
    // Réglage de l'application : il vaut dès l'envoi suivant.
    bench.verify_tls(&doc, true).unwrap();
    assert!(shoot(false).is_err());
    let settings = Settings {
        verify_tls: false,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    shoot(false).unwrap();
}

/// Le choix durable vaut pour le serveur que montrait l'écran, pas pour celui où mène un autre environnement.
#[test]
fn an_unchecked_certificate_is_for_the_server_of_that_moment() {
    const OTHER: &str = "environments/autre.yml";
    let [here, there] = [(); 2].map(|()| distrusted(|_| ok("", "")));
    let bench = Bench::new();
    let named = |name: &str, host: &str, server: &Server| {
        let port = server.port;
        format!("name: {name}\nvariables:\n  - name: hote\n    value: {host}:{port}\n")
    };
    let files = [
        ("r.yml", &*request("GET", "https://{{hote}}/", "")),
        (LOCAL, &named("local", "localhost", &here)),
        (OTHER, &named("autre", "127.0.0.1", &there)),
    ];
    let collection = bench.open_with(&files);
    // Ce que l'aperçu en dit est ce que fait l'envoi.
    let is_checked = |bench: &Bench, environment: &str| {
        bench.choose(&collection, environment);
        let doc = bench.doc(&collection, "r.yml");
        let refused = bench.send_in(&doc, environment).err();
        let code = refused.map(|failure| failure.code).unwrap_or_default();
        assert!(code.is_empty() || code.starts_with("net.tls_"), "{code}");
        let shown = bench.preview(&doc, Some(environment)).unwrap();
        assert_eq!(shown.verify_tls, !code.is_empty(), "{environment}");
        shown.verify_tls
    };
    let verify = |environment: &str, verify: bool| {
        bench.choose(&collection, environment);
        let doc = bench.doc(&collection, "r.yml");
        bench.verify_tls(&doc, verify).unwrap();
    };
    verify(LOCAL, false);
    assert!(!is_checked(&bench, LOCAL));
    assert!(is_checked(&bench, OTHER));
    assert!(there.got_nothing());
    // Un choix par serveur : l'un ne défait pas l'autre.
    verify(OTHER, false);
    assert!(!is_checked(&bench, OTHER) && !is_checked(&bench, LOCAL));
    verify(LOCAL, true);
    assert!(is_checked(&bench, LOCAL) && !is_checked(&bench, OTHER));
    let bench = bench.restarted();
    bench.wait_collection(|found| found.state == CollectionState::Ready);
    assert!(is_checked(&bench, LOCAL) && !is_checked(&bench, OTHER));
}

/// Sans adresse complète, rien ne dit de quel serveur il s'agit. Hors de toute collection, le choix survit aussi au redémarrage.
#[test]
fn an_unchecked_certificate_needs_the_address_of_a_server() {
    let bench = Bench::new();
    let doc = bench.shell.doc_new(None).unwrap();
    let choose = |url: &str| {
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        bench.edit(&now, |value| value["http"]["url"] = url.into());
        bench
            .verify_tls(&doc, false)
            .map_err(|failure| failure.code)
    };
    let refused = |code: &str| Err(code.to_owned());
    assert_eq!(choose(""), refused("request.url_host"));
    let missing = "https://{{hote}}/";
    assert_eq!(choose(missing), refused("request.missing_variables"));
    assert!(bench.is_checked(&doc));
    assert_eq!(choose("https://localhost:8443/{{id}}"), Ok(()));
    let stale = bench.shell.doc_verify_tls(doc.id.clone(), 1, true);
    assert_eq!(stale.unwrap_err().code, "ui.doc_stale");
    let bench = bench.restarted();
    assert!(!bench.preview(&doc, None).unwrap().verify_tls);
}

/// Vingt envois à la fois, dont deux du même document : chacun a sa réponse. Au-delà de vingt, la première de ces deux-là pourrait
/// déjà avoir laissé sa place.
#[test]
fn many_sends_at_once_do_not_mix() {
    let server = Server::new(|request| {
        let path = request.split(' ').nth(1).unwrap().to_owned();
        ok("", &path)
    });
    let bench = Bench::new();
    let names: Vec<_> = (0..19).map(|n| format!("r{n}.yml")).collect();
    let texts: Vec<_> = (0..19)
        .map(|n| request("GET", &server.at(&format!("/{n}")), ""))
        .collect();
    let files: Vec<_> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (&**name, &**text))
        .collect();
    let collection = bench.open_with(&files);
    let mut docs: Vec<_> = names
        .iter()
        .map(|name| bench.doc(&collection, name))
        .collect();
    docs.push(docs[0].clone());
    thread::scope(|scope| {
        let sends: Vec<_> = docs
            .iter()
            .map(|doc| (doc, scope.spawn(|| bench.send(doc).unwrap())))
            .collect();
        for (doc, sent) in sends {
            let kept = bench.shell.kept(&sent.join().unwrap().response).unwrap();
            let body = fs::read_to_string(&kept.exchange.response.body.path).unwrap();
            assert_eq!(doc.path.clone().unwrap().0, format!("r{}.yml", &body[1..]));
            assert_eq!(kept.doc, doc.id);
        }
    });
}

/// Les phases arrivent dans l'ordre, sous l'identifiant de cet envoi, et rien d'autre que des phases.
#[test]
fn each_phase_is_told_in_order() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), ""))]);
    let doc = bench.doc(&collection, "r.yml");
    bench.forget_events();
    let shot = Shot::default();
    let send = shot.send.clone();
    bench.shoot(&doc, shot).unwrap();
    let phases = bench.events().into_iter().map(|event| match event {
        AppEvent::SendProgress {
            send: own, phase, ..
        } if own == send => phase,
        other => panic!("{other:?}"),
    });
    let phases: Vec<_> = phases.collect();
    assert_eq!(
        phases,
        [Phase::Connect, Phase::Send, Phase::Wait, Phase::Download]
    );
}

/// Tout est figé au départ : changer d'environnement, de valeur ou de texte pendant l'attente n'y touche plus.
#[test]
fn what_changes_during_a_send_does_not_reach_it() {
    let gate = Arc::new(Mutex::new(()));
    let answered = Arc::clone(&gate);
    let last = Server::new(|_| ok("", ""));
    let to = last.at("/fin");
    let first = Server::new(move |_| {
        drop(answered.lock());
        found(307, &to, "")
    });
    let bench = Bench::new();
    let named = |name: &str| format!("name: {name}\nvariables:\n  - name: v\n    value: {name}\n");
    let more = "  headers:\n    - name: X-V\n      value: \"{{v}}\"\n";
    let files = [
        ("r.yml", &*request("GET", &first.at("/{{v}}"), more)),
        (LOCAL, &named("local")),
        ("environments/autre.yml", &named("autre")),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "r.yml");
    let closed = gate.lock().unwrap();
    let exchange = thread::scope(|scope| {
        let sent = scope.spawn(|| bench.send_in(&doc, LOCAL).unwrap());
        bench.wait(|event| match event {
            AppEvent::SendProgress {
                phase: Phase::Wait, ..
            } => Some(()),
            _ => None,
        });
        bench.choose(&collection, "environments/autre.yml");
        bench.edit(&doc, |value| {
            value["http"]["headers"][0]["value"] = "x".into()
        });
        drop(closed);
        sent.join().unwrap()
    });
    assert!(first.next().starts_with("GET /local "));
    assert_eq!(header(&last.next(), "X-V"), Some("local"));
    assert_eq!(exchange.environment.unwrap().name, "local");
}

/// Proxy des réglages, compte compris : son mot de passe vient du coffre.
#[test]
fn the_proxy_of_the_settings_serves_the_next_send() {
    let (proxy, target) = (Server::new(|_| ok("", "")), "http://exemple.test/x");
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", target, ""))]);
    let doc = bench.doc(&collection, "r.yml");
    let through = ProxySettings {
        mode: ProxyMode::Manual,
        host: "127.0.0.1".to_owned(),
        port: Some(proxy.port),
        username: "ada".to_owned(),
        ..ProxySettings::default()
    };
    let settings = Settings {
        proxy: through,
        ..Settings::default()
    };
    let password = Some("sentinelle-proxy".to_owned());
    bench.shell.settings_save(settings, password).unwrap();
    let name = format!("127.0.0.1:{}", proxy.port);
    let shown = bench.preview(&doc, None).unwrap().proxy.unwrap();
    assert_eq!(
        shown,
        ProxyUse {
            address: name.clone(),
            from_collection: false,
            allowed: true
        }
    );
    let exchange = bench.send(&doc).unwrap();
    let received = proxy.next();
    assert!(
        received.starts_with(&format!("GET {target} HTTP/1.1\r\n")),
        "{received}"
    );
    // ada:sentinelle-proxy
    let account = Some("Basic YWRhOnNlbnRpbmVsbGUtcHJveHk=");
    assert_eq!(header(&received, "Proxy-Authorization"), account);
    assert_eq!(exchange.proxy, Some(name));
}

/// Un script des réglages est annoncé sans être consulté. Injoignable, la requête part sans lui, et l'écran le dit : à côté de la réponse,
/// ou dans l'échec, que sa vraie cause n'expliquerait pas. Le jouer demande un vrai enfant : voir `scripts/essai-proxy`.
#[test]
fn a_script_of_the_settings_is_announced_then_told_if_it_is_missing() {
    let bench = Bench::new();
    *bench.desk.files.lock().unwrap() = vec!["/nulle/part/proxy.pac".into()];
    let script = bench.shell.proxy_script_pick().unwrap().unwrap();
    assert_eq!(bench.shell.proxy_script_pick().unwrap(), None);
    let own = own_address();
    let listener = answering(own);
    let port = listener.unwrap_or(9);
    let closed = request("GET", &format!("http://{own}:9/x"), "");
    let open = request("GET", &format!("http://{own}:{port}/x"), "");
    let collection = bench.open_with(&[("closed.yml", &closed), ("open.yml", &open)]);
    let through = ProxySettings {
        mode: ProxyMode::Script,
        script: script.clone(),
        ..ProxySettings::default()
    };
    let settings = Settings {
        proxy: through,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();

    let doc = bench.doc(&collection, "closed.yml");
    let shown = bench.preview(&doc, None).unwrap();
    assert_eq!((shown.proxy, shown.proxy_by_script), (None, true));
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(refused.code, "net.unrouted");
    assert_eq!(refused.params["host"], own.to_string());
    if listener.is_some() {
        let exchange = bench.send(&bench.doc(&collection, "open.yml")).unwrap();
        assert_eq!((exchange.proxy, exchange.proxy_source), (None, None));
        let told = exchange.script_skipped.unwrap();
        assert_eq!(told.code, "net.proxy_script_unread");
        assert_eq!(told.params["place"], script);
    }
}

/// Ce poste, vu du réseau : sous `127.0.0.1`, aucun script ne serait consulté. Choisir une route n'envoie rien.
fn own_address() -> IpAddr {
    let route = UdpSocket::bind("0.0.0.0:0").unwrap();
    route.connect("192.0.2.1:9").unwrap();
    route.local_addr().unwrap().ip()
}

/// Répond une fois à cette adresse. Pas sous Windows, dont le pare-feu poserait une question.
fn answering(own: IpAddr) -> Option<u16> {
    if cfg!(windows) {
        return None;
    }
    let listener = TcpListener::bind((own, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
    });
    Some(port)
}

#[test]
fn the_timeout_of_the_settings_serves_the_next_send() {
    let slow = Server::new(|_| Reply::Stalled(String::new()));
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &slow.at("/"), ""))]);
    let settings = Settings {
        timeout_ms: 300,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    let refused = bench.send(&bench.doc(&collection, "r.yml")).unwrap_err();
    assert_eq!(refused.code, "net.timeout_wait");
}

#[test]
fn desktop_scripts_require_the_current_collection() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let text = request(
        "GET",
        &server.at("/"),
        "runtime:\n  scripts:\n    - type: before-request\n      code: throw Error('stop')\n",
    );
    let collection = bench.open_with(&[("r.yml", &text)]);
    let doc = bench.doc(&collection, "r.yml");
    bench.preview(&doc, None).unwrap();
    let wrong = Shot {
        scripts: Some("other".into()),
        ..Shot::default()
    };
    assert_eq!(bench.shoot(&doc, wrong).unwrap_err().code, "ui.doc_stale");
    assert!(server.got_nothing());
    bench.unwatch(&collection);
    fs::write(
        bench.path("essai/iamapi.json"),
        format!(r#"{{"id":"{}"}}"#, uuid::Uuid::new_v4()),
    )
    .unwrap();
    let stale = Shot {
        scripts: Some(collection.script_scope.clone()),
        ..Shot::default()
    };
    assert_eq!(bench.shoot(&doc, stale).unwrap_err().code, "ui.doc_stale");
    assert!(bench.send(&doc).unwrap().checks.is_empty());
    assert!(server.next().starts_with("GET / "));
}

fn scripted_request(server: &Server) -> String {
    request(
        "GET",
        &server.at("/{{id}}"),
        r#"  headers:
    - name: Authorization
      value: Bearer private-key
runtime:
  scripts:
    - type: before-request
      code: |
        expect(req.getExecutionMode()).to.equal('standalone')
        expect(req.getAuthMode()).to.equal('bearer')
        bru.setVar('id', '42')
    - type: tests
      code: |
        test('body', () => expect(res.getBody()).to.equal('ok'))
        test(req.getHeader('Authorization'), () => { throw Error('cookie-private') })
        bru.visualize('table', { name:'A', provider:'ag-grid', props:{
          columnDefinitions:[{field:'id'}], rowData:[{id:'cookie-private'}]
        }})
  assertions:
    - expression: res.status
      operator: eq
      value: '200'
"#,
    )
}

#[test]
#[ignore = "IAMAPI_TEST_CHILD doit désigner le binaire iamapi de la CLI"]
fn desktop_scripts_run_against_the_real_server() {
    let server = Server::new(|_| ok("Set-Cookie: id=cookie-private; Path=/\r\n", "ok"));
    let bench = Bench::new();
    let text = scripted_request(&server);
    let collection = bench.open_with(&[("r.yml", &text), (LOCAL, "name: local\n")]);
    let doc = bench.doc(&collection, "r.yml");
    let send = |environment| {
        bench.shoot(
            &doc,
            Shot {
                scripts: Some(collection.script_scope.clone()),
                environment,
                ..Shot::default()
            },
        )
    };
    let result = send(None).unwrap();
    assert!(server.next().starts_with("GET /42 "));
    assert_eq!(result.status, 200);
    assert_eq!(result.tables, ["A\nid\n•••"]);
    let checks = &result.checks;
    assert_eq!(checks.len(), 3, "{checks:?}");
    assert_eq!(
        checks.iter().filter(|row| row.failure.is_some()).count(),
        1,
        "{checks:?}"
    );
    let shown = format!("{checks:?}");
    assert!(shown.contains("r.yml:2"), "{shown}");
    assert!(!shown.contains("private"), "{shown}");
    bench.edit(&doc, |value| {
        value["runtime"]["scripts"][0]["code"] = "throw Error('stop')".into()
    });
    let failure = send(None).unwrap_err();
    assert_eq!(failure.code, "ui.scripts.failed");
    assert!(failure.params["message"].contains("stop"));
    bench.choose(&collection, LOCAL);
    bench
        .shell
        .environment_protect(collection.id.clone(), path(LOCAL), true)
        .unwrap();
    let latest = bench.shell.doc_read(doc.id.clone()).unwrap();
    bench.edit(&latest, |value| {
        value["runtime"]["scripts"][0]["code"] = "req.setMethod('DELETE')".into()
    });
    assert_eq!(
        send(Some(path(LOCAL))).unwrap_err().code,
        "ui.environment_protected"
    );
    assert!(server.got_nothing());
}

#[test]
#[ignore = "IAMAPI_TEST_CHILD doit désigner le binaire iamapi de la CLI"]
fn desktop_scripts_require_separate_module_permission() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let text = request(
        "GET",
        &server.at("/"),
        "runtime:\n  scripts:\n    - type: before-request\n      code: req.setHeader('X-Local', require('./lib').value)\n",
    );
    let collection = bench.open_with(&[("r.yml", &text), ("lib.js", "exports.value = 'loaded'")]);
    let doc = bench.doc(&collection, "r.yml");
    let send = |scope| {
        bench.shoot(
            &doc,
            Shot {
                scripts: Some(scope),
                ..Shot::default()
            },
        )
    };
    assert_eq!(
        send(collection.script_scope.clone()).unwrap_err().code,
        "ui.scripts.failed"
    );
    assert!(server.got_nothing());
    send(format!("modules:{}", collection.script_scope)).unwrap();
    assert!(server.next().to_lowercase().contains("x-local: loaded"));
}

#[test]
#[ignore = "IAMAPI_TEST_CHILD doit désigner le binaire iamapi de la CLI"]
fn desktop_scripts_can_skip_an_exchange() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let text = request(
        "GET",
        &server.at("/"),
        "runtime:\n  scripts:\n    - type: before-request\n      code: bru.runner.skipRequest()\n",
    );
    let collection = bench.open_with(&[("r.yml", &text)]);
    let doc = bench.doc(&collection, "r.yml");
    let shot = Shot {
        scripts: Some(collection.script_scope),
        ..Shot::default()
    };
    assert_eq!(bench.shoot(&doc, shot).unwrap_err().code, "script.skipped");
    assert!(server.got_nothing());
}

fn runtime_collection(bench: &Bench, server: &Server) -> Collection {
    let write = request(
        "GET",
        &server.at("/write"),
        r#"  headers:
    - name: Cookie
      value: sid=opaque-long
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setVar('ref', bru.cookies.get('sid'))
        bru.cookies.add({key:'lang', value:'transient'})
        bru.setVar('lang', bru.cookies.get('lang'))
        bru.cookies.clear()
    - type: after-response
      code: |
        bru.setVar('alias', bru.getVar('lang'))
        bru.setVar('item', {id: 42, txt: '{{raw}}'})
        bru.setVar('obj', {password: 'bad'})
        bru.setVar('accessToken', 'bad')
"#,
    );
    let read = request("GET", &server.at("/{{item.id}}"), "");
    let remove = request(
        "GET",
        &server.at("/remove"),
        r#"runtime:
  scripts:
    - type: before-request
      code: |
        expect(bru.getVar('item')).to.deep.equal({id:42, txt:'{{raw}}'})
        for (const name of ['ref','lang','alias','obj','accessToken']) expect(bru.hasVar(name)).to.equal(false)
        bru.deleteVar('item')
"#,
    );
    let files = [
        ("a.yml", write.as_str()),
        ("b.yml", &read),
        ("c.yml", &remove),
        (LOCAL, "name: local\n"),
    ];
    bench.open_with(&files)
}

#[test]
#[ignore = "IAMAPI_TEST_CHILD doit désigner le binaire iamapi de la CLI"]
fn desktop_scripts_keep_only_public_runtime_values_for_the_same_grant() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let collection = runtime_collection(&bench, &server);
    let grant = || format!("{}:{}", uuid::Uuid::new_v4(), collection.script_scope);
    let scope = grant();
    let send = |name, scope: &str, environment| {
        let doc = bench.doc(&collection, name);
        bench.shoot(
            &doc,
            Shot {
                scripts: Some(scope.to_owned()),
                environment,
                ..Shot::default()
            },
        )
    };
    let write = || {
        send("a.yml", &scope, None).unwrap();
        assert!(server.next().starts_with("GET /write "));
    };
    write();
    send("b.yml", &scope, None).unwrap();
    assert!(server.next().starts_with("GET /42 "));
    send("c.yml", &scope, None).unwrap();
    assert!(server.next().starts_with("GET /remove "));
    assert_eq!(
        send("b.yml", &scope, None).unwrap_err().code,
        "request.missing_variables"
    );
    write();
    assert_eq!(
        send("b.yml", &grant(), None).unwrap_err().code,
        "request.missing_variables"
    );
    write();
    bench.choose(&collection, LOCAL);
    assert_eq!(
        send("b.yml", &scope, Some(path(LOCAL))).unwrap_err().code,
        "request.missing_variables"
    );
    assert!(server.got_nothing());
}
