//! Le rapport que l'utilisateur enregistre : complet, masqué, écrit d'un seul tenant, et un échec se dit.

use super::*;

const SECRET: &str = "S3cret-de-la-serie";

fn played() -> (Bench, Doc) {
    let server = Server::new(|request| {
        let key = request
            .lines()
            .find_map(|line| line.strip_prefix("X-Cle: "));
        match request.starts_with("GET /image ") {
            true => Reply::Raw(
                [
                    b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n",
                    &b"\x89PNG\r\n\x1a\n"[..],
                ]
                .concat(),
            ),
            false => ok(
                "X-Rappel: oui\r\nContent-Type: text/plain\r\n",
                &format!("{}{}", key.unwrap_or_default(), "y".repeat(70_000)),
            ),
        }
    });
    let bench = Bench::new();
    let sent = "  headers:\n    - name: X-Cle\n      value: \"{{cle}}\"\n  body:\n    type: text\n    data: \"corps {{cle}} envoyé\"\n";
    let files = [
        ("a.yml", &*step(1, "POST", &server.at("/a?c={{cle}}"), sent)),
        ("b.yml", &step(2, "GET", &server.at("/image"), "")),
        (ENVIRONMENT, &local("  - name: cle\n    secret: true\n")),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, ENVIRONMENT);
    bench.fill(&bench.doc(&collection, "a.yml"), ENVIRONMENT, "cle", SECRET);
    let doc = bench.doc(&collection, "");
    let wide = SeriesOrder {
        iterations: 2,
        lanes: 2,
        ..order(&bench, &doc)
    };
    let summary = start(&bench, &doc, Some(ENVIRONMENT), id(), wide).unwrap();
    assert!(summary.success);
    (bench, doc)
}

#[test]
fn the_report_carries_headers_and_bodies_only_on_request_and_masked() {
    let (bench, doc) = played();
    for format in [ReportFormat::Html, ReportFormat::Json, ReportFormat::Junit] {
        for details in [false, true] {
            let text = saved(&bench, &doc, format, details);
            assert!(!text.contains(SECRET), "{format:?}");
            assert_eq!(
                text.to_lowercase().contains("x-rappel"),
                details,
                "{format:?}"
            );
            assert_eq!(text.contains("corps ••• envoyé"), details, "{format:?}");
        }
    }
    let names = bench.desk.names.lock().unwrap().clone();
    let params = [("name", "Essai".to_owned())].into();
    let name = bench.shell.say_with("ui.series.report_name", &params);
    let wanted = ["html", "json", "xml"].map(|extension| format!("{name}.{extension}"));
    assert_eq!([&names[0], &names[2], &names[4]], wanted.each_ref());
    let report: Value =
        serde_json::from_str(&saved(&bench, &doc, ReportFormat::Json, true)).unwrap();
    for (rank, entry) in report["entries"].as_array().unwrap().iter().enumerate() {
        assert_eq!(entry["iteration"], rank / 2);
        let details = &entry["details"];
        match rank % 2 {
            0 => {
                let body = details["body"].as_str().unwrap();
                assert!(
                    body.starts_with("•••yyy")
                        && body.len() <= 64 << 10
                        && details["isCut"] == true
                );
                assert!(entry["address"].as_str().unwrap().ends_with("/a?c=•••"));
            }
            // Une image n'est pas du texte : le rapport le dit, sans ses octets.
            _ => assert!(
                details["body"].is_null() && details["isCut"] == false,
                "{details}"
            ),
        }
    }
}

/// Renoncé, rien ne s'écrit ; refusé par le disque, cela se dit, et le fichier qui existait est intact.
#[test]
fn a_report_that_cannot_be_written_is_told() {
    let (bench, doc) = played();
    let save = || {
        bench
            .shell
            .series_report(doc.id.clone(), ReportFormat::Html, false)
    };
    assert!(!save().unwrap());
    let missing = bench.path("absent/rapport.html");
    bench.desk.saves.lock().unwrap().push_back(missing);
    assert_eq!(save().unwrap_err().code, "ui.series.report_unsaved");
    let held = bench.path("dossier");
    fs::create_dir(&held).unwrap();
    bench.desk.saves.lock().unwrap().push_back(held.clone());
    assert_eq!(save().unwrap_err().code, "ui.series.report_unsaved");
    assert!(held.is_dir());
    let left = fs::read_dir(&bench.dir.0)
        .unwrap()
        .map(|one| one.unwrap().file_name());
    assert!(
        left.into_iter()
            .all(|name| !name.to_string_lossy().contains(".tmp"))
    );
}

/// Un fichier envoyé, seul ou en partie : le rapport dit son nom, jamais où ce poste le range.
#[test]
fn a_file_that_was_sent_is_named_without_its_folder() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let alone = "  body:\n    type: file\n    data:\n      - filePath: pieces/plan.bin\n        selected: true\n";
    let parts = "  body:\n    type: multipart-form\n    data:\n      - name: titre\n        type: text\n        value: bilan\n      - name: piece\n        type: file\n        value: [pieces/plan.bin]\n";
    let files = [
        ("a.yml", &*step(1, "POST", &server.at("/a"), alone)),
        ("b.yml", &step(2, "POST", &server.at("/b"), parts)),
        ("pieces/plan.bin", "octets"),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    let summary = run(&bench, &doc, order(&bench, &doc));
    assert!(summary.success, "{:#?}", entries(&bench));
    let text = saved(&bench, &doc, ReportFormat::Json, true);
    let report: Value = serde_json::from_str(&text).unwrap();
    let sent = |rank: usize| report["entries"][rank]["details"]["sentBody"].clone();
    assert_eq!(sent(0), "@plan.bin");
    assert_eq!(sent(1), "titre=bilan\npiece=@plan.bin");
    assert!(!text.contains(&*bench.dir.0.to_string_lossy()), "{text}");
}

/// Le bilan est celui que l'utilisateur regardait, même si la série repart ou que l'onglet se ferme pendant que le dialogue attend.
#[test]
fn the_report_is_ready_before_the_dialog() {
    let (bench, doc) = played();
    let (shell, id) = (Arc::clone(&bench.shell), doc.id.clone());
    meanwhile(&bench, move || shell.doc_close(id).unwrap());
    let text = saved(&bench, &doc, ReportFormat::Json, true);
    let report: Value = serde_json::from_str(&text).unwrap();
    assert!(report["entries"][0]["details"]["body"].is_string());
}
