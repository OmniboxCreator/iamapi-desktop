//! Gestes sur l'arbre : ce qui change sur le disque, et tout ce qui suit l'élément.

use super::bench::*;
use super::collections::tab;
use crate::api::*;
use crate::documents::read_documents;
use crate::gestures::{Step, Subject};
use iamapi_core::store::RelPath as StorePath;
use serde_json::Value;
use std::fs;
use std::thread;

pub(super) fn path(path: &str) -> RelPath {
    RelPath(path.to_owned())
}

fn value(doc: &Doc) -> &Value {
    match &doc.content {
        Content::Value { value } => value,
        content => panic!("{content:?}"),
    }
}

/// Fermée pendant que ce geste attendait son tour, ou rouverte depuis : ce qu'il y changerait ne se verrait pas.
#[test]
fn a_gesture_whose_collection_was_closed_changes_nothing() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let root = bench.path("minimale");
    let before = files(&root);
    let space = bench.shell.space(&collection.id).unwrap();
    bench.shell.collection_close(collection.id).unwrap();
    for is_open_again in [false, true] {
        if is_open_again {
            bench.open(&root);
        }
        let from = StorePath::new("Bonjour.yml").unwrap();
        let step = Step::Rename("Salut".to_owned());
        let subject = Subject::Item(from.clone(), from.parent(), step);
        let late = bench
            .shell
            .gesture(&space, subject, |store| store.rename(&from, "Salut"));
        assert_eq!(late.unwrap_err().code, "ui.internal");
        assert_eq!(files(&root), before);
    }
}

impl Bench {
    fn rename(&self, collection: &Collection, from: &str, name: &str) -> Result<String, Failure> {
        let id = collection.id.clone();
        let renamed = self.shell.item_rename(id, path(from), name.to_owned());
        renamed.map(|path| path.0)
    }

    fn move_to(
        &self,
        collection: &Collection,
        from: &str,
        to: &str,
        after: Option<&str>,
    ) -> String {
        let id = collection.id.clone();
        let moved = self
            .shell
            .item_move(id, path(from), path(to), after.map(path));
        moved.unwrap().0
    }

    fn trash(&self, collection: &Collection, from: &str, forget: bool) -> Result<(), Failure> {
        let id = collection.id.clone();
        self.shell.item_trash(id, path(from), forget)
    }

    fn create(&self, collection: &Collection, to: &str, kind: NewItem, name: &str) -> String {
        let id = collection.id.clone();
        let created = self
            .shell
            .item_create(id, path(to), None, kind, name.to_owned());
        created.unwrap().0
    }
}

/// Collection de cinq requêtes numérotées comme le fait Bruno : de 1 à 5, sans intervalle.
pub(super) fn numbered(bench: &Bench) -> Collection {
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let text = fs::read_to_string(folder.join("Bonjour.yml")).unwrap();
    fs::remove_file(folder.join("Bonjour.yml")).unwrap();
    for rank in 1..=5 {
        let text = text.replace("seq: 1", &format!("seq: {rank}"));
        let text = text.replace("name: Bonjour", &format!("name: R{rank}"));
        fs::write(folder.join(format!("R{rank}.yml")), text).unwrap();
    }
    bench.open(&folder)
}

#[test]
fn a_new_item_is_created_where_it_was_asked() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let id = || collection.id.clone();
    let (name, kind) = ("Une: neuve".to_owned(), NewItem::Request);
    let after = Some(path("R2.yml"));
    bench.forget_events();
    let created = bench.shell.item_create(id(), path(""), after, kind, name);
    let created = created.unwrap();
    assert_eq!(created.0, "Une- neuve.yml");
    let expected = [
        "R1.yml",
        "R2.yml",
        "Une- neuve.yml",
        "R3.yml",
        "R4.yml",
        "R5.yml",
    ];
    assert_eq!(bench.tree(&collection), expected);
    bench.wait(|event| matches!(event, AppEvent::TreeChanged { .. }).then_some(()));
    let doc = bench.doc(&collection, &created.0);
    assert_eq!(
        (doc.name.as_str(), doc.state),
        ("Une: neuve", DocState::Saved)
    );
    assert_eq!(value(&doc)["http"]["auth"], "inherit");

    let folder = bench.create(&collection, "", NewItem::Folder, "Clients");
    let inside = bench.create(&collection, &folder, NewItem::Folder, "Clients");
    assert_eq!(
        (folder.as_str(), inside.as_str()),
        ("Clients", "Clients/Clients")
    );
    let text = fs::read_to_string(bench.path("minimale/Clients/folder.yml")).unwrap();
    assert!(text.contains("auth: inherit"), "{text}");
    assert_eq!(
        bench.create(&collection, "", NewItem::Folder, "clients"),
        "clients (2)"
    );
}

/// Il ignore la place demandée, et le menu l'apprend aussitôt.
#[test]
fn a_new_environment_goes_among_the_environments() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let created = bench.create(&collection, "absent", NewItem::Environment, "Recette: EU");
    assert_eq!(created, "environments/Recette- EU.yml");
    let now = bench.wait_collection(|heard| !heard.environments.is_empty());
    assert_eq!(now.environments[0].path.0, created);
    let text = fs::read_to_string(bench.path("minimale").join(&created)).unwrap();
    assert_eq!(text, "name: Recette- EU\nvariables: []\n");
}

#[test]
fn a_renamed_request_keeps_its_draft_and_saves_in_its_new_file() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let doc = bench.doc(&collection, "R3.yml");
    let other = bench.doc(&collection, "R4.yml");
    bench.verify_tls(&doc, false).unwrap();
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/brouillon".into());
    bench.forget_events();
    assert_eq!(
        bench.rename(&collection, "R3.yml", "Clients").unwrap(),
        "Clients.yml"
    );
    let now = bench.wait_doc(&doc.id);
    assert_eq!(
        (now.path.clone(), now.name.as_str()),
        (Some(path("Clients.yml")), "Clients")
    );
    assert_eq!((now.state, now.revision), (DocState::Draft, revision));
    assert_eq!(value(&now)["http"]["url"], "/brouillon");
    let is_other =
        |event: &AppEvent| matches!(event, AppEvent::DocChanged { doc } if doc.id == other.id);
    assert!(
        !bench.events().iter().any(is_other),
        "les autres n'ont pas changé"
    );

    // Une frappe partie de l'ancienne version n'est pas un conflit.
    let (revision, draft) = bench.edit(&saved(&doc, revision), |value| {
        value["http"]["url"] = "/suite".into()
    });
    assert_eq!(draft.state, DocState::Draft);
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    assert!(!bench.path("minimale/R3.yml").exists());
    let text = fs::read_to_string(bench.path("minimale/Clients.yml")).unwrap();
    assert!(
        text.contains("name: Clients") && text.contains("url: /suite"),
        "{text}"
    );
    // Le choix du certificat suit aussi : il vaut pour l'élément, pas pour son nom.
    bench.shell.doc_close(doc.id).unwrap();
    assert!(!bench.is_checked(&bench.doc(&collection, "Clients.yml")));
}

/// Ce que la webview tenait avant d'apprendre le geste.
fn saved(doc: &Doc, revision: u32) -> Doc {
    Doc {
        revision,
        ..doc.clone()
    }
}

/// Dossiers, requêtes, sous-dossiers : tous changent de chemin, et leurs brouillons s'enregistrent là où ils sont.
#[test]
fn a_folder_takes_every_document_inside_it_along() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let files = [
        "Étage 1",
        "Étage 1/En haut.yml",
        "Étage 1/Étage 2 – à côté/Au milieu.yml",
    ];
    let docs = files.map(|path| bench.doc(&collection, path));
    for doc in &docs {
        bench.edit(doc, |value| value["docs"] = "à moi".into());
    }
    assert_eq!(bench.rename(&collection, "Étage 1", "Rez").unwrap(), "Rez");
    let expected = files.map(|path| path.replacen("Étage 1", "Rez", 1));
    for (doc, expected) in docs.iter().zip(expected) {
        let now = bench.wait_doc(&doc.id);
        let state = (now.path, now.state);
        assert_eq!(state, (Some(path(&expected)), DocState::Draft));
        assert_eq!(
            bench.save(doc, now.revision).unwrap().state,
            DocState::Saved
        );
        let file = bench.path("boutique").join(expected);
        let file = match file.is_dir() {
            true => file.join("folder.yml"),
            false => file,
        };
        assert!(fs::read_to_string(file).unwrap().contains("docs: à moi"));
    }
}

/// Onglets retrouvés au démarrage, que personne n'a encore relus. Un dossier voisin commence par le même nom.
#[test]
fn tabs_that_were_never_read_follow_too() {
    let bench = Bench::new();
    copy(&fixture("boutique"), &bench.path("boutique"));
    copy(&fixture("minimale"), &bench.path("boutique/Étage 10"));
    let collection = bench.open(&bench.path("boutique"));
    let inside = "Étage 1/Étage 2 – à côté/Étage 3/Tout au fond.yml";
    let docs = [inside, "Étage 10/Bonjour.yml"].map(|path| bench.doc(&collection, path));
    let [unread, near] = &docs;
    let session = Session {
        tabs: docs.iter().map(|doc| tab(doc, false)).collect(),
        ..Session::default()
    };
    bench.shell.session_save(session).unwrap();

    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    bench.rename(&collection, "Étage 1", "Rez").unwrap();
    let now = bench.wait_doc(&unread.id).path;
    assert_eq!(now, Some(path(&inside.replacen("Étage 1", "Rez", 1))));
    let path_of = |bench: &Bench, doc: &Doc| bench.shell.doc_read(doc.id.clone()).unwrap().path;
    assert_eq!(path_of(&bench, near), near.path);
    let bench = bench.restarted();
    assert_eq!(path_of(&bench, unread), now);
}

/// Mettre une requête en tête d'un niveau numéroté de 1 à N récrit tous les autres.
#[test]
fn renumbered_neighbours_do_not_put_their_drafts_in_conflict() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let form = bench.doc(&collection, "R1.yml");
    let (typed, _) = bench.edit(&form, |value| value["http"]["url"] = "/un".into());
    // En texte, le brouillon porte aussi l'ordre : enregistré tel quel, il déferait le geste.
    let text = bench
        .shell
        .doc_as_text(bench.doc(&collection, "R2.yml").id)
        .unwrap();
    let Content::Text { text: content } = &text.content else {
        panic!()
    };
    let content = Content::Text {
        text: content.replace("8080/", "8080/deux # note"),
    };
    let (written, _) = bench.confide(&text, content);
    // Changé par un collègue juste avant, sans que personne ne l'ait encore vu : c'est un vrai conflit.
    let clash = bench.doc(&collection, "R3.yml");
    bench.edit(&clash, |value| value["http"]["url"] = "/trois".into());
    let file = bench.path("minimale/R3.yml");
    let theirs = fs::read_to_string(&file)
        .unwrap()
        .replace("8080/", "8080/collègue");
    fs::write(&file, theirs).unwrap();

    bench.move_to(&collection, "R5.yml", "", None);
    let expected = ["R5.yml", "R1.yml", "R2.yml", "R3.yml", "R4.yml"];
    assert_eq!(bench.tree(&collection), expected);
    let state = |doc: &Doc| bench.shell.doc_read(doc.id.clone()).unwrap().state;
    assert_eq!(state(&form), DocState::Draft);
    assert_eq!(state(&text), DocState::Draft);
    assert_eq!(state(&clash), DocState::Conflict);
    assert_eq!(bench.save(&form, typed).unwrap().state, DocState::Saved);
    assert_eq!(bench.save(&text, written).unwrap().state, DocState::Saved);
    let kept = fs::read_to_string(&file).unwrap();
    assert!(kept.contains("8080/collègue"), "{kept}");
    let text = fs::read_to_string(bench.path("minimale/R2.yml")).unwrap();
    assert!(text.contains("8080/deux # note"), "{text}");
    bench.reread(&collection);
    assert_eq!(
        bench.tree(&collection),
        expected,
        "l'ordre a survécu aux enregistrements"
    );
}

/// Un collègue range l'arbre dans Bruno, qui renumérote tout : nom et ordre ne sont jamais repris d'un brouillon.
#[test]
fn a_new_order_from_elsewhere_is_not_a_conflict_but_a_new_content_is() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let doc = bench.doc(&collection, "R1.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/un".into());
    let file = bench.path("minimale/R1.yml");
    let change = |from: &str, to: &str| {
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(from), "{text}");
        fs::write(&file, text.replace(from, to)).unwrap();
        bench
            .shell
            .reread(&bench.shell.space(&collection.id).unwrap());
        bench.shell.doc_read(doc.id.clone()).unwrap()
    };
    let now = change("seq: 1", "seq: 7");
    assert_eq!(now.state, DocState::Draft);
    let now = change("name: R1", "name: Première");
    assert_eq!(
        (now.state, now.name.as_str()),
        (DocState::Draft, "Première")
    );
    // Le redémarrage n'y change rien.
    assert_eq!(change("timeout: 0", "timeout: 9").state, DocState::Conflict);
    bench.shell.doc_keep(doc.id.clone()).unwrap();
    bench.save(&doc, revision).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("name: Première") && text.contains("seq: 7"),
        "{text}"
    );
}

/// Un environnement renommé change aussi dans ceux qui en héritent, brouillons compris.
#[test]
fn a_renamed_environment_stays_chosen_protected_and_cited() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let (id, old) = (|| collection.id.clone(), "environments/Développement.yml");
    bench
        .shell
        .environment_select(id(), Some(path(old)))
        .unwrap();
    bench
        .shell
        .environment_protect(id(), path(old), true)
        .unwrap();
    let child = bench.doc(&collection, "environments/Recette.yml");
    let (revision, _) = bench.edit(&child, |value| value["color"] = "#112233".into());
    bench.forget_events();

    let new = bench.rename(&collection, old, "Local: ici").unwrap();
    assert_eq!(new, "environments/Local- ici.yml");
    let is_chosen = |heard: &Collection| heard.environment.as_ref().is_some_and(|now| now.0 == new);
    let now = bench.wait_collection(is_chosen);
    let protected = now.environments.iter().filter(|one| one.protected);
    assert_eq!(
        protected.map(|one| one.path.0.as_str()).collect::<Vec<_>>(),
        [new.as_str()]
    );
    assert_eq!(
        bench.shell.doc_read(child.id.clone()).unwrap().state,
        DocState::Draft
    );
    bench.save(&child, revision).unwrap();
    let text = fs::read_to_string(bench.path("boutique/environments/Recette.yml")).unwrap();
    assert!(
        text.contains("extends: Local- ici") && text.contains("#112233"),
        "{text}"
    );
}

#[test]
fn a_copy_stands_beside_its_original_with_no_draft() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let doc = bench.doc(&collection, "R2.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/brouillon".into());
    let copy = bench
        .shell
        .item_duplicate(collection.id.clone(), path("R2.yml"))
        .unwrap();
    assert_eq!(copy.0, "R2 (2).yml");
    assert_eq!(
        bench.tree(&collection)[..3],
        ["R1.yml", "R2.yml", "R2 (2).yml"]
    );
    let copy = bench.doc(&collection, &copy.0);
    assert_eq!(
        (copy.state, copy.name.as_str()),
        (DocState::Saved, "R2 (2)")
    );
    assert_eq!(value(&copy)["http"]["url"], value(&doc)["http"]["url"]);
    assert_eq!(bench.shell.doc_read(doc.id).unwrap().state, DocState::Draft);
}

#[test]
fn a_collection_changes_its_name_not_its_folder() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "");
    bench.edit(&doc, |value| value["docs"] = "neuf".into());
    assert_eq!(bench.rename(&collection, "", "Maximale").unwrap(), "");
    assert_eq!(
        bench.wait_collection(|heard| heard.name == "Maximale").root,
        collection.root
    );
    let now = bench.wait_doc(&doc.id);
    assert_eq!(
        (now.name.as_str(), now.state),
        ("Maximale", DocState::Draft)
    );
}

#[test]
fn a_new_collection_takes_a_folder_of_its_name_and_opens() {
    let bench = Bench::new();
    let choose = || bench.desk.folders.lock().unwrap().push_back(bench.path(""));
    choose();
    let created = bench
        .shell
        .collection_create("Boutique: été".to_owned())
        .unwrap()
        .unwrap();
    assert_eq!(created.name, "Boutique: été");
    assert!(bench.path("Boutique- été/opencollection.yml").exists());
    assert_eq!(
        bench.create(&created, "", NewItem::Request, "Une"),
        "Une.yml"
    );
    choose();
    let again = bench.shell.collection_create("Boutique: été".to_owned());
    assert_eq!(again.unwrap_err().code, "store.exists");
    assert_eq!(
        bench.shell.collection_create("x".to_owned()).unwrap(),
        None,
        "dialogue refermé"
    );
    assert_eq!(bench.restarted().startup.collections.len(), 1);
}

#[test]
fn a_trashed_folder_takes_its_drafts_and_leaves_the_rest() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let inside = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let idle = bench.doc(&collection, "Verbes/Verbe GET.yml");
    let other = bench.doc(&collection, "Accueil.yml");
    let unsaved = bench.shell.doc_new(Some(collection.id.clone())).unwrap();
    for doc in [&inside, &other, &unsaved] {
        bench.edit(doc, |value| {
            value["http"]["url"] = "/sentinelle-7q4z".into()
        });
    }
    bench.trash(&collection, "Verbes", false).unwrap();
    assert!(bench.path("corbeille/Verbes/Verbe POST.yml").exists());
    assert!(!bench.path("boutique/Verbes").exists());
    assert!(
        !bench
            .tree(&collection)
            .iter()
            .any(|path| path.starts_with("Verbes"))
    );
    for doc in [&inside, &idle] {
        assert_eq!(
            bench.shell.doc_read(doc.id.clone()).unwrap_err().code,
            "ui.doc_gone"
        );
        // La webview ferme ensuite ses onglets.
        bench.shell.doc_close(doc.id.clone()).unwrap();
    }
    for doc in [&other, &unsaved] {
        assert_eq!(
            bench.shell.doc_read(doc.id.clone()).unwrap().state,
            DocState::Draft
        );
    }
    assert_eq!(bench.restarted().startup.session.tabs.len(), 2);
}

/// Partage réseau, fichier ouvert ailleurs : le geste échoue, et rien n'a disparu.
#[test]
fn without_a_trash_nothing_disappears() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    bench.save_own_secret(&doc, "j", "sentinelle-j");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    *bench.desk.bin.lock().unwrap() = None;
    let refused = bench.trash(&collection, "Verbes", true).unwrap_err();
    assert_eq!(refused.code, "store.no_trash");
    assert!(bench.path("boutique/Verbes/Verbe POST.yml").exists());
    assert_eq!(bench.kept(&collection).len(), 1);
    let bench = bench.restarted();
    let again = bench.doc(&collection, "Verbes/Verbe POST.yml");
    assert_eq!(
        (again.id, again.state, again.revision),
        (doc.id, DocState::Draft, revision)
    );
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| space.lock().owner.is_some());
    assert_eq!(bench.kept(&collection).len(), 1);
}

/// Un refus ne déplace rien : ni document, ni choix.
#[test]
fn a_refused_gesture_leaves_everything_where_it_was() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let id = || collection.id.clone();
    let inside = (bench.shell).item_move(id(), path("Verbes"), path("Verbes"), None);
    assert_eq!(inside.unwrap_err().code, "store.place");
    let outside = bench
        .shell
        .item_rename(id(), path("../voisin"), "x".to_owned());
    assert_eq!(outside.unwrap_err().code, "store.outside");
    assert_eq!(
        bench.rename(&collection, "Verbes", "  ").unwrap_err().code,
        "store.blank_name"
    );
    let now = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!((now.path, now.state), (doc.path, DocState::Draft));
}

/// Renuméroter des centaines de voisins, ou recopier un gros dossier, prend du temps. La frappe n'attend pas ; un
/// enregistrement, lui, recréerait le fichier à son ancienne place.
#[test]
fn typing_goes_on_during_a_gesture_and_saving_waits_for_it() {
    let bench = Bench::new();
    let collection = numbered(&bench);
    let doc = bench.doc(&collection, "R1.yml");
    let space = bench.shell.space(&collection.id).unwrap();
    let (from, to) = (StorePath::new("R1.yml").unwrap(), StorePath::default());
    let step = Step::Rename("Neuf".to_owned());
    let turn = space.lock().turn;
    thread::scope(|scope| {
        let mut saving = None;
        let done = bench
            .shell
            .gesture(&space, Subject::Item(from.clone(), to, step), |store| {
                let done = store.rename(&from, "Neuf");
                // Une lecture commencée avant le geste cherche encore l'ancien fichier.
                let read = read_documents(&space, store).unwrap();
                assert_eq!(bench.shell.adopt(&space, turn, read), None);
                let edit = || bench.edit(&doc, |value| value["http"]["url"] = "/pendant".into());
                let (revision, draft) = scope.spawn(edit).join().unwrap();
                assert_eq!(draft.state, DocState::Draft);
                bench.shell.reread_all();
                let save = scope.spawn({
                    let (bench, doc) = (&bench, &doc);
                    move || bench.save(doc, revision)
                });
                thread::sleep(std::time::Duration::from_millis(50));
                assert!(!save.is_finished());
                saving = Some(save);
                done
            });
        assert_eq!(done.unwrap().as_str(), "Neuf.yml");
        let saved = saving.unwrap().join().unwrap().unwrap();
        assert_eq!(
            (saved.path, saved.state),
            (Some(path("Neuf.yml")), DocState::Saved)
        );
    });
    assert!(!bench.path("minimale/R1.yml").exists());
    let is_lost = |event: &AppEvent| matches!(event, AppEvent::DocChanged { doc } if doc.state == DocState::Deleted);
    assert!(
        !bench.events().iter().any(is_lost),
        "jamais annoncé disparu"
    );
    let text = fs::read_to_string(bench.path("minimale/Neuf.yml")).unwrap();
    assert!(text.contains("url: /pendant"), "{text}");
}

/// `git status` ne montre que ce que le geste devait changer, et l'identité de la collection, créée à sa première écriture.
#[cfg(unix)]
#[test]
fn git_sees_only_what_the_gesture_had_to_change() {
    use super::collections::git;
    let bench = Bench::new();
    let root = bench.path("boutique");
    copy(&fixture("boutique"), &root);
    let commit = || {
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-qm", "étape"]);
    };
    git(&root, &["init", "-q"]);
    git(&root, &["config", "core.quotePath", "false"]);
    commit();
    let collection = bench.open(&root);
    let status = || {
        git(&root, &["add", "-A"]);
        let status = git(&root, &["status", "--porcelain"]);
        commit();
        status.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    bench
        .rename(&collection, "Verbes/Verbe POST.yml", "Créer")
        .unwrap();
    let expected = [
        "R  \"Verbes/Verbe POST.yml\" -> Verbes/Créer.yml",
        "A  iamapi.json",
    ];
    assert_eq!(status(), expected);
    bench.move_to(
        &collection,
        "Verbes/Créer.yml",
        "Verbes",
        Some("Verbes/Verbe PUT.yml"),
    );
    assert_eq!(
        status(),
        ["M  Verbes/Créer.yml"],
        "les numéros sont espacés : un seul fichier"
    );
    bench.create(&collection, "Verbes", NewItem::Request, "Dernière");
    assert_eq!(status(), ["A  Verbes/Dernière.yml"]);
    bench
        .trash(&collection, "Verbes/Dernière.yml", false)
        .unwrap();
    assert_eq!(status(), ["D  Verbes/Dernière.yml"]);
    bench.rename(&collection, "Étage 1", "Rez").unwrap();
    let changed = status();
    assert!(
        changed.iter().all(|line| line.starts_with('R')),
        "{changed:?}"
    );
}

/// L'arbre cherche aussi dans les adresses : elles s'y montrent, sans leurs identifiants.
#[test]
fn the_tree_shows_addresses_without_their_credentials() {
    let bench = Bench::new();
    copy(&fixture("minimale"), &bench.path("minimale"));
    let file = bench.path("minimale/Bonjour.yml");
    let text = fs::read_to_string(&file).unwrap();
    let address = "https://moi:sentinelle-1@h.test/a?api_key=sentinelle-2&page=1";
    fs::write(&file, text.replace("http://127.0.0.1:8080/", address)).unwrap();
    let environment = bench.path("minimale/environments/e.yml");
    fs::create_dir(environment.parent().unwrap()).unwrap();
    let text = "name: e\nvariables:\n  - name: host\n    value: https://moi:sentinelle-3@h.test\n";
    fs::write(environment, text).unwrap();
    let collection = bench.open(&bench.path("minimale"));
    let tree = bench.shell.collection_tree(collection.id.clone()).unwrap();
    assert_eq!(tree[0].address, "https://•••@h.test/a?api_key=•••&page=1");
    let shown = collection.environments[0].address.as_deref();
    assert_eq!(shown, Some("https://•••@h.test"));
}
