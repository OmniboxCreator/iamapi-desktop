//! Plusieurs enregistrements : retour au texte d'avant, écritures simultanées.

use super::*;
use std::sync::Barrier;

const COMMENTED: &str = "http:\n  method: GET # lecture\n  headers:\n    # Pour le proxy\n    - name: X-A\n      value: '1'\n  url: \"x\"\n";

/// Objet de [`COMMENTED`] sans ses en-têtes : le commentaire part avec eux.
fn without_headers(value: &Value) -> Value {
    let mut value = value.clone();
    value["http"]
        .as_object_mut()
        .unwrap()
        .shift_remove("headers");
    value
}

struct Session {
    bench: Bench,
    collection: Collection,
    state: Snapshot,
}

impl Session {
    fn new(text: &str) -> Self {
        let bench = Bench::new();
        bench.write("a.yml", text);
        let collection = bench.open();
        let state = collection.read(&rel("a.yml")).unwrap();
        Self {
            bench,
            collection,
            state,
        }
    }

    fn save(&mut self, wanted: &Value) -> String {
        self.state = written(
            self.collection
                .save(&rel("a.yml"), Some(self.state.hash), wanted),
        );
        self.bench.text("a.yml")
    }
}

#[test]
fn a_value_put_back_gives_the_original_text_back() {
    let mut session = Session::new(COMMENTED);
    let (original, mut other) = (
        session.state.value.clone(),
        without_headers(&session.state.value),
    );
    assert!(!session.save(&other).contains("proxy"));
    other["http"]["method"] = json!("PUT");
    session.save(&other);

    assert_eq!(session.save(&original), COMMENTED);
    // Et encore une fois : la mémoire sert autant de fois qu'il le faut.
    session.save(&other);
    assert_eq!(session.save(&original), COMMENTED);
}

/// La mémoire est celle de la session : le commentaire supprimé ne revient pas de lui-même.
#[test]
fn another_session_starts_from_the_text_of_the_disk() {
    let mut session = Session::new(COMMENTED);
    let original = session.state.value.clone();
    session.save(&without_headers(&original));
    session.collection = session.bench.open();

    let back = session.save(&original);

    assert_ne!(back, COMMENTED);
    assert_eq!(yaml::parse(&back).unwrap(), yaml::parse(COMMENTED).unwrap());
}

/// Un collègue a changé le fichier entre deux de nos gestes : son texte ne doit pas disparaître.
#[test]
fn a_change_made_elsewhere_makes_the_original_text_forgotten() {
    let mut session = Session::new(COMMENTED);
    let original = session.state.value.clone();
    let ours = session.save(&without_headers(&original));
    session
        .bench
        .write("a.yml", ours.replace("# lecture", "# relu par Zoé"));
    let path = rel("a.yml");
    let conflict = session
        .collection
        .save(&path, Some(session.state.hash), &original);
    assert!(matches!(conflict, Ok(Saved::Conflict { .. })));
    session.state = session.collection.read(&path).unwrap();

    let back = session.save(&original);

    assert!(
        back.contains("# relu par Zoé") && !back.contains("proxy"),
        "{back}"
    );
    // Le nouveau point de départ est ce que Zoé a écrit.
    let theirs = ours.replace("# lecture", "# relu par Zoé");
    assert_eq!(session.save(&yaml::parse(&theirs).unwrap()), theirs);
}

/// Un commentaire ajouté dans la vue texte est un choix : revenir sur une valeur ne le retire pas.
#[test]
fn a_text_written_by_hand_becomes_the_new_original() {
    let mut session = Session::new(COMMENTED);
    let original = session.state.value.clone();
    let changed = session.save(&without_headers(&original));
    let by_hand = format!("# À revoir\n{changed}");
    let saved = session
        .collection
        .save_text(&rel("a.yml"), Some(session.state.hash), &by_hand);
    session.state.hash = written(saved).1;

    assert!(session.save(&original).starts_with("# À revoir\n"));
    assert_eq!(session.save(&without_headers(&original)), by_hand);
}

/// Un refus ne fait perdre ni le fichier, ni de quoi revenir en arrière.
#[test]
fn a_refused_save_keeps_the_original_text() {
    let mut session = Session::new(COMMENTED);
    let original = session.state.value.clone();
    let stale = session.state.hash;
    session.save(&without_headers(&original));
    let path = rel("a.yml");
    let refused = session.collection.save(
        &path,
        Some(session.state.hash),
        &json!({ "k".repeat(2_000): 1 }),
    );
    assert_eq!(code(refused), Code::YamlNotReproduced);
    let conflict = session
        .collection
        .save(&path, Some(stale), &json!({ "a": 1 }));
    assert!(matches!(conflict, Ok(Saved::Conflict { .. })));

    assert_eq!(session.save(&original), COMMENTED);
}

/// Deux fils partent du même contenu : un seul écrit, l'autre voit un conflit.
#[test]
fn two_threads_never_overwrite_each_other() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    for round in 0..100 {
        let base = collection.read(&path).unwrap().hash;
        let start = Barrier::new(2);
        let save = |who: usize| {
            start.wait();
            let wanted = json!({ "round": round, "who": who });
            matches!(
                collection.save(&path, Some(base), &wanted),
                Ok(Saved::Written(_))
            )
        };
        let wrote = std::thread::scope(|scope| {
            let threads = [0, 1].map(|who| scope.spawn(move || save(who)));
            threads.map(|thread| thread.join().unwrap())
        });
        assert_ne!(wrote[0], wrote[1], "tour {round}");
        let winner = usize::from(wrote[1]);
        assert_eq!(
            bench.text("a.yml"),
            format!("round: {round}\nwho: {winner}\n")
        );
    }
}

/// Lancé par le test suivant dans deux processus : ajoute 1 au compteur, autant de fois que demandé.
#[test]
fn child_increments_a_counter() {
    let Some(dir) = child_dir("compteur") else {
        return;
    };
    let (collection, path) = (Collection::open(&dir).unwrap(), rel("a.yml"));
    let mut conflicts = 0;
    for _ in 0..INCREMENTS {
        loop {
            let now = collection.read(&path).unwrap_or_else(|error| fail(&error));
            let wanted = json!({ "n": now.value["n"].as_u64().unwrap() + 1 });
            let saved = collection.save(&path, Some(now.hash), &wanted);
            match saved.unwrap_or_else(|error| fail(&error)) {
                Saved::Written(_) => break,
                _ => conflicts += 1,
            }
        }
    }
    println!("conflits={conflicts}");
}

/// Avec la cause, que l'erreur ne montre pas d'elle-même.
fn fail<T>(error: &Error) -> T {
    panic!("{error} : {:?}", std::error::Error::source(error));
}

const INCREMENTS: usize = 200;

/// L'application et la commande, par exemple. Sans verrou, un ajout sur trois se perdait sous Windows.
#[test]
fn two_processes_never_overwrite_each_other() {
    let bench = Bench::new();
    bench.write("a.yml", "n: 0\n");
    let test = "store::tests::session::child_increments_a_counter";
    let children = [0, 1].map(|_| child(test, "compteur", bench.dir.path()).spawn().unwrap());
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(bench.text("a.yml"), format!("n: {}\n", 2 * INCREMENTS));
    let left = bench.files().len();
    assert_eq!(left, 3, "ni verrou ni temporaire oublié");
}

/// Fenêtre laissée aux autres programmes, et renommages que le système refuse (antivirus actif ?).
#[test]
#[ignore = "mesure"]
fn measures_the_window_and_the_refused_renames() {
    let bench = Bench::request();
    let (target, temporary) = (bench.path("a.yml"), bench.path(".iamapi-mesure.tmp"));
    let (mut windows, mut refused) = (Vec::new(), std::collections::BTreeMap::new());
    for n in 0..3_000 {
        fs::write(&temporary, format!("n: {n}\n{REQUEST}")).unwrap();
        let start = std::time::Instant::now();
        fs::read(&target).unwrap();
        while let Err(error) = fs::rename(&temporary, &target) {
            *refused.entry(error.raw_os_error()).or_insert(0) += 1;
        }
        windows.push(start.elapsed());
    }
    windows.sort();
    let at = |rank: usize| windows[rank * (windows.len() - 1) / 100];
    println!(
        "fenêtre : médiane {:?}, 99 % {:?}, pire {:?}",
        at(50),
        at(99),
        at(100)
    );
    println!("renommages refusés sur 3000, par code : {refused:?}");
}
