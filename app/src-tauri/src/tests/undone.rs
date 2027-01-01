//! Annuler un import ne défait que lui : ce que l'utilisateur a tapé, renommé ou rangé au coffre lui survit, et ce qui reste se dit.

use super::bench::*;
use super::imports::{expected, in_folder, path, shop};
use crate::api::*;
use std::fs;
use std::path::Path;

/// Tape une adresse dans une requête neuve de cette collection.
fn untitled(bench: &Bench, collection: &CollectionId) -> DocId {
    let doc = bench.shell.doc_new(Some(collection.clone())).unwrap();
    bench.edit(&doc, |value| value["http"]["url"] = "/tapée".into());
    doc.id
}

fn address(bench: &Bench, id: &DocId) -> String {
    match bench.shell.doc_read(id.clone()).unwrap().content {
        Content::Value { value } => value["http"]["url"].as_str().unwrap().to_owned(),
        other => panic!("{other:?}"),
    }
}

/// Jamais enregistrée, une requête n'a de place que dans la collection : tout le reste part, pas elle, même après un redémarrage.
#[test]
fn an_unsaved_request_keeps_the_collection_an_import_created() {
    for is_restarted in [false, true] {
        let bench = Bench::new();
        let plan = bench.pick(&shop(), None, "");
        let result = bench.apply(&plan).unwrap().unwrap();
        let id = untitled(&bench, &result.collection);
        bench.save_own_secret(
            &bench.shell.doc_read(id.clone()).unwrap(),
            "clé",
            "à garder",
        );
        // Laissée telle quelle, une autre n'a rien à perdre.
        bench
            .shell
            .doc_new(Some(result.collection.clone()))
            .unwrap();

        let kept = bench.shell.import_undo(plan.id).unwrap();
        assert_eq!(kept, [path("opencollection.yml")]);
        let bench = match is_restarted {
            true => bench.restarted(),
            false => bench,
        };
        let collection = bench.collection(&result.collection);
        bench.until(|| bench.is_settled());
        assert_eq!(bench.tree(&collection), [""; 0]);
        assert_eq!(address(&bench, &id), "/tapée");
        let scope = format!("draft/{}", id.0);
        assert_eq!(
            bench.secret(&collection, &scope, "clé").as_deref(),
            Some("à garder")
        );
    }
}

/// Son fichier a disparu hors de l'application : ce qui est à l'écran est tout ce qui en reste, et son dossier lui garde sa place.
#[test]
fn a_draft_whose_file_vanished_keeps_its_folder() {
    for is_new in [false, true] {
        let bench = Bench::new();
        let to = (!is_new).then(|| bench.open_fixture("minimale"));
        let plan = bench.pick(&shop(), to.as_ref(), "");
        let result = bench.apply(&plan).unwrap().unwrap();
        let collection = bench.collection(&result.collection);
        let at = |path: &str| {
            if is_new {
                path.to_owned()
            } else {
                format!("Achats/{path}")
            }
        };
        let doc = bench.doc(&collection, &at("Clients/Lister.yml"));
        bench.edit(&doc, |value| value["http"]["url"] = "/tapée".into());
        let root = std::path::PathBuf::from(&collection.root);
        fs::remove_file(root.join(at("Clients/Lister.yml"))).unwrap();

        let kept = bench.shell.import_undo(plan.id).unwrap();
        assert_eq!(kept, [path(&at("Clients/Lister.yml"))]);
        assert_eq!(address(&bench, &doc.id), "/tapée");
        assert!(root.join(at("Clients/folder.yml")).exists());
        assert!(!root.join(at("Stock")).exists());
    }
}

/// SQLite doit encore une écriture, peut-être le trajet d'un secret, qui arriverait après coup : rien n'est jeté, et l'annulation
/// reste possible.
#[test]
fn an_undo_waits_for_what_the_base_still_owes() {
    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    bench.apply(&plan).unwrap();
    bench.until(|| bench.is_settled());
    let base = bench.sqlite();
    refuse(&base, &TABLES);
    bench.shell.doc_new(None).unwrap();
    let refused = bench.shell.import_undo(plan.id.clone()).unwrap_err();
    assert_eq!(refused.code, "ui.gesture_refused");
    assert!(bench.path("ici/Achats").exists());
    accept(&base);
    bench.until(|| bench.shell.db.catch_up());
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert!(!bench.path("ici/Achats").exists());
}

/// Renommé par l'explorateur ou par Git, ce que l'import a écrit n'est plus à sa place : l'annulation le dit, au lieu de se croire
/// complète.
#[test]
fn what_was_renamed_outside_is_said_to_stay() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let root = bench.path("boutique");
    let imported = || {
        let plan = bench.pick(&shop(), Some(&collection), "");
        bench.apply(&plan).unwrap().unwrap();
        plan.id
    };
    // Son nom change à chaque fois : le coffre garde les secrets du précédent.
    let received = || {
        let entries = fs::read_dir(&root).unwrap();
        let mut places = entries.map(|entry| entry.unwrap().path());
        places.find(|path| path.join("Stock").exists()).unwrap()
    };
    let before = files(&root).len();
    let plan = imported();
    let count = files(&root).len() - before;
    rename(&root.join("Achats"), &root.join("Ventes"));
    assert_eq!(bench.shell.import_undo(plan).unwrap(), [path("Ventes")]);
    assert_eq!(
        files(&root.join("Ventes")).len(),
        count - 2,
        "tout est là, sauf `iamapi.json` et `.gitignore`, à côté"
    );
    remove(&root.join("Ventes"));
    assert_eq!(
        bench.values(&collection),
        in_folder("Achats"),
        "remis à son nom, il les retrouverait"
    );

    // Un seul dossier, puis une seule requête : le reste part.
    for (from, to) in [("Clients", "Personnes"), ("État.yml", "Santé.yml")] {
        let plan = imported();
        let top = received();
        rename(&top.join(from), &top.join(to));
        let kept = format!("{}/{to}", top.file_name().unwrap().display());
        assert_eq!(bench.shell.import_undo(plan).unwrap(), [path(&kept)]);
        assert!(top.join(to).exists() && !top.join("Stock").exists());
        remove(&top);
    }

    // Supprimé, rien n'en reste à dire ; ajouté, cela ne regarde pas l'import.
    let plan = imported();
    let top = received();
    fs::remove_file(top.join("État.yml")).unwrap();
    fs::write(top.join("Note.yml"), "info:\n  name: Note\n  type: http\n").unwrap();
    assert_eq!(bench.shell.import_undo(plan).unwrap(), []);
    assert!(top.join("Note.yml").exists());
}

/// Le dossier de la collection entière a été renommé : rien ne se croit annulé, et l'import peut encore l'être.
#[test]
fn a_new_collection_renamed_outside_is_not_said_to_be_undone() {
    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    let result = bench.apply(&plan).unwrap().unwrap();
    bench.until(|| bench.is_settled());
    let (from, to) = (bench.path("ici/Achats"), bench.path("ici/Ventes"));
    rename(&from, &to);
    bench.shell.import_undo(plan.id.clone()).unwrap_err();
    assert!(to.join("Clients/Lister.yml").exists());
    assert!(bench.shell.space(&result.collection).is_ok());
    rename(&to, &from);
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert!(!from.exists());
}

/// Supprimé hors de l'application, l'import n'a plus que ses secrets à rendre. Gardés, ils prendraient son nom : le même import refait
/// s'appellerait « Achats (2) ».
#[test]
fn an_import_deleted_outside_leaves_no_secret() {
    for is_new in [false, true] {
        let bench = Bench::new();
        let minimale = bench.open_fixture("minimale");
        let to = (!is_new).then_some(&minimale);
        let plan = bench.pick(&shop(), to, "");
        let result = bench.apply(&plan).unwrap().unwrap();
        let collection = bench.collection(&result.collection);
        assert_eq!(bench.values(&collection).len(), 5);
        let folder = Path::new(&collection.root).join(if is_new { "" } else { "Achats" });
        // Un onglet qui n'a rien reçu ne garde rien non plus.
        let tab = if is_new { "" } else { "Achats/" };
        let tab = bench.doc(&collection, &format!("{tab}Clients/Lister.yml"));
        let owner = bench.owner(&collection);
        remove(&folder);
        if !is_new {
            bench.shell.reread_all();
            bench
                .until(|| bench.shell.doc_read(tab.id.clone()).unwrap().state == DocState::Deleted);
        }

        assert_eq!(bench.shell.import_undo(plan.id.clone()).unwrap(), []);
        bench.until(|| bench.is_settled());
        let left = bench.shell.vault(|vault| vault.names(&owner)).unwrap();
        assert_eq!(left, []);
        let is_open = bench.shell.space(&collection.id).is_ok();
        assert_eq!(is_open, !is_new);
        let again = bench.shell.import_undo(plan.id).unwrap_err();
        assert_eq!(again.code, "import.gone");
        let plan = bench.pick(&shop(), to, "");
        assert!(!plan.lines[0].renamed);
    }
}

/// Une partie seulement : ce qui reste garde ses secrets, et ceux des dossiers où il est.
#[test]
fn what_stays_keeps_its_secrets_beside_what_was_deleted_outside() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    let top = bench.path("minimale/Achats");
    remove(&top.join("Stock"));
    for file in ["folder.yml", "Clients/folder.yml", "Clients/Créer.yml"] {
        fs::remove_file(top.join(file)).unwrap();
    }
    let kept = top.join("Clients/Lister.yml");
    let text = fs::read_to_string(&kept).unwrap();
    fs::write(&kept, text.replace("GET", "PUT")).unwrap();
    assert_eq!(
        bench.shell.import_undo(plan.id).unwrap(),
        [path("Achats/Clients/Lister.yml")]
    );
    let own = [
        ("folder/Achats", "collection"),
        ("request/Achats/Clients/Lister.yml", "lister"),
    ];
    assert_eq!(bench.values(&collection), expected(&own));
}

/// Illisible n'est pas supprimé.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_stays_with_its_secrets_and_is_said_to() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    let folder = bench.path("minimale/Achats/Stock");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0);
    let mut kept = bench.shell.import_undo(plan.id).unwrap();
    allow(0o700);
    kept.sort();
    let own = ["Achats/Stock", "Achats/Stock/Compter.yml"];
    assert_eq!(kept, own.map(path));
    let own = [
        ("folder/Achats", "collection"),
        ("request/Achats/Stock/Compter.yml", "compter"),
    ];
    assert_eq!(bench.values(&collection), expected(&own));
}

/// Un disque débranché laisse à sa place un dossier vide : la collection n'est pas supprimée pour autant.
#[test]
fn a_new_collection_on_an_unplugged_disk_is_not_said_to_be_undone() {
    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    let result = bench.apply(&plan).unwrap().unwrap();
    let collection = bench.collection(&result.collection);
    let kept = bench.values(&collection);
    let (disk, away) = (bench.path("ici"), bench.path("débranché"));
    // Sous Windows, elle retiendrait le dossier.
    let space = bench.shell.space(&collection.id).unwrap();
    *space.watcher.lock().unwrap() = None;
    rename(&disk, &away);
    fs::create_dir(&disk).unwrap();
    bench.shell.import_undo(plan.id.clone()).unwrap_err();
    fs::remove_dir(&disk).unwrap();
    rename(&away, &disk);
    assert_eq!(bench.values(&collection), kept);
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert!(!disk.join("Achats").exists());
}

/// Un dossier vide choisi pour recevoir l'import était là avant lui.
#[test]
fn an_empty_folder_that_received_an_import_stays() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let folder = bench.path("minimale/Vide");
    fs::create_dir(&folder).unwrap();
    let plan = bench.pick(&shop(), Some(&collection), "Vide");
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

// ---- Les secrets d'un autre

/// Secrets d'un élément qui est sur une autre branche, au chemin que l'import prendrait.
const ELSEWHERE: [(&str, &str); 4] = [
    ("folder/Achats", "jeton"),
    ("request/Achats/Lister.yml", "autre"),
    ("environment/Recette Postman", "token"),
    ("collection", "commun"),
];

fn put_elsewhere(bench: &Bench, collection: &Collection) {
    let space = bench.shell.space(&collection.id).unwrap();
    let owner = bench.shell.owner(&space).unwrap();
    let all = ELSEWHERE.map(|(scope, name)| {
        (
            (scope.to_owned(), name.to_owned()),
            iamapi_core::vault::Secret::new("d'une autre branche"),
        )
    });
    bench
        .shell
        .vault(|vault| vault.set_all(&owner, all))
        .unwrap();
}

fn are_all_there(bench: &Bench, collection: &Collection) {
    bench.until(|| bench.is_settled());
    let mut kept: Vec<_> = bench.kept(collection);
    kept.sort();
    let mut expected = ELSEWHERE.map(|(scope, name)| (scope.to_owned(), name.to_owned()));
    expected.sort();
    assert_eq!(kept, expected);
    for (scope, name) in ELSEWHERE {
        let value = bench.secret(collection, scope, name);
        assert_eq!(value.as_deref(), Some("d'une autre branche"), "{scope}");
    }
}

/// Le nom d'un élément absent est pris : son secret partirait avec les requêtes importées, puis avec l'annulation.
#[test]
fn an_import_leaves_the_secrets_of_an_absent_item_alone() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    put_elsewhere(&bench, &collection);
    let plan = bench.pick(&shop(), Some(&collection), "");
    let top = &plan.lines[0];
    assert_eq!(
        (&top.target, top.renamed),
        (&Some(path("Achats (2)")), true)
    );
    bench.apply(&plan).unwrap().unwrap();
    bench.until(|| bench.is_settled());
    assert_eq!(bench.kept(&collection).len(), ELSEWHERE.len() + 5);
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    are_all_there(&bench, &collection);

    // Un environnement, de même.
    let mut source =
        serde_json::json!({ "name": "Recette Postman", "_postman_variable_scope": "environment" });
    source["values"] =
        serde_json::json!([{ "key": "token", "value": "neuf", "type": "secret", "enabled": true }]);
    let plan = bench.pick(&source, Some(&collection), "");
    let target = path("environments/Recette Postman (2).yml");
    assert_eq!(plan.lines[0].target, Some(target));
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    are_all_there(&bench, &collection);
}

/// Le coffre était fermé quand le plan a choisi son nom : ouvert, il refuse avant le premier fichier. Et un import sans secret, qui
/// n'a rien à lui demander, n'y efface rien en s'annulant.
#[test]
fn a_vault_closed_during_the_plan_loses_nothing_either() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    // Sans trousseau, seul un premier secret montre qu'il faut une phrase de passe.
    bench.shell.try_vault().unwrap_err();
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    put_elsewhere(&bench, &collection);
    let bench = bench.restarted();
    let mut bare = shop();
    bare.as_object_mut().unwrap().remove("variable");
    bare["item"] = serde_json::json!([{ "name": "Lister", "request": { "method": "GET", "url": "https://a.test/" } }]);
    let plan = bench.pick(&bare, Some(&collection), "");
    assert_eq!(plan.lines[0].target, Some(path("Achats")));
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);

    let before = files(&bench.path("minimale"));
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    let refused = bench.apply(&plan).unwrap_err();
    assert_eq!(
        (&*refused.code, &*refused.params["name"]),
        ("ui.import.name_kept", "Achats")
    );
    assert_eq!(files(&bench.path("minimale")), before);
    are_all_there(&bench, &collection);
}
