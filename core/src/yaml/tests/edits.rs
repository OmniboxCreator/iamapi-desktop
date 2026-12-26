//! Contrat de `patch` : le texte exact attendu pour chaque sorte de modification.

use super::*;

const REQUEST: &str = "\
# Requête d'exemple
info:
  name: Créer   # affiché à gauche
  type: http
  seq: 2

http:
  method: POST
  url: '{{hôte}}/users'
  headers:
    # obligatoire
    - name: Accept
      value: application/json # voir RFC

    # de secours
    - name: X-Trace
      value: \"1\"
      disabled: true
  body:
    type: json
    data: |-
      {
        \"nom\": \"Zoé\"
      }
futur: {inconnu: [1,  2], garde: ~}
";

#[test]
fn keeps_every_byte_when_nothing_changes() {
    for (name, text) in cases::all() {
        assert_eq!(
            patch(&text, &parse(&text).unwrap()).unwrap(),
            text,
            "{name}"
        );
    }
}

#[test]
fn changes_a_scalar_in_its_own_style() {
    check(
        REQUEST,
        |v| v["info"]["name"] = json!("Modifier"),
        "Créer ",
        "Modifier ",
    );
    check(
        REQUEST,
        |v| v["info"]["seq"] = json!(12),
        "seq: 2",
        "seq: 12",
    );
    check(
        REQUEST,
        |v| v["http"]["url"] = json!("l'autre"),
        "'{{hôte}}/users'",
        "'l''autre'",
    );
    check(
        REQUEST,
        |v| v["http"]["headers"][1]["value"] = json!("2\t"),
        "\"1\"",
        "\"2\\t\"",
    );
    check(
        REQUEST,
        |v| v["futur"]["inconnu"][1] = json!("a, b"),
        "[1,  2]",
        "[1,  \"a, b\"]",
    );
}

#[rustfmt::skip]
const MUST_BE_QUOTED: [&str; 30] = [
    "true", "123", "1.0", "null", "~", "", "- x", "#x", "a #b", "a: b", "{{var}}", "[x]", " a", "a ", "*a",
    "&a", "!a", "|", "> a", "%a", "@a", "? a", "'a'", "0x1F", "1e3", ".5", ".nan", "-.inf", "=", "a\tb\u{7}",
];

#[test]
fn quotes_a_plain_text_only_when_needed() {
    for text in MUST_BE_QUOTED {
        let edited = edit("a: x # note\n", |v| v["a"] = json!(text));
        assert_eq!(parse(&edited).unwrap(), json!({ "a": text }));
        assert!(
            edited.starts_with("a: \"") || edited.starts_with("a: '") || text == "=",
            "{edited}"
        );
        assert!(edited.ends_with(" # note\n"), "{edited}");
    }
    for text in [
        "2026-01-01",
        "12:30",
        "yes",
        "1_000",
        "1.2.3",
        "a:b",
        "a#b",
        "-x",
        "https://a.b/?c=d&e",
        "é",
    ] {
        assert_eq!(
            edit("a: x # note\n", |v| v["a"] = json!(text)),
            format!("a: {text} # note\n")
        );
    }
}

#[test]
fn toggles_a_line() {
    check(
        REQUEST,
        |v| remove(&mut v["http"]["headers"][1], "disabled"),
        "\n      disabled: true",
        "",
    );
    let added = |v: &mut Value| v["http"]["headers"][0]["disabled"] = json!(true);
    check(
        REQUEST,
        added,
        "json # voir RFC\n",
        "json # voir RFC\n      disabled: true\n",
    );
}

#[test]
fn edits_a_list() {
    let new = || json!({ "name": "B", "value": "{{b}}" });
    check(
        REQUEST,
        |v| list(&mut v["http"]["headers"]).push(new()),
        "disabled: true\n",
        "disabled: true\n\n    - name: B\n      value: \"{{b}}\"\n",
    );
    let first =
        "    # obligatoire\n    - name: Accept\n      value: application/json # voir RFC\n\n";
    check(
        REQUEST,
        |v| drop(list(&mut v["http"]["headers"]).remove(0)),
        first,
        "",
    );
    let second =
        "    # de secours\n    - name: X-Trace\n      value: \"1\"\n      disabled: true\n";
    let swapped = format!(
        "{second}\n{}",
        first.trim_end_matches('\n').to_owned() + "\n"
    );
    check(
        REQUEST,
        |v| list(&mut v["http"]["headers"]).swap(0, 1),
        &format!("{first}{second}"),
        &swapped,
    );
    check(
        REQUEST,
        |v| v["http"]["headers"] = json!([]),
        &format!("headers:\n{first}{second}"),
        "headers: []\n",
    );
}

/// L'interface rend `1` pour `1.0`, et l'ordre des clés est libre : l'élément déplacé reste le même.
#[test]
fn moves_an_element_equal_for_javascript() {
    let text = "- # flottant\n  1.0\n- a: 1 # objet\n  b: [-0.0]\n- x\n";
    let moved = patch(text, &json!(["x", { "b": [0], "a": 1.0 }, 1])).unwrap();
    assert_eq!(
        moved,
        "- x\n- a: 1 # objet\n  b: [-0.0]\n- # flottant\n  1.0\n"
    );
}

/// Un élément supprimé n'emporte que ses commentaires, jamais ceux d'un voisin ni un commentaire isolé.
#[test]
fn removes_no_comment_of_a_neighbour() {
    let (_, text) = cases::all()
        .into_iter()
        .find(|(name, _)| name == "commentaires")
        .unwrap();
    let headers = |i: usize| move |v: &mut Value| drop(list(&mut v["http"]["headers"]).remove(i));
    check(
        &text,
        headers(0),
        "    # premier\n    - name: Accept # nom\n      # entre deux clés\n      value: application/json # valeur\n      # fin du premier\n",
        "",
    );
    check(
        &text,
        headers(1),
        "    # second, collé\n    - name: X-Deux\n      value: \"2\"\n",
        "",
    );
    // Avec la ligne vide qui le séparait du commentaire isolé.
    check(
        &text,
        headers(2),
        "\n    - name: X-Trois\n      value: '3'\n",
        "",
    );
    check(
        &text,
        |v| remove(&mut v["info"], "seq"),
        "  seq: 2   # après un nombre\n",
        "",
    );
    let (from, to) = (
        text.find("  headers:").unwrap(),
        text.find("  # avant le corps").unwrap(),
    );
    check(
        &text,
        |v| remove(&mut v["http"], "headers"),
        &text[from..to],
        "",
    );
}

#[test]
fn edits_optional_keys() {
    check(
        REQUEST,
        |v| remove(&mut v["info"], "type"),
        "  type: http\n",
        "",
    );
    check(
        REQUEST,
        |v| v["info"]["tags"] = json!(["a", "b"]),
        "  seq: 2\n",
        "  seq: 2\n  tags:\n    - a\n    - b\n",
    );
    check(
        REQUEST,
        |v| v["docs"] = json!("# Titre\n\nTexte\n"),
        "garde: ~}\n",
        "garde: ~}\n\ndocs: |\n  # Titre\n\n  Texte\n",
    );
    check(
        REQUEST,
        |v| remove(v, "futur"),
        "futur: {inconnu: [1,  2], garde: ~}\n",
        "",
    );
}

#[test]
fn rewrites_only_the_touched_lines_of_a_body() {
    check(
        REQUEST,
        |v| v["http"]["body"]["data"] = json!("{\n  \"nom\": \"Zoé\",\n  \"n\": 1\n}"),
        "\"Zoé\"\n",
        "\"Zoé\",\n        \"n\": 1\n",
    );
    check(
        REQUEST,
        |v| v["http"]["body"]["data"] = json!("a: 1\n"),
        "|-\n      {\n        \"nom\": \"Zoé\"\n      }\n",
        "|\n      a: 1\n",
    );
    check(
        REQUEST,
        |v| v["http"]["method"] = json!("un\ndeux"),
        "method: POST",
        "method: |-\n    un\n    deux",
    );
}

#[test]
fn keeps_line_endings_byte_order_mark_and_open_end() {
    let text = "\u{feff}info:\r\n  name: a\r\n  seq: 1";
    assert_eq!(
        edit(text, |v| v["info"]["seq"] = json!(2)),
        "\u{feff}info:\r\n  name: a\r\n  seq: 2"
    );
    assert_eq!(
        edit(text, |v| v["docs"] = json!("x\ny")),
        format!("{text}\r\n\r\ndocs: |-\r\n  x\r\n  y")
    );
    assert_eq!(
        edit(text, |v| remove(&mut v["info"], "seq")),
        "\u{feff}info:\r\n  name: a"
    );
}

#[test]
fn keeps_an_alias_only_while_it_holds() {
    let text = "base: &b {x: 1}\ncopie: *b\nautre: 1\n";
    assert_eq!(
        edit(text, |v| v["autre"] = json!(2)),
        text.replace("autre: 1", "autre: 2")
    );
    assert_eq!(
        edit(text, |v| v["base"]["x"] = json!(2)),
        "base: &b {x: 2}\ncopie:\n  x: 1\nautre: 1\n"
    );
    let both = |v: &mut Value| (v["base"]["x"], v["copie"]["x"]) = (json!(2), json!(2));
    assert_eq!(edit(text, both), text.replace("x: 1", "x: 2"));
}

#[test]
fn never_lets_a_blank_line_enter_a_keep_block() {
    let text = "a: |+\n  x\nb: 1\n\ninfo: 2\n";
    assert_eq!(edit(text, |v| remove(v, "b")), "a: |+\n  x\ninfo: 2\n");
}

/// Le magasin garde le texte lu à l'ouverture et retouche toujours celui-là : tout retour est exact,
/// même quand la modification a détruit un commentaire ou une écriture inhabituelle.
#[test]
fn returns_to_the_exact_file_from_its_origin_text() {
    let origin = parse(REQUEST).unwrap();
    let mut wanted = origin.clone();
    wanted["http"]["headers"] = json!([]);
    wanted["futur"] = json!(null);
    let saved = patch(REQUEST, &wanted).unwrap();
    assert_ne!(saved, REQUEST);
    assert_eq!(patch(REQUEST, &origin).unwrap(), REQUEST);
}

#[test]
fn writes_a_new_file_like_bruno() {
    let value = json!({
        "info": { "name": "A", "seq": 1 },
        "http": { "url": "{{h}}/a", "headers": [{ "name": "B", "value": "" }], "auth": { "type": "none" }, "params": [] },
        "docs": "x\ny",
    });
    let expected = "\
info:
  name: A
  seq: 1

http:
  url: \"{{h}}/a\"
  headers:
    - name: B
      value: \"\"
  auth:
    type: none
  params: []

docs: |-
  x
  y
";
    assert_eq!(emit(&value).unwrap(), expected);
    assert_eq!(patch("", &value).unwrap(), expected);
    assert_eq!(
        patch("# seul\n", &json!({ "a": 1 })).unwrap(),
        "# seul\na: 1\n"
    );
    assert_eq!(patch("...\n", &json!({ "a": 1 })).unwrap(), "a: 1\n...\n");
}
