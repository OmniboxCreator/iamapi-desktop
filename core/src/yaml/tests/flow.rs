//! Collections en ligne étalées sur plusieurs lignes : chaque commentaire suit l'élément qu'il décrit.

use super::*;

const TAGS: &str = "\
tags: [
  # premier
  a,
  # second
  b, # à côté de b
    # sous b
  # troisième
  c
]
";

const FIRST: &str = "  # premier\n  a,\n";
const SECOND: &str = "  # second\n  b, # à côté de b\n    # sous b\n";

fn tags(change: impl Fn(&mut Vec<Value>)) -> impl Fn(&mut Value) {
    move |v| change(list(&mut v["tags"]))
}

/// Un élément retiré n'emporte que ses commentaires, comme dans une liste en bloc.
#[test]
fn removes_an_element_with_its_own_comments() {
    check(TAGS, tags(|l| drop(l.remove(0))), FIRST, "");
    check(TAGS, tags(|l| drop(l.remove(1))), SECOND, "");
    check(
        TAGS,
        tags(|l| drop(l.remove(2))),
        "  b, # à côté de b\n    # sous b\n  # troisième\n  c\n",
        "  b # à côté de b\n    # sous b\n",
    );
    let headers = "\
h: [
  # obligatoire
  { name: A, value: 1 },
  # facultatif, voir RFC
  { name: B, value: 2 }
]
";
    check(
        &headers.replace('\n', "\r\n"),
        |v| drop(list(&mut v["h"]).remove(0)),
        "  # obligatoire\r\n  { name: A, value: 1 },\r\n",
        "",
    );
    let auth = "auth: {\n  # le mode\n  type: basic,\n  # l'identifiant\n  user: a\n  }\n";
    check(
        auth,
        |v| remove(&mut v["auth"], "type"),
        "  # le mode\n  type: basic,\n",
        "",
    );
}

#[test]
fn moves_an_element_with_its_own_comments() {
    check(
        TAGS,
        tags(|l| l.swap(0, 1)),
        &format!("{FIRST}{SECOND}"),
        &format!("{SECOND}{FIRST}"),
    );
    // Les crochets occupent la même ligne que les éléments : il faut en faire une pour le commentaire.
    assert_eq!(
        edit("l: [a, # un\n    # deux\n    b]\n", |v| list(&mut v["l"])
            .swap(0, 1)),
        "l: [\n    # deux\n    b,\n    a # un\n    ]\n"
    );
}

#[test]
fn adds_an_element_between_the_comments_of_its_neighbours() {
    let insert = |at: usize| tags(move |l| l.insert(at, json!("n")));
    check(TAGS, insert(0), "tags: [\n", "tags: [\n  n,\n");
    check(TAGS, insert(1), FIRST, &format!("{FIRST}  n,\n"));
    check(TAGS, insert(2), SECOND, &format!("{SECOND}  n,\n"));
    check(TAGS, insert(3), "  c\n", "  c,\n  n\n");
}

/// Une ligne vide isole un commentaire de l'élément qui le suit : il garde sa place.
#[test]
fn keeps_an_isolated_comment_when_its_neighbours_leave() {
    let text = "\
l: [ # la liste

  # avant tout

  # de a
  a, # aussi de a

  # au milieu

  # de b
  b , # aussi de b
  c

  # fin
]
";
    let without = |at: usize| edit(text, |v| drop(list(&mut v["l"]).remove(at)));
    assert_eq!(
        without(0),
        text.replace("  # de a\n  a, # aussi de a\n\n", "")
    );
    assert_eq!(
        without(1),
        text.replace("  # de b\n  b , # aussi de b\n", "")
    );
    assert_eq!(
        without(2),
        text.replace("b , # aussi de b\n  c\n", "b  # aussi de b\n")
    );
    let emptied = edit(text, |v| drop(list(&mut v["l"]).drain(1..)));
    assert_eq!(
        emptied,
        "l: [ # la liste\n\n  # avant tout\n\n  # de a\n  a # aussi de a\n\n  # au milieu\n\n  # fin\n]\n"
    );
    // Déplacé, `b` passe sous son commentaire même si le voisin n'avait pas de ligne à lui.
    let inline = "l: [a, b,\n  # de c\n  c]\n";
    let moved = edit(inline, |v| list(&mut v["l"]).swap(1, 2));
    assert_eq!(moved, "l: [a,\n    # de c\n  c,\n  b]\n");
    // Un élément neuf prend l'habitude de la liste, pas le commentaire isolé.
    let grown = edit(text, |v| list(&mut v["l"]).push(json!("n")));
    assert_eq!(grown, text.replace("  c\n", "  c,\n  n\n"));
}

#[test]
fn follows_the_layout_of_the_list() {
    let push = |v: &mut Value| list(&mut v["l"]).push(json!("n"));
    let airy = "l: [\n  a,\n\n  b\n]\n";
    check(airy, push, "  b\n", "  b,\n\n  n\n");
    check("l: [a, b]\n", push, "b]", "b, n]");
    // Le crochet suivait l'élément retiré : il passe sous le commentaire qui reste.
    let text = "l: [\n  a,\n\n  # isolé\n\n  b]\n";
    let removed = edit(text, |v| drop(list(&mut v["l"]).remove(1)));
    assert_eq!(removed, "l: [\n  a\n\n  # isolé\n  ]\n");
}

/// Ligne mise en commentaire par un éditeur. Sans virgule devant elle, npm `yaml` refuse le fichier.
#[test]
fn keeps_the_comma_before_a_comment_in_the_first_column() {
    let text = "http:\n  body: {\n    a: 1,\n#   b: 2,\n    c: 3\n  }\n";
    check(
        text,
        |v| remove(&mut v["http"]["body"], "c"),
        "    c: 3\n",
        "",
    );
    let noted = text.replace("a: 1,", "a: 1, # un");
    check(
        &noted,
        |v| remove(&mut v["http"]["body"], "c"),
        "    c: 3\n",
        "",
    );
    check(
        text,
        |v| remove(&mut v["http"]["body"], "a"),
        "    a: 1,\n",
        "",
    );
    // Le fichier s'en passait derrière une clé sans valeur, seul cas où npm l'admet.
    assert_eq!(
        edit("k: {\n  a:\n#   b: 2\n  }\n", |v| v["k"]["c"] = json!(1)),
        "k: {\n  a:,\n  c: 1,\n#   b: 2\n  }\n"
    );
}
