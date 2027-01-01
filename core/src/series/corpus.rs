//! `fixtures/series/` : le corpus que la commande et l'application jouent. Ici, ce qui se vérifie sans jouer : la table du serveur, les
//! scénarios, et la raison de chaque écart avec Bruno.

#[path = "../../../fixtures/series/corpus.rs"]
pub(super) mod shared;

use super::*;
use crate::store::Collection;
use serde_json::json;
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpStream;

fn scenarios() -> Vec<Value> {
    let Value::Array(scenarios) = shared::read("scenarios.json") else {
        panic!("une liste est attendue");
    };
    scenarios
}

fn entries(scenario: &Value) -> impl Iterator<Item = &Value> {
    scenario["expected"]["entries"].as_array().unwrap().iter()
}

#[test]
fn the_server_answers_as_its_table_says() {
    let address = shared::serve();
    let asked = |request: &str, headers: &str, body: &str| {
        let mut stream = TcpStream::connect(address.strip_prefix("http://").unwrap()).unwrap();
        let length = body.len();
        write!(
            stream,
            "{request} HTTP/1.1\r\nHost: x\r\n{headers}Content-Length: {length}\r\n\r\n{body}"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    let logged = "cookie: session=ouverte\r\nauthorization: Bearer j-1\r\n";
    let login = asked("POST /connexion", "", r#"{ "compte": "ada" }"#);
    assert!(login.starts_with("HTTP/1.1 200 "), "{login}");
    assert!(login.contains("\r\nSet-Cookie: session=ouverte; Path=/\r\n"));
    assert!(login.ends_with("\r\n\r\n{\"jeton\":\"j-1\"}"), "{login}");
    for (request, headers, status) in [
        ("GET /articles", logged, 200),
        ("GET /articles", "authorization: Bearer j-1\r\n", 401),
        ("GET /ok", "", 200),
        ("GET /ok?a=b", "", 404),
        ("POST /ok", "", 404),
    ] {
        let answer = asked(request, headers, "");
        let expected = format!("HTTP/1.1 {status} ");
        assert!(answer.starts_with(&expected), "{request} : {answer}");
    }
}

#[test]
fn a_scenario_names_only_what_exists() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("collection");
    shared::install(&root, "http://127.0.0.1:5");
    let environment = std::fs::read_to_string(root.join("environments/Essai.yml")).unwrap();
    assert!(environment.contains("value: http://127.0.0.1:5\n"));
    Collection::open(&root).unwrap();

    let known = [
        "roots",
        "deep",
        "tags",
        "without",
        "testedOnly",
        "iterations",
        "data",
        "lanes",
        "bail",
        "failOnStatus",
    ];
    for scenario in scenarios() {
        let options = scenario["options"].as_object().unwrap();
        let unknown: Vec<_> = options
            .keys()
            .filter(|name| !known.contains(&name.as_str()))
            .collect();
        assert!(unknown.is_empty(), "{unknown:?}");
        let roots = options.get("roots").and_then(Value::as_array);
        let roots = roots.into_iter().flatten();
        for path in roots.chain(entries(&scenario).map(|entry| &entry[0])) {
            assert!(root.join(path.as_str().unwrap()).exists(), "{path}");
        }
        if let Some(name) = options.get("data") {
            let rows = read_data(&shared::folder().join(name.as_str().unwrap())).unwrap();
            assert_eq!(rows.len(), 3, "{name}");
        }
    }
}

/// Toute requête sert, sauf celles que les autres doivent faire éviter.
#[test]
fn every_request_plays_unless_it_is_there_to_be_jumped_over() {
    let folder = tempfile::tempdir().unwrap();
    shared::install(folder.path(), "http://127.0.0.1:5");
    let mut unplayed = BTreeSet::new();
    let mut folders = vec![folder.path().to_owned()];
    while let Some(one) = folders.pop() {
        for entry in std::fs::read_dir(one).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let short = path.strip_prefix(folder.path()).unwrap();
            let short = short.to_str().unwrap().replace('\\', "/");
            let is_request = !["opencollection.yml", "folder.yml"]
                .iter()
                .any(|name| short.ends_with(name));
            if is_request && !short.starts_with("environments/") {
                unplayed.insert(short);
            }
        }
    }
    for scenario in scenarios() {
        for entry in entries(&scenario).filter(|entry| entry[2] != "notRun") {
            unplayed.remove(entry[0].as_str().unwrap());
        }
    }
    let expected = [
        "Arrêt/Ensuite.yml",
        "Fin/Jamais.yml",
        "Homonymes/Deux/Entre les deux.yml",
        "Homonymes/Trois/Arrivée.yml",
        "Perdu/Ensuite.yml",
        "Sauts/Enjambée aussi.yml",
        "Sauts/Enjambée.yml",
    ];
    assert_eq!(unplayed, expected.map(str::to_owned).into());
}

/// `releve.json` : ce que Bruno 4.4.0 en a fait. Un écart sans raison est une faute, une raison sans écart aussi.
#[test]
fn every_gap_with_bruno_is_explained() {
    let bruno = shared::read("releve.json");
    for scenario in scenarios() {
        let name = scenario["name"].as_str().unwrap();
        let expected = json!({
            "success": scenario["expected"]["success"], "entries": scenario["expected"]["entries"],
        });
        let is_same = bruno[name] == expected;
        let is_silent = scenario["gaps"].as_array().unwrap().is_empty();
        assert_eq!(is_same, is_silent, "{name}");
    }
}

/// L'attendu se compare à un bilan passé par `reduced`.
#[test]
fn a_report_is_reduced_to_what_never_changes() {
    let check = |name: &str, failure: Option<&str>| Check {
        name: name.into(),
        failure: failure.map(Into::into),
    };
    let report = Report {
        name: "Série".into(),
        environment: None,
        started_at: SystemTime::now(),
        duration: Duration::from_millis(7),
        iterations: 1,
        entries: vec![Entry {
            path: "Échecs/Test.yml".into(),
            name: "Test".into(),
            iteration: 0,
            outcome: Outcome::Failed,
            method: "GET".into(),
            address: "http://localhost/".into(),
            status: Some(200),
            duration: Duration::from_millis(5),
            size: 2,
            checks: vec![check("a", None), check("b", Some("non"))],
            error: None,
            details: None,
        }],
        unlisted: 0,
        stop: Some(Stop::Bail),
    };
    let report = serde_json::from_str(&report::json(&report).unwrap()).unwrap();
    assert_eq!(
        shared::reduced(&report),
        json!({
            "success": false, "unchecked": 0, "stop": "bail",
            "entries": [["Échecs/Test.yml", 0, "failed", 200, { "a": true, "b": false }]],
        })
    );
}
