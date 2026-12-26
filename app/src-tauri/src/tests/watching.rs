//! Ce que d'autres programmes changent se voit sans rien demander (F-FILE-04, D-PERF-05).

use super::bench::*;
use crate::api::*;
use crate::shell::hold;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

fn change(file: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{text}");
    fs::write(file, text.replace(from, to)).unwrap();
}

/// Attend que la surveillance ait dit tout ce qu'elle avait à dire : deux fois rien, plus longtemps que son attente. La relecture
/// d'un gros dossier ne dit rien tant qu'elle dure : attendre alors ce qu'elle doit trouver.
fn calm(bench: &Bench) {
    let mut before = usize::MAX;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        std::thread::sleep(Duration::from_millis(700));
        let now = bench.events().len();
        if now == before {
            return;
        }
        assert!(Instant::now() < deadline, "{:?}", bench.events());
        before = now;
    }
}

#[test]
fn a_change_made_elsewhere_shows_without_any_gesture() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let quiet = bench.doc(&collection, "Accueil.yml");
    let edited = bench.doc(&collection, "Verbes/Verbe POST.yml");
    bench.edit(&edited, |value| value["http"]["url"] = "/à moi".into());
    calm(&bench);
    bench.forget_events();
    change(
        &bench.path("boutique/Accueil.yml"),
        "name: ",
        "name: Nouvel ",
    );
    let now = bench.wait_doc(&quiet.id);
    assert!(now.name.starts_with("Nouvel ") && now.state == DocState::Saved);
    change(
        &bench.path("boutique/Verbes/Verbe POST.yml"),
        "articles/42",
        "articles/43",
    );
    assert_eq!(bench.wait_doc(&edited.id).state, DocState::Conflict);
    fs::remove_file(bench.path("boutique/Accueil.yml")).unwrap();
    assert_eq!(bench.wait_doc(&quiet.id).state, DocState::Deleted);
    assert!(!bench.tree(&collection).contains(&"Accueil.yml".to_owned()));
}

/// Ni une date qui change, ni un fichier étranger, ni notre propre enregistrement ne dérangent la webview.
#[test]
fn a_change_without_effect_says_nothing() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Accueil.yml");
    let (revision, _) = bench.edit(&doc, |value| value["docs"] = "neuf".into());
    bench.save(&doc, revision).unwrap();
    calm(&bench);
    bench.forget_events();
    let file = bench.path("boutique/Verbes/Verbe POST.yml");
    let text = fs::read(&file).unwrap();
    fs::write(&file, text).unwrap();
    fs::write(bench.path("boutique/journal.txt"), "rien pour nous").unwrap();
    let (revision, _) = bench.edit(&bench.shell.doc_read(doc.id.clone()).unwrap(), |value| {
        value["docs"] = "encore".into()
    });
    bench.save(&doc, revision).unwrap();
    calm(&bench);
    assert_eq!(bench.events(), []);
}

/// Un `git checkout` de 3 000 fichiers : quelques annonces, pas une par fichier, et l'utilisateur continue.
#[test]
fn a_checkout_of_thousands_of_files_is_announced_a_few_times() {
    let bench = Bench::new();
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let text = fs::read_to_string(folder.join("Bonjour.yml")).unwrap();
    let write = |method: &str| {
        for rank in 0..3000 {
            let dir = folder.join(format!("D{}", rank % 30));
            fs::create_dir_all(&dir).unwrap();
            let text = text.replace("method: GET", &format!("method: {method}"));
            fs::write(dir.join(format!("{rank}.yml")), text).unwrap();
        }
    };
    write("GET");
    let collection = bench.open(&folder);
    let doc = bench.doc(&collection, "Bonjour.yml");
    let other = bench.doc(&collection, "D7/7.yml");
    calm(&bench);
    bench.forget_events();
    std::thread::scope(|scope| {
        let checkout = scope.spawn(|| write("PATCH"));
        let mut doc = doc.clone();
        let mut rounds = 0;
        while !checkout.is_finished() || rounds < 3 {
            let url = format!("/{rounds}");
            let (revision, draft) = bench.edit(&doc, |value| value["http"]["url"] = url.into());
            assert_eq!(draft.state, DocState::Draft);
            doc = bench.save(&doc, revision).unwrap();
            assert_eq!(doc.state, DocState::Saved, "aucun faux conflit");
            rounds += 1;
        }
        eprintln!("{rounds} frappes enregistrées pendant le changement");
    });
    let is_new =
        |event: &AppEvent| matches!(event, AppEvent::DocChanged { doc } if doc.id == other.id);
    bench.until(|| bench.events().iter().any(is_new));
    // Une machine chargée peut mettre longtemps à relire le dernier lot, sans rien dire : attendre l'arbre, pas le silence.
    bench.until(|| {
        let tree = bench.shell.collection_tree(collection.id.clone()).unwrap();
        tree.iter().filter(|node| node.method == "PATCH").count() == 3000
    });
    calm(&bench);
    let events = bench.events();
    let trees = events
        .iter()
        .filter(|event| matches!(event, AppEvent::TreeChanged { .. }));
    eprintln!(
        "{} événements, dont {} d'arbre",
        events.len(),
        trees.count()
    );
    assert!(events.len() < 60, "{}", events.len());
}

#[test]
fn a_closed_collection_is_no_longer_watched() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let space = bench.shell.space(&collection.id).unwrap();
    assert!(hold(&space.watcher).is_some());
    bench.shell.collection_close(collection.id).unwrap();
    assert!(hold(&space.watcher).is_none());
    calm(&bench);
    bench.forget_events();
    change(&bench.path("minimale/Bonjour.yml"), "GET", "PUT");
    calm(&bench);
    assert_eq!(bench.events(), []);
}

/// Disque débranché, puis rebranché, sans que l'utilisateur ne fasse rien.
#[test]
fn a_folder_that_comes_back_is_watched_again() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (folder, away) = (bench.path("minimale"), bench.path("débranchée"));
    super::bench::rename(&folder, &away);
    bench.wait(|event| match event {
        AppEvent::BackgroundFailure { failure } => {
            assert_eq!(failure.code, "ui.watch_stopped");
            assert_eq!(failure.params["name"], collection.name);
            Some(())
        }
        _ => None,
    });
    assert_eq!(
        bench.shell.doc_read(doc.id.clone()).unwrap().state,
        DocState::Saved,
        "il n'a pas été supprimé"
    );
    change(&away.join("Bonjour.yml"), "GET", "PUT");
    super::bench::rename(&away, &folder);
    let method = |doc: Doc| match doc.content {
        Content::Value { value } => value["http"]["method"].clone(),
        content => panic!("{content:?}"),
    };
    assert_eq!(
        method(bench.wait_doc(&doc.id)),
        "PUT",
        "ce qui a changé entre-temps"
    );
    change(&folder.join("Bonjour.yml"), "PUT", "PATCH");
    assert_eq!(method(bench.wait_doc(&doc.id)), "PATCH");
}

/// Absent au démarrage : « Réessayer » le lit, et le surveille.
#[test]
fn a_retried_collection_is_watched() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let (folder, away) = (bench.path("minimale"), bench.path("débranchée"));
    let bench = bench.restarted_after(|| super::bench::rename(&folder, &away));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    super::bench::rename(&away, &folder);
    bench.shell.collection_retry(collection.id.clone()).unwrap();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    calm(&bench);
    bench.forget_events();
    change(&folder.join("Bonjour.yml"), "GET", "PUT");
    bench.wait(|event| matches!(event, AppEvent::TreeChanged { .. }).then_some(()));
    let tree = bench.shell.collection_tree(collection.id).unwrap();
    assert_eq!(tree[0].method, "PUT");
}

/// Le collègue d'en face a créé la collection de son côté : un `git pull` remplace son identité, donc ses secrets.
#[test]
fn an_identity_replaced_elsewhere_changes_whose_secrets_are_read() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    let space = bench.shell.space(&collection.id).unwrap();
    let before = space.lock().choices.uuid;
    calm(&bench);
    assert_eq!(space.lock().choices.uuid, before);
    let theirs = "{\n  \"id\": \"7f3c1f0e-5d1b-4c57-9a51-0a4f2f7f9b11\"\n}\n";
    fs::write(bench.path("minimale/iamapi.json"), theirs).unwrap();
    bench.until(|| {
        let inside = space.lock();
        inside.choices.uuid != before && inside.owner.is_some()
    });
    assert_eq!(
        bench.kept(&collection),
        [],
        "ceux de l'ancienne identité ne sont pas les siens"
    );
}
