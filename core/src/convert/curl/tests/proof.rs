//! La même commande, par le vrai curl et par IamApi, vers un serveur témoin : les octets reçus sont comparés.
//!
//! `fixtures/curl/commandes.json` : `commande` est le texte collé, où `HOTE` est le serveur ; `bash`, la même commande pour
//! bash, quand elle vient de cmd ou de PowerShell. `releve.json` : ce que curl 8.14.1 envoie. Partout, la comparaison se
//! fait à ce relevé ; là où ce curl est installé, il est d'abord rejoué. `ecarts.json` range par raison chaque écart voulu.
//!
//! Refaire le relevé : `IAMAPI_RELEVE=1 cargo test -p iamapi-core curl::tests::proof`, sur une machine qui a ce curl.

use super::*;
use crate::convert::tests::{Differences, answer, received};
use crate::model::OpenCollection;
use crate::run::tests::{Memory, PATIENCE, client, defaults, serve};
use crate::run::{Context, DRAFT, Target};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Receiver;
use tempfile::TempDir;

const VERSION: &str = "curl 8.14.1 ";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/curl")
}

fn json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Dossier où la commande est lancée.
fn folder(case: &Value) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in case["fichiers"].as_object().into_iter().flatten() {
        fs::write(folder.path().join(name), text.as_str().unwrap()).unwrap();
    }
    folder
}

/// Ce que le vrai curl envoie. Aucun réglage de cette machine ne compte : ni `.curlrc`, ni proxy.
fn play(case: &Value, host: &str, inbox: &Receiver<Vec<u8>>) -> Vec<String> {
    let command = case["bash"].as_str().or(case["commande"].as_str()).unwrap();
    let folder = folder(case);
    let done = Command::new("bash")
        .args([
            "--norc",
            "-c",
            &command.trim_start_matches("$ ").replace("HOTE", host),
        ])
        .current_dir(folder.path())
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap())
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    let requests = received(inbox, host);
    assert!(
        !requests.is_empty(),
        "{command} : {}",
        String::from_utf8_lossy(&done.stderr)
    );
    requests
}

/// Ce que nous envoyons pour la même commande, ou notre refus.
async fn ours(case: &Value, host: &str, inbox: &Receiver<Vec<u8>>) -> Vec<String> {
    let folder = folder(case);
    let read = read(&case["commande"].as_str().unwrap().replace("HOTE", host));
    let mut source = Memory::default();
    for (name, secret) in &read.secrets {
        let key = (DRAFT.to_owned(), name.clone());
        source.secrets.insert(key, secret.expose().to_owned());
    }
    if let Some(proxy) = &read.proxy {
        let mut manifest = json!({ "config": { "proxy": proxy.value } });
        if let Some((name, secret)) = &proxy.password {
            let variable = json!({ "secret": true, "name": name });
            manifest["request"] = json!({ "variables": [variable] });
            let key = ("collection".to_owned(), name.clone());
            source.secrets.insert(key, secret.expose().to_owned());
        }
        assert!(OpenCollection::from_value(&manifest).issues.is_empty());
        source
            .files
            .insert("opencollection.yml".to_owned(), manifest);
    }
    let target = Target {
        path: None,
        request: &read.request,
        environment: None,
    };
    let context = Context::load(&source, &target).unwrap();
    let (client, _responses) = client();
    let sent = async {
        let prepared = context.prepare(&defaults(folder.path()))?;
        prepared.send(&client, None, &|_| {}).await
    };
    let sent = tokio::time::timeout(PATIENCE, sent).await.unwrap();
    let mut requests = received(inbox, host);
    requests.extend(
        sent.err()
            .map(|error| format!("refusée : {}", error.code.as_str())),
    );
    requests
}

#[tokio::test]
async fn a_command_is_sent_as_curl_sends_it() {
    let (port, inbox) = serve(answer);
    let host = format!("127.0.0.1:{port}");
    let version = Command::new("curl").arg("--version").output();
    let version = version.map(|done| String::from_utf8_lossy(&done.stdout).into_owned());
    let is_recorded = cfg!(unix) && version.is_ok_and(|version| version.starts_with(VERSION));
    let record = fixtures().join("releve.json");
    let is_new = std::env::var_os("IAMAPI_RELEVE").is_some();
    let mut recorded = if is_new { json!({}) } else { json(&record) };
    let mut found = Differences::default();
    let cases = json(&fixtures().join("commandes.json"));
    for case in cases.as_array().unwrap() {
        let name = case["nom"].as_str().unwrap();
        let known: Vec<String> = serde_json::from_value(recorded[name].clone()).unwrap_or_default();
        let known = match is_recorded {
            true => play(case, &host, &inbox),
            false => known,
        };
        if is_new {
            recorded[name] = json!(known);
        }
        let mut same = Differences::default();
        let record: Vec<String> = serde_json::from_value(recorded[name].clone()).unwrap();
        same.compare(
            &format!("{name} : le relevé n'est plus celui de ce curl"),
            &record,
            &known,
        );
        same.assert_known(json!({}));
        let ours = ours(case, &host, &inbox).await;
        found.compare(name, &ours, &known);
    }
    if is_new {
        fs::write(&record, format!("{recorded:#}\n")).unwrap();
    }
    found.assert_known(json(&fixtures().join("ecarts.json")));
}
