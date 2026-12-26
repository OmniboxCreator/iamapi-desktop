//! Une commande curl collée (F-IMP-01) : le document qu'elle ouvre, ses secrets, ce qu'elle a perdu.

use super::bench::*;
use super::responses::{pretty, texts};
use super::servers::*;
use crate::api::*;
use serde_json::{Value, json};

const SENTINEL: &str = "sentinelle-7f3a9c";

/// Copiée d'un navigateur, avec un secret dans chaque sorte de place : en-têtes, cookie, adresse, corps.
fn copied() -> String {
    format!(
        "curl 'https://exemple.test/api?api_key={SENTINEL}-adresse&page=2' \\\n  -X POST \\\n  -H 'accept: application/json' \\\n  \
         -H 'authorization: Bearer {SENTINEL}-entete' \\\n  -b 'session={SENTINEL}-cookie; langue=fr' \\\n  \
         --data-raw '{{\"password\":\"{SENTINEL}-corps\",\"nom\":\"Ada\"}}' --insecure --tls-max 1.2 --parallel"
    )
}

impl Bench {
    fn paste(&self, text: &str, collection: Option<&Collection>) -> CurlImport {
        let to = collection.map(|one| one.id.clone());
        self.shell.curl_open(text.to_owned(), to).unwrap()
    }
}

fn value(doc: &Doc) -> &Value {
    match &doc.content {
        Content::Value { value } => value,
        other => panic!("{other:?}"),
    }
}

fn options(import: &CurlImport) -> Vec<&str> {
    let reasons = import.lines.iter().flat_map(|line| &line.reasons);
    let options = reasons.filter(|reason| reason.code == "import.curl_option");
    options
        .map(|reason| reason.params["option"].as_str())
        .collect()
}

#[test]
fn a_pasted_command_opens_a_new_document_and_its_secrets_go_to_the_vault() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    for to in [None, Some(&collection)] {
        let opened = bench.paste(&copied(), to);
        let doc = &opened.doc;
        assert_eq!(
            (&doc.path, &doc.collection),
            (&None, &to.map(|one| one.id.clone()))
        );
        assert_eq!(doc.state, DocState::Draft);
        assert_eq!(value(doc)["http"]["method"], "POST");
        assert!(!bench.is_checked(doc), "-k, pour ce seul document");
        assert_eq!(options(&opened), ["--tls-max", "--parallel"]);
        assert_eq!(opened.lines[0].status, ImportStatus::Degraded);
        assert!(!format!("{opened:?}").contains(SENTINEL), "{opened:?}");
        assert!(bench.holding(SENTINEL).is_empty());

        let kept = values_of(&bench, &doc.id).join(" ");
        for place in ["adresse", "entete", "cookie", "corps"] {
            assert!(kept.contains(&format!("{SENTINEL}-{place}")), "{kept}");
        }
    }
    let plain = bench.paste("curl https://exemple.test", None);
    assert!(bench.is_checked(&plain.doc));
}

/// `-k` valait pour le serveur de la commande : ni pour un autre, ni pour la même adresse sans lui.
#[test]
fn a_command_that_trusts_a_server_trusts_no_other() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let [here, there] = [(); 2].map(|()| distrusted(|_| ok("", "")));
    let command = |server: &Server| format!("curl https://localhost:{}/a", server.port);
    let opened = bench.paste(&format!("{} -k", command(&here)), Some(&collection));
    let doc = opened.doc;
    assert!(!bench.preview(&doc, None).unwrap().verify_tls);
    let exchange = bench.send(&doc).unwrap();
    assert!(here.next().starts_with("GET /a HTTP/1.1\r\n"));
    assert!(exchange.tls.unwrap().ignored.is_some(), "à dire quand même");

    bench.edit(&doc, |value| {
        value["http"]["url"] = format!("https://localhost:{}/a", there.port).into();
    });
    assert!(bench.preview(&doc, None).unwrap().verify_tls);
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(refused.code, "net.tls_self_signed");
    let plain = bench.paste(&command(&here), Some(&collection)).doc;
    assert_eq!(bench.send(&plain).unwrap_err().code, "net.tls_self_signed");
    assert!(here.got_nothing() && there.got_nothing());
}

/// Au coffre, pour ce document qui n'a pas de fichier.
fn values_of(bench: &Bench, id: &DocId) -> Vec<String> {
    let space = bench.shell.place(id).unwrap();
    let owner = bench.shell.owner(&space).unwrap();
    let scope = format!("draft/{}", id.0);
    let kept = bench.shell.vault(|vault| {
        let names = vault.names(&owner)?.into_iter();
        let own = names.filter(|(at, _)| *at == scope);
        own.map(|(at, name)| Ok(vault.get(&owner, &at, &name)?.unwrap().expose().to_owned()))
            .collect()
    });
    kept.unwrap()
}

#[test]
fn once_saved_a_pasted_command_keeps_its_secrets_and_its_choice() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let opened = bench.paste(&copied(), None);
    let (id, name) = (collection.id.clone(), "Collée".to_owned());
    let saved = bench.shell.doc_save_as(
        opened.doc.id,
        opened.doc.revision,
        id,
        RelPath(String::new()),
        name,
    );
    let saved = saved.unwrap();
    assert!(!bench.is_checked(&saved));
    bench.until(|| bench.is_settled());
    let scopes = bench
        .kept(&collection)
        .into_iter()
        .filter(|(scope, _)| scope == "request/Collée.yml");
    assert_eq!(scopes.count(), 4);
    assert!(bench.holding(SENTINEL).is_empty());
}

/// Digest, NTLM, et Negotiate avec la session de ce poste : l'enregistrement garde la méthode et le compte.
/// Sans accord pour cette session, l'envoi s'arrête avant tout contact, et le cœur dit pourquoi.
#[test]
fn an_authentication_by_challenge_is_kept_when_it_is_saved() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let server = Server::new(|_| json("{}"));
    let account = format!("-u 'ATELIER\\ada:{SENTINEL}'");
    let expected = [
        (
            format!("--digest {account}"),
            json!({ "type": "digest", "username": "ATELIER\\ada", "password": "{{password}}" }),
        ),
        (
            format!("--ntlm {account}"),
            json!({ "type": "ntlm", "username": "ada", "password": "{{password}}", "domain": "ATELIER" }),
        ),
        (
            "--negotiate -u :".to_owned(),
            json!({ "type": "ntlm", "domain": "negotiate:" }),
        ),
    ];
    for (option, auth) in expected {
        let command = format!("curl {option} {}", server.at("/"));
        let opened = bench.paste(&command, Some(&collection));
        assert_eq!(opened.lines[0].status, ImportStatus::Converted, "{option}");
        let (doc, id) = (opened.doc, collection.id.clone());
        let parent = RelPath(String::new());
        let saved = (bench.shell).doc_save_as(doc.id, doc.revision, id, parent, "x".to_owned());
        let saved = saved.unwrap();
        assert_eq!(value(&saved)["http"]["auth"], auth);
        bench.shell.doc_close(saved.id).unwrap();
        let again = bench.doc(&collection, &saved.path.unwrap().0);
        assert_eq!(value(&again)["http"]["auth"], auth);
        assert!(bench.preview(&again, None).unwrap().missing.is_empty());
        if auth["domain"] == "negotiate:" {
            let refused = bench.send(&again).unwrap_err();
            assert_eq!(refused.code, "ui.session_refused");
            assert!(server.got_nothing());
        }
    }
}

#[test]
fn an_authentication_by_challenge_is_kept_by_an_import() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let field = |key: &str, value: &str| json!({ "key": key, "value": value });
    let auth = |kind: &str| {
        let fields = [field("username", "ada"), field("password", SENTINEL)];
        json!({ "type": kind, kind: fields })
    };
    let request = |kind: &str| json!({ "name": kind, "request": { "method": "GET", "url": "https://a.test/", "auth": auth(kind) } });
    let source = json!({
        "info": { "name": "Achats", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "item": [request("digest"), request("ntlm")],
    });
    let plan = bench.pick(&source, Some(&collection), "");
    let made = bench.apply(&plan).unwrap().unwrap();
    for line in made.lines.iter().filter(|line| line.request) {
        assert!(line.reasons.is_empty(), "{line:?}");
        let doc = bench.doc(&collection, &line.target.clone().unwrap().0);
        let written = json!({ "type": line.source, "username": "ada", "password": "{{password}}" });
        assert_eq!(value(&doc)["http"]["auth"], written);
        assert!(bench.preview(&doc, None).unwrap().missing.is_empty());
    }
    assert!(
        bench
            .holding(SENTINEL)
            .iter()
            .all(|file| file.ends_with("export.json"))
    );
}

/// Envoyée avant d'avoir un fichier, enregistrée, puis fermée : « Derniers envois » rouvre sa réponse depuis ce fichier.
#[test]
fn the_response_of_a_pasted_command_is_reopened_from_its_file() {
    let server = Server::new(|request| json(&json!({ "recu": request }).to_string()));
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let command = format!("curl -u 'ada:{SENTINEL}' {}", server.at("/moi"));
    let doc = bench.paste(&command, Some(&collection)).doc;
    let sent = bench.send(&doc).unwrap();
    let parent = RelPath(String::new());
    let saved = bench.shell.doc_save_as(
        doc.id,
        doc.revision,
        collection.id.clone(),
        parent,
        "Moi".to_owned(),
    );
    bench.shell.doc_close(saved.unwrap().id).unwrap();

    let tab = bench.doc(&collection, "Moi.yml");
    let again = (bench.shell).response_reopen(sent.response.clone(), tab.id.clone());
    again.unwrap();
    let view = pretty(&bench.shell, &sent.response).unwrap();
    let text = texts(&bench.shell, &view).join("\n");
    assert!(
        text.contains("GET /moi HTTP/1.1") && text.contains("•••"),
        "{text}"
    );
    assert!(!text.contains(SENTINEL));
    assert_eq!(bench.send(&tab).unwrap().status, 200, "avec son secret");
}

/// Un formulaire envoyé par `FormData` : le navigateur copie son corps tel quel, noms et valeurs sur des lignes à part.
#[test]
fn a_multipart_form_copied_from_a_browser_hides_its_password() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let text = format!(
        "curl 'https://exemple.test/login' -H 'content-type: multipart/form-data; boundary=----X' \\\n  --data-raw \
         $'------X\\r\\nContent-Disposition: form-data; name=\"password\"\\r\\n\\r\\n{SENTINEL}\\r\\n------X--\\r\\n'"
    );
    let opened = bench.paste(&text, Some(&collection));
    assert!(!format!("{opened:?}").contains(SENTINEL), "{opened:?}");
    assert_eq!(values_of(&bench, &opened.doc.id), [SENTINEL]);
    let (id, name) = (collection.id.clone(), "Connexion".to_owned());
    let parent = RelPath(String::new());
    let (doc, revision) = (opened.doc.id, opened.doc.revision);
    let saved = bench.shell.doc_save_as(doc, revision, id, parent, name);
    assert!(!format!("{saved:?}").contains(SENTINEL));
    let file = std::fs::read_to_string(bench.path("minimale/Connexion.yml")).unwrap();
    assert!(file.contains("{{password}}"), "{file}");
    assert!(bench.holding(SENTINEL).is_empty());
}

/// Coffre fermé : les valeurs ne vivent qu'en mémoire. Ni SQLite, ni la webview ne les voient, et enregistrer les demande.
#[test]
fn with_a_closed_vault_the_values_stay_in_memory_behind_a_mark() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let opened = bench.paste(&copied(), Some(&collection));
    assert!(!format!("{opened:?}").contains(SENTINEL), "{opened:?}");
    assert!(bench.holding(SENTINEL).is_empty());
    assert!(!bench.path("minimale/iamapi.json").exists());

    // La requête garde ses valeurs : c'est ce qui partirait.
    let space = bench.shell.place(&opened.doc.id).unwrap();
    let whole = space.lock().docs[&opened.doc.id].value().unwrap();
    let variables = whole["runtime"]["variables"].as_array().unwrap();
    assert_eq!(variables.len(), 4);
    assert!(
        variables
            .iter()
            .all(|one| one["value"].as_str().unwrap().contains(SENTINEL))
    );
    let (doc, id) = (opened.doc, collection.id);
    let saved = bench.shell.doc_save_as(
        doc.id,
        doc.revision,
        id,
        RelPath(String::new()),
        "x".to_owned(),
    );
    let refused = saved.unwrap_err();
    assert_eq!(refused.code, "ui.secret_in_clear");
    assert_eq!(refused.field.as_deref(), Some("/runtime/variables/0/value"));
    assert!(!bench.shell.may_close(), "les perdre se demande");
}

/// Ce qui part est ce que la commande disait, même si le coffre n'a pas pu prendre ses valeurs. Perdues par un arrêt, rien ne part
/// à leur place.
#[test]
fn with_a_closed_vault_a_pasted_command_leaves_whole() {
    let server = Server::new(|_| json("{}"));
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let command = copied().replace("https://exemple.test", &server.at(""));
    let docs = [None, Some(&collection)].map(|to| {
        let doc = bench.paste(&command, to).doc;
        let shown = bench.preview(&doc, None).unwrap();
        assert!(shown.missing.is_empty(), "{:?}", shown.missing);
        let sent = bench.send(&doc).unwrap();
        let received = server.next();
        for place in ["adresse", "entete", "cookie", "corps"] {
            assert!(
                received.contains(&format!("{SENTINEL}-{place}")),
                "{received}"
            );
        }
        assert!(!format!("{shown:?} {sent:?}").contains(SENTINEL));
        doc
    });
    assert!(bench.holding(SENTINEL).is_empty());

    let bench = bench.restarted();
    for doc in docs {
        assert_eq!(bench.preview(&doc, None).unwrap().missing.len(), 4);
        let refused = bench.send(&doc).unwrap_err();
        assert_eq!(refused.code, "request.missing_variables");
    }
    assert!(server.got_nothing());
}

#[test]
fn what_is_not_a_command_is_said_without_opening_anything() {
    let bench = Bench::new();
    let refused = |text: String| bench.shell.curl_open(text, None).unwrap_err();
    assert_eq!(
        refused("wget exemple.test".to_owned()).code,
        "ui.curl.no_address"
    );
    let long = refused(format!(
        "curl https://exemple.test -d '{}'",
        "x".repeat(16 << 20)
    ));
    assert_eq!(
        (long.code.as_str(), long.params["mib"].as_str()),
        ("ui.curl.too_large", "16")
    );
    assert!(bench.shell.places.lock().unwrap().is_empty());
}
