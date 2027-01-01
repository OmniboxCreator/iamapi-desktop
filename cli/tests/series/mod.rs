//! Une série, jouée par la commande construite.

mod lanes;
mod refused;
mod reports;
mod stopped;

use super::*;
use crate::bench::Shown;
use crate::token::requests;
use serde_json::{Value, json};

#[path = "../../../fixtures/series/corpus.rs"]
mod corpus;

/// Collection du corpus, réglée sur son serveur. L'adresse est acceptée : des scripts y parlent.
fn corpus_bench() -> Bench {
    let bench = Bench::new();
    corpus::install(&bench.root(), &corpus::serve());
    bench
}

/// Options d'un scénario, dans celles de la commande.
fn arguments(options: &Value) -> Vec<String> {
    let texts = |key: &str| -> Vec<String> {
        let listed = options[key].as_array().into_iter().flatten();
        listed.map(|one| one.as_str().unwrap().into()).collect()
    };
    let mut args = texts("roots");
    if args.is_empty() {
        args.push(".".into());
    }
    let tags = [("tags", "--tags"), ("without", "--exclude-tags")];
    for (key, name) in tags {
        let list = texts(key);
        if !list.is_empty() {
            args.extend([name.into(), list.join(",")]);
        }
    }
    for (key, name) in [("iterations", "--iteration-count"), ("lanes", "--parallel")] {
        if let Some(number) = options[key].as_u64() {
            args.extend([name.into(), number.to_string()]);
        }
    }
    if let Some(data) = options["data"].as_str() {
        let data = corpus::folder().join(data);
        args.extend(["--data".into(), data.to_str().unwrap().into()]);
    }
    for (key, value, name) in [
        ("deep", false, "--no-subfolders"),
        ("testedOnly", true, "--tests-only"),
        ("bail", true, "--bail"),
        ("failOnStatus", true, "--fail"),
    ] {
        if options[key] == value {
            args.push(name.into());
        }
    }
    args
}

/// Le bilan, et ce que la commande a montré.
fn play(bench: &Bench, args: &[&str]) -> (Shown, Value) {
    let shown = bench.run(&[args, &["--reporter-json", "bilan.json"]].concat());
    let report = std::fs::read(bench.root().join("bilan.json"));
    let report = report.unwrap_or_else(|_| panic!("aucun bilan : {}", shown.errors));
    (shown, serde_json::from_slice(&report).unwrap())
}

/// Les mêmes scénarios que l'application et le moteur, par le vrai programme.
#[test]
fn the_shared_corpus_plays_as_expected() {
    for scenario in corpus::read("scenarios.json").as_array().unwrap() {
        let name = &scenario["name"];
        let bench = corpus_bench();
        let args = arguments(&scenario["options"]);
        let mut args: Vec<_> = args.iter().map(String::as_str).collect();
        args.extend(["--env", "Essai", "--scripts"]);
        let (shown, report) = play(&bench, &args);
        let expected = &scenario["expected"];
        assert_eq!(
            corpus::reduced(&report),
            *expected,
            "{name} : {}",
            shown.errors
        );
        let code = if expected["success"] == true { 0 } else { 1 };
        assert_eq!((shown.code, &*shown.output), (code, &b""[..]), "{name}");
        assert_eq!(report["environment"], json!("Essai"));
        assert_eq!(bench.temporary_files(), 0, "{name}");
    }
}

/// Chemin, itération à partir de 0 et issue de chaque requête.
fn outcomes(report: &Value) -> Vec<String> {
    let entries = report["entries"].as_array().unwrap().iter();
    let shown = entries.map(|entry| {
        let path = entry["path"].as_str().unwrap();
        let outcome = entry["outcome"].as_str().unwrap();
        format!("{} {path} {outcome}", entry["iteration"])
    });
    shown.collect()
}

/// Un texte du catalogue sans paramètre, hors des erreurs.
fn label(key: &str) -> String {
    let none = std::collections::BTreeMap::<&str, String>::new();
    iamapi_core::i18n::text(Lang::system(), key, &none).unwrap()
}

fn script(kind: &str, code: &str) -> String {
    format!("runtime:\n  scripts:\n    - type: {kind}\n      code: {code:?}\n")
}

/// Une ligne par requête finie, ses vérifications en échec dessous, puis le bilan. La sortie standard reste vide.
#[test]
fn each_request_has_its_line_then_comes_the_summary() {
    let bench = corpus_bench();
    let args = ["Échecs", "--env", "Essai", "--scripts"];
    let shown = bench.run(&args);
    assert_eq!((shown.code, &*shown.output), (1, &b""[..]));
    let lines: Vec<_> = shown.errors.lines().collect();
    let at = |start: &str| {
        let found = lines.iter().position(|line| line.starts_with(start));
        found.unwrap_or_else(|| panic!("{start} : {}", shown.errors))
    };
    let failed = at("✗ GET Échecs/Test · 200 · ");
    assert!(lines[failed].ends_with(" · Tests 1/2"), "{}", shown.errors);
    assert_eq!(lines[failed + 1], "    ✗ répond 201");
    assert!(
        lines[failed + 2].starts_with("      AssertionError: expected 200 to equal 201"),
        "{}",
        shown.errors
    );
    assert!(!shown.errors.contains("répond 200"), "{}", shown.errors);
    let script = at("✗ GET Échecs/Script");
    assert!(lines[script + 1].starts_with("    Error: avant l’envoi"));
    // Rien n'est silencieux : ni le 404 que personne ne vérifie, ni comment le faire échouer.
    at("✓ GET Échecs/Introuvable · 404 · ");
    let hint = text(Code::CliUnchecked, []);
    assert!(lines.last().unwrap().ends_with(&hint), "{}", shown.errors);
    let verdict = at(&label("report.failure"));
    assert!(verdict > script && lines[verdict - 1].is_empty());
    assert!(!shown.errors.contains(['\u{1b}', '\r']));
}

/// Sans accord, les scripts ne jouent pas : le bilan le dit une fois, pas à chaque requête.
#[test]
fn what_is_left_aside_is_said_once() {
    let bench = corpus_bench();
    let shown = bench.run(&["Connexion", "Compteur", "--env", "Essai"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let told = shown.errors.matches(&text(Code::CliScripts, [])).count();
    assert_eq!(told, 1, "{}", shown.errors);
}

/// Une série où rien n'a joué n'est pas une réussite, et son rapport le dit.
#[test]
fn a_series_that_plays_nothing_fails() {
    let bench = Bench::with_collection();
    bench.write("vide/folder.yml", "info:\n  name: vide\n  type: folder\n");
    let skip = script("before-request", "bru.runner.skipRequest()");
    bench.request("saut/a.yml", "GET", "http://127.0.0.1:9/", &skip);
    for (args, expected) in [
        (&["vide"][..], vec![]),
        (&["saut", "--scripts"], vec!["0 saut/a.yml skipped"]),
        (&["saut", "--tags", "rien"], vec![]),
    ] {
        let (shown, report) = play(&bench, args);
        assert_eq!(shown.code, 1, "{args:?} : {}", shown.errors);
        assert!(shown.errors.contains(&label("report.nothing")), "{args:?}");
        assert_eq!(report["success"], false);
        assert_eq!(outcomes(&report), expected);
    }
    let empty = Bench::with_collection();
    assert_eq!(play(&empty, &["."]).0.code, 1);
}

/// Un fichier illisible fait échouer sa requête, pas les autres.
#[test]
fn an_unreadable_request_fails_alone() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.write("a.yml", "info: [\n");
    bench.request("b.yml", "GET", &format!("http://127.0.0.1:{port}/b"), "");
    let (shown, report) = play(&bench, &["."]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let mut outcomes = outcomes(&report);
    outcomes.sort();
    assert_eq!(outcomes, ["0 a.yml failed", "0 b.yml passed"]);
    assert_eq!(requests(&received).len(), 1);
}

/// Hors de toute collection, une requête se répète aussi, et reçoit ses données.
#[test]
fn a_lonely_request_can_be_played_as_a_series() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    let rest = script(
        "tests",
        "test('ligne', () => expect(bru.runner.iterationData.get('qui')).to.equal(bru.getVar('qui')))",
    );
    let url = format!("http://127.0.0.1:{port}/{{{{qui}}}}");
    bench.request("seule.yml", "GET", &url, &rest);
    bench.write("qui.csv", "qui\nalice\nbob\n");
    let args = ["seule.yml", "--scripts", "--data", "qui.csv"];
    let (shown, report) = play(&bench, &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(report["entries"][1]["checks"][0]["failure"], Value::Null);
    let sent = requests(&received);
    let paths = sent.iter().map(|one| one.split(' ').nth(1).unwrap());
    assert_eq!(paths.collect::<Vec<_>>(), ["/alice", "/bob"]);
}

/// Un sous-dossier écarté ne disparaît pas sans un mot, comme chez Bruno.
#[test]
fn what_a_folder_leaves_out_is_said() {
    let bench = corpus_bench();
    let args = ["Articles", "--env", "Essai", "--no-subfolders"];
    let shown = bench.run(&args);
    let params = [("count", "1"), ("paths", "Articles/Détail")];
    let expected = text(Code::CliAside, params);
    assert_eq!(shown.errors.lines().next(), Some(&*expected));
    let whole = bench.run(&args[..3]);
    assert!(!whole.errors.contains(&expected), "{}", whole.errors);
}

/// Le bilan dit l'adresse demandée, le statut de la réponse finale, et pourquoi il est un échec.
#[test]
fn a_redirected_request_keeps_the_address_it_asked_for() {
    let (port, _) = serve(
        |request: &[u8]| match request.starts_with(b"POST /ancien ") {
            true => {
                b"HTTP/1.1 302 Found\r\nLocation: /nouveau\r\nContent-Length: 0\r\n\r\n".to_vec()
            }
            false => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
        },
    );
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/ancien");
    bench.request("r.yml", "POST", &url, "");
    let (shown, report) = play(&bench, &["r.yml", "--fail"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let entry = &report["entries"][0];
    assert_eq!(
        (&entry["method"], &entry["address"]),
        (&json!("POST"), &json!(url))
    );
    assert_eq!(entry["status"], 404);
    let why = text(Code::SeriesStatus, [("status", "404")]);
    assert_eq!(entry["error"], json!(why));
}
