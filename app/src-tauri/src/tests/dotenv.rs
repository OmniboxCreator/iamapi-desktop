//! `.env` tenu hors de Git, à la création d'une collection et à son premier secret (F-SEC-03).

use super::bench::*;
use super::imports::shop;
use crate::api::*;
use std::fs;
use std::path::PathBuf;

fn rules(bench: &Bench, folder: &str) -> Option<String> {
    fs::read_to_string(bench.path(folder).join(".gitignore")).ok()
}

#[test]
fn a_collection_created_here_keeps_its_dotenv_out_of_git() {
    let bench = Bench::new();
    let parent = bench.path("projets");
    fs::create_dir(&parent).unwrap();
    bench.desk.folders.lock().unwrap().push_back(parent);
    let created = bench.shell.collection_create("Paiements".to_owned());
    assert_eq!(created.unwrap().unwrap().name, "Paiements");
    assert_eq!(
        rules(&bench, "projets/Paiements").as_deref(),
        Some(".env\n")
    );
}

/// Une collection faite ailleurs ne change qu'à son premier secret, une seule fois.
#[test]
fn the_first_secret_takes_dotenv_out_of_git() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench
        .shell
        .secret_forget(doc.id.clone(), VariableTarget(None), "absent".to_owned())
        .ok();
    assert_eq!(rules(&bench, "minimale"), None);
    bench.save_secret(&doc, "jeton", "sentinelle").unwrap();
    assert_eq!(rules(&bench, "minimale").as_deref(), Some(".env\n"));
    // Retirée ensuite par l'utilisateur, la règle ne revient pas à chaque secret.
    fs::remove_file(bench.path("minimale/.gitignore")).unwrap();
    bench.save_secret(&doc, "autre", "sentinelle").unwrap();
    assert_eq!(rules(&bench, "minimale"), None);
}

/// Le secret se range, et le refus se dit.
#[test]
fn a_gitignore_that_cannot_change_does_not_hold_the_secret_back() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    // En UTF-16, comme en écrit PowerShell.
    fs::write(bench.path("minimale/.gitignore"), b"\xff\xfeb\0").unwrap();
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "jeton", "sentinelle").unwrap();
    assert!(bench.shell.holds_secret("sentinelle"));
    let failure = bench.wait(|event| match event {
        AppEvent::BackgroundFailure { failure } => Some(failure.clone()),
        _ => None,
    });
    assert_eq!(
        (&*failure.code, &*failure.params["path"]),
        ("store.write", ".gitignore")
    );
}

#[test]
fn an_import_does_the_same_and_its_undoing_leaves_nothing() {
    let bench = Bench::new();
    // Dans une collection neuve.
    let plan = bench.pick(&shop(), None, "");
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(rules(&bench, "ici/Achats").as_deref(), Some(".env\n"));
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert!(!bench.path("ici/Achats").exists());

    // Complété depuis par l'utilisateur, il reste avec ce qu'il y a mis.
    let plan = bench.pick(&shop(), None, "");
    bench.apply(&plan).unwrap().unwrap();
    fs::write(bench.path("ici/Achats/.gitignore"), ".env\nbuild/\n").unwrap();
    bench.shell.import_undo(plan.id).unwrap();
    assert_eq!(
        rules(&bench, "ici/Achats").as_deref(),
        Some(".env\nbuild/\n")
    );
    let left = fs::read_dir(bench.path("ici/Achats")).unwrap();
    let mut left: Vec<PathBuf> = left
        .map(|entry| entry.unwrap().file_name().into())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [".gitignore", "iamapi.json", "opencollection.yml"].map(PathBuf::from)
    );

    // Dans une collection qui existait, avec ses premiers secrets.
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(rules(&bench, "minimale").as_deref(), Some(".env\n"));
}
