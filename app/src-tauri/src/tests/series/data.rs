//! Le fichier de données : ce qui a été lu au moment du choix est ce qui joue, et l'aperçu disait la même chose.

use super::*;

pub(super) fn pick(
    bench: &Bench,
    doc: &Doc,
    name: &str,
    text: &str,
) -> Result<Option<SeriesData>, Failure> {
    let file = bench.path(name);
    fs::write(&file, text).unwrap();
    *bench.desk.files.lock().unwrap() = vec![file];
    bench.shell.series_data_pick(doc.id.clone())
}

fn opened(server: &Server) -> (Bench, Doc) {
    let bench = Bench::new();
    let secret = "opencollection: 1.0.0\ninfo:\n  name: Essai\nrequest:\n  variables:\n    - name: cache\n      secret: true\n";
    let file = step(1, "GET", &server.at("/{{ville}}"), "");
    let collection = bench.open_with(&[("opencollection.yml", secret), ("r.yml", &file)]);
    let doc = bench.doc(&collection, "");
    (bench, doc)
}

#[test]
fn what_was_read_plays_even_if_the_file_changes() {
    let server = Server::new(|_| ok("", "ok"));
    let (bench, doc) = opened(&server);
    let text = "ville;motDePasse;cache;note\n".to_owned()
        + &["Lyon", "Metz", "Pau", "Sète", "Brest", "Nice"]
            .map(|ville| format!("{ville};p-{ville};c-{ville};n\n"))
            .concat();
    let data = pick(&bench, &doc, "villes.csv", &text).unwrap().unwrap();
    assert_eq!((&*data.name, data.rows), ("villes.csv", 6));
    assert_eq!(data.columns, ["ville", "motDePasse", "cache", "note"]);
    assert_eq!(data.sample.len(), 5);
    // Un mot de passe, par son nom ou parce que la collection le déclare secret, ne va pas à l'écran.
    assert_eq!(data.sample[0], ["Lyon", "•••", "•••", "n"]);

    fs::write(bench.path("villes.csv"), "ville\nParis\n").unwrap();
    let order = SeriesOrder {
        data: true,
        ..order(&bench, &doc)
    };
    let summary = run(&bench, &doc, order.clone());
    assert_eq!(summary.passed, 6);
    assert!(server.next().starts_with("GET /Lyon "));
    (0..5).for_each(|_| assert!(!server.next().contains("Paris")));

    // Un fichier refusé laisse le précédent, comme à l'écran ; y renoncer aussi.
    let broken = pick(&bench, &doc, "villes.csv", "a;b\n1\n").unwrap_err();
    assert_eq!(broken.code, "series.data_columns");
    assert!(
        bench
            .shell
            .series_data_pick(doc.id.clone())
            .unwrap()
            .is_none()
    );
    assert_eq!(run(&bench, &doc, order.clone()).passed, 6);

    bench.shell.series_data_forget(doc.id.clone()).unwrap();
    assert_eq!(
        start(&bench, &doc, None, id(), order).unwrap_err().code,
        "ui.internal"
    );
}

/// JSON : types gardés, et une colonne que toutes les lignes n'ont pas.
#[test]
fn a_json_file_shows_every_column() {
    let server = Server::new(|_| ok("", "ok"));
    let (bench, doc) = opened(&server);
    let data = pick(
        &bench,
        &doc,
        "d.json",
        r#"[{"ville":"Lyon"},{"ville":"Metz","age":4,"plus":{"a":[1]}}]"#,
    );
    let data = data.unwrap().unwrap();
    assert_eq!(data.columns, ["ville", "age", "plus"]);
    assert_eq!(
        data.sample,
        [["Lyon", "", ""], ["Metz", "4", r#"{"a":[1]}"#]]
    );
}
