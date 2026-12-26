//! Les documents sur de vrais fichiers : ce qui s'écrit, et ce qui ne s'écrase pas.

use super::bench::*;
use crate::api::*;
use crate::documents::read_documents;
use std::fs;
use std::sync::Arc;

/// Lignes ajoutées ou retirées entre deux textes.
fn changed(before: &str, after: &str) -> Vec<String> {
    let only = |sign: &str, from: &str, other: &str| {
        let lines = from
            .lines()
            .filter(|line| !other.lines().any(|kept| kept == *line));
        lines
            .map(|line| format!("{sign}{}", line.trim()))
            .collect::<Vec<_>>()
    };
    [only("-", before, after), only("+", after, before)].concat()
}

#[test]
fn saving_changes_one_line_and_undoing_gives_the_file_back() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let file = bench.path("boutique/Verbes/Verbe POST.yml");
    let before = fs::read_to_string(&file).unwrap();
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let (revision, draft) = bench.edit(&doc, |value| {
        value["http"]["url"] = "{{host}}/articles/43".into()
    });
    assert_eq!(draft.state, DocState::Draft);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        before,
        "un brouillon ne touche pas au fichier"
    );

    assert_eq!(
        bench.save(&doc, revision + 1).unwrap_err().code,
        "ui.doc_stale"
    );
    let saved = bench.save(&doc, revision).unwrap();
    assert_eq!((saved.state, saved.revision), (DocState::Saved, revision));
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(
        changed(&before, &after),
        [
            r#"-url: "{{host}}/articles/42""#,
            r#"+url: "{{host}}/articles/43""#
        ]
    );

    let (revision, _) = bench.edit(&saved, |value| {
        value["http"]["url"] = "{{host}}/articles/42".into()
    });
    assert_eq!(bench.save(&saved, revision).unwrap().state, DocState::Saved);
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    // Enregistré, le brouillon quitte aussi SQLite.
    assert!(bench.restarted().startup.session.tabs.is_empty());
}

/// Deux documents ouverts sur la même collection, dont un qui n'a rien à enregistrer.
#[test]
fn saving_without_a_change_does_not_touch_the_file() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let file = bench.path("minimale/Bonjour.yml");
    let date = || fs::metadata(&file).unwrap().modified().unwrap();
    let before = date();
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (revision, draft) = bench.edit(&doc, |_| {});
    assert_eq!(draft.state, DocState::Saved);
    bench.save(&doc, revision).unwrap();
    assert_eq!(date(), before);
    assert!(!bench.path("minimale/iamapi.json").exists());
}

#[test]
fn a_file_changed_elsewhere_is_never_overwritten() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let file = bench.path("minimale/Bonjour.yml");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    let theirs = fs::read_to_string(&file)
        .unwrap()
        .replace("8080/", "8080/collègue");
    fs::write(&file, &theirs).unwrap();

    let refused = bench.save(&doc, revision).unwrap();
    assert_eq!(refused.state, DocState::Conflict);
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);

    let kept = bench.shell.doc_keep(doc.id.clone()).unwrap();
    assert_eq!(kept.state, DocState::Draft);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    // Notre version, telle qu'elle était à l'écran : ni fusion, ni mélange.
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("method: PUT") && !text.contains("collègue"),
        "{text}"
    );
}

#[test]
fn taking_the_disk_version_drops_the_draft_for_good() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    let file = bench.path("minimale/Bonjour.yml");
    let theirs = fs::read_to_string(&file)
        .unwrap()
        .replace("8080/", "8080/collègue");
    fs::write(&file, theirs).unwrap();
    let doc = bench.shell.doc_revert(doc.id).unwrap();
    let Content::Value { value } = &doc.content else {
        panic!()
    };
    assert_eq!(
        (doc.state, &value["http"]["method"]),
        (DocState::Saved, &"GET".into())
    );
    assert_eq!(value["http"]["url"], "http://127.0.0.1:8080/collègue");
    let bench = bench.restarted();
    assert!(
        bench.startup.session.tabs.is_empty(),
        "le brouillon ne renaît pas"
    );
}

/// Enregistrer ne se fait pas passer pour une modification venue d'ailleurs.
#[test]
fn our_own_save_is_not_announced_as_a_change_of_the_document() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PATCH".into());
    bench.forget_events();
    bench.save(&doc, revision).unwrap();
    bench.wait(|event| matches!(event, AppEvent::TreeChanged { .. }).then_some(()));
    let tree = bench.shell.collection_tree(collection.id).unwrap();
    let node = tree
        .iter()
        .find(|node| node.path.0 == "Verbes/Verbe POST.yml")
        .unwrap();
    assert_eq!(node.method, "PATCH");
    assert!(
        !bench
            .events()
            .iter()
            .any(|event| matches!(event, AppEvent::DocChanged { .. }))
    );
}

/// Sur un partage lent, une relecture commencée avant un enregistrement finit après lui : elle ne le défait pas.
#[test]
fn a_reading_started_before_a_save_does_not_undo_it() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let space = bench.shell.space(&collection.id).unwrap();
    let (store, turn) = {
        let inside = space.lock();
        (Arc::clone(inside.store.as_ref().unwrap()), inside.turn)
    };
    let read = read_documents(&space, &store).unwrap();
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/neuf".into());
    bench.save(&doc, revision).unwrap();
    bench.forget_events();
    assert_eq!(bench.shell.adopt(&space, turn, read), Some(false));
    let is_undone = |event: &AppEvent| matches!(event, AppEvent::DocChanged { .. });
    assert!(!bench.events().iter().any(is_undone));
    let Content::Value { value } = bench.shell.doc_read(doc.id).unwrap().content else {
        panic!()
    };
    assert_eq!(value["http"]["url"], "/neuf");
}

#[test]
fn the_draft_of_a_parent_tells_that_variables_changed() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    for path in ["", "Verbes", "environments/Recette.yml"] {
        let doc = bench.doc(&collection, path);
        bench.forget_events();
        let (revision, draft) = bench.edit(&doc, |value| value["docs"] = "neuf".into());
        assert_eq!(draft.state, DocState::Draft, "{path}");
        bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
        assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    }
    let file = fs::read_to_string(bench.path("boutique/Verbes/folder.yml")).unwrap();
    assert!(file.contains("docs: neuf"), "{file}");
}

#[test]
fn only_what_the_tree_shows_can_be_opened() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    fs::write(bench.path("boutique/.caché.yml"), "http: {}").unwrap();
    fs::write(bench.path("voisin.yml"), "http: {}").unwrap();
    for path in [
        ".caché.yml",
        "../voisin.yml",
        "fichiers/notice.txt",
        "iamapi.json",
        "Verbes/folder.yml",
        "absent.yml",
        "/etc/passwd",
    ] {
        let refused = bench
            .shell
            .doc_open(collection.id.clone(), RelPath(path.to_owned()));
        assert_eq!(refused.unwrap_err().code, "store.missing", "{path}");
    }
    // Arrivé depuis la dernière lecture de l'arbre : il s'ouvre sans attendre.
    copy(&fixture("minimale"), &bench.path("boutique/Verbes"));
    assert_eq!(bench.doc(&collection, "Verbes/Bonjour.yml").name, "Bonjour");
}

#[test]
fn a_document_is_opened_once() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let again = bench.doc(&collection, "Bonjour.yml");
    assert_eq!((again.id, again.state), (doc.id, DocState::Draft));
}

#[test]
fn a_text_the_form_cannot_write_can_still_be_saved_as_text() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let doc = bench.shell.doc_as_text(doc.id).unwrap();
    let Content::Text { text } = &doc.content else {
        panic!()
    };
    let broken = format!("{text}# à finir\nhttp: [");
    let (revision, draft) = bench.confide(
        &doc,
        Content::Text {
            text: broken.clone(),
        },
    );
    assert_eq!(draft.issues[0].code, "yaml.duplicate_key");
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    assert_eq!(
        fs::read_to_string(bench.path("minimale/Bonjour.yml")).unwrap(),
        broken
    );
    // Il reste ouvert en texte, même après un redémarrage.
    let tab = Tab {
        doc: doc.id.clone(),
        collection: doc.collection,
        path: doc.path,
        name: doc.name,
        method: String::new(),
        temporary: false,
    };
    bench
        .shell
        .session_save(Session {
            tabs: vec![tab],
            ..Session::default()
        })
        .unwrap();
    let bench = bench.restarted();
    assert_eq!(
        bench.shell.doc_read(doc.id).unwrap().content,
        Content::Text { text: broken }
    );
}

/// Gardé sur ce poste pour cette requête, jamais dans le fichier.
#[test]
fn an_unchecked_certificate_is_remembered_outside_the_collection() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let file = bench.path("minimale/Bonjour.yml");
    let before = fs::read(&file).unwrap();
    let doc = bench.doc(&collection, "Bonjour.yml");
    assert!(bench.is_checked(&doc));
    bench.verify_tls(&doc, false).unwrap();
    assert!(!bench.is_checked(&doc));
    bench.shell.doc_close(doc.id).unwrap();
    let bench = bench.restarted();
    let doc = bench.doc(&collection, "Bonjour.yml");
    assert!(!bench.is_checked(&doc));
    bench.verify_tls(&doc, true).unwrap();
    bench.shell.doc_close(doc.id).unwrap();
    assert!(bench.is_checked(&bench.doc(&collection, "Bonjour.yml")));
    assert_eq!(fs::read(&file).unwrap(), before);
}
