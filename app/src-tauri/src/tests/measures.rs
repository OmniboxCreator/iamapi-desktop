//! Mesures, à lire : aucune ne juge une durée. En version optimisée :
//! `cargo test --release -- --ignored measures:: --nocapture --test-threads=1`.

use super::bench::*;
use super::imports::{path, shop};
use serde_json::{Value, json};
use std::time::Instant;

fn since(start: Instant) -> u128 {
    start.elapsed().as_millis()
}

/// 10 000 requêtes en 125 dossiers, un secret pour `share` d'entre elles : lire et préparer, écrire, annuler.
#[test]
#[ignore = "mesure"]
fn ten_thousand_requests() {
    for (share, is_new) in [(100, true), (100, false), (1, false)] {
        let bench = Bench::new();
        let mut source = shop();
        let request = source["item"][2].clone();
        let folder = |n: usize| {
            let one = |i: usize| {
                let mut request = request.clone();
                request["name"] = format!("Lire la mesure {i}").into();
                if !(n * 80 + i).is_multiple_of(share) {
                    request["request"]["auth"] = Value::Null;
                }
                request
            };
            json!({ "name": format!("Dossier {n}"), "item": (0..80).map(one).collect::<Vec<_>>() })
        };
        source["item"] = (0..125).map(folder).collect();
        let to = (!is_new).then(|| bench.open_fixture("minimale"));
        let start = Instant::now();
        let plan = bench.pick(&source, to.as_ref(), "");
        let planned = since(start);
        let start = Instant::now();
        let result = bench.apply(&plan).unwrap().unwrap();
        let written = since(start);
        bench.until(|| bench.is_settled());
        let bytes = serde_json::to_string(&plan).unwrap().len() / 1024;
        let collection = bench.collection(&result.collection);
        assert_eq!(bench.kept(&collection).len(), plan.secrets.len());
        let start = Instant::now();
        assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
        let secrets = plan.secrets.len();
        println!(
            "{secrets} secrets, nouvelle collection : {is_new} ; plan {planned} ms ({bytes} Kio), import {written} ms, annulation {} ms",
            since(start)
        );
    }
}

/// Un corps fait de rien d'autre que de mots de passe, tous différents : ce qu'un fichier écrit pour nuire coûte de plus cher.
#[test]
#[ignore = "mesure"]
fn a_body_made_of_secrets() {
    for count in [16_000, 49_999, 200_000, 500_000] {
        let pairs = (0..count).map(|n| format!("\"password\":\"Kq{n:010}zX\""));
        let raw = format!("{{{}}}", pairs.collect::<Vec<_>>().join(","));
        let mut source = shop();
        source["item"] = json!([{
            "name": "Créer",
            "request": { "method": "POST", "url": "https://a.test/", "body": { "mode": "raw", "raw": raw } },
        }]);
        let bench = Bench::new();
        let start = Instant::now();
        let file = bench.path("export.json");
        std::fs::write(&file, source.to_string()).unwrap();
        bench.desk.files.lock().unwrap().push(file);
        let plan = bench.shell.import_pick(None, path(""));
        println!(
            "{count} valeurs, {} Kio : plan {} ms, {:?}, mémoire au plus {}",
            raw.len() / 1024,
            since(start),
            plan.map(|plan| plan.unwrap().secrets.len())
                .map_err(|refused| refused.code),
            peak()
        );
    }
}

/// Celle de tout le processus depuis son début.
fn peak() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    line.unwrap_or("inconnue").trim().to_owned()
}
