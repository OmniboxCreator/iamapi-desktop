//! Ce que Bruno lit doit se lire ici aussi, avec la même valeur.

use super::*;

/// Le crochet fermant revient à la colonne de sa clé : l'écriture à la main la plus courante.
#[test]
fn reads_and_edits_a_flow_closed_under_its_key() {
    let text = "info:\n  name: a\n  tags: [\n    smoke,\n    lent\n  ]\n";
    assert_eq!(
        parse(text).unwrap(),
        json!({ "info": { "name": "a", "tags": ["smoke", "lent"] } })
    );
    check(
        text,
        |v| v["info"]["name"] = json!("b"),
        "name: a",
        "name: b",
    );
    check(
        text,
        |v| list(&mut v["info"]["tags"]).push(json!("neuf")),
        "lent\n",
        "lent,\n    neuf\n",
    );
    check(
        text,
        |v| drop(list(&mut v["info"]["tags"]).remove(0)),
        "    smoke,\n",
        "",
    );
    check(
        text,
        |v| v["docs"] = json!("x"),
        "  ]\n",
        "  ]\n\ndocs: x\n",
    );

    let text = "http:\n  body:\n    data: {\n      \"a\": 1\n    }\n    type: json\n";
    check(
        text,
        |v| v["http"]["body"]["data"]["a"] = json!(2),
        "\"a\": 1",
        "\"a\": 2",
    );
}

#[test]
fn reads_and_edits_flows_closed_in_the_first_column() {
    let text = "tags: [\n  a,\n  b\n] # note\nx: 1\nl:\n- [\n  1\n]\n- c: {\n  }\n";
    assert_eq!(
        parse(text).unwrap(),
        json!({ "tags": ["a", "b"], "x": 1, "l": [[1], { "c": {} }] })
    );
    check(text, |v| v["x"] = json!(2), "x: 1", "x: 2");
    check(
        &text.replace('\n', "\r\n"),
        |v| v["x"] = json!(2),
        "x: 1",
        "x: 2",
    );
}

/// npm `yaml` ne tolère que ce crochet-là : tout le reste est refusé, à sa place.
#[test]
fn refuses_any_other_flow_line_outside_its_block() {
    for (text, place) in [
        ("a:\n  b: [\n    1\n ]\n", ["4", "2"]),
        ("a:\n  b: {\n    x: [\n      1\n  ]\n  }\n", ["5", "3"]),
        ("- a: [\n    1\n]\n", ["3", "1"]),
        ("a: [\n 1\n,\n 2 ]\n", ["3", "1"]),
        ("a: [\n1\n]\n", ["2", "1"]),
        ("a: 'x\ny'\n", ["2", "1"]),
        ("a: [\n  1\n]\nb: \"x\ny\"\n", ["5", "1"]),
        // Après un crochet admis, la colonne reste celle du fichier.
        ("a: [\n  1\n]\nb: }\n", ["4", "4"]),
        ("a: [\n  1\n] }\n", ["3", "3"]),
    ] {
        let error = parse(text).unwrap_err();
        let at = ["line", "column"].map(|name| error.params[name].as_str());
        assert_eq!((error.code, at), (Code::YamlSyntax, place), "{text:?}");
    }
}

/// Bruno écrit ces caractères tels quels, d'ordinaire après un texte mal décodé.
#[test]
fn reads_raw_control_characters() {
    let text = "info:\n  name: a\ndocs: \"Itâ\u{80}\u{99}s\"\n";
    assert_eq!(parse(text).unwrap()["docs"], "Itâ\u{80}\u{99}s");
    check(
        text,
        |v| v["info"]["name"] = json!("b"),
        "name: a",
        "name: b",
    );
    let controls = ('\u{1}'..='\u{9f}').filter(|c| c.is_control() && !"\t\n\r".contains(*c));
    for c in controls.chain(['\u{fffe}', '\u{ffff}']) {
        let text = format!("# {c}\n{c}é: \"{c}é{c}\" # {c}\nb: |- # {c}\n  x{c}\nc: {c}y\nd: é\n");
        let value = json!({ format!("{c}é"): format!("{c}é{c}"), "b": format!("x{c}"), "c": format!("{c}y"), "d": "é" });
        assert_eq!(parse(&text).unwrap(), value, "{c:?}");
        check(&text, |v| v["d"] = json!("e"), "d: é", "d: e");
        check(&text, |v| v["b"] = json!("z"), &format!("  x{c}"), "  z");
    }
    // L'en-tête d'un bloc est trouvé en reculant depuis son contenu.
    let text = "| # \u{80}\n  a\n";
    assert_eq!(edit(text, |v| *v = json!("b\n")), "| # \u{80}\n  b\n");
}

/// Le caractère qui en remplace un autre pendant l'analyse ne doit jamais venir du fichier.
#[test]
fn never_mistakes_a_character_for_a_control_character() {
    let private: String = ('\u{e000}'..='\u{e00f}').collect();
    let text = format!("a: \"\u{7f}{private}\\ue010\\U0000E011\\uE012\"\nb: \u{80}\n");
    let expected = format!("\u{7f}{private}\u{e010}\u{e011}\u{e012}");
    assert_eq!(
        parse(&text).unwrap(),
        json!({ "a": expected, "b": "\u{80}" })
    );
    // Plus aucun caractère libre : un refus, pas une valeur fausse.
    let all: String = ('\u{e000}'..='\u{f8ff}').collect();
    let error = parse(&format!("a: \"\u{7f}{all}\"\n")).unwrap_err();
    assert_eq!(error.code, Code::YamlSyntax);
}

/// Caractère invisible, souvent venu d'un copier-coller. Bruno l'écrit tel quel, même en tête d'un texte.
#[test]
fn reads_and_edits_a_byte_order_mark_inside_the_file() {
    let marked = |text: &str| text.replace('^', "\u{feff}");
    let text = marked(
        "info:\n  name: ^a b\n  ^cle: ^\nhttp:\n  url: ^https://a.b # note\n  headers:\n    - name: ^Accept\n    - ^\n  ids: [^a, b^, {^c: 1}]\n  code: |-\n    ^x\n^fin: 1\n^objet: { a: 1,\n  b: 2 }\n",
    );
    let value = json!({
        "info": { "name": marked("^a b"), marked("^cle"): marked("^") },
        "http": {
            "url": marked("^https://a.b"),
            "headers": [{ "name": marked("^Accept") }, marked("^")],
            "ids": [marked("^a"), marked("b^"), { marked("^c"): 1 }],
            "code": marked("^x"),
        },
        marked("^fin"): 1,
        marked("^objet"): { "a": 1, "b": 2 },
    });
    for text in [
        text.clone(),
        format!("\u{feff}{text}"),
        text.replace('\n', "\r\n"),
    ] {
        assert_eq!(parse(&text).unwrap(), value);
        let url = |url: &str| json!(marked(url));
        check(
            &text,
            |v| v["http"]["url"] = url("^https://a.c"),
            "a.b",
            "a.c",
        );
        check(
            &text,
            |v| v["http"]["url"] = url("https://a.b"),
            &marked("^https"),
            "https",
        );
        check(&text, |v| v[&marked("^fin")] = json!(2), "fin: 1", "fin: 2");
    }
    let written = json!({ "a": marked("^b"), "c": marked("^\n^"), "d": marked("^: x") });
    assert_eq!(
        emit(&written).unwrap(),
        marked("a: ^b\nc: |-\n  ^\n  ^\nd: \"^: x\"\n")
    );
    // En tête du fichier, il ne ferait pas partie de la clé.
    let first = json!({ marked("^a"): 1 });
    assert_eq!(emit(&first).unwrap(), marked("\"^a\": 1\n"));
    for text in ["^a", "---", "... b"].map(marked) {
        assert_eq!(edit("a\n", |v| *v = json!(text)), format!("\"{text}\"\n"));
    }
}

/// Un fichier plein de zéros, reste d'une coupure de courant, n'est pas un texte.
#[test]
fn refuses_null_characters() {
    for text in ["\0\0\0", "a: x\0\n"] {
        assert_eq!(parse(text).unwrap_err().code, Code::YamlSyntax);
    }
}

/// Contrôle central : un texte lisible mais d'une autre valeur ne sort pas du module.
#[test]
fn refuses_a_text_with_another_value() {
    let written = |wanted: Value| reread("a: 1\n".into(), &wanted);
    assert_eq!(written(json!({ "a": 1 })).unwrap(), "a: 1\n");
    for wanted in [
        json!({ "a": 2 }),
        json!({ "a": 1, "b": 2 }),
        json!({}),
        json!([1]),
    ] {
        assert_eq!(written(wanted).unwrap_err().code, Code::YamlNotReproduced);
    }
    assert_eq!(
        reread("a: [".into(), &json!(1)).unwrap_err().code,
        Code::YamlNotReproduced
    );
}
