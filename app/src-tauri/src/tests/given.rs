//! Accords donnés à une collection sans qu'un secret y soit nommé : montrés avec ses serveurs, et retirés de là.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use crate::db::Choices;

const MANIFEST: &str = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";
const SESSION: &str = "  auth:\n    type: ntlm\n    domain: \"negotiate:\"\n";
const PROFILE: &str = "  auth:\n    type: awsv4\n    profileName: iamapi-essai-absent\n    service: s3\n    region: eu-west-3\n";

fn accept(bench: &Bench, accepts: bool) {
    *bench.desk.accepts.lock().unwrap() = accepts;
}

fn questions(bench: &Bench) -> usize {
    std::mem::take(&mut *bench.desk.questions.lock().unwrap()).len()
}

fn rows(bench: &Bench, id: &CollectionId) -> Vec<AllowedServer> {
    bench.shell.secret_servers(id.clone()).unwrap()
}

/// La seule ligne montrée, telle que `scope`, nom et serveur.
fn only(bench: &Bench, id: &CollectionId, expected: [&str; 3]) -> AllowedServer {
    let [row] = <[_; 1]>::try_from(rows(bench, id)).unwrap();
    assert_eq!([&*row.scope, &*row.name, &*row.server], expected);
    row
}

fn withdraw(bench: &Bench, id: &CollectionId, row: AllowedServer) {
    bench.shell.server_revoke(id.clone(), 0, row).unwrap();
    assert!(rows(bench, id).is_empty());
}

#[test]
fn a_withdrawn_proxy_is_asked_again() {
    let proxy = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let manifest = format!(
        "{MANIFEST}config:\n  proxy:\n    inherit: false\n    config:\n      hostname: localhost\n      port: {}\n",
        proxy.port
    );
    let file = request("GET", "http://exemple.test/", "");
    let collection = bench.open_with(&[("opencollection.yml", &manifest), ("r.yml", &file)]);
    let (doc, id) = (bench.doc(&collection, "r.yml"), collection.id);
    accept(&bench, true);
    assert!(
        bench
            .shell
            .proxy_allow(doc.id.clone(), doc.revision)
            .unwrap()
    );
    bench.send(&doc).unwrap();
    proxy.next();
    let shown = only(
        &bench,
        &id,
        ["proxy", "", &format!("localhost:{}", proxy.port)],
    );

    // Une liste d'avant ne retire pas ce qui a pris sa place.
    let other = AllowedServer {
        server: "localhost:1".to_owned(),
        ..shown.clone()
    };
    let stale = bench.shell.server_revoke(id.clone(), 0, other).unwrap_err();
    assert_eq!(stale.code, "ui.doc_stale");
    assert!(bench.preview(&doc, None).unwrap().proxy.unwrap().allowed);

    bench.forget_events();
    withdraw(&bench, &id, shown);
    // L'écran relit l'aperçu, qui propose de nouveau l'accord.
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    assert!(!bench.preview(&doc, None).unwrap().proxy.unwrap().allowed);
    assert_eq!(bench.send(&doc).unwrap_err().code, "ui.proxy_unconfirmed");
    assert!(proxy.got_nothing());
}

/// Accepté, retiré, puis refusé : rien ne part, même après un redémarrage.
fn asked_again(auth: &str, scope: &str, name: &str, refusal: &str) {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let file = request("GET", &server.at("/"), auth);
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    let (doc, id) = (bench.doc(&collection, "r.yml"), collection.id);
    let origin = format!("http://127.0.0.1:{}", server.port);
    accept(&bench, true);
    // Ni ticket Kerberos ni profil ici : l'envoi peut échouer ensuite, l'accord est donné.
    let _ = bench.send(&doc);
    let _ = bench.send(&doc);
    assert_eq!(questions(&bench), 1);
    withdraw(&bench, &id, only(&bench, &id, [scope, name, &origin]));

    accept(&bench, false);
    while !server.got_nothing() {}
    assert_eq!(bench.send(&doc).unwrap_err().code, refusal);
    assert_eq!(questions(&bench), 1);
    let bench = bench.restarted();
    let collection = bench.open(&bench.path("essai"));
    let doc = bench.doc(&collection, "r.yml");
    assert_eq!(bench.send(&doc).unwrap_err().code, refusal);
    assert!(server.got_nothing());
}

#[test]
fn a_withdrawn_session_is_asked_again() {
    asked_again(SESSION, "session", "", "ui.session_refused");
}

#[test]
fn a_withdrawn_profile_is_asked_again() {
    asked_again(
        PROFILE,
        "profile",
        "iamapi-essai-absent",
        "ui.profile_refused",
    );
}

/// Le choix a trois places : la collection, le document ouvert, et celui d'une session précédente que rien n'a encore relu.
#[test]
fn a_certificate_is_checked_again_wherever_the_choice_was_kept() {
    for is_restarted in [false, true] {
        let server = distrusted(|_| ok("", ""));
        let bench = Bench::new();
        let address = format!("localhost:{}", server.port);
        let file = request("GET", &format!("https://{address}/"), "");
        let names = ["r.yml", "s.yml"];
        let collection = bench.open_with(&[
            ("opencollection.yml", MANIFEST),
            (names[0], &file),
            (names[1], &file),
        ]);
        let id = collection.id.clone();
        let docs = names.map(|name| bench.doc(&collection, name));
        for doc in &docs {
            bench.verify_tls(doc, false).unwrap();
            bench.send(doc).unwrap();
            // Un brouillon le fait revenir après un redémarrage.
            bench.edit(doc, |value| value["docs"] = "note".into());
        }
        let ready = |bench: Bench| {
            let bench = bench.restarted();
            bench.wait_collection(|found| found.state == CollectionState::Ready);
            bench
        };
        let bench = if is_restarted { ready(bench) } else { bench };
        let shown = rows(&bench, &id);
        let found: Vec<_> = shown.iter().map(|row| &*row.name).collect();
        assert_eq!(found, names);
        bench
            .shell
            .server_revoke(id.clone(), 0, shown[0].clone())
            .unwrap();
        only(&bench, &id, ["unchecked", "s.yml", &address]);
        // Le voisin garde le sien, et rien ne revient au redémarrage.
        let holds = |bench: &Bench| {
            let code = bench.send(&docs[0]).unwrap_err().code;
            assert!(code.starts_with("net.tls_"), "{code}");
            assert!(bench.preview(&docs[0], None).unwrap().verify_tls);
            bench.send(&docs[1]).unwrap();
        };
        holds(&bench);
        holds(&ready(bench));
    }
}

/// Un poste sans trousseau ni coffre n'a aucun secret : ses autres accords se retirent quand même.
#[test]
fn without_a_vault_the_other_agreements_are_still_shown() {
    let bench = Bench::with(Ring::absent());
    let file = request("GET", "https://localhost:8443/", "");
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    let doc = bench.doc(&collection, "r.yml");
    bench.verify_tls(&doc, false).unwrap();
    // Le trousseau a refusé un premier secret : le coffre attend une phrase de passe.
    bench.save_secret(&doc, "jeton", "sentinelle").unwrap_err();
    let id = collection.id;
    let shown = only(&bench, &id, ["unchecked", "r.yml", "localhost:8443"]);
    withdraw(&bench, &id, shown);
}

/// Trois requêtes d'un client public, deux vers la même API ; un proxy des réglages répond pour tous les serveurs.
pub fn public_client() -> (Server, Bench, Collection) {
    let proxy = Server::new(|request| match request.starts_with("POST ") {
        true => ok(
            "Content-Type: application/json\r\n",
            r#"{"access_token":"sentinelle-jeton","token_type":"Bearer"}"#,
        ),
        false => ok("", ""),
    });
    let bench = Bench::new();
    let auth = "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: http://sso.test/jeton\n    credentials:\n      clientId: essai\n";
    let files = [
        ("a.yml", "http://api.test/a"),
        ("b.yml", "http://api.test/b"),
        ("c.yml", "http://pirate.test/c"),
    ];
    let files = files.map(|(name, url)| (name, request("GET", url, auth)));
    let mut all = vec![("opencollection.yml", MANIFEST)];
    all.extend(files.iter().map(|(name, text)| (*name, &**text)));
    let collection = bench.open_with(&all);
    let settings = Settings {
        proxy: ProxySettings {
            mode: ProxyMode::Manual,
            host: "127.0.0.1".to_owned(),
            port: Some(proxy.port),
            ..ProxySettings::default()
        },
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    (proxy, bench, collection)
}

/// Le jeton OAuth 2.0 n'a pas de place au coffre : son serveur se demande même la première fois, se retient avec la collection,
/// se montre et se retire.
#[test]
fn the_token_of_a_public_client_asks_for_its_server() {
    let (proxy, bench, collection) = public_client();
    let send = |name: &str| bench.send(&bench.doc(&collection, name));

    accept(&bench, false);
    assert_eq!(send("a.yml").unwrap_err().code, "ui.token.server_refused");
    assert!(proxy.got_nothing(), "pas même la demande du jeton");
    assert_eq!(questions(&bench), 1);
    accept(&bench, true);
    send("a.yml").unwrap();
    send("b.yml").unwrap();
    assert_eq!(
        questions(&bench),
        1,
        "une fois par serveur : {:?}",
        bench.desk.questions.lock().unwrap()
    );
    accept(&bench, false);
    assert_eq!(
        send("c.yml").unwrap_err().code,
        "ui.token.server_refused",
        "jeton déjà en mémoire, adresse changée"
    );
    withdraw(
        &bench,
        &collection.id,
        only(&bench, &collection.id, ["token", "", "http://api.test"]),
    );
    assert_eq!(send("a.yml").unwrap_err().code, "ui.token.server_refused");
}

/// L'identifiant d'une collection est dans le dépôt : un autre dossier qui le porte n'hérite d'aucun accord.
#[test]
fn a_folder_known_by_its_identifier_alone_inherits_no_agreement() {
    let one = || vec!["x".to_owned()];
    let mut choices = Choices {
        allowed_files: vec!["/ailleurs/clients.csv".into()],
        allowed_certificates: vec!["/ailleurs/client.pfx".into()],
        allowed_proxies: one(),
        allowed_sessions: one(),
        allowed_script_servers: one(),
        allowed_token_servers: one(),
        allowed_profiles: vec![("a".to_owned(), "b".to_owned())],
        unchecked: vec![("r.yml".to_owned(), ("b".to_owned(), 443))],
        ..Choices::default()
    };
    choices.forget_personal();
    assert_eq!(choices, Choices::default());
}

/// Un nouveau serveur ne pose qu'une question, qui nomme le secret et le jeton ; le tout premier demande pour le jeton seul.
#[test]
fn a_secret_and_the_token_it_gives_share_one_question() {
    let (_proxy, bench, collection) = public_client();
    let doc = bench.doc(&collection, "a.yml");
    bench.edit(&doc, |value| {
        value["http"]["auth"]["credentials"]["clientSecret"] = "{{cle}}".into();
        value["http"]["variables"] = serde_json::json!([{ "name": "cle", "secret": true }]);
    });
    bench
        .save_secret(&bench.doc(&collection, "a.yml"), "cle", "S3cret-client")
        .unwrap();
    accept(&bench, true);
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    let token = bench.desk.questions.lock().unwrap().clone();
    assert!(token.len() == 1 && !token[0].contains("cle"), "{token:?}");
    questions(&bench);
    bench.edit(&bench.doc(&collection, "a.yml"), |value| {
        value["http"]["url"] = "http://autre.test/a".into()
    });
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    let both = bench.desk.questions.lock().unwrap().clone();
    let named = format!("cle, {}", bench.shell.say("ui.server.token"));
    assert!(both.len() == 1 && both[0].contains(&named), "{both:?}");
}

/// Un hôte tiré d'un secret se montre masqué, une fois : il n'entre pas dans la liste, et l'accord de ce secret vaut ensuite.
#[test]
fn a_token_for_a_hidden_server_is_asked_once_and_never_listed() {
    let (_proxy, bench, collection) = public_client();
    let doc = bench.doc(&collection, "a.yml");
    bench.edit(&doc, |value| {
        value["http"]["url"] = "http://{{hote}}/a".into();
        value["http"]["variables"] = serde_json::json!([{ "name": "hote", "secret": true }]);
    });
    bench
        .save_secret(&bench.doc(&collection, "a.yml"), "hote", "api-cachee.test")
        .unwrap();
    accept(&bench, true);
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    let asked = bench.desk.questions.lock().unwrap().clone();
    assert!(
        asked.len() == 1
            && !asked[0].contains("api-cachee")
            && asked[0].contains(&format!(
                "http://••• {}",
                bench.shell.say("ui.server.hidden")
            )),
        "{asked:?}"
    );
    questions(&bench);
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    assert_eq!(questions(&bench), 0);
    assert!(
        rows(&bench, &collection.id)
            .iter()
            .all(|row| row.scope != "token")
    );
}

/// Accepté pour le secret qui le nomme, un serveur caché ne l'est pas pour le jeton qu'un `git pull` y ajoute.
#[test]
fn the_agreement_of_a_hidden_server_is_not_the_one_of_the_token() {
    let (proxy, bench, collection) = public_client();
    let edit = |change: &dyn Fn(&mut serde_json::Value)| {
        bench.edit(&bench.doc(&collection, "a.yml"), |value| change(value));
    };
    let auth = std::cell::RefCell::default();
    edit(&|value| {
        *auth.borrow_mut() = value["http"]["auth"].take();
        value["http"]["auth"] = "none".into();
        value["http"]["url"] = "http://{{hote}}/a".into();
        value["http"]["variables"] = serde_json::json!([{ "name": "hote", "secret": true }]);
    });
    bench
        .save_secret(&bench.doc(&collection, "a.yml"), "hote", "api-cachee.test")
        .unwrap();
    accept(&bench, true);
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    proxy.next();
    questions(&bench);

    edit(&|value| value["http"]["auth"] = auth.borrow().clone());
    accept(&bench, false);
    let refused = bench.send(&bench.doc(&collection, "a.yml")).unwrap_err();
    assert_eq!(refused.code, "ui.token.server_refused");
    assert!(questions(&bench) == 1 && proxy.got_nothing());
}
