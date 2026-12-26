//! Générateurs de valeurs pour les tests par propriétés.

use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Map, Number, Value};

/// Textes qui ressemblent à autre chose, ou que YAML traite à part.
const TRICKY: &[&str] = &[
    "",
    " ",
    "  ",
    "\n",
    "\n\n",
    "a\n",
    "a\n\n",
    "\na",
    " a",
    "a ",
    "\ta",
    "a\t",
    "a\n b\nc",
    "  a\nb",
    "a\n  \nb",
    "a\n  ",
    "a \nb",
    "a\r\nb",
    "a\rb",
    "true",
    "True",
    "yes",
    "no",
    "null",
    "~",
    "NULL",
    "0",
    "-0",
    "42",
    "+1",
    "017",
    "0x1F",
    "0o7",
    "1.0",
    ".5",
    "5.",
    "1e3",
    ".nan",
    "-.inf",
    "1e999",
    "1_000",
    "2026-01-01",
    "12:30",
    "-",
    "- a",
    "-a",
    "?",
    "? a",
    ":",
    ": a",
    ":a",
    "a:",
    "a: b",
    "a:b",
    "#",
    "# a",
    "a #b",
    "a#b",
    "\t#b",
    "*a",
    "&a",
    "!a",
    "!!str a",
    "%a",
    "@a",
    "`a",
    "|",
    "|-",
    ">",
    ">a",
    "{{hote}}",
    "{{hote}}/a?b=c",
    "{a}",
    "[a]",
    "a, b",
    "a]",
    "a}",
    "'",
    "''",
    "\"",
    "'a'",
    "\"a\"",
    "it's",
    "say \"hi\"",
    "\\",
    "\\n",
    "---",
    "--- a",
    "...",
    "... a",
    "<<",
    "=",
    "\u{feff}",
    "\u{feff}a",
    "a\u{85}b",
    "\u{2028}",
    "a\u{2029}b",
    "\u{a0}",
    "é",
    "日本語",
    "🦀",
    "\0",
    "\u{7}",
    "\u{1b}[0m",
    "\u{7f}",
    "\u{9f}",
    "\u{fffe}",
    "{\n  \"a\": 1\n}",
    "{\n\t\"a\": 1\n}\n",
    "if (a) {\n\n    b();\n}\n\n\n",
    "# titre\n\n- a\n- b\n",
];

fn text() -> impl Strategy<Value = String> {
    let line = prop_oneof![3 => "[a-zé ]{0,12}", 2 => r"[ \ta-c#:\-'\x22{}\[\],&*!|>%@`?\\]{0,8}", 1 => select(TRICKY).prop_map(str::to_owned)];
    prop_oneof![
        4 => select(TRICKY).prop_map(str::to_owned),
        3 => "[a-zA-Z][a-zA-Z0-9 _./:-]{0,20}",
        3 => prop::collection::vec(line, 1..6).prop_map(|l| l.join("\n")),
        1 => prop::collection::vec(any::<char>(), 0..12).prop_map(String::from_iter),
        1 => r"[\x00-\x20\x7f-\xa0\u{2028}\u{feff}a\n]{0,6}",
    ]
}

/// Les clés de plus de 1 024 caractères n'existent pas en YAML sans `? ` : hors sujet pour le format.
fn key() -> impl Strategy<Value = String> {
    prop_oneof![4 => "[a-z]{1,8}", 1 => select(&["name", "type", "value", "disabled", "info", "http", "docs"][..]).prop_map(str::to_owned), 2 => text()]
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        1 => Just(Value::Null),
        1 => any::<bool>().prop_map(Value::Bool),
        1 => any::<i64>().prop_map(|n| Value::Number(n.into())),
        1 => any::<u64>().prop_map(|n| Value::Number(n.into())),
        1 => any::<f64>().prop_map(|n| Number::from_f64(n).map_or(Value::Null, Value::Number)),
        6 => text().prop_map(Value::String),
    ]
}

pub(super) fn value() -> impl Strategy<Value = Value> {
    leaf().prop_recursive(5, 40, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::vec((key(), inner), 0..5)
                .prop_map(|pairs| Value::Object(Map::from_iter(pairs))),
        ]
    })
}

/// Racine en objet, comme tout fichier OpenCollection.
pub(super) fn object() -> impl Strategy<Value = Value> {
    prop::collection::vec((key(), value()), 1..5)
        .prop_map(|pairs| Value::Object(Map::from_iter(pairs)))
}
