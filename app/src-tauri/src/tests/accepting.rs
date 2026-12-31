//! Serveurs où chaque secret peut partir (D-SEC-07). Un proxy local, choisi par l'utilisateur, tient lieu de tous les serveurs.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;

const MANIFEST: &str = "opencollection: 1.0.0
info:
  name: Essai
request:
  variables:
    - name: jeton
      secret: true
    - name: cle
      secret: true
";
const BEARER: &str = "  auth:\n    type: bearer\n    token: \"{{jeton}}\"\n";
const KEY: &str = "  auth:\n    type: bearer\n    token: \"{{cle}}\"\n";
const HERE: &str = "http://api.test/";
const THERE: &str = "http://pirate.test/";

/// Collection dont les secrets `jeton` et `cle` ont une valeur, derrière ce proxy.
fn opened(proxy: &Server, files: &[(&str, &str)]) -> (Bench, Collection) {
    let bench = Bench::new();
    let files = [&[("opencollection.yml", MANIFEST)], files].concat();
    let collection = bench.open_with(&files);
    let through = ProxySettings {
        mode: ProxyMode::Manual,
        host: "127.0.0.1".to_owned(),
        port: Some(proxy.port),
        ..ProxySettings::default()
    };
    let settings = Settings {
        proxy: through,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, "", "jeton", "sentinelle-jeton");
    bench.fill(&doc, "", "cle", "sentinelle-cle");
    (bench, collection)
}

fn questions(bench: &Bench) -> Vec<String> {
    std::mem::take(&mut *bench.desk.questions.lock().unwrap())
}

fn accept(bench: &Bench, accepts: bool) {
    *bench.desk.accepts.lock().unwrap() = accepts;
}

/// Un collègue change l'adresse : sans accord, rien ne part ; avec lui, plus jamais de question pour ce serveur.
#[test]
fn a_secret_goes_to_a_new_server_only_after_a_question() {
    let proxy = Server::new(|_| ok("", ""));
    let (bench, collection) = opened(&proxy, &[("r.yml", &request("GET", HERE, BEARER))]);
    let doc = bench.doc(&collection, "r.yml");
    bench.send(&doc).unwrap();
    bench.send(&doc).unwrap();
    assert!(proxy.next().contains("sentinelle-jeton") && proxy.next().contains(HERE));
    assert!(
        questions(&bench).is_empty(),
        "premier serveur de la collection"
    );

    bench.forget_events();
    bench.write("essai", &[("r.yml", &request("GET", THERE, BEARER))]);
    let doc = bench.wait_doc(&doc.id);
    let refused = bench.send(&doc).unwrap_err();
    let expected = ("ui.server_refused", "http://pirate.test");
    assert_eq!((&*refused.code, &*refused.params["server"]), expected);
    let asked = questions(&bench).concat();
    for shown in ["Essai", "http://pirate.test\n", "jeton"] {
        assert!(asked.contains(shown), "{asked}");
    }
    assert!(!asked.contains("sentinelle"), "{asked}");
    assert!(proxy.got_nothing());

    accept(&bench, true);
    bench.send(&doc).unwrap();
    assert!(proxy.next().starts_with(&format!("GET {THERE} ")));
    assert_eq!(questions(&bench).len(), 1);
    accept(&bench, false);
    let bench = bench.restarted();
    let collection = bench.open(&bench.path("essai"));
    let doc = bench.doc(&collection, "r.yml");
    bench.until(|| {
        bench
            .preview(&doc, None)
            .is_ok_and(|shown| shown.missing.is_empty())
    });
    bench.send(&doc).unwrap();
    assert!(questions(&bench).is_empty(), "retenu par le coffre");
}

/// Un secret jamais parti ne suit pas n'importe où : seulement là où la collection va déjà.
#[test]
fn a_secret_never_sent_is_free_only_for_a_server_already_employed() {
    let proxy = Server::new(|_| ok("", ""));
    let files = [
        ("r.yml", &*request("GET", HERE, BEARER)),
        ("b.yml", &*request("GET", HERE, KEY)),
        ("c.yml", &*request("GET", THERE, KEY)),
        ("d.yml", &*request("GET", "https://api.test/", BEARER)),
        ("e.yml", &*request("GET", THERE, "")),
    ];
    let (bench, collection) = opened(&proxy, &files);
    let send = |path: &str| bench.send(&bench.doc(&collection, path));
    send("r.yml").unwrap();
    assert_eq!(send("c.yml").unwrap_err().code, "ui.server_refused");
    assert_eq!(questions(&bench).len(), 1);
    send("b.yml").unwrap();
    // Le même serveur passé en TLS : la connexion échoue ici, sans question. Et sans secret, rien à demander.
    assert_ne!(send("d.yml").unwrap_err().code, "ui.server_refused");
    send("e.yml").unwrap();
    assert!(questions(&bench).is_empty());
}

/// Le secret du client va au serveur du jeton, et le jeton à celui de la requête : les deux comptent, demande seule comprise.
#[test]
fn a_token_request_names_each_server() {
    let proxy = Server::new(|_| json("{\"access_token\":\"a\",\"token_type\":\"Bearer\"}"));
    let auth = |server: &str| {
        format!(
            "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: {server}jeton\n    credentials:\n      clientId: a\n      clientSecret: \"{{{{jeton}}}}\"\n"
        )
    };
    let files = [
        ("r.yml", &*request("GET", HERE, &auth("http://sso.test/"))),
        ("b.yml", &*request("GET", THERE, &auth("http://sso.test/"))),
        ("c.yml", &*request("GET", HERE, &auth(THERE))),
    ];
    let (bench, collection) = opened(&proxy, &files);
    let doc = |path: &str| bench.doc(&collection, path);
    bench.fetch_token(&doc("r.yml"), None, id()).unwrap();
    assert!(questions(&bench).is_empty());
    assert!(proxy.next().starts_with("POST http://sso.test/jeton "));
    accept(&bench, true);
    bench.send(&doc("r.yml")).unwrap();
    assert!(questions(&bench).concat().contains("http://api.test\n"));
    accept(&bench, false);
    assert!(proxy.next().starts_with("GET http://api.test/ "));
    // Le jeton obtenu irait ailleurs ; puis le secret lui-même.
    assert_eq!(
        bench.send(&doc("b.yml")).unwrap_err().code,
        "ui.server_refused"
    );
    let asked = bench.fetch_token(&doc("c.yml"), None, id());
    assert_eq!(asked.unwrap_err().code, "ui.server_refused");
    assert_eq!(questions(&bench).len(), 2);
    assert!(proxy.got_nothing());
}

/// Un corps ne suit une redirection que vers un serveur accepté pour ses secrets.
#[test]
fn a_secret_body_follows_a_redirection_only_where_it_may_go() {
    let proxy = Server::new(
        |request| match request.starts_with("POST http://api.test/") {
            true => found(307, "http://autre.test/", ""),
            false => ok("", ""),
        },
    );
    let body = "  body:\n    type: text\n    data: \"{{jeton}}\"\n";
    let files = [
        ("r.yml", &*request("POST", HERE, body)),
        ("b.yml", &*request("POST", "http://autre.test/", body)),
    ];
    let (bench, collection) = opened(&proxy, &files);
    let send = |path: &str| bench.send(&bench.doc(&collection, path));
    let refused = send("r.yml").unwrap_err();
    let expected = ("net.redirect_secret", "http://autre.test");
    assert_eq!((&*refused.code, &*refused.params["server"]), expected);
    proxy.next();
    assert!(proxy.got_nothing());
    accept(&bench, true);
    send("b.yml").unwrap();
    send("r.yml").unwrap();
    let reached = [proxy.next(), proxy.next(), proxy.next()];
    assert!(reached[2].starts_with("POST http://autre.test/ "));
    assert!(reached[2].ends_with("sentinelle-jeton"));
}

/// Une variable renommée garde les accords de son ancien nom, brouillon compris ; une valeur tapée et pas enregistrée n'en demande pas.
#[test]
fn an_unsaved_rename_or_value_is_understood() {
    let proxy = Server::new(|_| ok("", ""));
    let own = "runtime:\n  variables:\n    - name: propre\n      secret: true\n";
    let auth = "  auth:\n    type: bearer\n    token: \"{{propre}}\"\n";
    let files = [("r.yml", &*format!("{}{own}", request("GET", HERE, auth)))];
    let (bench, collection) = opened(&proxy, &files);
    let doc = bench.doc(&collection, "r.yml");
    bench.save_own_secret(&doc, "propre", "sentinelle-propre");
    let doc = bench.shell.doc_read(doc.id).unwrap();
    bench.send(&doc).unwrap();
    let doc = bench.shell.doc_read(doc.id).unwrap();
    bench.edit(&doc, |value| value["http"]["url"] = THERE.into());
    assert_eq!(bench.send(&doc).unwrap_err().code, "ui.server_refused");
    assert!(questions(&bench).concat().contains("propre"));
    assert!(proxy.next().contains("sentinelle-propre") && proxy.got_nothing());

    // Retapée sans être enregistrée, la valeur suit les accords de sa place.
    let doc = bench.shell.doc_read(doc.id).unwrap();
    bench.edit(&doc, |value| {
        value["runtime"]["variables"][0]["value"] = "sentinelle-neuve".into();
    });
    assert_eq!(bench.send(&doc).unwrap_err().code, "ui.server_refused");
    assert!(proxy.got_nothing());
}

/// Une question ne cache aucun nom derrière les autres.
#[test]
fn every_secret_is_named_even_among_many() {
    let proxy = Server::new(|_| ok("", ""));
    let names: Vec<_> = (10..22).map(|rank| format!("s{rank}")).collect();
    let declared: String = names
        .iter()
        .map(|name| format!("    - name: {name}\n      secret: true\n"))
        .collect();
    let text: String = names.iter().map(|name| format!("{{{{{name}}}}}")).collect();
    let body = format!("  body:\n    type: text\n    data: \"{text}\"\n");
    let files = [
        ("opencollection.yml", &*format!("{MANIFEST}{declared}")),
        ("a.yml", &*request("GET", HERE, BEARER)),
        ("r.yml", &*request("POST", THERE, &body)),
    ];
    let (bench, collection) = opened(&proxy, &files);
    let doc = bench.doc(&collection, "r.yml");
    for name in &names {
        bench.fill(&doc, "", name, &format!("sentinelle-{name}"));
    }
    bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    accept(&bench, true);
    bench.send(&doc).unwrap();
    let asked = questions(&bench);
    assert_eq!(asked.len(), 2);
    let asked = asked.concat();
    assert!(names.iter().all(|name| asked.contains(name)), "{asked}");
}

#[test]
fn revoking_the_last_server_requires_consent_without_retyping() {
    let proxy = Server::new(|_| ok("", ""));
    let (bench, collection) = opened(&proxy, &[("r.yml", &request("GET", HERE, BEARER))]);
    let doc = bench.doc(&collection, "r.yml");
    let id = collection.id;
    bench.send(&doc).unwrap();
    assert!(proxy.next().contains("sentinelle-jeton"));
    let mut rules = bench.shell.secret_servers(id.clone()).unwrap();
    assert_eq!(rules.len(), 1);
    let rule = rules.pop().unwrap();
    assert_eq!((&*rule.name, &*rule.server), ("jeton", "http://api.test"));
    bench.shell.server_revoke(id.clone(), 0, rule).unwrap();
    assert!(bench.shell.secret_servers(id).unwrap().is_empty());
    accept(&bench, false);
    assert_eq!(bench.send(&doc).unwrap_err().code, "ui.server_refused");
    assert!(proxy.got_nothing());
    accept(&bench, true);
    bench.send(&doc).unwrap();
    assert!(proxy.next().contains("sentinelle-jeton"));
}

/// Retirer un accord est un geste de méfiance : il ne rend pas à la collection le premier serveur sans question.
#[test]
fn revoking_a_server_does_not_let_another_secret_leave_unasked() {
    let proxy = Server::new(|_| ok("", ""));
    let files = [
        ("r.yml", &*request("GET", HERE, BEARER)),
        ("k.yml", &*request("GET", THERE, KEY)),
    ];
    let (bench, collection) = opened(&proxy, &files);
    bench.send(&bench.doc(&collection, "r.yml")).unwrap();
    proxy.next();
    let id = collection.id.clone();
    let rule = bench.shell.secret_servers(id.clone()).unwrap().remove(0);
    bench.shell.server_revoke(id, 0, rule).unwrap();
    accept(&bench, false);
    let refused = bench.send(&bench.doc(&collection, "k.yml")).unwrap_err();
    assert_eq!(refused.code, "ui.server_refused");
    assert_eq!(questions(&bench).len(), 1);
    assert!(proxy.got_nothing());
}

#[test]
fn dotenv_requires_consent_for_the_key_and_its_destination_once_per_session() {
    let proxy = Server::new(|_| ok("", "ok"));
    let text = request(
        "GET",
        HERE,
        "  headers:\n    - name: X-Token\n      value: '{{process.env.TEST_TOKEN}}'\n",
    );
    let (bench, collection) = opened(
        &proxy,
        &[("r.yml", &text), (".env", "TEST_TOKEN=sentinelle")],
    );
    let doc = bench.doc(&collection, "r.yml");
    assert_eq!(bench.preview(&doc, None).unwrap().missing.len(), 1);
    assert!(questions(&bench).is_empty());
    accept(&bench, false);
    assert_eq!(bench.send(&doc).unwrap_err().code, "ui.cancelled");
    assert!(questions(&bench)[0].contains("TEST_TOKEN"));
    assert!(proxy.got_nothing());
    accept(&bench, true);
    for count in [2, 0] {
        let exchange = bench.send(&doc).unwrap();
        let asked = questions(&bench);
        assert_eq!(asked.len(), count);
        assert!(count == 0 || asked[1].contains("api.test"));
        assert!(!asked.join("").contains("sentinelle"));
        assert!(proxy.next().contains("sentinelle"));
        assert!(
            exchange
                .sent
                .iter()
                .any(|h| h.name == "X-Token" && h.masked)
        );
    }
}
