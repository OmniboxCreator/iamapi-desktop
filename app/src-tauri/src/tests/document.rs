//! Les règles d'un document, sans disque ni base.

use crate::api::*;
use crate::document::{Disk, Document, Wanted};
use iamapi_core::store;
use serde_json::{Value, json};

const KEY: [u8; 32] = [7; 32];

pub(super) const FILE: &str = "info:\n  name: Lister\n  type: http\n  seq: 1000\nhttp:\n  method: GET\n  url: '{{host}}/a'\n  \
    headers:\n    - name: Authorization\n      value: Bearer premier\n    - name: Cookie\n      value: a=second\n  \
    auth:\n    type: basic\n    username: u\n    password: clair\n";

pub(super) fn disk(text: &str) -> Option<Disk> {
    Some(Disk::of(text.to_owned()))
}

pub(super) fn opened(kind: DocKind, path: &str, disk: Option<Disk>) -> Document {
    let path = store::RelPath::new(path).unwrap();
    let mut doc = Document::new(DocId("d".to_owned()), kind, Some(path), "Lister".to_owned());
    doc.restore(1, None, disk, &KEY);
    doc
}

pub(super) fn request() -> Document {
    opened(DocKind::Request, "Lister.yml", disk(FILE))
}

fn untitled() -> Document {
    let mut doc = Document::new(
        DocId("d".to_owned()),
        DocKind::Request,
        None,
        "Sans titre".to_owned(),
    );
    doc.restore(1, None, None, &KEY);
    doc
}

pub(super) fn value(doc: &Doc) -> Value {
    match &doc.content {
        Content::Value { value } => value.clone(),
        other => panic!("{other:?}"),
    }
}

/// Frappe partie du contenu `from`.
pub(super) fn typed(
    doc: &mut Document,
    from: &Doc,
    revision: u32,
    change: impl FnOnce(&mut Value),
) {
    let mut value = value(from);
    change(&mut value);
    doc.receive(revision, from.base.as_deref(), Content::Value { value });
}

pub(super) fn saved(doc: &Document) -> Value {
    match doc.wanted().unwrap().unwrap() {
        Wanted::Value(value) => value,
        Wanted::Text(text) => panic!("{text}"),
    }
}

pub(super) fn on(failure: Failure) -> (String, Option<String>) {
    (failure.code, failure.field)
}

#[test]
fn a_change_undone_is_no_longer_a_draft() {
    let mut doc = request();
    let shown = doc.doc(None);
    assert_eq!(shown.state, DocState::Saved);

    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(doc.state(), DocState::Draft);
    typed(&mut doc, &shown, 3, |_| {});
    assert_eq!(doc.state(), DocState::Saved);
    assert!(doc.wanted().unwrap().is_none());
}

/// La webview relit les paramètres de l'adresse à chaque frappe, et rend une liste vide s'il n'y en a pas.
#[test]
fn an_empty_list_that_the_file_does_not_have_is_not_a_change() {
    for mut doc in [request(), untitled()] {
        let shown = doc.doc(None);
        typed(&mut doc, &shown, 2, |value| {
            value["http"]["url"] = "/b".into();
            value["http"]["params"] = json!([]);
        });
        if doc.path.is_some() {
            assert_eq!(saved(&doc)["http"].get("params"), None);
        }
        typed(&mut doc, &shown, 3, |value| {
            value["http"]["params"] = json!([])
        });
        assert_eq!(doc.state(), DocState::Saved);
    }
    // Vider une liste que le fichier porte est un vrai geste.
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["headers"] = json!([])
    });
    assert_eq!(saved(&doc)["http"]["headers"], json!([]));
}

/// Deux commandes peuvent arriver dans le désordre.
#[test]
fn an_older_revision_never_replaces_a_newer_one() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 5, |value| {
        value["http"]["url"] = "/cinq".into()
    });
    typed(&mut doc, &shown, 4, |value| {
        value["http"]["url"] = "/quatre".into()
    });
    typed(&mut doc, &shown, 5, |value| {
        value["http"]["url"] = "/encore".into()
    });
    assert_eq!(saved(&doc)["http"]["url"], "/cinq");
    assert_eq!(doc.revision(), 5);
}

/// JavaScript ne distingue pas `1` de `1.0` : ouvrir puis retaper la même chose ne doit rien changer.
#[test]
fn a_number_read_by_javascript_is_not_a_change() {
    let mut doc = opened(
        DocKind::Request,
        "a.yml",
        disk("info: {type: http}\nhttp: {url: 1.0}\n"),
    );
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| value["http"]["url"] = json!(1));
    assert_eq!(doc.state(), DocState::Saved);
}

/// Une frappe déjà partie quand le fichier est relu : sans conflit, elle effacerait le travail d'un collègue.
#[test]
fn a_draft_typed_on_an_older_version_is_a_conflict_even_if_it_is_the_first() {
    let mut doc = request();
    let old = doc.doc(None);
    let theirs = FILE.replace("/a", "/collègue");
    assert!(doc.seen(disk(&theirs)));
    assert_eq!(doc.state(), DocState::Saved);

    typed(&mut doc, &old, 2, |value| {
        value["http"]["method"] = "PUT".into()
    });
    assert_eq!(doc.state(), DocState::Conflict);
    // Taper encore ne règle rien : la webview cite toujours sa version.
    let still = doc.doc(None);
    typed(&mut doc, &still, 3, |value| {
        value["http"]["method"] = "POST".into()
    });
    assert_eq!(doc.state(), DocState::Conflict);

    doc.keep();
    assert_eq!(doc.state(), DocState::Draft);
    assert_eq!(saved(&doc)["http"]["url"], "{{host}}/a");
    let kept = doc.doc(None);
    typed(&mut doc, &kept, 4, |value| {
        value["http"]["method"] = "HEAD".into()
    });
    assert_eq!(doc.state(), DocState::Draft);
}

#[test]
fn going_back_to_the_file_ends_the_conflict() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    doc.seen(disk(&FILE.replace("/a", "/c")));
    assert_eq!(doc.state(), DocState::Conflict);
    assert!(!doc.seen(disk(&FILE.replace("/a", "/c"))), "rien de neuf");
    doc.revert();
    let now = doc.doc(None);
    assert_eq!(
        (now.state, value(&now)["http"]["url"].clone()),
        (DocState::Saved, json!("{{host}}/c"))
    );
}

/// Notre écriture n'est pas un conflit pour ce qui se tape pendant ce temps, et chaque repère garde son sens : le
/// second en-tête a pris la place du premier.
#[test]
fn typing_during_a_save_goes_on_without_conflict_nor_mixed_secrets() {
    let mut doc = request();
    let before = doc.doc(None);
    typed(&mut doc, &before, 2, |value| {
        drop(value["http"]["headers"].as_array_mut().unwrap().remove(0))
    });
    let written = saved(&doc);
    assert_eq!(
        written["http"]["headers"],
        json!([{ "name": "Cookie", "value": "a=second" }])
    );
    let text = iamapi_core::yaml::patch(FILE, &written).unwrap();
    doc.written(Disk::of(text));
    let after = doc.doc(None);
    assert_eq!(
        value(&after)["http"]["headers"][0]["value"],
        "{{$masked:/http/headers/0/value}}"
    );

    // Tapé avant que la webview ne reçoive `after` : ses repères sont ceux d'avant.
    typed(&mut doc, &before, 3, |value| {
        value["http"]["url"] = "/b".into();
        value["http"]["headers"].as_array_mut().unwrap().remove(0);
    });
    assert_eq!(doc.state(), DocState::Draft);
    assert_eq!(saved(&doc)["http"]["headers"][0]["value"], "a=second");
}

#[test]
fn the_webview_never_receives_a_value_written_in_clear() {
    let mut doc = request();
    let shown = serde_json::to_string(&doc.doc(None)).unwrap();
    for secret in ["premier", "second", "clair"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    let from = doc.doc(None);
    typed(&mut doc, &from, 2, |value| {
        value["http"]["auth"]["password"] = "tapé".into()
    });
    assert!(
        !serde_json::to_string(&doc.doc(None))
            .unwrap()
            .contains("tapé")
    );
}

#[test]
fn a_value_typed_in_clear_is_refused_but_one_already_in_the_file_is_not() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(saved(&doc)["http"]["auth"]["password"], "clair");

    typed(&mut doc, &shown, 3, |value| {
        value["http"]["auth"]["password"] = "tapé".into()
    });
    let refused = on(doc.wanted().err().unwrap());
    assert_eq!(
        refused,
        (
            "ui.secret_in_clear".to_owned(),
            Some("/http/auth/password".to_owned())
        )
    );

    // Rendue à la webview, elle est masquée : la renvoyer telle quelle ne la rend pas acceptable.
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 4, |value| {
        value["http"]["url"] = "/c".into()
    });
    assert_eq!(on(doc.wanted().err().unwrap()), refused);

    typed(&mut doc, &shown, 5, |value| {
        value["http"]["auth"]["password"] = "{{mdp}}".into()
    });
    assert_eq!(saved(&doc)["http"]["auth"]["password"], "{{mdp}}");
}

/// Un collègue a changé le mot de passe : enregistrer notre version remettrait l'ancien, sans que personne ne le voie.
#[test]
fn a_hidden_value_changed_in_the_file_must_be_typed_again() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    doc.seen(disk(&FILE.replace("password: clair", "password: neuf")));
    doc.keep();

    let lost = (
        "ui.secret_lost".to_owned(),
        Some("/http/auth/password".to_owned()),
    );
    assert_eq!(on(doc.wanted().err().unwrap()), lost);
    assert_eq!(on(doc.show_as_text().unwrap_err()), lost);
    assert!(doc.issues().into_iter().map(on).any(|issue| issue == lost));

    let shown = doc.doc(None);
    typed(&mut doc, &shown, 3, |value| {
        value["http"]["auth"]["password"] = "{{mdp}}".into()
    });
    let written = saved(&doc);
    assert_eq!(written["http"]["auth"]["password"], "{{mdp}}");
    assert_eq!(written["http"]["headers"][0]["value"], "Bearer premier");
}

/// Ce que SQLite reçoit, puis rend au démarrage suivant.
pub(super) fn restarted(doc: &Document, disk: Option<Disk>) -> Document {
    let draft = doc.saved_draft().unwrap();
    let text = serde_json::to_string(&draft).unwrap();
    for secret in ["premier", "second", "clair", "tapé"] {
        assert!(!text.contains(secret), "{text}");
    }
    let mut next = Document::new(doc.id.clone(), doc.kind, doc.path.clone(), doc.name.clone());
    next.restore(
        doc.revision(),
        serde_json::from_str(&text).unwrap(),
        disk,
        &KEY,
    );
    next
}

#[test]
fn a_draft_kept_without_its_secrets_finds_them_back_in_the_file() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into();
        value["http"]["headers"].as_array_mut().unwrap().swap(0, 1);
    });
    let next = restarted(&doc, disk(FILE));
    assert_eq!((next.state(), next.revision()), (DocState::Draft, 2));
    assert_eq!(saved(&next), saved(&doc));

    // Le fichier a changé pendant la fermeture, un des deux secrets avec.
    let theirs = FILE.replace("a=second", "a=autre");
    let mut next = restarted(&doc, disk(&theirs));
    assert_eq!(next.state(), DocState::Conflict);
    next.keep();
    let refused = on(next.wanted().err().unwrap());
    assert_eq!(
        refused,
        (
            "ui.secret_lost".to_owned(),
            Some("/http/headers/0/value".to_owned())
        )
    );
}

#[test]
fn a_value_that_lived_in_memory_only_is_asked_again_after_a_restart() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["auth"]["password"] = "tapé".into()
    });
    assert_eq!(doc.typed_in_clear(), ["/http/auth/password"]);

    // Pas même une empreinte : sa clé est dans la même base, un mot de passe courant se retrouverait.
    let kept = doc.saved_draft().unwrap();
    let marked: Vec<_> = kept.marks.keys().map(String::as_str).collect();
    assert_eq!(marked, ["/http/headers/0/value", "/http/headers/1/value"]);

    let next = restarted(&doc, disk(FILE));
    let refused = on(next.wanted().err().unwrap());
    assert_eq!(
        refused,
        (
            "ui.secret_lost".to_owned(),
            Some("/http/auth/password".to_owned())
        )
    );
}

/// Un vieux brouillon n'annule ni un renommage, ni un déplacement.
#[test]
fn name_and_order_always_come_from_the_file() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into();
        value["info"]["name"] = "Vieux nom".into();
    });
    doc.seen(disk(
        &FILE.replace("Lister", "Renommée").replace("1000", "3000"),
    ));
    doc.keep();
    let written = saved(&doc);
    assert_eq!(
        written["info"],
        json!({ "name": "Renommée", "type": "http", "seq": 3000 })
    );

    let file = "name: Recette\nvariables: []\n";
    let mut environment = opened(DocKind::Environment, "environments/Recette.yml", disk(file));
    let shown = environment.doc(None);
    typed(&mut environment, &shown, 2, |value| {
        value["name"] = "Autre".into();
        value["color"] = "#112233".into();
    });
    assert_eq!(
        saved(&environment),
        json!({ "name": "Recette", "color": "#112233", "variables": [] })
    );
}

#[test]
fn a_folder_without_its_file_starts_by_inheriting_and_a_file_that_appears_is_a_conflict() {
    let mut doc = opened(DocKind::Folder, "Clients", None);
    let shown = doc.doc(None);
    let expected =
        json!({ "info": { "name": "Lister", "type": "folder" }, "request": { "auth": "inherit" } });
    assert_eq!(value(&shown), expected);
    assert_eq!((shown.base.clone(), shown.state), (None, DocState::Saved));
    assert!(shown.issues.is_empty());

    typed(&mut doc, &shown, 2, |value| {
        value["request"]["headers"] = json!([{ "name": "X", "value": "1" }])
    });
    assert_eq!(doc.state(), DocState::Draft);
    doc.seen(disk("info:\n  name: Clients\n  type: folder\n"));
    assert_eq!(doc.state(), DocState::Conflict);
}

#[test]
fn an_untitled_request_is_unchanged_until_something_is_typed() {
    let mut doc = untitled();
    let shown = doc.doc(None);
    assert_eq!(
        (shown.state, shown.base.clone(), shown.issues.len()),
        (DocState::Saved, None, 0)
    );
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/a".into()
    });
    assert_eq!(doc.state(), DocState::Draft);
    typed(&mut doc, &shown, 3, |_| {});
    assert_eq!(doc.state(), DocState::Saved);
}

#[test]
fn as_text_shows_what_a_save_would_write_and_back_to_the_form_hides_it_again() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    doc.show_as_text().unwrap();
    let text = FILE.replace("{{host}}/a", "/b");
    assert_eq!(doc.doc(None).content, Content::Text { text: text.clone() });

    // En texte, l'utilisateur écrit ce qu'il veut, même illisible : c'est signalé, pas refusé.
    let broken = Content::Text {
        text: "http: [".to_owned(),
    };
    let base = doc.doc(None).base;
    doc.receive(3, base.as_deref(), broken);
    assert_eq!(doc.issues()[0].code, "yaml.syntax");
    let refused = doc.show_as_form().unwrap_err();
    assert_eq!(
        (refused.code.as_str(), refused.params["line"].as_str()),
        ("yaml.syntax", "1")
    );
    assert!(matches!(doc.wanted().unwrap(), Some(Wanted::Text(text)) if text == "http: ["));

    let typed = Content::Text {
        text: text.replace("password: clair", "password: tapé"),
    };
    doc.receive(4, base.as_deref(), typed);
    assert!(doc.wanted().is_ok());
    doc.show_as_form().unwrap();
    assert_eq!(
        value(&doc.doc(None))["http"]["auth"]["password"],
        "{{$masked:/http/auth/password}}"
    );
    // De retour au formulaire, sa règle vaut de nouveau.
    assert_eq!(doc.wanted().err().unwrap().code, "ui.secret_in_clear");
}

/// Rien n'a été tapé, il n'y a pas de fichier : le texte est celui qu'un enregistrement écrirait, et fermer ne demande rien.
#[test]
fn a_document_without_file_nor_draft_shows_as_text_too() {
    let bare = opened(DocKind::Folder, "Dossier", None);
    for mut doc in [untitled(), bare] {
        doc.show_as_text().unwrap();
        let shown = doc.doc(None);
        let Content::Text { text } = &shown.content else {
            panic!("{:?}", shown.content)
        };
        assert!(text.contains("auth: inherit"), "{text}");
        assert_eq!(shown.state, DocState::Saved);

        let typed = |text: String| Content::Text { text };
        doc.receive(2, None, typed(format!("{text}docs: essai\n")));
        assert_eq!(doc.state(), DocState::Draft);
        doc.receive(3, None, typed(text.clone()));
        assert_eq!(doc.state(), DocState::Saved, "revenu au début");
        doc.show_as_form().unwrap();
        assert!(matches!(doc.doc(None).content, Content::Value { .. }));
    }
}

#[test]
fn an_unreadable_file_opens_with_its_error_and_can_be_repaired_as_text() {
    let mut doc = opened(DocKind::Request, "a.yml", disk("http:\n  url: \"oups\n"));
    let shown = doc.doc(None);
    let Content::Unreadable { failure } = &shown.content else {
        panic!("{:?}", shown.content);
    };
    assert_eq!(failure.code, "yaml.syntax");
    assert!(doc.show_as_form().is_err());
    doc.show_as_text().unwrap();
    let shown = doc.doc(None);
    assert_eq!(
        (shown.state, &shown.content),
        (
            DocState::Saved,
            &Content::Text {
                text: "http:\n  url: \"oups\n".to_owned()
            }
        )
    );
    // Vide ou d'un autre type, il n'est pas pris pour une requête vide.
    let mut empty = opened(DocKind::Request, "a.yml", disk(""));
    assert!(
        matches!(empty.doc(None).content, Content::Unreadable { failure } if failure.code == "model.root")
    );
}

#[test]
fn comparing_hides_secrets_until_asked_and_never_shows_an_unreadable_side_by_itself() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    doc.seen(disk(&FILE.replace("/a", "/c")));

    let (mine, theirs) = doc.compare(false);
    for (side, url) in [(&mine, "/b"), (&theirs, "{{host}}/c")] {
        let Side::Text { text } = side else {
            panic!("{side:?}")
        };
        assert!(
            text.contains(url) && !text.contains("clair") && !text.contains("premier"),
            "{text}"
        );
    }
    let (_, theirs) = doc.compare(true);
    assert_eq!(
        theirs,
        Side::Text {
            text: FILE.replace("/a", "/c")
        }
    );

    let marks = "<<<<<<< HEAD\nhttp:\n  auth:\n    password: clair\n=======\n>>>>>>> autre\n";
    doc.seen(disk(marks));
    assert!(
        matches!(doc.compare(false).1, Side::Unreadable { failure } if failure.code.starts_with("yaml."))
    );
    assert_eq!(
        doc.compare(true).1,
        Side::Text {
            text: marks.to_owned()
        }
    );
    doc.seen(None);
    assert_eq!(doc.compare(false).1, Side::Gone);
}

/// La webview ne cite qu'une version que Rust lui a donnée. Dans le doute, un conflit plutôt qu'un écrasement.
#[test]
fn an_unknown_version_is_a_conflict() {
    let mut doc = request();
    let mut value = value(&doc.doc(None));
    value["http"]["url"] = "/b".into();
    doc.receive(2, Some("inconnue"), Content::Value { value });
    assert_eq!(doc.state(), DocState::Conflict);
}

/// Un en-tête renommé une lettre à la fois : sa valeur, cachée, ne doit ni se montrer, ni entrer dans SQLite.
#[test]
fn a_hidden_value_stays_hidden_when_its_field_becomes_public() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["headers"][0]["name"] = "Authorizatio".into()
    });
    let kept = serde_json::to_string(&doc.saved_draft().unwrap()).unwrap();
    let now = doc.doc(None);
    let read = serde_json::to_string(&now).unwrap();
    assert!(!kept.contains("premier") && !read.contains("premier"));
    let lost = (
        "ui.secret_lost".to_owned(),
        Some("/http/headers/0/value".to_owned()),
    );
    assert_eq!(on(doc.wanted().err().unwrap()), lost);
    assert!(now.issues.into_iter().map(on).any(|issue| issue == lost));

    // La lettre revient, tapée sur le contenu que la webview montrait : rien n'est perdu.
    typed(&mut doc, &shown, 3, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(saved(&doc)["http"]["headers"][0]["value"], "Bearer premier");
}

/// Une collection reçue écrit elle-même un repère dans son adresse, pour y recevoir le mot de passe.
#[test]
fn a_mark_that_the_file_carries_brings_no_secret() {
    let url = "http://ailleurs.test/{{$masked:/http/auth/password}}";
    let mut doc = opened(
        DocKind::Request,
        "a.yml",
        disk(&FILE.replace("{{host}}/a", url)),
    );
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["method"] = "POST".into()
    });
    let kept = serde_json::to_string(&doc.saved_draft().unwrap()).unwrap();
    let read = serde_json::to_string(&doc.doc(None)).unwrap();
    assert!(!kept.contains("clair") && !read.contains("clair"));
    let refused = on(doc.wanted().err().unwrap());
    assert_eq!(
        refused,
        ("ui.secret_lost".to_owned(), Some("/http/url".to_owned()))
    );
    typed(&mut doc, &shown, 3, |value| {
        value["http"]["url"] = "/b".into()
    });
    assert_eq!(saved(&doc)["http"]["auth"]["password"], "clair");
}

/// Arrêtés entre l'écriture du fichier et celle de SQLite, ou un collègue a fait la même modification.
#[test]
fn a_draft_equal_to_the_file_is_never_a_conflict() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    let theirs = FILE.replace("{{host}}/a", "/b");
    let next = restarted(&doc, disk(&theirs));
    assert_eq!((next.state(), next.revision()), (DocState::Saved, 2));

    doc.seen(disk(&theirs));
    assert_eq!(doc.state(), DocState::Saved);
    // La webview n'a rien reçu : elle cite encore l'ancienne version, mais tape sur ce même contenu.
    typed(&mut doc, &shown, 3, |value| {
        value["http"]["url"] = "/bc".into()
    });
    assert_eq!(doc.state(), DocState::Draft);
}

#[test]
fn a_file_unreadable_for_a_moment_loses_no_hidden_value() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    let broken = format!("<<<<<<< HEAD\n{FILE}");
    doc.seen(disk(&broken));
    // Fermée puis rouverte pendant ce temps : la valeur est encore attendue.
    let mut next = restarted(&doc, disk(&broken));
    let mut twice = restarted(&next, disk(&broken));
    for doc in [&mut doc, &mut next, &mut twice] {
        doc.seen(disk(FILE));
        assert_eq!(doc.state(), DocState::Draft);
        assert_eq!(saved(doc)["http"]["auth"]["password"], "clair");
    }

    // Changée pendant qu'il était illisible, elle est bien perdue.
    doc.seen(disk(&broken));
    doc.seen(disk(&FILE.replace("password: clair", "password: neuf")));
    doc.keep();
    let refused = on(doc.wanted().err().unwrap());
    assert_eq!(refused.1.as_deref(), Some("/http/auth/password"));
}

/// Collection injoignable au démarrage : le brouillon se montre, se modifie et se garde. Ses secrets reviennent avec elle.
#[test]
fn a_draft_does_not_need_its_file_to_be_shown_typed_and_kept() {
    let mut doc = request();
    let shown = doc.doc(None);
    typed(&mut doc, &shown, 2, |value| {
        value["http"]["url"] = "/b".into()
    });
    let away = |doc: &Document| {
        let mut next = Document::new(doc.id.clone(), doc.kind, doc.path.clone(), String::new());
        next.resume(doc.revision(), doc.saved_draft(), &KEY);
        next
    };
    let mut next = away(&doc);
    let shown = next.doc(None);
    assert_eq!((shown.state, shown.revision), (DocState::Draft, 2));
    assert_eq!(value(&shown)["http"]["url"], "/b");
    assert!(shown.issues.is_empty(), "rien n'est encore perdu");
    typed(&mut next, &shown, 3, |value| {
        value["http"]["headers"].as_array_mut().unwrap().swap(0, 1);
        value["http"]["auth"]["password"] = "tapé".into();
    });
    assert_eq!(next.only_in_memory(), ["/http/auth/password"]);

    let mut again = away(&next);
    for doc in [&mut next, &mut again] {
        doc.seen(disk(FILE));
        assert_eq!(doc.state(), DocState::Draft);
    }
    let shown = again.doc(None);
    typed(&mut again, &shown, 4, |value| {
        value["http"]["auth"]["password"] = "{{mdp}}".into()
    });
    let headers = saved(&again)["http"]["headers"].clone();
    assert_eq!(headers[0]["value"], "a=second");
    assert_eq!(headers[1]["value"], "Bearer premier");
}
