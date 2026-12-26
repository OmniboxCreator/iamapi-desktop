//! Ce qui est refusé, à quelle place, et sans épuiser ni la mémoire ni la pile.

use super::*;
use crate::i18n::{Lang, message};
use std::error::Error as _;
use std::time::{Duration, Instant};

/// Code, puis ligne et colonne.
fn placed(error: &Error) -> (Code, [&str; 2]) {
    let param = |name| error.params.get(name).map_or("", String::as_str);
    (error.code, [param("line"), param("column")])
}

#[test]
fn reports_line_and_column() {
    // Colonne en caractères, comme les éditeurs et le paquet npm `yaml`.
    let cases = [
        ("a: 1\nb: [1, 2\nc: 3\n", Code::YamlSyntax, ["3", "1"]),
        ("é: \"ouvert\nb: 1\n", Code::YamlSyntax, ["2", "1"]),
        ("a:\n  b: 1\n c: 2\n", Code::YamlSyntax, ["3", "2"]),
        // Échappement inconnu : granit donne le début du texte, npm l'échappement lui-même.
        ("clé: \"é\\q\"\n", Code::YamlSyntax, ["1", "6"]),
        ("a: 1\r\nb: }\r\n", Code::YamlSyntax, ["2", "4"]),
        ("a: b: c\n", Code::YamlSyntax, ["1", "5"]),
        ("a: 1\n\u{feff}b: }\n", Code::YamlSyntax, ["2", "5"]),
        ("a: *rien\n", Code::YamlSyntax, ["1", "4"]),
        ("a: 1\nclé: 1\nclé: 2\n", Code::YamlDuplicateKey, ["3", "1"]),
        ("a: 1\n---\nb: 2\n", Code::YamlUnsupported, ["2", "1"]),
        ("a: 1\nb: !!binary x\n", Code::YamlUnsupported, ["2", "4"]),
        ("é: !perso {a: 1}\n", Code::YamlUnsupported, ["1", "4"]),
        ("? [a]\n: 1\n", Code::YamlUnsupported, ["1", "3"]),
        (
            "%YAML 1.1\n---\na: yes\n",
            Code::YamlUnsupported,
            ["2", "1"],
        ),
        ("a: 1\né: x\ry\n", Code::YamlUnsupported, ["2", "5"]),
        ("# a\n\u{feff}b: 2\n", Code::YamlUnsupported, ["2", "1"]),
        ("\u{feff}\u{feff}b: 2\n", Code::YamlUnsupported, ["1", "1"]),
        ("a: &a [*a]\n", Code::YamlUnsupported, ["1", "8"]),
        ("a: &b\u{feff}c\n", Code::YamlUnsupported, ["1", "6"]),
        ("a: &b\u{feff} [c]\n", Code::YamlUnsupported, ["1", "6"]),
    ];
    for (text, code, place) in cases {
        let error = parse(text).unwrap_err();
        assert_eq!(placed(&error), (code, place), "{text:?}");
        assert!(error.source().is_some(), "cause absente : {text:?}");
        let refused = patch(text, &json!({ "a": 1 })).unwrap_err();
        assert_eq!(placed(&refused), (code, place), "patch {text:?}");
    }
}

#[test]
fn keeps_the_file_content_out_of_the_message() {
    for text in [
        "mot_de_passe: \"s3cret\\q\"\n",
        "a: !s3cret x\n",
        "s3cret: 1\ns3cret: 2\n",
        "a: *s3cret\n",
    ] {
        let error = parse(text).unwrap_err();
        let shown = [
            error.to_string(),
            format!("{error:?}"),
            serde_json::to_string(&error).unwrap(),
            message(Lang::Fr, &error),
            message(Lang::En, &error),
        ];
        assert!(!shown.concat().contains("s3cret"), "{shown:?}");
    }
}

/// Moitié de la pile d'un fil de travail. Mesuré à 128 niveaux sous Windows, sans rien d'autre sur la pile :
/// moins de 640 Kio sans optimisation, moins de 384 Kio avec.
fn on_a_small_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::Builder::new().stack_size(1 << 20);
    thread.spawn(work).unwrap().join().unwrap()
}

fn refuses(text: String, expected: Code) {
    let errors = on_a_small_stack(move || {
        let wanted = json!({ "a": 1 });
        [
            parse(&text).unwrap_err(),
            patch(&text, &wanted).unwrap_err(),
        ]
    });
    assert_eq!(errors.map(|e| e.code), [expected, expected]);
}

#[test]
fn refuses_an_alias_bomb() {
    let level = |i| {
        let aliases = vec![format!("*a{}", i - 1); 9].join(", ");
        format!("a{i}: &a{i} [{aliases}]\n")
    };
    let text = format!("a0: &a0 [lol]\n{}", (1..12).map(level).collect::<String>());
    refuses(text, Code::YamlUnsupported);
}

#[test]
fn refuses_a_million_aliases() {
    let text = format!("a: &a x\nb: [{}]\n", "*a,".repeat(1_000_000));
    refuses(text, Code::YamlUnsupported);
}

#[test]
fn refuses_copies_of_a_large_text() {
    let (large, aliases) = ("x".repeat(1 << 20), "*a,".repeat(20));
    refuses(
        format!("a: &a {large}\nb: [{aliases}]\n"),
        Code::YamlUnsupported,
    );
}

#[test]
fn refuses_nested_anchors() {
    let level = |i: usize| format!("{}- &b{i}\n", " ".repeat(2 * i));
    refuses((0..200).map(level).collect(), Code::YamlTooDeep);
}

/// Chaque ancre garde une copie de sa valeur, donc du même texte à chaque niveau.
#[test]
fn refuses_a_large_text_under_nested_anchors() {
    let level = |i: usize| format!("{}- &b{i}\n", " ".repeat(2 * i));
    let levels: String = (0..40).map(level).collect();
    let text = format!("{levels}{}- {}\n", " ".repeat(80), "x".repeat(1 << 20));
    refuses(text, Code::YamlUnsupported);
}

#[test]
fn refuses_deep_flow() {
    refuses("[".repeat(1 << 20), Code::YamlTooDeep);
    refuses("{a: ".repeat(1 << 18), Code::YamlTooDeep);
}

#[test]
fn refuses_deep_blocks() {
    refuses("- ".repeat(1 << 19), Code::YamlTooDeep);
    let level = |i| format!("{}a:\n", " ".repeat(i));
    refuses((0..2_000).map(level).collect(), Code::YamlTooDeep);
}

#[test]
fn accepts_the_maximum_depth_and_no_more() {
    let nested = |depth: usize| (0..depth).fold(json!(1), |value, _| json!([value]));
    on_a_small_stack(move || {
        let text = emit(&nested(MAX_DEPTH)).unwrap();
        assert_eq!(parse(&text).unwrap(), nested(MAX_DEPTH));
        assert!(patch(&text, &nested(MAX_DEPTH - 1)).is_ok());
        let too_deep = nested(MAX_DEPTH + 1);
        assert_eq!(emit(&too_deep).unwrap_err().code, Code::YamlTooDeep);
        let refused = patch("a: 1\n", &too_deep).unwrap_err();
        assert_eq!(refused.code, Code::YamlTooDeep);
    });
}

#[test]
fn refuses_an_endless_quote() {
    refuses(format!("a: \"{}", "x ".repeat(1 << 20)), Code::YamlSyntax);
}

#[test]
fn accepts_the_maximum_size_and_no_more() {
    let text = |size: usize| format!("a: |\n  {}\n", "x".repeat(size - 8));
    assert!(parse(&text(MAX_BYTES)).is_ok());
    refuses(text(MAX_BYTES + 1), Code::YamlTooLarge);

    // Un fichier qui deviendrait trop gros pour être relu n'est pas écrit.
    let wanted = json!({ "a": "x".repeat(MAX_BYTES) });
    let refused = patch("a: 1\n", &wanted).unwrap_err();
    assert_eq!(refused.code, Code::YamlTooLarge);
}

/// 1 Mo de texte suffirait à occuper 160 Mo de mémoire.
#[test]
fn refuses_too_many_values() {
    let error = parse(&format!("[{}]", "a,".repeat(MAX_VALUES))).unwrap_err();
    assert_eq!(error.code, Code::YamlTooLarge);
}

/// 200 000 éléments suivis de 8 Mo sur la même ligne : quelques secondes. Chercher la fin de la ligne à
/// chaque élément en prendrait plusieurs centaines.
#[test]
fn edits_a_long_line_in_linear_time() {
    let mut value = json!({ "a": vec![1; 200_000], "b": "x".repeat(8 << 20) });
    let text = format!("{value}\n");
    value["a"][100_000] = json!(2);
    let start = Instant::now();
    let edited = patch(&text, &value).unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(edited, format!("{value}\n"));
}

#[test]
fn edits_a_large_file() {
    let item =
        |i: usize| json!({ "name": format!("Clé {i}"), "value": "{{v}}", "body": "un\n  deux\n" });
    let mut value = json!({ "items": (0..10_000).map(item).collect::<Value>() });
    let texts = [emit(&value).unwrap(), value.to_string()];
    value["items"][9_000]["value"] = json!("neuf");
    value["items"].as_array_mut().unwrap().remove(500);
    for text in texts {
        assert_eq!(parse(&patch(&text, &value).unwrap()).unwrap(), value);
    }
}

#[test]
fn refuses_to_write_a_key_too_long_for_yaml() {
    assert!(emit(&json!({ "k".repeat(1_000): 1 })).is_ok());
    let refused = emit(&json!({ "k".repeat(2_000): 1 })).unwrap_err();
    assert_eq!(refused.code, Code::YamlNotReproduced);
}
