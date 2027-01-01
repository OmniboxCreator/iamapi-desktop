//! L'application joue une série avec le vrai moteur : vrais fichiers, vrais scripts, vrais serveurs, et les accords de l'utilisateur.

mod agreed;
mod data;
mod fresh;
mod kept;
mod listed;
mod reported;
mod stopped;

#[path = "../../../../fixtures/series/corpus.rs"]
mod corpus;

use super::bench::*;
use super::responses::stored;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use serde_json::Value;
use std::fs;
use std::mem;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::async_runtime::block_on;

const ENVIRONMENT: &str = "environments/local.yml";

fn questions(bench: &Bench) -> Vec<String> {
    mem::take(&mut *bench.desk.questions.lock().unwrap())
}

fn accept(bench: &Bench, accepts: bool) {
    *bench.desk.accepts.lock().unwrap() = accepts;
}

/// Pendant que l'utilisateur lit la prochaine question.
fn meanwhile(bench: &Bench, act: impl FnOnce() + Send + 'static) {
    *bench.desk.meanwhile.lock().unwrap() = Some(Box::new(act));
}

/// L'utilisateur accepte les scripts de cette collection, et répondra oui ensuite.
fn trust(bench: &Bench, collection: &Collection) {
    accept(bench, true);
    assert!(
        bench
            .shell
            .scripts_allow(collection.id.clone(), false)
            .unwrap()
    );
    questions(bench);
}

fn script(kind: &str, code: &str) -> String {
    let code = code.trim().replace('\n', "\n        ");
    format!("runtime:\n  scripts:\n    - type: {kind}\n      code: |\n        {code}\n")
}

/// Requête de ce rang dans son dossier.
fn step(seq: u32, method: &str, url: &str, more: &str) -> String {
    request(method, url, more).replace("  name: r\n", &format!("  name: r{seq}\n  seq: {seq}\n"))
}

fn local(variables: &str) -> String {
    format!("name: local\nvariables:\n{variables}")
}

fn series(bench: &Bench, doc: &Doc) -> Vec<SeriesItem> {
    bench.shell.series_items(doc.id.clone()).unwrap().items
}

/// Tout ce que ce document contient, une fois.
fn order(bench: &Bench, doc: &Doc) -> SeriesOrder {
    let collection = doc.collection.clone().unwrap();
    let space = bench.shell.space(&collection).unwrap();
    let access = space.describe(&space.lock()).scripts;
    SeriesOrder {
        items: series(bench, doc)
            .into_iter()
            .map(|item| item.path)
            .collect(),
        iterations: 1,
        data: false,
        delay: 0,
        lanes: 1,
        bail: false,
        fail_on_status: false,
        scripts: access != ScriptAccess::Off,
    }
}

/// Tant d'itérations, sur tant de files.
fn times(bench: &Bench, doc: &Doc, iterations: usize, lanes: usize) -> SeriesOrder {
    SeriesOrder {
        iterations,
        lanes,
        ..order(bench, doc)
    }
}

fn only(bench: &Bench, doc: &Doc, name: &str) -> SeriesOrder {
    SeriesOrder {
        items: vec![path(name)],
        ..order(bench, doc)
    }
}

fn start(
    bench: &Bench,
    doc: &Doc,
    environment: Option<&str>,
    send: SendId,
    order: SeriesOrder,
) -> Result<SeriesSummary, Failure> {
    let shell = Arc::clone(&bench.shell);
    block_on(shell.series_start(doc.id.clone(), environment.map(path), send, order))
}

fn run(bench: &Bench, doc: &Doc, order: SeriesOrder) -> SeriesSummary {
    start(bench, doc, None, id(), order).unwrap()
}

/// Ce que l'écran a reçu depuis la dernière fois.
fn entries(bench: &Bench) -> Vec<SeriesEntry> {
    let all = bench.events().into_iter();
    let found = all.filter_map(|event| match event {
        AppEvent::SeriesEntry { entry, .. } => Some(entry),
        _ => None,
    });
    let found = found.collect();
    bench.forget_events();
    found
}

/// Les phases annoncées à l'écran.
fn phases(bench: &Bench) -> Vec<Phase> {
    let all = bench.events().into_iter();
    let found = all.filter_map(|event| match event {
        AppEvent::SendProgress { phase, .. } => Some(phase),
        _ => None,
    });
    found.collect()
}

/// `chemin sans .yml`, puis l'issue si ce n'est pas une réussite.
fn told(entries: &[SeriesEntry]) -> Vec<String> {
    let shown = |entry: &SeriesEntry| {
        let path = entry.path.0.trim_end_matches(".yml");
        match entry.outcome {
            SeriesOutcome::Passed => path.to_owned(),
            other => format!("{path} {other:?}"),
        }
    };
    entries.iter().map(shown).collect()
}

fn refused(summary: &SeriesSummary) -> &str {
    match &summary.stop {
        Some(SeriesStop::Refused { failure }) => &failure.code,
        other => panic!("{other:?}"),
    }
}

/// Bilan enregistré par l'application.
fn saved(bench: &Bench, doc: &Doc, format: ReportFormat, details: bool) -> String {
    let file = bench.path("rapport");
    bench.desk.saves.lock().unwrap().push_back(file.clone());
    let id = doc.id.clone();
    assert!(bench.shell.series_report(id, format, details).unwrap());
    fs::read_to_string(file).unwrap()
}

/// Les requêtes que l'écran demanderait : la même règle que `series::Filter`, jouée dans la webview.
fn chosen(items: Vec<SeriesItem>, options: &Value) -> Vec<RelPath> {
    let texts = |key: &str| -> Vec<String> {
        let all = options[key].as_array().into_iter().flatten();
        all.map(|one| one.as_str().unwrap().to_owned()).collect()
    };
    let (roots, tags, without) = (texts("roots"), texts("tags"), texts("without"));
    let roots = if roots.is_empty() {
        vec![String::new()]
    } else {
        roots
    };
    let is_under = |item: &SeriesItem, root: &str| {
        let inside = match root {
            "" => Some(&*item.path.0),
            root => item
                .path
                .0
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/')),
        };
        item.path.0 == root
            || inside.is_some_and(|rest| options["deep"] != false || !rest.contains('/'))
    };
    let is_kept = |item: &&SeriesItem| {
        let has = |tags: &[String]| tags.iter().any(|tag| item.tags.contains(tag));
        (tags.is_empty() || has(&tags))
            && !has(&without)
            && (item.tested || options["testedOnly"] != true)
    };
    let found = roots
        .iter()
        .flat_map(|root| items.iter().filter(|item| is_under(item, root)));
    found
        .filter(is_kept)
        .map(|item| item.path.clone())
        .collect()
}

/// Ce que demanderait l'écran pour ce scénario. Son fichier de données passe par le dialogue.
fn wanted(bench: &Bench, doc: &Doc, options: &Value) -> SeriesOrder {
    let number = |key: &str| options[key].as_u64().unwrap_or(1) as usize;
    if let Some(data) = options["data"].as_str() {
        *bench.desk.files.lock().unwrap() = vec![corpus::folder().join(data)];
        let picked = bench.shell.series_data_pick(doc.id.clone());
        assert!(picked.unwrap().is_some());
    }
    SeriesOrder {
        items: chosen(series(bench, doc), options),
        data: options["data"].is_string(),
        bail: options["bail"] == true,
        fail_on_status: options["failOnStatus"] == true,
        ..times(bench, doc, number("iterations"), number("lanes"))
    }
}

/// L'écran dit la même chose que le rapport.
fn agrees(summary: &SeriesSummary, heard: &[SeriesEntry], report: &Value) {
    let count = |key: &str| report[key].as_u64().unwrap() as usize;
    let SeriesSummary {
        passed,
        failed,
        skipped,
        ..
    } = *summary;
    assert_eq!(
        [passed, failed, skipped],
        ["passed", "failed", "skipped"].map(count)
    );
    assert_eq!(
        [summary.not_run, summary.unchecked],
        ["notRun", "unchecked"].map(count)
    );
    assert_eq!(summary.success, report["success"] == true);
    let played = heard.iter();
    let played = played.filter(|entry| entry.outcome != SeriesOutcome::NotRun);
    assert_eq!(played.count(), passed + failed + skipped);
    let mut ranks: Vec<_> = heard.iter().map(|entry| entry.rank).collect();
    ranks.dedup();
    assert_eq!(ranks.len(), heard.len(), "un rang désigne une réponse");
}

/// Le corpus que la commande joue aussi, et le bilan qu'elle doit rendre. Il se lit dans le rapport que l'utilisateur enregistre.
#[test]
fn the_shared_corpus_plays_as_expected() {
    let bench = Bench::new();
    let folder = bench.path("série");
    corpus::install(&folder, &corpus::serve());
    let collection = bench.open(&folder);
    bench.wait(|event| matches!(event, AppEvent::VaultChanged { .. }).then_some(()));
    let environment = "environments/Essai.yml";
    bench.choose(&collection, environment);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    let scenarios = corpus::read("scenarios.json");
    let scenarios = scenarios.as_array().unwrap();
    assert_eq!(scenarios.len(), 15);
    for scenario in scenarios {
        let order = wanted(&bench, &doc, &scenario["options"]);
        bench.forget_events();
        let summary = start(&bench, &doc, Some(environment), id(), order).unwrap();
        let report = saved(&bench, &doc, ReportFormat::Json, false);
        let report: Value = serde_json::from_str(&report).unwrap();
        let name = &scenario["name"];
        assert_eq!(corpus::reduced(&report), scenario["expected"], "{name}");
        assert_eq!(report["environment"], "Essai");
        agrees(&summary, &entries(&bench), &report);
    }
    assert!(questions(&bench).is_empty(), "ce poste ne se demande pas");
}
