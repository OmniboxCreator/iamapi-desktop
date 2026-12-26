//! Ce qui entoure une modification : lignes blanches, commentaires et fins de ligne des voisins.

use super::*;

const BODY: &str = "{\n  \"a\": 1\n}";

/// Une ligne de blancs ou un commentaire en retrait qui suit la valeur ne doit pas entrer dans son bloc.
#[test]
fn writes_a_block_before_a_blank_line_with_spaces() {
    let text = "info:\n  name: a\nhttp:\n  url: /x\n    \n";
    assert_eq!(
        edit(text, |v| v["docs"] = json!("# T\n\ntexte")),
        "info:\n  name: a\nhttp:\n  url: /x\ndocs: |-\n  # T\n\n  texte\n\n"
    );
    let text =
        "http:\n  body:\n    type: json\n    data: \"\"\n        \nsettings:\n  timeout: 0\n";
    let data = |v: &mut Value| v["http"]["body"]["data"] = json!(BODY);
    assert_eq!(
        edit(text, data),
        "http:\n  body:\n    type: json\n    data: |-\n      {\n        \"a\": 1\n      }\n\nsettings:\n  timeout: 0\n"
    );
    // Pas plus large que le bloc : elle n'y entre pas, elle reste telle quelle.
    let text = text.replace("        \n", "      \n");
    assert!(edit(&text, data).contains("\n      }\n      \nsettings"));
}

/// Une tabulation dans le retrait d'un bloc : granit l'admet, npm `yaml` refuse le fichier.
#[test]
fn writes_a_block_before_a_line_that_starts_with_a_tab() {
    let docs = |v: &mut Value| v["docs"] = json!("a\nb");
    for blank in ["\t", " \t", "\t\t", "  \t"] {
        assert_eq!(
            edit(
                &format!("docs: \"\"\n{blank}\nsettings:\n  timeout: 0\n"),
                docs
            ),
            "docs: |-\n  a\n  b\n\nsettings:\n  timeout: 0\n"
        );
        assert_eq!(
            edit(&format!("info: a\n{blank}\n"), docs),
            "info: a\n\ndocs: |-\n  a\n  b\n\n"
        );
        let data = |v: &mut Value| v["http"]["data"] = json!("a\nb");
        assert_eq!(
            edit(&format!("http:\n  data: \"\"\n{blank}\nfin: 1\n"), data),
            "http:\n  data: |-\n    a\n    b\n\nfin: 1\n"
        );
        let text = format!("- a: |-\n    x\n- 1\n{blank}\n- 2\n");
        let moved = edit(&text, |v| list(v).swap(0, 1));
        assert_eq!(moved, "- 1\n- a: |-\n    x\n\n- 2\n");
    }
    // Un commentaire ne peut pas être vidé : son retrait devient des espaces, sans entrer dans le bloc.
    assert_eq!(
        edit("docs: \"\"\n\t# note\nfin: 1\n", docs),
        "docs: |-\n  a\n  b\n # note\nfin: 1\n"
    );
    // Seule la tabulation séparait ce commentaire du bloc.
    let text = "k: |-\n    a\n\t\n    # note\nz: 1\n";
    let edited = edit(text, |v| v["z"] = json!(2));
    assert_eq!(edited, "k: |-\n    a\n\n   # note\nz: 2\n");
    // Sans bloc devant elle, la ligne ne gêne personne.
    let text = "docs: a\n\t\n \t# note\nfin: 1\n";
    check(text, |v| v["docs"] = json!("b"), "docs: a", "docs: b");
}

/// npm `yaml` refuse aussi une tabulation juste sous une clé sans valeur, si une autre clé suit.
#[test]
fn removes_a_key_between_an_empty_one_and_a_line_that_starts_with_a_tab() {
    let without_m = |text: &str| edit(text, |v| remove(&mut v["h"], "m"));
    for blank in ["\t", " \t", "  \t"] {
        for before in [
            "  k:\n  m: 1\n",
            "  k: # note\n  m: 1\n",
            "  k:\n  m: 1\n# un\n    # deux\n",
        ] {
            let text = format!("h:\n{before}{blank}\n  y: 2\n");
            let expected = format!("h:\n{before}\n  y: 2\n").replace("  m: 1\n", "");
            assert_eq!(without_m(&text), expected);
        }
        // Les autres lignes, que npm accepte, ne changent pas.
        for text in [
            format!("h:\n  k: 1\n  m: 1\n{blank}\n  y: 2\n"),
            format!("h:\n  k:\n  m: 1\n  # note\n{blank}\n  y: 2\n"),
            format!("h:\n  k:\n  m: 1\n\n{blank}\n  y: 2\n"),
            format!("h:\n  k:\n  m: 1\n{blank}\nz: 2\n"),
            "h:\n  k:\n  m: 1\n   \t\n  y: 2\n".to_owned(),
        ] {
            assert_eq!(without_m(&text), text.replace("  m: 1\n", ""));
        }
    }
}

#[test]
fn writes_a_block_before_a_deeper_comment() {
    let note = "      # exemple : { \"a\": 1 }\n";
    let text = format!("http:\n  body:\n    data: \"\"\n{note}    type: json\n");
    check(
        &text,
        |v| v["http"]["body"]["data"] = json!(BODY),
        "data: \"\"\n",
        "data: |-\n        {\n          \"a\": 1\n        }\n",
    );
    // La valeur neuve finit par un bloc, ou garde ses lignes vides.
    let nested = |v: &mut Value| v["http"]["body"]["data"] = json!({ "code": BODY });
    assert!(edit(&text, nested).contains(note));
    let kept = |v: &mut Value| v["http"]["body"]["data"] = json!("x\n\n");
    let edited = edit(&text.replace(note, &format!("\n{note}")), kept);
    assert!(edited.contains(note), "{edited}");
    // Rien d'autre qu'un commentaire après une racine vide.
    assert_eq!(
        edit("{}\n  # note\n", |v| *v = json!({ "docs": "a\nb" })),
        "docs: |-\n    a\n    b\n  # note\n"
    );
}

/// Un élément déplacé garde ses lignes ; la ligne de blancs, elle, garde sa place.
#[test]
fn moves_a_block_before_a_blank_line_with_spaces() {
    let text = "- a: |-\n    x\n- 1\n          \n- 2\n";
    let moved = edit(text, |v| list(v).swap(0, 1));
    assert_eq!(moved, "- 1\n- a: |-\n    x\n\n- 2\n");
}

#[test]
fn ends_a_keep_block_at_the_end_of_the_file() {
    // Une seule ligne, faite d'espaces et sans saut final, donne déjà sa valeur au bloc.
    let blank = "b: 1\na: |+\n   ";
    assert_eq!(parse(blank).unwrap(), json!({ "b": 1, "a": "\n" }));
    assert_eq!(edit(blank, |v| v["c"] = json!(2)), format!("{blank}\nc: 2"));
    assert_eq!(edit(blank, |v| remove(v, "b")), "a: |+\n   ");
    // Sous une ligne vide, elle ne compte pas encore.
    let added = edit("a: |+\n\n  ", |v| v["c"] = json!(2));
    assert_eq!(parse(&added).unwrap(), json!({ "a": "\n", "c": 2 }));
    let text = "a: |+\n  x";
    assert_eq!(edit(text, |v| v["a"] = json!("x\n\n")), "a: |+\n  x\n\n");
    assert_eq!(
        edit("a: 1", |v| v["a"] = json!("x\n\n\n")),
        "a: |+\n  x\n\n\n"
    );
}

/// Le commentaire a déjà fermé le bloc `|+` : la ligne vide qui le suit ne risque plus d'y entrer.
#[test]
fn keeps_a_blank_line_after_a_closed_keep_block() {
    let text = "a:\n  b: |+\n    x\n  # note\n\nc: 1\n\nd: 2\n";
    check(text, |v| v["d"] = json!(3), "d: 2", "d: 3");
    let text =
        "http:\n  code: |+\n    x\n      # ancien\n   # ancien test\n\nsettings: 1\ndocs: a\n";
    check(text, |v| v["docs"] = json!("b"), "docs: a", "docs: b");
    // Dernier élément du fichier.
    let text = "d: 2\na:\n  b: |+\n    x\n  # note\n\n\n";
    check(text, |v| v["d"] = json!(3), "d: 2", "d: 3");
}

/// Fichier aux fins de ligne mêlées : chaque ligne gardée garde la sienne.
#[test]
fn keeps_the_line_ending_of_each_neighbour() {
    let text = "info:\r\n  name: a\n  seq: 1\r\nhttp:\r\n  url: /x\r\n";
    check(text, |v| remove(&mut v["info"], "seq"), "  seq: 1\r\n", "");
    check(
        text,
        |v| v["info"]["tag"] = json!("b"),
        "  seq: 1\r\n",
        "  seq: 1\r\n  tag: b\r\n",
    );
    let text = "a: 1\nb: |\r\n  x\r\n  y\r\nc: 2\nd: 3\r\n";
    check(text, |v| remove(v, "c"), "c: 2\n", "");
    check(text, |v| remove(v, "d"), "d: 3\r\n", "");
    check(text, |v| v["b"] = json!("x\nz\n"), "y", "z");
    let list_text = "l:\r\n  - 1\n  - 2\r\n  - 3\n  - 4\r\n";
    check(
        list_text,
        |v| drop(list(&mut v["l"]).remove(1)),
        "  - 2\r\n",
        "",
    );
    check(
        list_text,
        |v| drop(list(&mut v["l"]).remove(3)),
        "  - 4\r\n",
        "",
    );
    assert_eq!(
        edit(list_text, |v| list(&mut v["l"]).swap(1, 2)),
        "l:\r\n  - 1\n  - 3\n  - 2\r\n  - 4\r\n"
    );
    // Le commentaire isolé reste, avec la fin de ligne qu'il avait.
    let isolated = "l:\r\n  - 1\r\n\n  # isolé\n\n  - 2\r\nfin: 1\n";
    check(
        isolated,
        |v| drop(list(&mut v["l"]).remove(1)),
        "\n  - 2\r\n",
        "",
    );
    let flow = "l: [\r\n  1,  \n  2,\r\n  3\n  ]\r\n";
    check(flow, |v| drop(list(&mut v["l"]).remove(1)), "  2,\r\n", "");
}

#[test]
fn closes_a_flow_after_the_comment_of_its_last_element() {
    assert_eq!(
        edit("a: [x, # n\n  y]\nb: 1\n", |v| drop(
            list(&mut v["a"]).remove(1)
        )),
        "a: [x # n\n    ]\nb: 1\n"
    );
}

/// Un commentaire isolé garde sa place, sans ligne vide de plus, quand l'élément qui le suit part.
#[test]
fn removes_an_element_after_an_isolated_comment() {
    let text = "a: 1\n\n# isolé\n\nb: 2\nc: 3\n";
    check(text, |v| remove(v, "b"), "b: 2\n", "");
    // Lignes mises en commentaire par un éditeur, devant un élément qui devient le premier.
    let text = "h:\n  - name: A\n#  - name: B\n#    value: b\n  - name: C\n";
    check(
        text,
        |v| drop(list(&mut v["h"]).remove(0)),
        "  - name: A\n",
        "",
    );
    let text = "- a: 1\n# isolé\n  b: 2\n";
    assert_eq!(
        edit(text, |v| remove(&mut v[0], "a")),
        "- # isolé\n  b: 2\n"
    );
}

#[test]
fn keeps_the_comments_around_a_replaced_value() {
    let push = |v: &mut Value| list(&mut v["info"]["tags"]).push(json!("a"));
    for empty in ["[] # à remplir", "[ # à remplir\n    ]"] {
        let text = format!("info:\n  tags: {empty}\n");
        assert_eq!(edit(&text, push), "info:\n  tags: # à remplir\n    - a\n");
    }
    assert_eq!(
        edit("info:\n  tags: [ # un\n    # deux\n    ] # trois\n", push),
        "info:\n  tags: # un\n    # deux\n    # trois\n    - a\n"
    );
    let below = "k: # un\n  # dessous\n  valeur\nz: 1\n";
    check(
        below,
        |v| v["k"] = json!({ "a": 1, "b": "x" }),
        "  valeur",
        "  a: 1\n  b: x",
    );
    let inside = "k: { # un\n  # deux\n  }\nz: 1\n";
    let emptied = edit(inside, |v| v["k"] = json!("neuf"));
    assert_eq!(emptied, "k: # un\n  # deux\n  neuf\nz: 1\n");
    // En première colonne au-dessus d'une valeur simple, npm `yaml` refuserait la clé suivante.
    let edited = edit("k: [\n# un\n  ]\nz: 1\n", |v| v["k"] = json!("neuf"));
    assert_eq!(edited, "k:\n  # un\n  neuf\nz: 1\n");
    // Dans une collection en ligne, et à la racine.
    let nested = edit("k: { a: [ # un\n  ], b: 1 }\n", |v| {
        v["k"]["a"] = json!([1])
    });
    assert!(nested.contains("# un\n"), "{nested}");
    assert_eq!(edit("[ # un\n]\n", |v| *v = json!([1])), "# un\n- 1\n");
}

/// Une liste neuve suit l'habitude du fichier : sans décalage, ou comme les objets s'il n'y a pas de liste.
#[test]
fn indents_a_new_list_like_the_others() {
    let text = "http:\n  headers:\n  - name: A\n  url: /x\n";
    check(
        text,
        |v| v["http"]["params"] = json!([{ "name": "B" }]),
        "  url: /x\n",
        "  url: /x\n  params:\n  - name: B\n",
    );
    check(
        "http:\n    url: /x\n",
        |v| v["http"]["params"] = json!([{ "name": "B" }]),
        "    url: /x\n",
        "    url: /x\n    params:\n        - name: B\n",
    );
}
