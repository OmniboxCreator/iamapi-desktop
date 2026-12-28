//! Nos conversions, comparées à l'import de Bruno 4.4.0, puis envoyées comme `bru run` les envoie.
//!
//! `fixtures/postman/releve.mjs` écrit les deux relevés. `ecarts.json` range par raison chaque différence.

use super::*;
use crate::convert::tests::{Differences, answer, received};
use crate::cookies::Jar;
use crate::net::tests::servers::closed_port;
use crate::run::tests::{Memory, PATIENCE, client, defaults, serve};
use crate::run::{Context, Target};
use std::collections::BTreeMap;
use std::fs;

const COLLECTIONS: [&str; 3] = ["boutique", "ancienne", "authentifications"];

fn json(name: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(fixtures().join(name)).unwrap()).unwrap()
}

/// Écrit nos conversions pour `releve.mjs`, et les noms délicats, que `bru run -r` doit tous ouvrir.
#[test]
#[ignore = "sert au relevé"]
fn write() {
    let folder = PathBuf::from(std::env::var("IAMAPI_ECRIRE").unwrap());
    for name in COLLECTIONS.into_iter().chain(["noms"]) {
        let plan = plan(&format!("{name}.json"));
        crate::store::Collection::init_with(&folder.join(name), &plan.files).unwrap();
    }
}

/// Champs d'un fichier, un par ligne : `/http/url: "…"`.
fn flat(value: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = vec![(String::new(), value)];
    while let Some((path, value)) = pending.pop() {
        match value {
            Value::Object(fields) if !fields.is_empty() => {
                pending.extend(
                    fields
                        .iter()
                        .map(|(key, field)| (format!("{path}/{key}"), field)),
                );
            }
            Value::Array(items) if !items.is_empty() => {
                let items = items.iter().enumerate();
                pending.extend(items.map(|(rank, item)| (format!("{path}/{rank}"), item)));
            }
            value => lines.push(format!("{path}: {value}")),
        }
    }
    lines
}

/// Propre à Bruno, partout : numéros de 1 à N, réglages par défaut écrits en toutes lettres, champs vides.
fn is_usual(line: &str) -> bool {
    line.starts_with("/info/seq")
        || line.starts_with("/extensions")
        || [
            "/settings/encodeUrl: true",
            "/settings/timeout: 0",
            "/settings/followRedirects: true",
            "/settings/maxRedirects: 5",
        ]
        .contains(&line)
}

fn difference(ours: &Value, bruno: &Value) -> Vec<String> {
    let lines = |value| {
        flat(value)
            .into_iter()
            .filter(|line| !is_usual(line))
            .collect::<Vec<_>>()
    };
    let (ours, bruno) = (lines(ours), lines(bruno));
    let lost = bruno.iter().filter(|line| !ours.contains(line));
    let added = ours.iter().filter(|line| !bruno.contains(line));
    let lost = lost.map(|line| format!("- {line}"));
    lost.chain(added.map(|line| format!("+ {line}"))).collect()
}

/// Fichiers d'un plan, rangés comme dans le relevé : par les noms de la source, séparés par ` / `.
fn by_source(plan: &Plan) -> BTreeMap<&str, &Value> {
    let mut files = BTreeMap::from([("", &plan.files[0].value)]);
    for line in &plan.lines {
        let path = match line.target.as_deref() {
            Some(path) if line.request => path.to_owned(),
            Some(path) if !path.ends_with(".yml") => format!("{path}/folder.yml"),
            _ => continue,
        };
        files.insert(&line.source, file(plan, &path));
    }
    files
}

#[test]
fn a_collection_becomes_the_files_that_bruno_would_write() {
    let recorded = json("bruno.json");
    let mut found = Differences::default();
    for name in COLLECTIONS {
        let plan = plan(&format!("{name}.json"));
        let files = by_source(&plan);
        let bruno = recorded[name].as_object().unwrap();
        for place in files
            .keys()
            .copied()
            .chain(bruno.keys().map(String::as_str))
        {
            let lines = match (files.get(place), bruno.get(place)) {
                (Some(ours), Some(bruno)) => difference(ours, bruno),
                (Some(_), None) => vec!["+ absente de l'import de Bruno".to_owned()],
                (None, _) => vec!["- absente du nôtre".to_owned()],
            };
            found.add(&format!("{name}: {place}"), lines);
        }
    }
    let environment = plan("recette.postman_environment.json");
    let lines = difference(&environment.files[1].value, &recorded["environnement"]);
    found.add("environnement", lines);
    found.assert_known(json("ecarts.json")["fichiers"].take());
}

/// Sans ce qui change à chaque envoi signé : l'heure, le nonce, donc la signature. `run::tests::signed` prouve leur calcul.
fn timeless(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("POST /dynamique?u=") {
        let (query, _) = rest.split_once(' ').unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let data: Value = serde_json::from_str(body).unwrap();
        let id = data["b"].as_str().unwrap();
        for guid in [query, id] {
            assert_eq!(uuid::Uuid::parse_str(guid).unwrap().get_version_num(), 4);
        }
        assert_ne!(query, id);
        let name = data["a"].as_str().unwrap();
        assert!(!name.is_empty() && name.chars().all(char::is_alphabetic));
        let length = head
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("content-length: "))
            .unwrap();
        assert_eq!(length.split_once(": ").unwrap().1, body.len().to_string());
        return format!(
            "{}\r\n\r\n{}",
            head.replace(query, "GUID")
                .replace(length, "Content-Length: …"),
            body.replace(id, "GUID").replace(name, "NAME")
        );
    }
    const MOVING: [(&str, char); 9] = [
        ("X-Amz-Date: ", '\r'),
        ("Credential=v-aws_id/", '/'),
        (", Signature=", '\r'),
        (";timestamp=", ';'),
        (";nonce=", ';'),
        (";signature=", '\r'),
        ("oauth_nonce=\"", '"'),
        ("oauth_signature=\"", '"'),
        ("oauth_timestamp=\"", '"'),
    ];
    let mut text = raw.to_owned();
    for (start, end) in MOVING {
        if let Some((before, value)) = text.split_once(start) {
            let rest = &value[value.find(end).unwrap_or(value.len())..];
            text = format!("{before}{start}…{rest}");
        }
    }
    text
}

/// Une collection convertie, ouverte par Bruno et par nous : les mêmes octets partent.
#[tokio::test]
async fn a_converted_collection_is_sent_as_bruno_sends_it() {
    let (port, inbox) = serve(answer);
    let host = format!("127.0.0.1:{port}");
    // Celui du corpus, 8990, peut être pris par un autre programme.
    let callback = format!("127.0.0.1:{}/", closed_port());
    let recorded: BTreeMap<String, Vec<String>> =
        serde_json::from_value(json("octets.json")).unwrap();
    let mut found = Differences::default();
    let mut count = 0;
    for name in COLLECTIONS {
        let plan = plan(&format!("{name}.json"));
        let mut source = Memory::default();
        for file in &plan.files {
            let text = file.value.to_string().replace("HOTE", &host);
            let text = text.replace("127.0.0.1:8990/", &callback);
            source
                .files
                .insert(file.path.to_string(), serde_json::from_str(&text).unwrap());
        }
        for line in plan.lines.iter().filter(|line| line.request) {
            let path = line.target.as_deref().unwrap();
            let ours = sent(&source, path, &host, &inbox).await;
            let name = format!("{name}/{path}");
            let mut bruno: Vec<_> = recorded[&name].iter().map(|raw| timeless(raw)).collect();
            if ours.last().is_some_and(|last| last.starts_with("refusée")) {
                // Ce que Bruno envoie quand même n'apprend rien de plus.
                bruno.truncate(ours.len() - 1);
            }
            found.compare(&name, &ours, &bruno);
            count += 1;
        }
    }
    assert_eq!(count, recorded.len());
    found.assert_known(json("ecarts.json")["octets"].take());
}

/// Requêtes reçues, et notre refus.
async fn sent(
    source: &Memory,
    path: &str,
    host: &str,
    inbox: &std::sync::mpsc::Receiver<Vec<u8>>,
) -> Vec<String> {
    let target = Target {
        path: Some(&RelPath::new(path).unwrap()),
        request: &source.files[path],
        environment: None,
    };
    let mut context = Context::load(source, &target).unwrap();
    let (client, _responses) = client();
    let folder = tempfile::tempdir().unwrap();
    let missing = context.prepare(&defaults(folder.path()));
    // Comme pour `bru` : une variable citée et sans valeur vaut `v-<nom>`.
    for missing in missing.iter().flat_map(|one| &one.resolved.missing) {
        if !missing.name.starts_with('$') {
            context.define(&missing.name, &format!("v-{}", missing.name));
        }
    }
    let exchange = async {
        let mut prepared = context.prepare(&defaults(folder.path()))?;
        let closed = |_: &url::Url| Err(Error::new(Code::OauthTokenNeeded, []));
        prepared.authorize(&client, None, &closed, &|_| {}).await?;
        prepared.send(&client, Some(&Jar::default()), &|_| {}).await
    };
    let exchange = tokio::time::timeout(PATIENCE, exchange).await.unwrap();
    let mut requests: Vec<_> = received(inbox, host)
        .iter()
        .map(|raw| timeless(raw))
        .collect();
    let refusal = exchange.err().map(|error| error.code.as_str());
    requests.extend(refusal.map(|code| format!("refusée : {code}")));
    requests
}
