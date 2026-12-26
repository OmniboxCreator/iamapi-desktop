//! Toutes les modifications de `ops`, une par une, sur nos exemples et sur de vrais fichiers de Bruno.

use super::*;
use std::path::Path;

/// Les 60 fichiers du dépôt Bruno, téléchargés par `scripts/corpus`. Absents, le critère de la phase 1 ne serait pas
/// mesuré : c'est un échec.
pub(crate) fn corpus() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus-bruno");
    let entries = std::fs::read_dir(dir)
        .expect("corpus Bruno absent, le télécharger : scripts/w . scripts/corpus");
    let mut files: Vec<_> = entries
        .map(|entry| entry.unwrap())
        .map(|e| {
            (
                e.file_name().into_string().unwrap(),
                std::fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    assert_eq!(
        files.len(),
        60,
        "corpus incomplet : relancer scripts/corpus"
    );
    files
}

#[derive(Debug, Default)]
struct Counts {
    edits: usize,
    /// Modifications d'une seule ligne : valeur simple, ou une ligne d'un corps.
    one_line: usize,
    /// Retours exacts à partir du seul texte modifié.
    undone: usize,
}

fn changed_lines(before: &str, after: &str) -> usize {
    let [before, after] = [before, after].map(|text| text.split('\n').collect::<Vec<_>>());
    assert_eq!(before.len(), after.len(), "nombre de lignes");
    before.iter().zip(&after).filter(|(a, b)| a != b).count()
}

/// Applique chaque modification, puis son inverse. `is_strict` : une valeur ne change que sa ligne.
fn sweep(name: &str, files: &[(String, String)], is_strict: bool) -> Counts {
    let (output, mut counts) = (Output::open(name), Counts::default());
    for (file, text) in files {
        let value = parse(text).unwrap_or_else(|e| panic!("{file} : {e}"));
        let emitted = emit(&value).unwrap();
        assert_eq!(&patch(text, &value).unwrap(), text, "{file}");
        output.write(|| json!({ "file": file, "op": "lecture", "before": text, "wanted": value, "emitted": emitted }));
        for op in ops::all(&value) {
            let wanted = op.apply(&value);
            let context = || format!("{file} {} {:?}", op.name, op.path);
            let after = patch(text, &wanted).unwrap_or_else(|e| panic!("{} : {e}", context()));
            let back =
                patch(&after, &value).unwrap_or_else(|e| panic!("retour, {} : {e}", context()));
            counts.edits += 1;
            counts.undone += usize::from(&back == text);
            if is_strict && op.is_one_line() {
                counts.one_line += 1;
                assert_eq!(changed_lines(text, &after), 1, "{}\n{after}", context());
            }
            output.write(|| {
                json!({
                    "file": file, "op": op.name, "path": op.path, "act": op.describe(),
                    "before": text, "wanted": wanted, "after": after, "back": back,
                })
            });
        }
    }
    counts
}

/// Mêmes fichiers, remis dans la présentation de Bruno.
fn written_by_bruno(files: &[(String, String)]) -> Vec<(String, String)> {
    let emitted = |text: &str| emit(&parse(text).unwrap()).unwrap();
    files
        .iter()
        .map(|(name, text)| (name.clone(), emitted(text)))
        .collect()
}

#[test]
fn applies_every_edit_to_the_examples() {
    let files = cases::all();
    let counts = sweep("exemples", &files, false);
    assert!(counts.edits > 1_000, "exemples trop pauvres : {counts:?}");
    let counts = sweep("exemples-presentes", &written_by_bruno(&files), false);
    assert_eq!(counts.undone, counts.edits, "retour exact");
}

/// Critère de la phase 1. La sortie est montrée même en cas de succès : voir `.config/nextest.toml`.
#[test]
fn changes_one_line_of_the_bruno_corpus() {
    let files = corpus();
    println!(
        "corpus Bruno, {} fichiers : {:?}",
        files.len(),
        sweep("corpus", &files, true)
    );
    let counts = sweep("corpus-presente", &written_by_bruno(&files), true);
    assert_eq!(counts.undone, counts.edits, "retour exact");
    println!("les mêmes, présentés par Bruno : {counts:?}");
}
