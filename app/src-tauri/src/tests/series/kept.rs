//! Les réponses d'une série : relues dans la vue habituelle, à part des derniers envois, dans une place bornée.

use super::*;
use crate::series::MAX_BYTES;

fn view(bench: &Bench, exchange: &Exchange) -> String {
    let raw = ResponseFormat::Raw;
    let view = bench
        .shell
        .response_view(exchange.response.clone(), raw, false, 120)
        .unwrap();
    let rows = bench.shell.response_rows(view.id, 0, 10).unwrap();
    rows.into_iter().map(|row| row.text).collect()
}

fn reply(bench: &Bench, doc: &Doc, entry: &SeriesEntry) -> Option<Exchange> {
    let id = doc.id.clone();
    bench.shell.series_exchange(id, entry.rank).unwrap()
}

/// Dix requêtes, dont la réponse pèse 2 Ko, et l'onglet de la première.
fn ten() -> (Bench, Doc, Doc) {
    let server = Server::new(|request| ok("", &format!("{}{}", &request[..20], "x".repeat(2000))));
    let bench = Bench::new();
    let files = (1..=10).map(|seq| {
        let text = step(seq, "GET", &server.at("/r"), "");
        (format!("r{seq}.yml"), text)
    });
    let files: Vec<_> = files.collect();
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (&**name, &**text))
        .collect();
    let collection = bench.open_with(&files);
    let [doc, alone] = ["", "r1.yml"].map(|name| bench.doc(&collection, name));
    (bench, doc, alone)
}

/// Mille requêtes : chacune a sa ligne, les réponses gardées tiennent dans leur place, et le disque aussi.
#[test]
fn a_thousand_requests_stay_within_bounds() {
    let (bench, doc, _) = ten();
    bench.forget_events();
    let summary = run(&bench, &doc, times(&bench, &doc, 100, 5));
    assert_eq!(summary.passed, 1000);
    let heard = entries(&bench);
    let kept = heard.iter().filter(|entry| entry.kept).count();
    assert!((50..1000).contains(&kept), "{kept}");
    // Les premières, tant qu'il y a de la place.
    assert!(heard[0].kept && !heard[999].kept);
    let files = stored(&bench);
    assert_eq!(files.len(), kept);
    let sizes = files.iter().map(|file| fs::metadata(file).unwrap().len());
    assert!(sizes.sum::<u64>() < MAX_BYTES);
    for entry in &heard {
        assert_eq!(reply(&bench, &doc, entry).is_some(), entry.kept);
    }
}

/// Les derniers envois et la série ne se chassent pas l'un l'autre ; la suivante la remplace.
#[test]
fn the_responses_of_a_series_are_kept_apart() {
    let (bench, doc, alone) = ten();
    let sent = || bench.send(&alone).unwrap().response;
    let former: Vec<_> = (0..20).map(|_| sent()).collect();
    bench.forget_events();
    run(&bench, &doc, times(&bench, &doc, 3, 1));
    let heard = entries(&bench);
    let is_there = |response: &ResponseId| bench.shell.kept(response).is_ok();
    assert!(former.iter().all(is_there));
    let first = reply(&bench, &doc, &heard[0]).unwrap();
    assert!(view(&bench, &first).starts_with("GET /r HTTP/1.1"));
    (0..21).for_each(|_| drop(sent()));
    assert!(
        heard
            .iter()
            .all(|entry| reply(&bench, &doc, entry).is_some())
    );
    assert!(
        !former.iter().any(is_there),
        "les envois, eux, tournent toujours"
    );

    run(&bench, &doc, only(&bench, &doc, "r1.yml"));
    assert!(!is_there(&first.response));
    assert_eq!(stored(&bench).len(), 21);
}

/// Trop grosse pour sa place, une réponse compte, se dit « plus gardée », et la petite d'après se garde.
#[test]
fn a_response_too_large_is_told_and_not_kept() {
    let server = Server::new(|request| match request.starts_with("GET /gros ") {
        true => ok("", &"x".repeat(MAX_BYTES as usize + 1)),
        false => ok("", "petit"),
    });
    let bench = Bench::new();
    let files = [
        ("gros.yml", &*step(1, "GET", &server.at("/gros"), "")),
        ("petit.yml", &step(2, "GET", &server.at("/petit"), "")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    assert!(run(&bench, &doc, order(&bench, &doc)).success);
    let heard = entries(&bench);
    assert_eq!((heard[0].size, heard[0].status), (MAX_BYTES + 1, Some(200)));
    assert_eq!([heard[0].kept, heard[1].kept], [false, true]);
    assert_eq!(stored(&bench).len(), 1);
    let report = saved(&bench, &doc, ReportFormat::Html, true);
    assert_eq!(report.matches(&bench.shell.say("report.unkept")).count(), 1);
}
