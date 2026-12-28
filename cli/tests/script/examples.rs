//! Scripts tirés des exemples de la documentation de Bruno, comparés à ce que Bruno 4.4.0 en fait (`fixtures/scripts/releve.mjs`).
//!
//! Écarts voulus, donc absents d'ici : une valeur écrite par un script n'est pas relue comme gabarit, `req.url` et ses voisins suivent
//! les modifications, `setHeader` ne tient pas compte de la casse.

use super::*;
use crate::bench::serve;
use iamapi_core::net::{Client, ClientOptions};
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::script::{Changes, Content, Scope, Variable};
use serde_json::{Map, Value, json};
use std::path::Path;

fn context() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/scripts/contexte.json")).unwrap()
}

/// Sert les adresses du bloc `serveur`.
fn server() -> String {
    let pages = context()["serveur"].take();
    let (port, _) = serve(move |request| {
        let request = String::from_utf8_lossy(request);
        let page = &pages[request.split(' ').nth(1).unwrap()];
        let (status, body) = (&page["status"], page["body"].as_str().unwrap());
        let reason = if *status == 200 { "OK" } else { "Not Found" };
        let kind = page["headers"]["content-type"].as_str().unwrap();
        let length = body.len();
        format!("HTTP/1.1 {status} {reason}\r\ncontent-type: {kind}\r\ncontent-length: {length}\r\n\r\n{body}").into_bytes()
    });
    format!("http://127.0.0.1:{port}")
}

struct Sending {
    client: Client,
    defaults: Defaults,
}

impl Host for Sending {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        let resolved = request.resolve(&self.defaults)?;
        Incoming::send(&self.client, &resolved, None, &|_| {}).await
    }
}

fn job_of(name: &str, code: String, address: &str, root: &Path) -> Job {
    let mut context = context();
    context["variables"]["Global"]["serveur"] = json!(address);
    let scopes: Map<String, Value> = serde_json::from_value(context["variables"].take()).unwrap();
    let mut variables = Vec::new();
    for (scope, named) in scopes {
        let scope: Scope = serde_json::from_value(json!(scope)).unwrap();
        let named = named.as_object().unwrap().clone().into_iter();
        variables.extend(named.map(|(name, value)| Variable {
            scope,
            name,
            value: match value {
                Value::String(text) => Content::Template(text, None),
                value => Content::Literal(value),
            },
        }));
    }
    let response: Response = serde_json::from_value(context["response"].take()).unwrap();
    Job {
        root: Some(root.to_owned()),
        collection: "Boutique".to_owned(),
        environment: Some("Recette".to_owned()),
        variables,
        request: serde_json::from_value(context["request"].take()).unwrap(),
        response: name.starts_with("apres").then_some(response),
        ..job(&code)
    }
}

/// État de la requête après les changements du script, tel que Bruno le garde.
fn request_after(changes: &Changes) -> Value {
    let before = context()["request"].take();
    let mut headers: Map<String, Value> = Map::new();
    for pair in before["headers"].as_array().unwrap() {
        headers.insert(pair[0].as_str().unwrap().to_owned(), pair[1].clone());
    }
    for (name, value) in &changes.headers {
        match value {
            Some(value) => drop(headers.insert(name.clone(), json!(value))),
            None => drop(headers.shift_remove(name)),
        }
    }
    json!({
        "method": changes.method.as_ref().map_or(before["method"].clone(), |method| json!(method)),
        "url": changes.url.as_ref().map_or(before["url"].clone(), |url| json!(url)),
        "headers": headers,
        "body": changes.body.clone().unwrap_or(before["body"].clone()),
        "timeout": changes.timeout.map_or(before["timeout"].clone(), |timeout| json!(timeout)),
        "maxRedirects": changes.max_redirects,
    })
}

/// Variables après le script, celles que Bruno garde.
fn variables_after(outcome: &Outcome) -> Value {
    let mut after = context()["variables"].take();
    for change in &outcome.variables {
        let scope = &mut after[format!("{:?}", change.scope)];
        let scope = scope.as_object_mut().unwrap();
        match &change.value {
            Some(value) => drop(scope.insert(change.name.clone(), value.clone())),
            None => drop(scope.shift_remove(&change.name)),
        }
    }
    let after = after.as_object_mut().unwrap();
    after.remove("Request");
    after.remove("Folder");
    json!(after)
}

/// Sous la forme de `releve.json`. Les tests y sont dans l'ordre de leur fin, ici dans celui de leur début : tous sont rangés par nom.
fn observed(outcome: &Outcome) -> Value {
    if let Some(failure) = &outcome.failure {
        panic!("{} {} {:?}", failure.error, failure.message, failure.trace);
    }
    let console = outcome
        .journal
        .iter()
        .map(|line| json!([line.level, line.text]));
    let tests = outcome.tests.iter().map(|test| {
        let failure = test.failure.as_ref().map(|failure| {
            let message = failure.message.split_once("Error: ");
            message.map_or(&*failure.message, |(_, message)| message)
        });
        json!([test.name, failure])
    });
    json!({
        "console": console.collect::<Vec<_>>(),
        "tests": tests.collect::<Vec<_>>(),
        "variables": variables_after(outcome),
        "request": request_after(&outcome.request),
        "body": outcome.body.clone().unwrap_or_else(|| serde_json::from_str(context()["response"]["body"].as_str().unwrap()).unwrap()),
    })
}

#[tokio::test]
async fn the_examples_of_the_documentation_do_what_bruno_does() {
    let bench = Bench::new();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/scripts");
    let mut expected: Map<String, Value> =
        serde_json::from_str(include_str!("../../../fixtures/scripts/releve.json")).unwrap();
    // Le jeton reste dans la variable et l’en-tête du relevé. Seul le journal le masque.
    expected.get_mut("avant-jeton.js").unwrap()["console"][0][1] =
        json!(r#"200 OK {"access_token":"•••","expires_in":3600}"#);
    let headers = &mut expected.get_mut("avant-requete.js").unwrap()["console"][3][1];
    *headers = json!(
        headers
            .as_str()
            .unwrap()
            .replace("Bearer cle-de-recette", "•••")
    );
    let address = server();
    let folder = tempfile::tempdir().unwrap();
    let host = Sending {
        client: Client::new(ClientOptions::new(folder.path())).unwrap(),
        defaults: Defaults {
            root: examples.clone(),
            allowed_files: Vec::new(),
            allowed_certificates: Vec::new(),
            allowed_sessions: Vec::new(),
            timeout: Some(PATIENCE),
            follow_redirects: true,
            max_redirects: 5,
            verify_tls: true,
            proxy: Proxy::Off,
        },
    };
    let mut runner = Runner::with_program(bench.program());
    assert_eq!(expected.len(), 13);
    for (name, expected) in &mut expected {
        let code = std::fs::read_to_string(examples.join(name)).unwrap();
        let job = job_of(name, code, &address, &examples);
        let mut found = observed(&runner.run(&job, &host).await.unwrap());
        for one in [&mut *expected, &mut found] {
            one["tests"]
                .as_array_mut()
                .unwrap()
                .sort_by_key(|test| test[0].to_string());
        }
        // Une adresse supprimée ne se compare pas.
        let found: Value =
            serde_json::from_str(&found.to_string().replace(&address, "http://serveur")).unwrap();
        assert_eq!(found, *expected, "{name}");
    }
}
