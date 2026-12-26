//! Listes relevées dans Bruno 4.4.0, sous Linux, le 23 décembre 2026.

use super::*;

/// Noms délicats : majuscules, accents, chiffres, ponctuation, ligature.
const NAMES: [&str; 24] = [
    "10", "2", "1", "B", "a", "A", "é", "e", "E", "É", "f", "z", "a b", "a-b", "a_b", "ab", "_x",
    "(p)", "à", "œ", "Z", "ça", "cb", "ca",
];

fn names(bench: &Bench) -> Vec<String> {
    let tree = bench.open().tree().unwrap();
    tree.items.into_iter().map(|node| node.name).collect()
}

fn info(name: &str, kind: &str, seq: Option<&str>) -> String {
    let seq = seq.map(|seq| format!("  seq: {seq}\n")).unwrap_or_default();
    format!("info:\n  name: '{name}'\n  type: {kind}\n{seq}")
}

/// Fichiers créés à l'envers : l'ordre de création ne doit pas compter.
fn requests(files: &[(&str, Option<&str>)]) -> Bench {
    let bench = Bench::new();
    for (name, seq) in files.iter().rev() {
        bench.write(&format!("{name}.yml"), info(name, "http", *seq));
    }
    bench
}

fn folders(files: &[(&str, Option<&str>)]) -> Bench {
    let bench = Bench::new();
    for (rank, (name, seq)) in files.iter().enumerate() {
        bench.write(
            &format!("d{}/folder.yml", files.len() - rank),
            info(name, "folder", *seq),
        );
    }
    bench
}

#[cfg(unix)]
#[test]
fn requests_of_equal_rank_follow_the_bytes_of_their_file_name() {
    let bruno = [
        "(p)", "1", "10", "2", "A", "B", "E", "Z", "_x", "a b", "a-b", "a", "a_b", "ab", "ca",
        "cb", "e", "f", "z", "É", "à", "ça", "é", "œ",
    ];
    assert_eq!(
        names(&requests(&NAMES.map(|name| (name, Some("7"))))),
        bruno
    );
    assert_eq!(names(&requests(&NAMES.map(|name| (name, None)))), bruno);
}

/// Le nom affiché ne départage pas deux requêtes.
#[test]
fn requests_of_equal_rank_ignore_their_shown_name() {
    let bench = Bench::new();
    for (file, name) in [("a", "z"), ("b", "y"), ("c", "x")] {
        bench.write(&format!("{file}.yml"), info(name, "http", Some("7")));
    }
    assert_eq!(names(&bench), ["z", "y", "x"]);
}

#[test]
fn requests_are_sorted_by_seq_and_a_missing_one_counts_as_1() {
    let bruno = [
        ("n5", Some("-5")),
        ("d05", Some("0.5")),
        ("absent", None),
        ("faux", Some("false")),
        ("n0", Some("0")),
        ("nulle", Some("null")),
        ("un", Some("1")),
        ("vide", Some("\"\"")),
        ("vrai", Some("true")),
        ("deci", Some("1.5")),
        ("deux", Some("2")),
        ("t2", Some("\"2\"")),
        ("t3", Some("\"3\"")),
        ("hexa", Some("0x4")),
        ("exp", Some("5e0")),
        ("zz", Some("6")),
        ("mille", Some("1000")),
        ("gros", Some("99999999999")),
    ];
    assert_eq!(names(&requests(&bruno)), bruno.map(|(name, _)| name));
}

/// Entre guillemets, un nombre se lit comme `Number` en JavaScript, zéro compris.
#[test]
fn a_quoted_seq_of_a_request_is_read_as_bruno_does() {
    let bruno = [
        ("dm11", Some("-1.1")),
        ("tm1", Some("\"-1\"")),
        ("dm09", Some("-0.9")),
        ("blanc", Some("\"  \"")),
        ("t0", Some("\"0\"")),
        ("u0", Some("\"-0\"")),
        ("d05", Some("0.5")),
        ("n0", Some("0")),
        ("un", Some("1")),
        ("vide", Some("\"\"")),
        ("d15", Some("1.5")),
        ("d29", Some("2.9")),
        ("tb11", Some("\"0b11\"")),
        ("d31", Some("3.1")),
        ("d39", Some("3.9")),
        ("tx4", Some("\"0x4\"")),
        ("ux4", Some("\"0X4\"")),
        ("d41", Some("4.1")),
        ("tp5", Some("\"+5\"")),
        ("d69", Some("6.9")),
        ("to7", Some("\"0o7\"")),
        ("d71", Some("7.1")),
        ("tpt", Some("\"8.\"")),
        ("d81", Some("8.1")),
        ("tesp", Some("\" 9 \"")),
        ("d99", Some("9.9")),
        ("te3", Some("\"1e1\"")),
        ("d101", Some("10.1")),
    ];
    assert_eq!(names(&requests(&bruno)), bruno.map(|(name, _)| name));
}

/// Bruno, lui, donne ici 3, abc, 1, 2, 4, 5 : une comparaison impossible dérange toute la liste.
#[test]
fn an_unreadable_seq_does_not_disturb_the_others() {
    let files = [
        ("c", Some("1")),
        ("z", Some("abc")),
        ("d", Some("2")),
        ("a", Some("3")),
        ("f", Some("4")),
    ];
    let bench = requests(&files);
    bench.write("y.yml", "info: [\n");
    assert_eq!(names(&bench), ["c", "y", "z", "d", "a", "f"]);
}

#[test]
fn folders_of_equal_rank_are_alphabetical() {
    let bruno = [
        "_x", "(p)", "1", "10", "2", "a", "A", "à", "a b", "a_b", "a-b", "ab", "B", "ca", "ça",
        "cb", "e", "E", "é", "É", "f", "œ", "z", "Z",
    ];
    assert_eq!(
        names(&folders(&NAMES.map(|name| (name, Some("1000"))))),
        bruno
    );
    assert_eq!(names(&folders(&NAMES.map(|name| (name, None)))), bruno);
}

/// Le `seq` d'un dossier est un rang, pas une clé de tri.
#[test]
fn a_folder_takes_its_rank_among_those_that_have_none() {
    let mixed = [
        ("A", None),
        ("C", None),
        ("E", None),
        ("G", None),
        ("un", Some("1")),
        ("trois", Some("3")),
        ("trois bis", Some("3")),
        ("deux", Some("2")),
        ("dix", Some("10")),
        ("mille", Some("1000")),
    ];
    let bruno = [
        "un",
        "deux",
        "trois",
        "trois bis",
        "A",
        "C",
        "E",
        "G",
        "dix",
        "mille",
    ];
    assert_eq!(names(&folders(&mixed)), bruno);
}

#[test]
fn only_a_positive_integer_ranks_a_folder() {
    let files = [
        ("n5", Some("-5")),
        ("n0", Some("0")),
        ("absent", None),
        ("un", Some("1")),
        ("deci", Some("1.5")),
        ("deux", Some("2")),
        ("t3", Some("\"3\"")),
        ("abc", Some("abc")),
        ("nul", Some("null")),
        ("quatre", Some("4")),
        ("exp", Some("5e0")),
    ];
    let bruno = [
        "un", "deux", "abc", "quatre", "exp", "absent", "deci", "n0", "n5", "nul", "t3",
    ];
    assert_eq!(names(&folders(&files)), bruno);
}

#[test]
fn folders_then_applications_then_requests_then_scripts() {
    let bench = requests(&[("r1", Some("1")), ("r2", Some("2"))]);
    bench.write("a-script.yml", "type: script\nscript: x()\n");
    bench.write("z9.yml", info("app 9", "app", Some("9")));
    bench.write("z8.yml", info("app 1", "app", Some("1")));
    bench.write("zz/r.yml", info("r", "http", Some("1")));
    assert_eq!(
        names(&bench),
        ["zz", "app 1", "app 9", "r1", "r2", "a-script"]
    );
}

#[test]
fn environments_are_alphabetical() {
    let bench = Bench::new();
    for name in ["é", "f", "10", "b", "2", "A"] {
        bench.write(&format!("environments/{name}.yml"), "variables: []\n");
    }
    let tree = bench.open().tree().unwrap();
    let names: Vec<_> = tree
        .environments
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(names, ["10", "2", "A", "b", "é", "f"]);
}
