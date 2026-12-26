//! Ce qu'un arrêt a laissé dans le dépôt de l'utilisateur, et ce qui reste quand SQLite refuse d'en finir.

use super::bench::*;
use super::cut::{at, cut};
use crate::api::*;
use crate::gestures::Step;
use iamapi_core::files::stage;
use std::fs;

const LEFT: &str = ".iamapi-a1B2c3.tmp";

/// Un simple enregistrement n'est pas noté : son reste se retire à l'ouverture, sans toucher à celui d'une instance vivante, ni
/// à ce que l'utilisateur a pu nommer ainsi.
#[test]
fn a_save_cut_by_a_kill_leaves_no_file_behind() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let root = bench.path("boutique");
    let dead = [
        LEFT,
        "Verbes/.iamapi-d4E5f6.tmp",
        "environments/.iamapi-000000.tmp",
    ];
    let own = [".iamapi-notes.tmp", "node_modules/.iamapi-a1B2c3.tmp"];
    fs::create_dir(root.join("node_modules")).unwrap();
    for path in dead.iter().chain(&own) {
        fs::write(root.join(path), "info:").unwrap();
    }
    let writing = stage(&root.join("Verbes/Autre.yml"), b"info: {}\n").unwrap();

    let bench = bench.restarted();
    bench.until(|| dead.iter().all(|path| !root.join(path).exists()));
    assert!(own.iter().all(|path| root.join(path).exists()));
    writing.create().unwrap();
    assert!(root.join("Verbes/Autre.yml").exists());

    // Fermée puis rouverte pendant la session, de même.
    fs::write(root.join(LEFT), "info:").unwrap();
    bench.shell.collection_close(collection.id).unwrap();
    bench.open(&root);
    bench.until(|| !root.join(LEFT).exists());
}

/// La copie d'une requête renommée à moitié ne s'efface qu'une fois l'effacement noté : sinon, coupé ensuite, plus rien ne dirait
/// que le geste avait commencé.
#[test]
fn a_recovery_that_cannot_be_noted_waits_for_the_next_start() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let folder = bench.path("boutique/Verbes");
    let (old, new) = (folder.join("Verbe POST.yml"), folder.join("Créer.yml"));
    let step = Step::Rename("Créer".to_owned());
    let from = "Verbes/Verbe POST.yml";
    cut(&bench, &collection, (from, "Verbes"), step, |store| {
        let before = fs::read(&old).unwrap();
        store.rename(&at(from), "Créer").unwrap();
        fs::write(&old, before).unwrap();
    });
    let base = bench.sqlite();
    let bench = bench.restarted_after(|| refuse(&base, &["collection"]));
    let ready = |bench: &Bench| {
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    };
    ready(&bench);
    assert!(old.exists() && new.exists(), "rien ne s'efface sans note");

    let bench = bench.killed();
    ready(&bench);
    assert!(
        !old.exists() && new.exists(),
        "fini dès que SQLite l'accepte"
    );
}
