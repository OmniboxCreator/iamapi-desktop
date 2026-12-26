//! De deux lignes du même nom, seule compte celle que le cœur emploie, et une ligne décochée ne perd jamais sa valeur. Même
//! règle qu'`employedAt`, dans `app/src/lib/variables.ts`.

use super::bench::*;
use crate::api::*;
use crate::secrets::employed_at;
use serde_json::{Value, json};
use std::fs;

const LOCAL: &str = "environments/local.yml";

/// Une collection dont l'environnement `local`, actif, a ces lignes.
fn with_lines(lines: &str) -> (Bench, Collection, Doc) {
    let bench = Bench::new();
    copy(&fixture("minimale"), &bench.path("minimale"));
    let file = bench.path("minimale").join(LOCAL);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("name: local\nvariables:\n{lines}")).unwrap();
    let collection = bench.open(&bench.path("minimale"));
    let chosen = Some(RelPath(LOCAL.to_owned()));
    let selected = bench
        .shell
        .environment_select(collection.id.clone(), chosen);
    selected.unwrap();
    let doc = bench.doc(&collection, "Bonjour.yml");
    (bench, collection, doc)
}

fn save(
    bench: &Bench,
    doc: &Doc,
    (name, value): (&str, &str),
    secret: bool,
    field: Option<&str>,
) -> Result<(), Failure> {
    let to = VariableTarget(Some(RelPath(LOCAL.to_owned())));
    bench.shell.variable_save(
        doc.id.clone(),
        to,
        name.to_owned(),
        value.to_owned(),
        secret,
        field.map(str::to_owned),
    )
}

fn text(bench: &Bench) -> String {
    let text = fs::read_to_string(bench.path("minimale").join(LOCAL)).unwrap();
    text.strip_prefix("name: local\nvariables:\n")
        .unwrap()
        .to_owned()
}

#[test]
fn the_employed_line_is_active_and_the_last_secret_or_else_the_last() {
    let plain = json!({ "name": "a", "value": "1" });
    let secret = json!({ "name": "a", "secret": true });
    let off = |line: &Value| {
        let mut line = line.clone();
        line["disabled"] = true.into();
        line
    };
    let other = json!({ "name": "b", "value": "2" });
    let cases: [(&[&Value], Option<usize>); 8] = [
        (&[&plain, &other], Some(0)),
        (&[&plain, &plain], Some(1)),
        (&[&secret, &plain], Some(0)),
        (&[&secret, &secret, &plain], Some(1)),
        (&[&plain, &off(&plain)], Some(0)),
        (&[&plain, &off(&secret)], Some(0)),
        (&[&off(&plain), &off(&secret)], None),
        (&[&other], None),
    ];
    for (lines, expected) in cases {
        let lines: Vec<_> = lines.iter().map(|line| (*line).clone()).collect();
        assert_eq!(employed_at(&lines, "a"), expected, "{lines:?}");
    }
}

/// La première ligne, décochée, garde l'identifiant d'un autre client. C'est elle qui était écrasée.
#[test]
fn a_disabled_line_keeps_its_value_and_the_active_one_changes() {
    let off = "  - name: id\n    value: autre-client\n    disabled: true\n";
    let (bench, _, doc) = with_lines(&format!("{off}  - name: id\n    value: \"1\"\n"));
    save(&bench, &doc, ("id", "2"), false, None).unwrap();
    assert_eq!(
        text(&bench),
        format!("{off}  - name: id\n    value: \"2\"\n")
    );
}

#[test]
fn without_an_active_line_one_is_added() {
    let off = "  - name: id\n    value: autre-client\n    disabled: true\n";
    let (bench, _, doc) = with_lines(off);
    save(&bench, &doc, ("id", "2"), false, None).unwrap();
    assert_eq!(
        text(&bench),
        format!("{off}  - name: id\n    value: \"2\"\n")
    );
}

/// La valeur décochée est secrète, sa voisine publique : elle reste publique, et le coffre garde ce qu'il a.
#[test]
fn a_disabled_secret_does_not_make_its_neighbour_secret() {
    let lines =
        "  - secret: true\n    name: cle\n    disabled: true\n  - name: cle\n    value: a\n";
    let (bench, _, doc) = with_lines(lines);
    save(&bench, &doc, ("cle", "b"), false, None).unwrap();
    assert_eq!(text(&bench), lines.replace("value: a", "value: b"));
    assert!(!bench.data().join("coffre.bin").exists());
}

/// Deux lignes actives : la secrète l'emporte, où qu'elle soit, et la valeur va au coffre sans toucher au fichier.
#[test]
fn an_active_secret_wins_over_its_plain_neighbour() {
    let lines = "  - secret: true\n    name: cle\n  - name: cle\n    value: a\n";
    let (bench, collection, doc) = with_lines(lines);
    save(&bench, &doc, ("cle", "sentinelle-c"), false, None).unwrap();
    assert_eq!(text(&bench), lines);
    let kept = bench.secret(&collection, "environment/local", "cle");
    assert_eq!(kept.as_deref(), Some("sentinelle-c"));
}

/// Le coffre n'a qu'une valeur par nom : celle d'une ligne décochée serait écrasée par un secret rangé sous le même.
#[test]
fn the_name_of_a_disabled_secret_is_not_free() {
    let lines = "  - secret: true\n    name: cle\n";
    let (bench, collection, doc) = with_lines(lines);
    save(&bench, &doc, ("cle", "sentinelle-ancienne"), true, None).unwrap();
    let file = bench.path("minimale").join(LOCAL);
    let off = format!("{lines}    disabled: true\n");
    fs::write(&file, format!("name: local\nvariables:\n{off}")).unwrap();
    for field in [None, Some("/http/auth/token")] {
        let refused = save(&bench, &doc, ("cle", "sentinelle-neuve"), true, field);
        assert_eq!(refused.unwrap_err().code, "ui.name_taken");
    }
    assert_eq!(text(&bench), off);
    let kept = bench.secret(&collection, "environment/local", "cle");
    assert_eq!(kept.as_deref(), Some("sentinelle-ancienne"));

    // Dans son propre document, « Remplacer » vise cette ligne-là ; un champ, lui, cherche un nom libre.
    let own = bench.doc(&collection, LOCAL);
    let save_own = |field: Option<&str>| {
        let (name, value) = ("cle".to_owned(), "sentinelle-remplacee".to_owned());
        let field = field.map(str::to_owned);
        let to = VariableTarget(None);
        (bench.shell).variable_save(own.id.clone(), to, name, value, true, field)
    };
    let refused = save_own(Some("/variables/0/value")).unwrap_err();
    assert_eq!(refused.code, "ui.name_taken");
    save_own(None).unwrap();
    let kept = bench.secret(&collection, "environment/local", "cle");
    assert_eq!(kept.as_deref(), Some("sentinelle-remplacee"));
}
