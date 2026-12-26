//! Deux choses au même instant : un geste et un autre programme, une frappe déjà partie, un trousseau qui attend, un second clic.

use super::bench::*;
use super::gestures::{numbered, path};
use crate::api::*;
use crate::gestures::{Step, Subject};
use crate::shell::hold;
use iamapi_core::store::RelPath as StorePath;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

fn at(path: &str) -> StorePath {
    StorePath::new(path).unwrap()
}

fn change(file: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{text}");
    fs::write(file, text.replace(from, to)).unwrap();
}

impl Bench {
    /// Relit tout de suite, sur ce fil : ce qu'un autre programme a fait est vu.
    pub fn reread(&self, collection: &Collection) {
        let space = self.shell.space(&collection.id).unwrap();
        self.shell.reread(&space);
    }

    /// Personne ne verra ce qu'un autre programme fait, comme sur un partage réseau.
    pub fn stop_watching(&self, collection: &Collection) {
        *hold(&self.shell.space(&collection.id).unwrap().watcher) = None;
    }

    fn state(&self, doc: &Doc) -> DocState {
        self.shell.doc_read(doc.id.clone()).unwrap().state
    }

    fn move_first(&self, collection: &Collection, from: &str) {
        let id = collection.id.clone();
        self.shell
            .item_move(id, path(from), path(""), None)
            .unwrap();
    }

    fn rename_to(&self, collection: &Collection, from: &str, name: &str) -> String {
        let id = collection.id.clone();
        let renamed = self.shell.item_rename(id, path(from), name.to_owned());
        renamed.unwrap().0
    }

    fn text_of(&self, doc: &Doc) -> Doc {
        self.shell.doc_as_text(doc.id.clone()).unwrap()
    }
}

/// Même document, dont la webview a changé le texte.
fn replaced(doc: &Doc, from: &str, to: &str) -> Content {
    let Content::Text { text } = &doc.content else {
        panic!("{:?}", doc.content);
    };
    assert!(text.contains(from), "{text}");
    Content::Text {
        text: text.replace(from, to),
    }
}

/// Ce que la webview tenait encore quand elle a tapé : le contenu et la version d'avant, à la révision suivante.
fn later(doc: &Doc, revision: u32) -> Doc {
    Doc {
        revision,
        ..doc.clone()
    }
}

/// Entre l'écriture de `store` et la fin du geste passe la relecture de tout l'arbre : ce qu'un collègue écrit alors n'est pas
/// notre œuvre. L'élément renommé comme un voisin renuméroté.
#[test]
fn what_another_program_writes_during_a_gesture_is_a_conflict() {
    for (from, step, file) in [
        ("R5.yml", Step::Move(None), "R1.yml"),
        ("R1.yml", Step::Rename("Neuf".to_owned()), "Neuf.yml"),
    ] {
        let bench = Bench::new();
        let collection = numbered(&bench);
        bench.stop_watching(&collection);
        let doc = bench.doc(&collection, "R1.yml");
        let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/a-moi".into());
        let space = bench.shell.space(&collection.id).unwrap();
        let subject = Subject::Item(at(from), at(""), step.clone());
        let file = bench.path("minimale").join(file);
        let done = bench.shell.gesture(&space, subject, |store| {
            let done = match &step {
                Step::Rename(name) => store.rename(&at(from), name),
                _ => store.relocate(&at(from), &at(""), None),
            };
            change(&file, "8080/", "8080/collègue");
            done
        });
        done.unwrap();
        assert_eq!(bench.state(&doc), DocState::Conflict);
        let refused = bench.save(&doc, revision).unwrap();
        assert_eq!(refused.state, DocState::Conflict);
        assert!(fs::read_to_string(&file).unwrap().contains("collègue"));
    }
}

/// La frappe ne s'arrête pas pendant un geste : la webview envoie encore le contenu d'avant. Un document en texte y porte son nom
/// et son rang ; un environnement, même en formulaire, celui de son parent.
#[test]
fn a_keystroke_sent_before_the_gesture_was_known_does_not_undo_it() {
    for has_draft in [true, false] {
        let bench = Bench::new();
        let collection = numbered(&bench);
        let old = bench.text_of(&bench.doc(&collection, "R3.yml"));
        let neighbour = bench.text_of(&bench.doc(&collection, "R1.yml"));
        if has_draft {
            for doc in [&old, &neighbour] {
                bench.confide(doc, replaced(doc, "8080/", "8080/un"));
            }
        }
        bench.rename_to(&collection, "R3.yml", "Clients");
        bench.move_first(&collection, "R5.yml");
        for doc in [&old, &neighbour] {
            let typed = replaced(doc, "8080/", "8080/deux");
            let (revision, draft) = bench.confide(&later(doc, doc.revision + 1), typed);
            assert_eq!(draft.state, DocState::Draft);
            let saved = bench.save(doc, revision).unwrap();
            assert_eq!(saved.state, DocState::Saved);
        }
        let text = fs::read_to_string(bench.path("minimale/Clients.yml")).unwrap();
        assert!(
            text.contains("name: Clients") && text.contains("8080/deux"),
            "{text}"
        );
        bench.reread(&collection);
        let expected = ["R5.yml", "R1.yml", "R2.yml", "Clients.yml", "R4.yml"];
        assert_eq!(bench.tree(&collection), expected);
    }
}

#[test]
fn a_keystroke_in_an_environment_keeps_the_new_name_of_its_parent() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let child = bench.doc(&collection, "environments/Recette.yml");
    bench.rename_to(&collection, "environments/Développement.yml", "Local");
    let (revision, draft) = bench.edit(&child, |value| value["color"] = "#112233".into());
    assert_eq!(draft.state, DocState::Draft);
    bench.save(&child, revision).unwrap();
    let text = fs::read_to_string(bench.path("boutique/environments/Recette.yml")).unwrap();
    assert!(
        text.contains("extends: Local\n") && text.contains("#112233"),
        "{text}"
    );
}

/// Une fois le geste reçu, ce que l'utilisateur écrit l'emporte, même si c'est le nom d'avant.
#[test]
fn what_is_typed_after_the_gesture_is_known_is_kept_as_typed() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let doc = bench.text_of(&bench.doc(&collection, "R3.yml"));
    bench.confide(&doc, replaced(&doc, "8080/", "8080/un"));
    bench.rename_to(&collection, "R3.yml", "Clients");
    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    let typed = replaced(&now, "name: Clients", "name: R3");
    let (revision, _) = bench.confide(&now, typed);
    bench.save(&doc, revision).unwrap();
    let text = fs::read_to_string(bench.path("minimale/Clients.yml")).unwrap();
    assert!(text.contains("name: R3"), "{text}");
}

/// Renommé par un `git pull` à l'instant : le recréer mettrait la requête en double, et l'utilisateur n'a rien confirmé.
#[test]
fn a_file_found_missing_by_the_save_itself_is_not_recreated() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    bench.stop_watching(&collection);
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let (old, new) = ["Verbe POST.yml", "Créer.yml"]
        .map(|name| bench.path("boutique/Verbes").join(name))
        .into();
    super::bench::rename(&old, &new);
    bench.forget_events();
    let refused = bench.save(&doc, revision).unwrap_err();
    assert_eq!(refused.code, "store.missing");
    assert!(!old.exists());
    // La webview l'apprend, et pose sa question au prochain enregistrement.
    assert_eq!(bench.wait_doc(&doc.id).state, DocState::Deleted);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    assert!(old.exists());
}

/// « Abandonner mes modifications » découvre que le fichier n'est plus là : la webview l'apprend aussi, sinon l'enregistrement
/// suivant le recréerait sans avoir rien demandé.
#[test]
fn a_file_found_missing_by_a_revert_is_told_and_not_recreated_unasked() {
    for is_watched in [true, false] {
        let bench = Bench::new();
        let collection = bench.open_fixture("boutique");
        if !is_watched {
            bench.stop_watching(&collection);
        }
        let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
        bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
        bench.forget_events();
        fs::remove_file(bench.path("boutique/Verbes/Verbe POST.yml")).unwrap();
        let refused = bench.shell.doc_revert(doc.id.clone()).unwrap_err();
        assert_eq!(refused.code, "store.missing");
        assert_eq!(bench.wait_doc(&doc.id).state, DocState::Deleted);
    }
}

/// Une autre commande l'a vu disparaître sans le dire : l'enregistrement se fie à ce que la webview a reçu, pas à ce que Rust sait.
#[test]
fn a_loss_the_window_never_heard_of_is_told_before_anything_is_recreated() {
    let bench = Bench::new();
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let file = folder.join("Bonjour.yml");
    let auth = "\n  auth:\n    type: bearer\n    token: sentinelle-claire\n";
    change(&file, "8080/\n", &format!("8080/{auth}"));
    let collection = bench.open(&folder);
    bench.stop_watching(&collection);
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["docs"] = json!("à moi"));
    fs::remove_file(&file).unwrap();
    let (id, name) = (collection.id.clone(), "Ailleurs".to_owned());
    let refused = (bench.shell).doc_save_as(doc.id.clone(), revision, id, path(""), name);
    assert_eq!(refused.unwrap_err().code, "ui.secret_in_clear");
    let refused = bench.save(&doc, revision).unwrap_err();
    assert_eq!(refused.code, "store.missing");
    assert!(!file.exists());
    assert_eq!(bench.wait_doc(&doc.id).state, DocState::Deleted);
}

/// Un point de montage vide n'est pas la collection : ni son premier secret, ni « c'est une copie » n'y laissent une identité, que le
/// vrai dossier n'aurait pas à son retour.
#[test]
fn an_empty_mount_point_gets_no_identity() {
    let bench = Bench::new();
    let emptied = |name: &str| {
        let folder = bench.path(name);
        rename(&folder, &bench.path(&format!("{name} démonté")));
        fs::create_dir(&folder).unwrap();
        folder
    };
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Accueil.yml");
    let folder = emptied("boutique");
    let (own, name, value) = (VariableTarget(None), "jeton".to_owned(), "x".to_owned());
    let refused = (bench.shell).variable_save(doc.id, own, name, value, true, None);
    assert_eq!(refused.unwrap_err().code, "store.not_collection");
    assert_eq!(files(&folder), Vec::<std::path::PathBuf>::new());

    let original = bench.open_fixture("minimale");
    bench.save_own_secret(
        &bench.doc(&original, "Bonjour.yml"),
        "jeton",
        "sentinelle-1",
    );
    copy(&bench.path("minimale"), &bench.path("copie"));
    let clone = bench.open(&bench.path("copie"));
    let is_asked = |heard: &Collection| {
        heard.id == clone.id && matches!(heard.state, CollectionState::Copied { .. })
    };
    bench.wait_collection(is_asked);
    let folder = emptied("copie");
    let refused = (bench.shell).collection_identify(clone.id.clone(), CopyAnswer::Copy);
    assert_eq!(refused.unwrap_err().code, "store.not_collection");
    assert_eq!(files(&folder), Vec::<std::path::PathBuf>::new());
    bench.wait_collection(is_asked);
}

/// Disque démonté dont le point de montage reste : ce qu'on y écrirait disparaîtrait à son retour.
#[test]
fn nothing_is_written_in_an_empty_mount_point() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/mon-travail".into());
    let loose = bench.shell.doc_new(None).unwrap();
    let (folder, away) = (bench.path("minimale"), bench.path("démonté"));
    rename(&folder, &away);
    fs::create_dir(&folder).unwrap();
    let id = || collection.id.clone();
    let name = || "Neuve".to_owned();
    let refused = [
        bench.save(&doc, revision).map(drop),
        bench
            .shell
            .item_create(id(), path(""), None, NewItem::Request, name())
            .map(drop),
        bench
            .shell
            .doc_save_as(loose.id.clone(), 1, id(), path(""), name())
            .map(drop),
        bench.shell.doc_revert(doc.id.clone()).map(drop),
    ];
    for refused in refused {
        assert_eq!(refused.unwrap_err().code, "store.not_collection");
    }
    assert_eq!(files(&folder), Vec::<std::path::PathBuf>::new());
    fs::remove_dir(&folder).unwrap();
    rename(&away, &folder);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    let text = fs::read_to_string(folder.join("Bonjour.yml")).unwrap();
    assert!(text.contains("url: /mon-travail"), "{text}");
}

/// Le chemin a changé sur le disque, le geste n'est pas fini : ouvrir ou abandonner chercherait l'ancien fichier.
#[test]
fn opening_and_reverting_wait_for_the_gesture() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let files = ["Verbes/Verbe POST.yml", "Verbes/Verbe PUT.yml"];
    let [open, edited] = files.map(|path| bench.doc(&collection, path));
    bench.edit(&edited, |value| value["http"]["url"] = "/x".into());
    let space = bench.shell.space(&collection.id).unwrap();
    let subject = Subject::Item(at("Verbes"), at(""), Step::Rename("Gestes".to_owned()));
    thread::scope(|scope| {
        let (shell, id) = (&bench.shell, collection.id.clone());
        let mut asked = None;
        let done = shell.gesture(&space, subject, |store| {
            let done = store.rename(&at("Verbes"), "Gestes");
            let reopened = scope.spawn(|| shell.doc_open(id, path(files[0])));
            let reverted = scope.spawn(|| shell.doc_revert(edited.id.clone()));
            thread::sleep(Duration::from_millis(100));
            asked = Some([reopened, reverted]);
            done
        });
        done.unwrap();
        let docs = asked.unwrap().map(|asked| asked.join().unwrap().unwrap());
        for (doc, before) in docs.into_iter().zip([&open, &edited]) {
            let expected = before.path.as_ref().unwrap().0.replace("Verbes", "Gestes");
            assert_eq!(
                (doc.path, doc.state),
                (Some(path(&expected)), DocState::Saved)
            );
        }
    });
    let is_lost = |event: &AppEvent| matches!(event, AppEvent::DocChanged { doc } if doc.state == DocState::Deleted);
    assert!(!bench.events().iter().any(is_lost));
}

/// Onglet retrouvé au démarrage, que personne n'a encore relu, et document rangé ailleurs : l'un croirait son fichier disparu,
/// l'autre en écrirait un second.
#[test]
fn reading_a_tab_and_saving_elsewhere_wait_for_the_gesture_too() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let other = bench.open_fixture("minimale");
    let tab = bench.doc(&collection, "Verbes/Verbe GET.yml");
    let session = Session {
        tabs: vec![super::collections::tab(&tab, false)],
        ..Session::default()
    };
    bench.shell.session_save(session).unwrap();
    let bench = bench.restarted();
    for _ in 0..2 {
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    }
    let open = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let space = bench.shell.space(&collection.id).unwrap();
    let subject = Subject::Item(at("Verbes"), at(""), Step::Rename("Gestes".to_owned()));
    thread::scope(|scope| {
        let (shell, to) = (&bench.shell, other.id.clone());
        let mut asked = None;
        let done = shell.gesture(&space, subject, |store| {
            let done = store.rename(&at("Verbes"), "Gestes");
            let read = scope.spawn(|| shell.doc_read(tab.id.clone()));
            let id = open.id.clone();
            let name = "Double".to_owned();
            let saved = scope.spawn(|| shell.doc_save_as(id, 1, to, path(""), name));
            thread::sleep(Duration::from_millis(100));
            asked = Some([read, saved]);
            done
        });
        done.unwrap();
        let [read, saved] = asked.unwrap().map(|asked| asked.join().unwrap());
        let read = read.unwrap();
        let expected = (Some(path("Gestes/Verbe GET.yml")), DocState::Saved);
        assert_eq!((read.path, read.state), expected);
        assert_eq!(saved.unwrap_err().code, "ui.internal", "il a son fichier");
    });
    assert_eq!(bench.tree(&other), ["Bonjour.yml"]);
}

/// Collection injoignable au démarrage, revenue sans ce fichier : l'enregistrement est le premier à le voir.
#[test]
fn a_file_lost_with_its_unplugged_folder_is_not_recreated_unasked() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let (folder, away) = (bench.path("minimale"), bench.path("débranchée"));
    let bench = bench.restarted_after(|| rename(&folder, &away));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    assert_eq!(bench.state(&doc), DocState::Draft);
    rename(&away, &folder);
    fs::remove_file(folder.join("Bonjour.yml")).unwrap();
    // Relue sans donner leur fichier aux brouillons déjà montrés.
    let space = bench.shell.space(&collection.id).unwrap();
    space.lock().state = CollectionState::Loading;
    drop(bench.shell.ready(&space).unwrap());
    bench.forget_events();
    assert_eq!(
        bench.save(&doc, revision).unwrap_err().code,
        "store.missing"
    );
    assert!(!folder.join("Bonjour.yml").exists());
    assert_eq!(bench.wait_doc(&doc.id).state, DocState::Deleted);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
}

/// Un double clic sur « Enregistrer ».
#[test]
fn a_document_saved_twice_at_once_gets_one_file() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.shell.doc_new(None).unwrap();
    let save = || {
        let (id, name) = (collection.id.clone(), "Neuve".to_owned());
        bench
            .shell
            .doc_save_as(doc.id.clone(), 1, id, path(""), name)
    };
    let space = bench.shell.space(&collection.id).unwrap();
    let saved = thread::scope(|scope| {
        // Les deux sont en route avant que l'un ne commence.
        let gate = space.moving.write().unwrap();
        let clicks = [scope.spawn(save), scope.spawn(save)];
        thread::sleep(Duration::from_millis(200));
        drop(gate);
        clicks.map(|click| click.join().unwrap())
    });
    assert_eq!(saved.iter().filter(|saved| saved.is_ok()).count(), 1);
    assert_eq!(bench.tree(&collection), ["Bonjour.yml", "Neuve.yml"]);
}

/// Le trousseau du système demande son mot de passe : personne ne sait quand l'utilisateur répondra.
#[test]
fn a_secret_that_waits_for_the_keyring_holds_neither_a_gesture_nor_a_save() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    bench.save_own_secret(&bench.doc(&collection, "Accueil.yml"), "j", "sentinelle-0");
    let question = bench.ring.question();
    thread::scope(|scope| {
        let asking = question.lock().unwrap();
        let bench = bench.restarted();
        let ready = |heard: &Collection| heard.state == CollectionState::Ready;
        bench.wait_collection(ready);
        let doc = bench.doc(&collection, "Accueil.yml");
        let other = bench.doc(&collection, "Verbes/Verbe POST.yml");
        let (revision, _) = bench.edit(&other, |value| value["http"]["url"] = "/x".into());
        let shell = &bench.shell.clone();
        let (id, name, value) = (doc.id.clone(), "j".to_owned(), "sentinelle-1".to_owned());
        let shell_ = shell.clone();
        let saving = scope
            .spawn(move || shell_.variable_save(id, VariableTarget(None), name, value, true, None));
        thread::sleep(Duration::from_millis(100));
        let (shell_, id) = (shell.clone(), collection.id.clone());
        let renaming =
            scope.spawn(move || shell_.item_rename(id, path("Accueil.yml"), "Seuil".to_owned()));
        let (shell_, id) = (shell.clone(), other.id.clone());
        let writing = scope.spawn(move || shell_.doc_save(id, revision, false));
        bench.until(|| renaming.is_finished() && writing.is_finished());
        assert!(!saving.is_finished());
        drop(asking);
        saving.join().unwrap().unwrap();
        // Rangé là où l'élément est maintenant.
        let kept = bench.secret(&collection, "request/Seuil.yml", "j");
        assert_eq!(kept.as_deref(), Some("sentinelle-1"));
        assert_eq!(bench.kept(&collection).len(), 1);
    });
}

/// Un onglet dont le fichier a disparu, et un autre élément qui prend sa place : ce ne sont pas les mêmes.
#[test]
fn the_draft_of_a_vanished_file_never_follows_who_takes_its_place() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let lost = bench.doc(&collection, "Accueil.yml");
    let taker = bench.doc(&collection, "Verbes/Verbe POST.yml");
    bench.save_own_secret(&lost, "jeton", "sentinelle-perdue");
    bench.save_own_secret(&taker, "jeton", "sentinelle-prenante");
    let (revision, _) = bench.edit(&lost, |value| value["http"]["url"] = "/perdu".into());
    fs::remove_file(bench.path("boutique/Accueil.yml")).unwrap();
    bench.reread(&collection);
    assert_eq!(bench.state(&lost), DocState::Deleted);

    bench.move_first(&collection, "Verbes/Verbe POST.yml");
    bench.rename_to(&collection, "Verbe POST.yml", "Accueil");
    let now = bench.shell.doc_read(lost.id.clone()).unwrap();
    assert_eq!((now.path, now.state), (None, DocState::Deleted));
    bench.rename_to(&collection, "Accueil.yml", "Suite");
    let id = || collection.id.clone();
    bench
        .shell
        .item_trash(id(), path("Suite.yml"), true)
        .unwrap();
    let gone = bench.shell.doc_read(taker.id).unwrap_err();
    assert_eq!(gone.code, "ui.doc_gone");

    // Il se range comme un document jamais enregistré, avec son secret à lui.
    let name = "Retrouvé".to_owned();
    let saved = bench
        .shell
        .doc_save_as(lost.id, revision, id(), path("Verbes"), name)
        .unwrap();
    let Content::Value { value } = &saved.content else {
        panic!()
    };
    assert_eq!(value["http"]["url"], "/perdu");
    let kept = bench.secret(&collection, "request/Verbes/Retrouvé.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-perdue"));
    assert_eq!(bench.kept(&collection).len(), 1);
}

/// Un brouillon retrouvé au démarrage, que personne n'a encore relu, garde lui aussi ses distances.
#[test]
fn a_new_item_does_not_take_the_draft_of_a_vanished_one() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let lost = bench.doc(&collection, "Accueil.yml");
    bench.edit(&lost, |value| value["http"]["url"] = "/perdu".into());
    let file = bench.path("boutique/Accueil.yml");
    let bench = bench.restarted_after(|| fs::remove_file(file).unwrap());
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    let (id, name) = (collection.id.clone(), "Accueil".to_owned());
    let created = bench
        .shell
        .item_create(id, path(""), None, NewItem::Request, name);
    let new = bench.doc(&collection, &created.unwrap().0);
    assert_ne!(new.id, lost.id);
    let now = bench.shell.doc_read(lost.id).unwrap();
    assert_eq!((now.path, now.state), (None, DocState::Deleted));
    let Content::Value { value } = &now.content else {
        panic!()
    };
    assert_eq!(value["http"]["url"], "/perdu");
}

/// Ne pas contrôler un certificat est un choix fait pour une requête, pas pour son nom.
#[test]
fn an_unchecked_certificate_is_never_inherited_by_another_request() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let id = || collection.id.clone();
    let distrust = |path: &str| {
        let doc = bench.doc(&collection, path);
        // Neuve, elle n'a pas encore d'adresse.
        let url = "https://localhost/";
        let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = url.into());
        bench.save(&doc, revision).unwrap();
        bench.verify_tls(&doc, false).unwrap();
        bench.shell.doc_close(doc.id).unwrap();
    };
    let is_checked = |path: &str| {
        let doc = bench.doc(&collection, path);
        let is_checked = bench.is_checked(&doc);
        bench.shell.doc_close(doc.id).unwrap();
        is_checked
    };
    let create = |name: &str| {
        let kind = NewItem::Request;
        bench
            .shell
            .item_create(id(), path(""), None, kind, name.to_owned())
            .unwrap()
    };
    let file = bench.path("minimale/R1.yml");
    let text = fs::read(&file).unwrap();
    distrust("R1.yml");
    bench.shell.item_trash(id(), path("R1.yml"), true).unwrap();
    // Celle d'un collègue, reçue par Git.
    fs::write(&file, text).unwrap();
    bench.reread(&collection);
    assert!(is_checked("R1.yml"), "jetée, puis une autre du même nom");
    distrust("R1.yml");
    fs::remove_file(&file).unwrap();
    bench.reread(&collection);
    create("R1");
    assert!(is_checked("R1.yml"), "une neuve du même nom");

    // Effacée par un autre programme : seule l'arrivée d'une autre à sa place dit qu'elle ne reviendra pas.
    distrust("R1.yml");
    fs::remove_file(bench.path("minimale/R1.yml")).unwrap();
    bench.reread(&collection);
    bench.rename_to(&collection, "R2.yml", "R1");
    assert!(is_checked("R1.yml"), "une autre qui prend son nom");
    distrust("R1.yml");
    bench.rename_to(&collection, "R1.yml", "R9");
    assert!(!is_checked("R9.yml"), "elle emporte son choix");
}

/// Onglet jamais relu depuis le démarrage, sans brouillon, dont le fichier a disparu : il n'en reste rien, et ce qui arrive à son
/// chemin est une autre requête, dans un autre onglet.
#[test]
fn a_lost_tab_never_read_again_does_not_become_who_takes_its_place() {
    for is_renamed in [false, true] {
        let bench = Bench::new();
        let collection = numbered(&bench);
        let [lost, taker] = ["R1.yml", "R2.yml"].map(|path| bench.doc(&collection, path));
        bench.verify_tls(&lost, false).unwrap();
        let tabs = [&lost, &taker].map(|doc| super::collections::tab(doc, false));
        let session = Session {
            tabs: tabs.into(),
            ..Session::default()
        };
        bench.shell.session_save(session).unwrap();
        let file = bench.path("minimale/R1.yml");
        let bench = bench.restarted_after(|| fs::remove_file(file).unwrap());
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        match is_renamed {
            true => drop(bench.rename_to(&collection, "R2.yml", "R1")),
            false => {
                let (id, name) = (collection.id.clone(), "R1".to_owned());
                let kind = NewItem::Request;
                let created = bench.shell.item_create(id, path(""), None, kind, name);
                assert_eq!(created.unwrap().0, "R1.yml");
            }
        }
        let new = bench.doc(&collection, "R1.yml");
        assert!(bench.is_checked(&new), "le choix était pour l'autre");
        assert_ne!(new.id, lost.id);
        assert_eq!(
            new.id == taker.id,
            is_renamed,
            "un document n'est ouvert qu'une fois"
        );
        let gone = bench.shell.doc_read(lost.id.clone()).unwrap_err();
        assert_eq!(gone.code, "ui.doc_gone");
        bench.shell.doc_close(lost.id).unwrap();
        assert_eq!(bench.shell.doc_read(new.id).unwrap().path, new.path);
    }
}

/// Rangée ailleurs, une requête emporte son choix : celle qu'un `git pull` apporte ensuite à son ancien chemin est contrôlée.
#[test]
fn an_unchecked_certificate_leaves_with_a_document_saved_elsewhere() {
    let bench = Bench::new();
    let (first, second) = (numbered(&bench), bench.open_fixture("boutique"));
    for (file, to) in [("R1.yml", &first), ("R2.yml", &second)] {
        let doc = bench.doc(&first, file);
        bench.verify_tls(&doc, false).unwrap();
        let place = bench.path("minimale").join(file);
        let text = fs::read(&place).unwrap();
        fs::remove_file(&place).unwrap();
        bench.reread(&first);
        let (id, name) = (to.id.clone(), "Ailleurs".to_owned());
        let saved = (bench.shell).doc_save_as(doc.id, doc.revision, id, path(""), name);
        assert!(!bench.is_checked(&saved.unwrap()), "elle emporte son choix");
        fs::write(&place, text).unwrap();
        bench.reread(&first);
        assert!(
            bench.is_checked(&bench.doc(&first, file)),
            "une autre, au même chemin"
        );
        let bench = &bench;
        let kept = |collection: &Collection| {
            let space = bench.shell.space(&collection.id).unwrap();
            let unchecked = space.lock().choices.unchecked.clone();
            unchecked.into_iter().map(|(path, _)| path).collect()
        };
        let [kept, left]: [Vec<_>; 2] = [kept(to), kept(&first)];
        assert!(kept.contains(&"Ailleurs.yml".to_owned()));
        assert!(!left.contains(&file.to_owned()));
    }
}

/// L'écran n'en montrait qu'un repère : l'utilisateur ne peut pas savoir qu'il l'envoie dans un autre dépôt.
#[test]
fn a_value_in_clear_does_not_follow_its_document_into_another_file() {
    let bench = Bench::new();
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let auth = "\n  auth:\n    type: bearer\n    token: sentinelle-claire\n";
    change(
        &folder.join("Bonjour.yml"),
        "8080/\n",
        &format!("8080/{auth}"),
    );
    let first = bench.open(&folder);
    let second = bench.open_fixture("boutique");
    for has_draft in [false, true] {
        let mut doc = bench.doc(&first, "Bonjour.yml");
        if has_draft {
            doc.revision = bench.edit(&doc, |value| value["docs"] = json!("à moi")).0;
        }
        let file = folder.join("Bonjour.yml");
        let text = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        bench.reread(&first);
        let (id, name) = (second.id.clone(), "Jeton".to_owned());
        let refused = bench
            .shell
            .doc_save_as(doc.id.clone(), doc.revision, id, path(""), name)
            .unwrap_err();
        let expected = ("ui.secret_in_clear", Some("/http/auth/token"));
        assert_eq!((refused.code.as_str(), refused.field.as_deref()), expected);
        assert!(!bench.path("boutique/Jeton.yml").exists());
        fs::write(&file, text).unwrap();
        bench.reread(&first);
    }
}
