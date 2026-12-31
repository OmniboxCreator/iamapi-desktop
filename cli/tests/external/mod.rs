//! Secrets externes, de la commande jusqu'au serveur de la requête : un faux serveur Vault, qui rejoue de vraies réponses, et un
//! faux programme `op`.

mod program;
mod real;

use crate::bench::{Bench, echo, ok, serve};
use crate::text;
use crate::token::requests;
use iamapi_core::error::Code;
use iamapi_core::external::ACCOUNTS;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

pub const TOKEN: &str = "S3nt-jeton-vault";
const SERVICE: &str = "ops_S3nt-compte-de-service";
const VALUE: &str = "S3nt\"in elle&é";
const REFERENCE: &str = "op://Atelier commun/boutique/mot de passe";
const RECORDED: &str = include_str!("../../../fixtures/coffres/vault-2.2.3.txt");

/// Réponse relevée sous ce titre, sur un vrai serveur.
fn recorded(title: &str) -> (&'static str, &'static str) {
    let start = format!("### {title}\n");
    let at = RECORDED.find(&start).unwrap() + start.len();
    let mut lines = RECORDED[at..].lines();
    (lines.next().unwrap(), lines.next().unwrap())
}

/// Serveur Vault qui garde `cle` dans `secret/data/boutique`.
pub fn vault() -> (String, Receiver<Vec<u8>>) {
    let (port, received) = serve(|request| {
        let request = String::from_utf8_lossy(request);
        let is_known = request.contains(&format!("\r\nX-Vault-Token: {TOKEN}\r\n"));
        let title = match request.split(' ').nth(1).unwrap() {
            _ if !is_known => "jeton inconnu",
            "/v1/auth/token/lookup-self" => "soi, sans fin",
            "/v1/secret/data/boutique" => "kv2",
            _ => "kv2 absent",
        };
        let (status, body) = recorded(title);
        // Une valeur plus difficile à masquer que celle du relevé.
        let body = body.replace("\"valeur-2\"", &serde_json::Value::from(VALUE).to_string());
        let length = body.len();
        format!("HTTP/1.1 {status} S\r\nContent-Length: {length}\r\n\r\n{body}").into()
    });
    (format!("http://127.0.0.1:{port}"), received)
}

/// Faux `op` dans son propre dossier, avec ses réponses : référence, code, texte. `nextest` et `cargo test` le construisent, mais pas
/// `cargo test <filtre>` : lancer alors d'abord `cargo build -p iamapi-cli --example op`.
fn fake_op(bench: &Bench, answers: &[(&str, &str, &str)]) -> PathBuf {
    let name = format!("op{}", std::env::consts::EXE_SUFFIX);
    let built = std::env::var_os("IAMAPI_BIN").map(|bin| PathBuf::from(bin).with_file_name(&name));
    let built = built.unwrap_or_else(|| {
        let near = PathBuf::from(env!("CARGO_BIN_EXE_iamapi"));
        near.with_file_name("examples").join(&name)
    });
    let folder = bench.data_dir().with_file_name("outils");
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join(&name);
    if !program.exists() && fs::hard_link(&built, &program).is_err() {
        fs::copy(&built, &program).unwrap_or_else(|error| panic!("{} : {error}", built.display()));
    }
    let lines = answers
        .iter()
        .map(|(reference, code, text)| format!("{reference}\t{code}\t{text}\n"));
    fs::write(folder.join("reponses.txt"), lines.collect::<String>()).unwrap();
    program
}

/// Ce que reçoit `op` pour lire [`REFERENCE`] : ni cache qui rendrait une ancienne valeur, ni rien d'un autre compte.
fn expected_call() -> String {
    format!("read --no-newline {REFERENCE} | OP_CACHE=false OP_SERVICE_ACCOUNT_TOKEN={SERVICE}")
}

fn journal(program: &std::path::Path) -> Vec<String> {
    let text = fs::read_to_string(program.with_file_name("journal.txt")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// Réglages de ce poste, écrits comme le ferait l'application.
fn settle(bench: &Bench, address: &str, program: &std::path::Path) {
    let accounts = serde_json::json!([
        {"name": "atelier", "type": "hashicorp-vault-server", "address": address, "login": {"method": "token"}},
        {"name": "équipe", "type": "one-password", "program": program, "login": {"method": "service-account"}},
    ]);
    fs::write(bench.data_dir().join(ACCOUNTS), accounts.to_string()).unwrap();
    bench.station_secret("external/atelier", "token", TOKEN);
    bench.station_secret("external/équipe", "token", SERVICE);
}

/// Collection dont l'environnement « Production » lit un secret dans Vault, et celui qu'il étend un autre dans 1Password.
fn collection() -> Bench {
    let bench = Bench::with_collection();
    bench.write(
        "environments/Commun.yml",
        &format!(
            "variables: []\nexternalSecrets:\n  type: one-password\n  variables:\n    - name: acces\n      \
             secretReference: \"{REFERENCE}\"\n"
        ),
    );
    bench.write(
        "environments/Production.yml",
        "extends: Commun\nexternalSecrets:\n  type: hashicorp-vault-server\n  variables:\n    - name: paiement\n      \
         path: secret/data/boutique\n    - name: ailleurs\n      path: secret/data/absent\n",
    );
    bench
}

const ARGS: [&str; 4] = ["r.yml", "--env", "Production", "-v"];

#[test]
fn a_request_carries_a_secret_of_each_vault_and_shows_none() {
    let bench = collection();
    let (address, at_vault) = vault();
    let program = fake_op(&bench, &[(REFERENCE, "0", "S3nt-1Password é")]);
    settle(&bench, &address, &program);
    let (port, received) = serve(echo);
    let rest = "  headers:\n    - name: X-Acces\n      value: \"{{acces}}\"\n  body:\n    type: text\n    data: \
                \"{{paiement.cle}}|{{$secrets.paiement.port}}\"\n";
    let url = format!("http://127.0.0.1:{port}/x?acces={{{{$secrets.acces}}}}");
    bench.request("r.yml", "POST", &url, rest);
    let before = bench.snapshot();

    let accepted = ["--allow-vault", "atelier", "--allow-vault", "équipe"];
    let shown = bench.with_passphrase(&[&ARGS[..], &accepted].concat());

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = String::from_utf8(received.recv().unwrap()).unwrap();
    assert!(
        sent.starts_with("POST /x?acces=S3nt-1Password%20%C3%A9 HTTP/1.1\r\n"),
        "{sent}"
    );
    assert!(sent.contains("\r\nX-Acces: S3nt-1Password é\r\n"), "{sent}");
    assert!(sent.ends_with(&format!("\r\n\r\n{VALUE}|5432")), "{sent}");
    let asked: Vec<_> = requests(&at_vault);
    let lines: Vec<_> = asked.iter().flat_map(|one| one.lines().next()).collect();
    let expected = [
        "GET /v1/auth/token/lookup-self HTTP/1.1",
        "GET /v1/secret/data/boutique HTTP/1.1",
    ];
    assert_eq!(lines, expected);
    let expected = expected_call();
    assert_eq!(journal(&program), [expected]);

    assert!(shown.errors.contains("< x-recu: "), "{}", shown.errors);
    for secret in [VALUE, "S3nt-1Password é", TOKEN, SERVICE, "5432"] {
        shown.hides(secret);
    }
    assert!(!shown.errors.contains(&text(Code::CliExternalSecrets, [])));
    assert_eq!(bench.snapshot(), before, "rien n'est écrit");
    assert_eq!(bench.temporary_files(), 0);
}

/// Sans accord, sans besoin ou sans réglage, personne n'est contacté.
#[test]
fn nothing_is_read_without_need_nor_consent() {
    let bench = collection();
    let (address, at_vault) = vault();
    let program = fake_op(&bench, &[]);
    settle(&bench, &address, &program);
    let (port, received) = serve(ok);
    bench.request("sans.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{paiement.cle}}}}"),
        "",
    );

    let shown = bench.run(&["r.yml", "--env", "Production"]);
    let provider = [("provider", "HashiCorp Vault")];
    let problem = text(Code::ExternalUnconfirmed, provider);
    let expected = [
        failed("paiement", "secret/data/boutique", &problem),
        text(Code::CliExternalAllow, [("names", "atelier")]),
        text(Code::RequestMissingVariables, [("names", "paiement")]),
    ];
    assert_eq!(
        (shown.code, shown.errors.lines().collect::<Vec<_>>()),
        (1, expected.iter().map(|line| &**line).collect())
    );

    let unknown = bench.run(&["r.yml", "--env", "Production", "--allow-vault", "absent"]);
    let expected = text(Code::CliExternalUnknown, []);
    assert_eq!((unknown.code, unknown.errors.trim_end()), (2, &*expected));

    // La requête n'en emploie aucun : la liste des coffres, même illisible, n'est pas ouverte, et celui de ce poste non plus.
    fs::write(bench.data_dir().join(ACCOUNTS), "[").unwrap();
    let shown = bench.run(&["sans.yml", "--env", "Production", "--allow-vault", "absent"]);
    assert_eq!(
        (shown.code, shown.errors.lines().count()),
        (0, 1),
        "{}",
        shown.errors
    );
    let shown = bench.run(&[
        "r.yml",
        "--env",
        "Production",
        "--var",
        "paiement={\"cle\": \"main\"}",
    ]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(requests(&received).len(), 2);
    assert!(requests(&at_vault).is_empty() && journal(&program).is_empty());
}

/// Ligne qui dit pourquoi ce secret n'a pas pu être lu.
fn failed(name: &str, place: &str, problem: &str) -> String {
    let params = [("name", name), ("location", place), ("problem", problem)];
    text(Code::CliExternal, params)
}

/// Chaque secret introuvable est nommé, avec son coffre et sa cause ; la requête ne part pas.
#[test]
fn a_secret_that_cannot_be_read_stops_the_command_by_its_name() {
    let bench = collection();
    let (address, _) = vault();
    let refused = "[ERROR] 2026/12/26 02:24:05 could not read secret: could not find field or file S3nt on item";
    let program = fake_op(&bench, &[(REFERENCE, "1", refused)]);
    settle(&bench, &address, &program);
    let (port, received) = serve(ok);
    let url =
        format!("http://127.0.0.1:{port}/{{{{paiement.pin}}}}/{{{{ailleurs.cle}}}}/{{{{acces}}}}");
    bench.request("r.yml", "GET", &url, "");
    let accepted = ["--allow-vault", "atelier", "--allow-vault", "équipe"];

    let shown = bench.with_passphrase(&[&ARGS[..], &accepted].concat());

    let missing = text(Code::ExternalMissing, []);
    let no_key = text(Code::ExternalKey, [("key", "pin")]);
    let names = [("names", "paiement.pin, ailleurs, acces")];
    let expected = [
        failed("ailleurs", "atelier, secret/data/absent", &missing),
        failed("acces", &format!("équipe, {REFERENCE}"), &missing),
        failed("paiement", "atelier, secret/data/boutique", &no_key),
        text(Code::RequestMissingVariables, names),
    ];
    let lines: Vec<_> = shown.errors.lines().skip(1).collect();
    assert_eq!(
        (shown.code, lines),
        (1, expected.iter().map(|line| &**line).collect())
    );
    for secret in [VALUE, TOKEN, SERVICE, "S3nt"] {
        shown.hides(secret);
    }
    assert!(requests(&received).is_empty());
}

/// Sans réglage sur ce poste, comme sur une machine d'intégration. L'option nomme le serveur : `VAULT_ADDR` seul ne suffit pas.
#[test]
fn the_usual_variables_serve_when_the_option_names_their_server() {
    let bench = collection();
    let (address, at_vault) = vault();
    let (port, received) = serve(ok);
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{paiement.port}}}}"),
        "",
    );
    let variables = [
        ("VAULT_ADDR", &*address),
        ("VAULT_TOKEN", TOKEN),
        ("VAULT_NAMESPACE", "equipe"),
    ];
    let allowing =
        |name: &str| bench.run_with(&[&ARGS[..], &["--allow-vault", name]].concat(), &variables);

    let slash = format!("{address}/");
    let shown = allowing(&slash);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    shown.hides(TOKEN);
    let sent = requests(&received);
    assert!(sent[0].starts_with("GET /5432 HTTP/1.1\r\n"), "{sent:?}");
    let asked = requests(&at_vault);
    assert!(
        asked
            .iter()
            .all(|one| one.contains("\r\nX-Vault-Namespace: equipe\r\n")),
        "{asked:?}"
    );

    let refused = bench.run_with(&ARGS, &variables);
    assert_eq!(refused.code, 1, "{}", refused.errors);
    let expected = text(Code::ExternalNone, [("provider", "HashiCorp Vault")]);
    assert!(refused.errors.contains(&expected), "{}", refused.errors);
    for other in [
        "http://127.0.0.1:9",
        &address.replace("http:", "https:"),
        "atelier",
        "",
    ] {
        let shown = allowing(other);
        let expected = text(Code::CliExternalUnknown, []);
        assert_eq!(
            (shown.code, shown.errors.lines().last()),
            (2, Some(&*expected))
        );
    }
    assert!(requests(&at_vault).is_empty() && requests(&received).is_empty());
}
