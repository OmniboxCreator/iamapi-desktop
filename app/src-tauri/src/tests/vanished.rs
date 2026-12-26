//! Un fichier qui disparaît, revient, ou vient d'être écrit : ce que le document en garde.

use super::document::*;
use crate::api::*;
use crate::document::{Document, Wanted};
use iamapi_core::store;
use serde_json::json;

#[test]
fn a_file_that_disappears_leaves_its_content_as_a_draft() {
    let mut doc = request();
    doc.doc(None);
    assert!(doc.seen(None));
    let shown = doc.doc(None);
    assert_eq!(shown.state, DocState::Deleted);
    assert_eq!(value(&shown)["http"]["url"], "{{host}}/a");
    // Revenu à l'identique, par exemple après un changement de branche.
    doc.seen(disk(FILE));
    assert_eq!(doc.state(), DocState::Saved);
}

/// Deux changements de branche à la suite, sans que personne n'ait rien tapé.
#[test]
fn an_untouched_file_that_comes_back_different_is_read_again_in_silence() {
    let theirs = FILE.replace("/a", "/v2");
    let mut open = request();
    open.seen(None);
    // Même chose si l'application a été fermée entre les deux.
    let mut kept = restarted(&open, None);
    for doc in [&mut open, &mut kept] {
        let shown = doc.doc(None);
        assert_eq!(shown.state, DocState::Deleted);
        assert_eq!(value(&shown)["http"]["url"], "{{host}}/a");
        doc.seen(disk(&theirs));
        let shown = doc.doc(None);
        assert_eq!(
            (shown.state, &value(&shown)["http"]["url"]),
            (DocState::Saved, &json!("{{host}}/v2"))
        );
        assert!(doc.saved_draft().is_none() && shown.issues.is_empty());
    }
    // Le recréer rend le même texte, sauf si quelqu'un y a touché.
    let mut doc = request();
    doc.seen(None);
    assert!(matches!(doc.wanted().unwrap(), Some(Wanted::Text(text)) if text == FILE));
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(saved(&doc)["http"]["auth"]["password"], "clair");
    doc.seen(disk(&theirs));
    assert_eq!(doc.state(), DocState::Conflict);
}

/// Un conflit Git, puis le fichier disparaît : son texte brut n'a jamais été demandé.
#[test]
fn an_unreadable_file_that_disappears_does_not_give_its_text_away() {
    let marks = "<<<<<<< HEAD\nhttp:\n  auth:\n    password: clair\n";
    let mut doc = opened(DocKind::Request, "a.yml", disk(marks));
    doc.seen(None);
    let shown = doc.doc(None);
    assert!(matches!(shown.content, Content::Unreadable { .. }));
    assert_eq!(shown.state, DocState::Deleted);
    assert!(doc.saved_draft().is_none());
    // Sur un geste, si.
    doc.show_as_text().unwrap();
    let text = marks.to_owned();
    assert_eq!(doc.doc(None).content, Content::Text { text });
}

/// Fermer perdrait ces valeurs : elles ne sont plus dans aucun fichier, et SQLite ne les reçoit pas.
#[test]
fn values_of_a_vanished_file_live_in_memory_only_even_untouched() {
    let clear = [
        "/http/headers/0/value",
        "/http/headers/1/value",
        "/http/auth/password",
    ];
    let mut doc = request();
    assert_eq!(doc.only_in_memory(), [""; 0], "elles sont dans le fichier");
    doc.seen(None);
    assert_eq!(doc.only_in_memory(), clear);
    doc.show_as_text().unwrap();
    assert_eq!(
        doc.only_in_memory(),
        clear,
        "SQLite n'en garde pas le texte"
    );
    // Après un redémarrage, elles sont déjà perdues : rien à demander de nouveau.
    assert_eq!(restarted(&doc, None).only_in_memory(), [""; 0]);
    doc.seen(disk(FILE));
    assert_eq!(doc.only_in_memory(), [""; 0]);

    // Illisible, son texte entier n'est gardé nulle part.
    doc.seen(disk("http: ["));
    assert_eq!(doc.only_in_memory(), [""; 0]);
    doc.seen(None);
    assert!(doc.saved_draft().is_none());
    assert_eq!(doc.only_in_memory(), [""]);
}

/// Ce qui vient d'être écrit est dans le fichier : ni refusé ensuite, ni l'ancienne valeur tenue pour encore là.
#[test]
fn a_save_changes_which_values_the_file_holds() {
    let mut doc = request();
    doc.show_as_text().unwrap();
    let text = FILE.replace("password: clair", "password: tapé");
    let base = doc.doc(None).base;
    doc.receive(2, base.as_deref(), Content::Text { text: text.clone() });
    assert!(matches!(doc.wanted().unwrap(), Some(Wanted::Text(now)) if now == text));
    doc.written(crate::document::Disk::of(text));
    doc.show_as_form().unwrap();

    let shown = doc.doc(None);
    typed(&mut doc, &shown, 3, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(saved(&doc)["http"]["auth"]["password"], "tapé");
    typed(&mut doc, &shown, 4, |value| {
        value["http"]["auth"]["password"] = "clair".into()
    });
    let refused = on(doc.wanted().err().unwrap());
    let expected = ("ui.secret_in_clear", Some("/http/auth/password"));
    assert_eq!((refused.0.as_str(), refused.1.as_deref()), expected);
}

/// La webview continue pendant « Enregistrer sous ». En texte, ce qu'elle envoie n'a ni le nom ni le rang que le fichier vient de
/// recevoir : l'enregistrer les effacerait.
#[test]
fn what_is_typed_while_saving_as_is_a_draft_of_the_new_file() {
    let text = |url: &str| Content::Text {
        text: format!("info:\n  type: http\nhttp:\n  method: GET\n  url: {url}\n"),
    };
    let mut doc = Document::new(
        DocId("d".to_owned()),
        DocKind::Request,
        None,
        "x".to_owned(),
    );
    doc.restore(1, None, None, &[7; 32]);
    let before = doc.doc(None);
    doc.receive(2, before.base.as_deref(), text("/un"));
    let was = doc.value().unwrap().as_ref().clone();
    doc.receive(3, before.base.as_deref(), text("/deux"));
    let file =
        "info:\n  name: Clients\n  type: http\n  seq: 1000\nhttp:\n  method: GET\n  url: /un\n";
    let place = (
        store::RelPath::new("Clients.yml").unwrap(),
        "Clients".to_owned(),
    );
    doc.stored(place, was, disk(file).unwrap(), 2);
    for (revision, url) in [(3, "/deux"), (4, "/trois")] {
        // La seconde est partie avant la réponse, de la même version que la première.
        doc.receive(revision, before.base.as_deref(), text(url));
        assert_eq!((doc.state(), doc.revision()), (DocState::Draft, revision));
        assert_eq!(doc.text().unwrap(), file.replace("/un", url));
    }
    // Rien de tapé depuis : tout est dans le fichier.
    let place = (
        store::RelPath::new("Clients.yml").unwrap(),
        "Clients".to_owned(),
    );
    doc.stored(
        place,
        doc.value().unwrap().as_ref().clone(),
        disk(file).unwrap(),
        4,
    );
    assert_eq!(doc.state(), DocState::Saved);
}
