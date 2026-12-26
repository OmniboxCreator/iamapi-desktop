//! Enregistrer ce qui n'a pas, ou plus, de fichier.

use super::bench::*;
use crate::api::*;
use serde_json::json;
use std::fs;

fn read(bench: &Bench, path: &str) -> String {
    fs::read_to_string(bench.path(path)).unwrap()
}

fn target(path: &str) -> VariableTarget {
    VariableTarget(Some(RelPath(path.to_owned())))
}

/// Ouvre `minimale`, avec un dossier que rien ne décrit et une requête commentée dedans.
fn with_a_bare_folder(bench: &Bench) -> Collection {
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    fs::create_dir(folder.join("Clients")).unwrap();
    let text = read(bench, "minimale/Bonjour.yml");
    let text = text.replace("http:\n", "# à relire par Zoé\nhttp:\n");
    fs::write(folder.join("Clients/Liste.yml"), text).unwrap();
    bench.open(&folder)
}

fn save_as(
    bench: &Bench,
    doc: &Doc,
    revision: u32,
    to: (&Collection, &str, &str),
) -> Result<Doc, Failure> {
    let (collection, parent, name) = to;
    let parent = RelPath(parent.to_owned());
    let id = collection.id.clone();
    bench
        .shell
        .doc_save_as(doc.id.clone(), revision, id, parent, name.to_owned())
}

/// Sans `auth`, le fichier qui naît couperait l'authentification de toutes les requêtes du dossier.
#[test]
fn saving_a_folder_for_the_first_time_creates_its_settings() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients");
    assert_eq!((doc.state, &doc.base), (DocState::Saved, &None));
    // Rien de changé : rien ne s'écrit.
    bench.save(&doc, doc.revision).unwrap();
    assert!(!bench.path("minimale/Clients/folder.yml").exists());

    let (revision, _) = bench.edit(&doc, |value| value["docs"] = "neuf".into());
    let saved = bench.save(&doc, revision).unwrap();
    assert_eq!(saved.state, DocState::Saved);
    let text = read(&bench, "minimale/Clients/folder.yml");
    let expected =
        "info:\n  name: Clients\n  type: folder\n\nrequest:\n  auth: inherit\n\ndocs: neuf\n";
    assert_eq!(text, expected);
}

/// Tapé pendant le premier enregistrement : la webview ne sait pas encore que le fichier existe.
#[test]
fn what_is_typed_during_a_first_save_is_not_a_conflict() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients");
    let (revision, _) = bench.edit(&doc, |value| value["docs"] = "neuf".into());
    bench.save(&doc, revision).unwrap();
    let later = saved_as(&doc, revision);
    assert_eq!(later.base, None);
    let (revision, draft) = bench.edit(&later, |value| value["docs"] = "suite".into());
    assert_eq!(draft.state, DocState::Draft);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    assert!(read(&bench, "minimale/Clients/folder.yml").contains("docs: suite"));
}

/// Un collègue vient de créer le même : il n'est pas remplacé.
#[test]
fn a_first_save_never_replaces_a_file_that_appeared() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients");
    let (revision, _) = bench.edit(&doc, |value| value["docs"] = "le mien".into());
    let theirs = "info:\n  name: Clients\n  type: folder\ndocs: le sien\n";
    fs::write(bench.path("minimale/Clients/folder.yml"), theirs).unwrap();
    let refused = bench.save(&doc, revision).unwrap();
    assert_eq!(refused.state, DocState::Conflict);
    assert_eq!(read(&bench, "minimale/Clients/folder.yml"), theirs);
}

#[test]
fn a_variable_can_be_declared_in_a_folder_without_settings() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients/Liste.yml");
    let save = |name: &str, value: &str, secret| {
        let (name, value) = (name.to_owned(), value.to_owned());
        let id = doc.id.clone();
        (bench.shell).variable_save(id, target("Clients"), name, value, secret, None)
    };
    save("page", "2", false).unwrap();
    save("jeton", "sentinelle-j", true).unwrap();
    let text = read(&bench, "minimale/Clients/folder.yml");
    assert!(text.contains("auth: inherit"), "{text}");
    assert!(
        text.contains("- name: page\n      value: \"2\"\n"),
        "{text}"
    );
    assert!(
        text.contains("- secret: true\n      name: jeton\n"),
        "{text}"
    );
    let kept = bench.secret(&collection, "folder/Clients", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-j"));
}

/// La webview demande avant ; ensuite, le fichier revient tel qu'il était, avec ce que le brouillon y change.
#[test]
fn a_deleted_file_comes_back_with_its_comments() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients/Liste.yml");
    let file = bench.path("minimale/Clients/Liste.yml");
    let before = fs::read_to_string(&file).unwrap();
    // Personne n'y a touché : à l'octet près.
    fs::remove_file(&file).unwrap();
    bench.reread(&collection);
    assert_eq!(bench.save(&doc, 1).unwrap().state, DocState::Saved);
    assert_eq!(fs::read_to_string(&file).unwrap(), before);

    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    fs::remove_file(&file).unwrap();
    bench.reread(&collection);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(after, before.replace("method: GET", "method: PUT"));
}

#[test]
fn a_document_without_its_folder_is_saved_somewhere_else() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients/Liste.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-j");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    fs::remove_dir_all(bench.path("minimale/Clients")).unwrap();
    bench.reread(&collection);
    assert_eq!(
        bench.save(&doc, revision).unwrap_err().code,
        "ui.parent_missing"
    );
    let saved = save_as(&bench, &doc, revision, (&collection, "", "Liste")).unwrap();
    assert_eq!(saved.id, doc.id);
    assert_eq!(saved.path, Some(RelPath("Liste.yml".to_owned())));
    assert_eq!(
        (saved.state, saved.name.as_str()),
        (DocState::Saved, "Liste")
    );
    let text = read(&bench, "minimale/Liste.yml");
    for line in ["name: Liste", "method: PUT", "# à relire par Zoé"] {
        assert!(text.contains(line), "{line} dans {text}");
    }
    let kept = [("request/Liste.yml".to_owned(), "jeton".to_owned())];
    assert_eq!(bench.kept(&collection), kept);
    assert_eq!(bench.doc(&collection, "Liste.yml").id, doc.id);
}

/// Toute la collection a disparu, débranchée peut-être : ce n'est pas le moment de ranger ailleurs.
#[test]
fn a_vanished_collection_does_not_ask_for_another_folder() {
    let bench = Bench::new();
    let collection = with_a_bare_folder(&bench);
    let doc = bench.doc(&collection, "Clients/Liste.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    let (folder, away) = (bench.path("minimale"), bench.path("débranchée"));
    super::bench::rename(&folder, &away);
    let refused = bench.save(&doc, revision).unwrap_err();
    assert_ne!(refused.code, "ui.parent_missing");
    assert!(!folder.exists());
    super::bench::rename(&away, &folder);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    assert!(read(&bench, "minimale/Clients/Liste.yml").contains("method: PUT"));
}

#[test]
fn a_request_without_a_collection_gets_its_first_file() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-j");
    let (revision, _) = bench.edit(&doc, |value| {
        value["http"]["url"] = "https://exemple.test/clients".into();
        // La webview en ajoute en relisant l'adresse.
        value["http"]["params"] = json!([]);
    });
    bench.verify_tls(&doc, false).unwrap();
    let stale = save_as(&bench, &doc, revision + 1, (&collection, "", "Clients"));
    assert_eq!(stale.unwrap_err().code, "ui.doc_stale");

    let saved = save_as(&bench, &doc, revision, (&collection, "", "Clients")).unwrap();
    assert!(!bench.is_checked(&saved), "le choix de ce poste suit");
    let expected = (Some(collection.id.clone()), DocState::Saved, revision);
    assert_eq!((saved.collection, saved.state, saved.revision), expected);
    assert_eq!(
        read(&bench, "minimale/Clients.yml"),
        "info:\n  name: Clients\n  type: http\n  seq: 1001\n\nhttp:\n  method: GET\n  \
         url: https://exemple.test/clients\n  auth: inherit\n"
    );
    let kept = [("request/Clients.yml".to_owned(), "jeton".to_owned())];
    assert_eq!(bench.kept(&collection), kept);
    let own = bench.shell.own_owner().unwrap();
    let left = bench.shell.vault(|vault| vault.names(&own)).unwrap();
    assert_eq!(left, [], "une seule fois");

    // La frappe suivante, partie de l'ancien contenu, est un brouillon de ce fichier.
    let (revision, draft) = bench.edit(&saved_as(&doc, revision), |value| {
        value["http"]["method"] = "PUT".into()
    });
    assert_eq!(draft.state, DocState::Draft);
    let bench = bench.restarted();
    let again = bench.doc(&collection, "Clients.yml");
    assert!(!bench.is_checked(&again));
    let expected = (doc.id, DocState::Draft, revision);
    assert_eq!((again.id, again.state, again.revision), expected);
}

/// Ce que la webview tenait pour ce document avant de recevoir la réponse.
fn saved_as(doc: &Doc, revision: u32) -> Doc {
    Doc {
        revision,
        ..doc.clone()
    }
}

/// Même règle que pour enregistrer : le fichier irait dans un dépôt.
#[test]
fn a_value_typed_in_clear_is_not_written_by_a_first_save() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.shell.doc_new(None).unwrap();
    let (revision, _) = bench.edit(&doc, |value| {
        value["http"]["auth"] = json!({ "type": "bearer", "token": "sentinelle-9f3" })
    });
    let refused = save_as(&bench, &doc, revision, (&collection, "", "A")).unwrap_err();
    let expected = ("ui.secret_in_clear", Some("/http/auth/token"));
    assert_eq!((refused.code.as_str(), refused.field.as_deref()), expected);
    assert!(!bench.path("minimale/A.yml").exists());
    assert!(bench.holding("sentinelle").is_empty());
    // Le document reste où il était.
    let again = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!((again.collection, again.state), (None, DocState::Draft));
}

/// Un document qui a son fichier n'en gagne pas un second.
#[test]
fn a_document_that_has_its_file_is_not_saved_elsewhere() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let refused = save_as(&bench, &doc, doc.revision, (&collection, "", "Bis"));
    assert_eq!(refused.unwrap_err().code, "ui.internal");
    assert_eq!(bench.tree(&collection), ["Bonjour.yml"]);
}

/// D'une collection à l'autre, chacune ayant ses propres secrets.
#[test]
fn a_request_can_be_saved_in_another_collection() {
    let bench = Bench::new();
    let first = bench.open_fixture("minimale");
    let second = bench.open_fixture("boutique");
    let doc = bench.shell.doc_new(Some(first.id.clone())).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-j");
    let saved = save_as(&bench, &doc, 1, (&second, "Verbes", "Neuve")).unwrap();
    assert_eq!(saved.collection, Some(second.id.clone()));
    let kept = bench.secret(&second, "request/Verbes/Neuve.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-j"));
    assert_eq!(bench.kept(&first), []);
    // L'ancienne se ferme : plus rien n'y est ouvert.
    bench.shell.collection_close(first.id).unwrap();
    assert_eq!(bench.shell.doc_read(doc.id).unwrap().state, DocState::Saved);
}
