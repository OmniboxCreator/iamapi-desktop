//! Corps, scripts et documentations : retoucher une ligne n'en change qu'une dans le fichier.

use super::*;

/// Script tel que Bruno l'écrit, suivi de la fin de son texte.
fn script(end: &str) -> String {
    format!(
        "runtime:\n  scripts:\n    - type: tests\n      code: |-\n        test(\"ok\", () => {{\n          expect(res.status).to.equal(200);\n        }});{end}"
    )
}

fn code(value: &mut Value) -> &mut Value {
    &mut value["runtime"]["scripts"][0]["code"]
}

fn replace(value: &mut Value, from: &str, to: &str) {
    let text = value.as_str().unwrap();
    assert!(text.contains(from), "{from:?} absent de {text:?}");
    *value = json!(text.replacen(from, to, 1));
}

#[test]
fn keeps_a_block_that_ends_with_a_blank() {
    for end in [" \n", "\t\n", "  "] {
        let text = script(end);
        check(&text, |v| replace(code(v), "200", "201"), "200", "201");
    }
    let typed = |v: &mut Value| replace(code(v), "});", "}); ");
    check(&script("\n"), typed, "});", "}); ");
}

/// Entrée puis retrait automatique puis Entrée : Bruno garde un bloc, mais `|+`.
#[test]
fn keeps_a_block_that_ends_with_a_blank_line() {
    let text = script("\n          \n").replace("|-", "|+");
    check(&text, |v| replace(code(v), "200", "201"), "200", "201");
    assert_eq!(
        emit(&json!({ "a": "x\n  \n", "b": "y\n\t\n" })).unwrap(),
        "a: |+\n  x\n    \nb: |+\n  y\n  \t\n"
    );
}

/// Ce que npm `yaml` 2.9.1 écrit pour un script qui finit par une ligne de blancs.
const SPREAD: &str = "\
info:
  name: a
code: \"test(\\\"ok\\\", () => {

  \\  expect(res.status).to.equal(200);


  \\  a('\\\\d');

  });

  \\  \"
docs: x
";

#[test]
fn retouches_one_line_of_a_quoted_text_written_by_bruno() {
    let value = parse(SPREAD).unwrap();
    assert_eq!(
        value["code"],
        "test(\"ok\", () => {\n  expect(res.status).to.equal(200);\n\n  a('\\d');\n});\n  "
    );
    assert_eq!(emit(&value).unwrap(), SPREAD.replace("docs", "\ndocs"));
    check(
        SPREAD,
        |v| replace(&mut v["code"], "200", "201"),
        "200",
        "201",
    );
    check(
        SPREAD,
        |v| replace(&mut v["code"], "a(", "// \"b\"\n  a("),
        "  \\  a(",
        "  \\  // \\\"b\\\"\n\n  \\  a(",
    );
    // Sur la ligne vide.
    check(
        SPREAD,
        |v| replace(&mut v["code"], "\n\n", "\n  b();\n"),
        "\n\n\n",
        "\n\n  \\  b();\n\n",
    );
    check(
        SPREAD,
        |v| replace(&mut v["code"], "  a('\\d');\n", ""),
        "  \\  a('\\\\d');\n\n",
        "",
    );
}

/// Sans la ligne de blancs, Bruno écrit un bloc : y revenir redonne le fichier de départ.
#[test]
fn leaves_and_regains_a_block() {
    let text = script("\n");
    let typed = edit(&text, |v| replace(code(v), "});", "});\n  "));
    assert_eq!(
        typed,
        text.replace("|-\n        test(\"ok\"", "\"test(\\\"ok\\\"")
            .replace("{\n          expect", "{\n\n        \\  expect")
            .replace("200);\n", "200);\n\n")
            .replace("});\n", "});\n\n        \\  \"\n")
    );
    assert_eq!(patch(&typed, &parse(&text).unwrap()).unwrap(), text);
}

/// Écrits à la main, avec d'autres retours à la ligne et d'autres retraits que Bruno.
#[test]
fn retouches_one_line_of_a_quoted_text_written_by_hand() {
    let double =
        "a: \"un \\\"mot\\\"\n     et la\n\n     suite \\\n     collée\\  \n     fin\"\nb: 1\n";
    assert_eq!(
        parse(double).unwrap()["a"],
        "un \"mot\" et la\nsuite collée  fin"
    );
    for (from, to) in [
        ("mot", "nom"),
        ("et la", "ou la"),
        ("suite", "fuite"),
        ("fin", "sens"),
    ] {
        check(double, |v| replace(&mut v["a"], from, to), from, to);
    }
    // Une espace insécable n'est pas un blanc pour YAML.
    let fixed = "a: \"un\n\n     \u{a0}\"\n";
    check(fixed, |v| replace(&mut v["a"], "un", "deux"), "un", "deux");
    let single = "a: 'l''un\n     d''eux\n\n     s''en va'\nb: 1\n";
    check(
        single,
        |v| replace(&mut v["a"], "d'eux", "d'elles"),
        "d''eux",
        "d''elles",
    );
    check(single, |v| replace(&mut v["a"], "va", "l'a"), "va", "l''a");
}

#[test]
fn keeps_the_other_lines_of_a_folded_block() {
    let text = "docs: >\n  Un paragraphe\n  replié ici.\n\n  Deuxième\n  paragraphe.\n";
    check(
        text,
        |v| replace(&mut v["docs"], "Deuxième", "Second"),
        "Deuxième",
        "Second",
    );
}

#[test]
fn keeps_the_header_comment_when_a_block_becomes_quoted() {
    let bell = |v: &mut Value| v["a"] = json!("x\u{7}");
    check(
        "a: |- # note\n    x\nb: 1\n",
        bell,
        "|- # note\n    x",
        "\"x\\a\" # note",
    );
}

/// Marque d'ordre des octets collée avec le reste du texte : le bloc écrit par Bruno reste un bloc.
#[test]
fn keeps_a_block_that_contains_a_byte_order_mark() {
    let text = "data: |-\n  \u{feff}{\n    \"a\": 1,\n    \"b\": 2,\n    \"c\": 3\n  }\n";
    let grown = |v: &mut Value| replace(&mut v["data"], "2", "20");
    check(text, grown, "2", "20");
    assert_eq!(
        patch(&edit(text, grown), &parse(text).unwrap()).unwrap(),
        text
    );
    let text = "docs: |-\n  # Titre\n  un\u{feff}deux\n  trois\n  quatre\n";
    check(
        text,
        |v| replace(&mut v["docs"], "trois", "3"),
        "trois",
        "3",
    );
    check(text, |v| replace(&mut v["docs"], "deux", "2"), "deux", "2");
}

/// npm `yaml` met en retrait la première ligne d'un bloc même quand elle est vide, pas les suivantes.
#[test]
fn writes_a_block_that_starts_with_an_empty_line_like_bruno() {
    let text = "a:\n  code: |-\n    \n\n    x\n\n    y\n  docs: |2\n    \n      z\n";
    let value = json!({ "a": { "code": "\n\nx\n\ny", "docs": "\n  z\n" } });
    assert_eq!(parse(text).unwrap(), value);
    assert_eq!(emit(&value).unwrap(), text);
}

/// Texte de npm `yaml` 2.9.1 : la première ligne est vide, la dernière faite de blancs.
#[test]
fn writes_a_quoted_text_that_starts_with_an_empty_line() {
    for (code, expected) in [
        (
            "\ntest(\"un deux trois quatre\");\n  b();\n  ",
            "code: \"\n\n  test(\\\"un deux trois quatre\\\");\n\n  \\  b();\n\n  \\  \"\n",
        ),
        (
            "\n\ntest(\"un\", () => {\n  a();\n});\n  ",
            "code: \"\n\n\n  test(\\\"un\\\", () => {\n\n  \\  a();\n\n  });\n\n  \\  \"\n",
        ),
    ] {
        assert_eq!(emit(&json!({ "code": code })).unwrap(), expected);
    }
}

/// Un chiffre d'en-tête s'arrête à neuf, mais il n'en faut un que devant une première ligne en retrait.
#[test]
fn keeps_a_block_indented_by_more_than_nine_columns() {
    let text = "a: |-\n            x\nb: 1\n";
    check(
        text,
        |v| v["a"] = json!("x\n"),
        "|-\n            x\n",
        "|\n            x\n",
    );
    let quoted = edit(text, |v| v["a"] = json!(" x\ny"));
    assert_eq!(quoted, "a: \" x\\ny\"\nb: 1\n");
    // Bloc neuf : le commentaire qui suit l'écarte de treize colonnes.
    let note = "            # note\n";
    let text = format!("a: \"\"\n{note}b: 1\n");
    let started = edit(&text, |v| v["a"] = json!("x\ny"));
    assert_eq!(
        started,
        format!("a: |-\n{0}x\n{0}y\n{note}b: 1\n", " ".repeat(14))
    );
    check(&text, |v| v["a"] = json!(" x\ny"), "\"\"", "\" x\\ny\"");
}

/// npm `yaml` ignore la dernière ligne, faite de blancs, d'un `|2` dont la première est en retrait.
/// Avec `|2+`, qu'il écrit lui-même, il la lit.
#[test]
fn keeps_a_last_blank_line_readable_by_npm() {
    for (style, digit) in [("|", "2"), (">", "2"), ("|", "")] {
        let text = format!("a: {style}{digit}\n  x\nb: 1\n");
        assert_eq!(
            edit(&text, |v| v["a"] = json!(" x\n \n")),
            format!("a: {style}2+\n   x\n   \nb: 1\n")
        );
    }
    // Sans retrait en tête, npm lit ce bloc comme nous : le `|` de l'auteur reste.
    check(
        "a: |\n    x\nb: 1\n",
        |v| v["a"] = json!("x\n \n"),
        "    x\n",
        "    x\n     \n",
    );
}

/// Un saut de ligne échappé puis une ligne vide : npm `yaml` y lit un espace, et nous un saut de ligne.
#[test]
fn never_leaves_an_empty_line_after_an_escaped_break() {
    let text = "k: \"a\\\n  b\n  c\"\n";
    assert_eq!(parse(text).unwrap(), json!({ "k": "ab c" }));
    check(
        text,
        |v| v["k"] = json!("a\nc"),
        "a\\\n  b\n  c",
        "a\n\n  c",
    );
    check(text, |v| v["k"] = json!("ab d"), "  c", "  d");
}
