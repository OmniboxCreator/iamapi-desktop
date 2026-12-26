//! Ce que d'autres programmes changent.
//!
//! Aucune durée n'est supposée : un silence se prouve par un changement témoin, annoncé après lui.

use super::create::{new_item, numbered};
use super::*;
use std::collections::HashSet;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{Receiver, channel};

/// Bien plus qu'il n'en faut : une machine chargée ne fait pas échouer le test.
pub(super) const LONG: Duration = Duration::from_secs(60);

pub(super) struct Watched {
    pub bench: Bench,
    pub collection: Collection,
    pub changes: Receiver<Change>,
    _watcher: Watcher,
}

impl Watched {
    pub fn new(bench: Bench) -> Self {
        let collection = bench.open();
        Self::over(bench, collection)
    }

    /// Surveille une collection qui n'est pas forcément à la racine de `bench`.
    pub fn over(bench: Bench, collection: Collection) -> Self {
        let (sender, changes) = channel();
        let watcher = collection.watch(move |change| sender.send(change).unwrap_or_default());
        Self {
            _watcher: watcher.unwrap(),
            bench,
            collection,
            changes,
        }
    }

    fn next(&self) -> Change {
        self.changes.recv_timeout(LONG).expect("aucune annonce")
    }

    /// Attend qu'il n'y ait plus rien à annoncer.
    pub fn settle(&self) {
        while self.changes.recv_timeout(Duration::from_secs(1)).is_ok() {}
    }

    /// Fichiers annoncés, une fois `last` parmi eux.
    pub fn files_until(&self, last: &str) -> Vec<String> {
        let mut files = Vec::new();
        while !files.iter().any(|file| file == last) {
            if let Change::Files(paths) = self.next() {
                files.extend(paths.iter().map(|path| path.as_str().to_owned()));
            }
        }
        files.sort();
        files.dedup();
        files
    }

    /// Fichiers annoncés jusqu'ici, ce témoin mis à part.
    fn files(&self) -> Vec<String> {
        self.bench.write("témoin.yml", REQUEST);
        let mut files = self.files_until("témoin.yml");
        fs::remove_file(self.bench.path("témoin.yml")).unwrap();
        self.files_until("témoin.yml");
        files.retain(|file| file != "témoin.yml");
        files
    }
}

/// La surveillance, sans son fil : un relevé quand le test le demande, et rien entre-temps.
pub(super) struct Quiet {
    eye: crate::store::watch::Eye,
}

impl Quiet {
    pub fn new(collection: &Collection) -> Self {
        let eye = crate::store::watch::Eye::new(collection, channel().0);
        Self { eye: eye.unwrap() }
    }

    /// Fichiers annoncés depuis le relevé précédent, alors que nous n'écrivons pas.
    pub fn files(&mut self) -> Vec<String> {
        self.look().unwrap()
    }

    fn look(&mut self) -> Option<Vec<String>> {
        let changes = self.eye.changes(&HashSet::new()).unwrap()?;
        let files = changes.into_iter().find_map(|change| match change {
            Change::Files(files) => Some(files),
            _ => None,
        });
        let files = files.unwrap_or_default().into_iter();
        Some(files.map(|path| path.as_str().to_owned()).collect())
    }
}

fn sample() -> Bench {
    let bench = Bench::new();
    bench.write(
        "iamapi.json",
        r#"{"id":"b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"}"#,
    );
    for path in ["a", "b", "Un/c", "Un/Sous/d", "Deux/e"] {
        bench.write(&format!("{path}.yml"), numbered("r", "1000"));
    }
    bench
}

/// F-FILE-04
#[test]
fn a_file_changed_elsewhere_is_announced() {
    let watched = Watched::new(sample());
    let bench = &watched.bench;

    bench.write("Un/Sous/d.yml", REQUEST);
    assert!(matches!(watched.next(), Change::Tree));
    assert!(matches!(watched.next(), Change::Files(files) if files == [rel("Un/Sous/d.yml")]));

    // Créé, retiré, renommé, ou remplacé comme le font Git et les éditeurs.
    bench.write("neuf.yml", REQUEST);
    assert_eq!(watched.files(), ["neuf.yml"]);
    fs::remove_file(bench.path("neuf.yml")).unwrap();
    assert_eq!(watched.files(), ["neuf.yml"]);
    fs::rename(bench.path("a.yml"), bench.path("z.yml")).unwrap();
    assert_eq!(watched.files(), ["a.yml", "z.yml"]);
    bench.write("temporaire", "x");
    fs::rename(bench.path("temporaire"), bench.path("b.yml")).unwrap();
    assert_eq!(watched.files(), ["b.yml"]);
    bench.write("opencollection.yml", "info:\n  name: Autre\n");
    assert_eq!(watched.files(), ["opencollection.yml"]);
}

/// Un dossier entier change de nom ou disparaît : chaque fichier ouvert doit le savoir.
#[test]
fn a_folder_moved_or_removed_elsewhere_announces_its_files() {
    let watched = Watched::new(sample());
    let bench = &watched.bench;
    fs::rename(bench.path("Un"), bench.path("Trois")).unwrap();
    assert_eq!(
        watched.files(),
        [
            "Trois/Sous/d.yml",
            "Trois/c.yml",
            "Un/Sous/d.yml",
            "Un/c.yml"
        ]
    );
    // Il est toujours surveillé, sous son nouveau nom. Sans témoin, qui ferait tout relire.
    bench.write("Trois/Sous/d.yml", REQUEST);
    assert_eq!(
        watched.files_until("Trois/Sous/d.yml"),
        ["Trois/Sous/d.yml"]
    );

    fs::remove_dir_all(bench.path("Trois")).unwrap();
    assert_eq!(watched.files(), ["Trois/Sous/d.yml", "Trois/c.yml"]);
    // Recréé, il l'est encore ; effacé et recréé d'un trait aussi, comme le fait `git checkout`.
    bench.write("Trois/Sous/d.yml", REQUEST);
    watched.files_until("Trois/Sous/d.yml");
    fs::remove_dir_all(bench.path("Trois")).unwrap();
    bench.write("Trois/Sous/d.yml", numbered("r", "2000"));
    watched.files_until("Trois/Sous/d.yml");
    // Une annonce de plus peut suivre : seul un contenu lu après elle prouve la surveillance.
    watched.settle();
    bench.write("Trois/Sous/d.yml", numbered("r", "3000"));
    watched.files_until("Trois/Sous/d.yml");
    // Un dossier vide change l'arbre, sans aucun fichier.
    fs::create_dir(bench.path("vide")).unwrap();
    assert!(matches!(watched.next(), Change::Tree));
}

/// Ce qui change dans un dossier neuf entre le relevé et la pose de sa veille n'est annoncé par personne : le relevé dit
/// alors qu'il en faut un second.
#[test]
fn a_folder_just_watched_is_looked_at_twice() {
    let bench = sample();
    let collection = bench.open();
    let mut eye = crate::store::watch::Eye::new(&collection, channel().0).unwrap();
    assert!(eye.seen.is_early);
    let mut is_early = || eye.look().unwrap().is_early;
    assert!(!is_early());
    fs::create_dir(bench.path("neuf")).unwrap();
    // Sous Windows, la veille de la racine couvre déjà tout.
    assert_eq!([is_early(), is_early()], [cfg!(unix), false]);
}

/// `docChanged` ne vaut que pour les autres : la nôtre ferait passer un brouillon pour un conflit.
#[test]
fn our_own_writes_are_not_those_of_another() {
    let watched = Watched::new(sample());
    let collection = &watched.collection;
    let path = rel("a.yml");
    let before = collection.read(&path).unwrap();
    let now = written(collection.save(&path, Some(before.hash), &json!({ "a": 1 })));
    assert!(
        matches!(watched.next(), Change::Tree),
        "mais l'arbre a pu changer"
    );
    assert_eq!(watched.files(), [""; 0]);
    written(collection.save_text(&path, Some(now.hash), "a: 2\n"));
    collection
        .create(&rel(""), None, &new_item(NewKind::Request, "neuve"))
        .unwrap();
    collection
        .create(&rel(""), None, &new_item(NewKind::Folder, "Neuf"))
        .unwrap();
    collection
        .create(&rel(""), None, &new_item(NewKind::Environment, "Recette"))
        .unwrap();
    collection.rename(&rel("neuve.yml"), "Vieille").unwrap();
    collection.rename(&rel("Un"), "Trois").unwrap();
    collection.rename(&rel(""), "Boutique").unwrap();
    assert_eq!(watched.files(), [""; 0]);
    collection.duplicate(&rel("Trois")).unwrap();
    collection
        .relocate(&rel("Trois"), &rel("Deux"), None)
        .unwrap();
    collection
        .relocate(&rel("b.yml"), &rel("Deux/Trois/Sous"), None)
        .unwrap();
    collection
        .trash_with(&rel("Deux/e.yml"), |place| fs::remove_file(place))
        .unwrap();
    collection
        .trash_with(&rel("Neuf"), |place| fs::remove_dir_all(place))
        .unwrap();
    assert_eq!(watched.files(), [""; 0]);
}

/// Un outil remet en forme ce que nous venons d'enregistrer, puis Git rend notre version : les deux comptent.
#[test]
fn a_change_made_to_our_file_is_announced_and_its_return_too() {
    let watched = Watched::new(sample());
    let (collection, path) = (&watched.collection, rel("a.yml"));
    let before = collection.read(&path).unwrap();
    written(collection.save(&path, Some(before.hash), &json!({ "a": 1 })));
    // Même longueur, et peut-être même date.
    watched.bench.write("a.yml", "a: 2\n");
    assert_eq!(watched.files(), ["a.yml"]);
    watched.bench.write("a.yml", "a: 1\n");
    assert_eq!(watched.files(), ["a.yml"]);
    // Effacé, puis remis tel que nous l'avions écrit.
    let ours = watched.collection.read(&path).unwrap();
    written(collection.save(&path, Some(ours.hash), &json!({ "a": 3 })));
    assert_eq!(watched.files(), [""; 0]);
    fs::remove_file(watched.bench.path("a.yml")).unwrap();
    assert_eq!(watched.files(), ["a.yml"]);
    watched.bench.write("a.yml", "a: 3\n");
    assert_eq!(watched.files(), ["a.yml"]);
    // Déplacé par nous, il est encore suivi.
    collection.relocate(&rel("Un"), &rel("Deux"), None).unwrap();
    assert_eq!(watched.files(), [""; 0]);
    watched.bench.write("Deux/Un/c.yml", "a: 1\n");
    assert_eq!(watched.files(), ["Deux/Un/c.yml"]);
}

type Play = fn(&Collection) -> Result<Done>;

/// Fichier changé, son chemin après le geste, et ce geste.
const GESTURES: [(&str, &str, Play); 6] = [
    ("b.yml", "z.yml", |collection| {
        collection.rename(&rel("b.yml"), "z")
    }),
    ("b.yml", "Un/b.yml", |collection| {
        collection.relocate(&rel("b.yml"), &rel("Un"), None)
    }),
    // Renuméroté : `a` et `b` se suivent.
    ("b.yml", "b.yml", |collection| {
        collection.create(
            &rel(""),
            Some(&rel("a.yml")),
            &new_item(NewKind::Request, "neuve"),
        )
    }),
    ("Un/c.yml", "Trois/c.yml", |collection| {
        collection.rename(&rel("Un"), "Trois")
    }),
    // Réécrit, puis emporté avec son dossier, deux fois.
    ("Un/c.yml", "Quatre/Un/z.yml", |collection| {
        collection.rename(&rel("Un/c.yml"), "z")?;
        collection.relocate(&rel("Un"), &rel("Deux"), None)?;
        collection.rename(&rel("Deux"), "Quatre")
    }),
    ("Un/c.yml", "Trois/c.yml", |collection| {
        collection.rename(&rel("Un"), "Deux (2)")?;
        collection.rename(&rel("Deux (2)/c.yml"), "C")?;
        collection.rename(&rel("Deux (2)/C.yml"), "c")?;
        collection.rename(&rel("Deux (2)"), "Trois")
    }),
];

/// Un autre programme change un fichier, puis un de nos gestes le réécrit, le renomme ou le déplace avant l'annonce : son
/// changement est annoncé quand même, sous le nouveau nom. Notre propre écriture qui précède un geste, non.
#[test]
fn a_change_just_before_our_gesture_is_announced() {
    for (path, now, play) in GESTURES {
        for is_ours in [false, true] {
            let bench = sample();
            bench.write("a.yml", numbered("a", "1"));
            bench.write("b.yml", numbered("b", "2"));
            let collection = bench.open();
            let mut quiet = Quiet::new(&collection);
            let changed = bench.text(path).replace("GET", "DELETE");
            if is_ours {
                let hash = collection.read(&rel(path)).unwrap().hash;
                written(collection.save_text(&rel(path), Some(hash), &changed));
            } else {
                bench.write(path, &changed);
            }
            play(&collection).unwrap();
            assert!(bench.text(now).contains("DELETE"));
            let expected: &[&str] = if is_ours { &[] } else { &[now] };
            assert_eq!(quiet.files(), expected, "{path} {now}");
            assert_eq!(quiet.files(), [""; 0], "une seule fois");
        }
    }
}

/// Des relevés sans fin pendant nos gestes : ils en voient la moitié. Aucun n'est pris pour l'œuvre d'un autre, et ce qui
/// suit n'est pas oublié.
#[test]
fn a_look_during_our_own_write_is_taken_again() {
    let bench = sample();
    let collection = bench.open();
    let mut quiet = Quiet::new(&collection);
    let is_over = std::sync::atomic::AtomicBool::new(false);
    let end = std::time::Instant::now() + LONG;
    let announced = std::thread::scope(|scope| {
        let looks = scope.spawn(|| {
            let mut announced = Vec::new();
            while !is_over.load(SeqCst) && std::time::Instant::now() < end {
                announced.extend(quiet.look().unwrap_or_default());
            }
            announced
        });
        for n in 0..60 {
            // Le temps qu'un relevé commence : sinon le verrou passerait d'un de nos gestes au suivant.
            std::thread::sleep(Duration::from_millis(n % 5));
            let item = new_item(NewKind::Request, &format!("n{n}"));
            let path = collection.create(&rel("Un"), None, &item).unwrap().path;
            let path = collection.relocate(&path, &rel("Deux"), None).unwrap().path;
            collection.rename(&path, &format!("m{n}")).unwrap();
        }
        is_over.store(true, SeqCst);
        looks.join().unwrap()
    });
    assert_eq!(announced, [""; 0]);
    bench.write("a.yml", REQUEST);
    assert_eq!(quiet.files(), ["a.yml"]);
}

/// D-PERF-05
#[test]
fn what_is_not_in_the_tree_announces_nothing() {
    let bench = sample();
    bench.write(
        "opencollection.yml",
        "extensions:\n  bruno:\n    ignore: [brouillons]\n",
    );
    let left_out = [
        ".git/objects/ab",
        "node_modules/x",
        "Un/node_modules",
        "target/debug",
        "brouillons",
        ".vscode",
    ];
    for folder in left_out {
        bench.write(&format!("{folder}/a.yml"), REQUEST);
    }
    bench.write("journal.log", "");
    let watched = Watched::new(bench);
    for folder in left_out {
        watched.bench.write(&format!("{folder}/a.yml"), "a: 1\n");
        watched
            .bench
            .write(&format!("{folder}/neuf/b.yml"), "a: 1\n");
    }
    watched.bench.write(".iamapi-Ab12.tmp", "x");
    watched.bench.write("journal.log", "une ligne\n");
    watched.bench.write("image.png", "x");
    // Premier témoin, qui ne touche pas à l'arbre : rien n'a pu être annoncé avec lui.
    let other = r#"{"id":"11111111-2222-4333-8444-555555555555"}"#;
    watched.bench.write("iamapi.json", other);
    assert!(matches!(watched.next(), Change::Identity { .. }));
    watched.bench.write("a.yml", REQUEST);
    assert!(matches!(watched.next(), Change::Tree));
    assert!(matches!(watched.next(), Change::Files(files) if files == [rel("a.yml")]));
}

#[test]
fn a_link_is_followed_inside_the_collection_only() {
    let (bench, outside) = (sample(), Bench::request());
    links::link_dir(outside.dir.path(), &bench.path("dehors"));
    links::link_dir(
        &bench.path("Un").canonicalize().unwrap(),
        &bench.path("dedans"),
    );
    let watched = Watched::new(bench);
    outside.write("a.yml", "a: 1\n");
    assert_eq!(watched.files(), [""; 0]);
    // Il figure deux fois dans l'arbre.
    watched.bench.write("Un/c.yml", REQUEST);
    assert_eq!(watched.files(), ["Un/c.yml", "dedans/c.yml"]);
}

/// Un collègue répond « c'est une copie », puis `git pull` : le coffre doit être rattaché.
#[test]
fn a_new_uuid_is_told_apart_from_another_field() {
    const OTHER: &str = "11111111-2222-4333-8444-555555555555";
    let first = "b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655";
    let watched = Watched::new(sample());
    let id = |change: Change| match change {
        Change::Identity { new_id } => new_id.map(|id| id.to_string()),
        change => panic!("{change:?}"),
    };
    let write = |text: String| watched.bench.write("iamapi.json", text);
    write(format!(r#"{{"id":"{first}","couleur":"bleu"}}"#));
    assert_eq!(id(watched.next()), None);
    write(format!(r#"{{"id":"{OTHER}"}}"#));
    assert_eq!(id(watched.next()).as_deref(), Some(OTHER));
    // Disparu ou illisible : l'identité de la session reste. Revenu tel quel : rien de neuf non plus.
    fs::remove_file(watched.bench.path("iamapi.json")).unwrap();
    assert_eq!(id(watched.next()), None);
    write(format!(r#"{{"id":"{OTHER}"}}"#));
    assert_eq!(id(watched.next()), None);
    // Le nôtre aussi : c'est ainsi que l'application apprend la création du premier.
    let renewed = watched.collection.renew_id().unwrap().to_string();
    assert_eq!(id(watched.next()), Some(renewed));
}

/// `git checkout` : quelques annonces, pas une par fichier, et aucun fichier oublié.
#[test]
fn thousands_of_files_changed_at_once_make_a_few_announcements() {
    const FOLDERS: usize = 60;
    const FILES: usize = 50;
    let bench = Bench::new();
    let paths: Vec<_> = (0..FOLDERS)
        .flat_map(|folder| (0..FILES).map(move |file| format!("d{folder}/r{file}.yml")))
        .collect();
    // Un dossier sur deux n'existe pas encore.
    for path in paths
        .iter()
        .filter(|path| path.as_bytes()[path.find('/').unwrap() - 1] % 2 == 0)
    {
        bench.write(path, REQUEST);
    }
    let watched = Watched::new(bench);
    paths
        .iter()
        .for_each(|path| watched.bench.write(path, "info:\n  type: http\n"));

    let (mut announced, mut left) = (0, HashSet::<String>::from_iter(paths));
    while !left.is_empty() {
        announced += 1;
        if let Change::Files(files) = watched.next() {
            for file in files {
                left.remove(file.as_str());
            }
        }
    }
    println!("{} fichiers, {announced} annonces", FOLDERS * FILES);
    assert!(announced <= 40, "{announced} annonces");
}

#[test]
fn a_root_moved_or_removed_stops_everything() {
    for is_removed in [false, true] {
        let bench = Bench::new();
        bench.write("collection/opencollection.yml", "");
        let root = bench.path("collection");
        let collection = Collection::open(&root).unwrap();
        let (sender, changes) = channel();
        let _watcher = collection
            .watch(move |change| sender.send(change).unwrap_or_default())
            .unwrap();
        match is_removed {
            true => fs::remove_dir_all(&root).unwrap(),
            false => fs::rename(&root, bench.path("ailleurs")).unwrap(),
        }
        let stopped = std::iter::from_fn(|| changes.recv_timeout(LONG).ok()).last();
        assert!(
            matches!(stopped, Some(Change::Stopped(error)) if error.code == Code::StoreNotCollection)
        );
    }
}

/// Le fil rend ce qu'il tient : l'appel de l'application, la veille du système.
#[test]
fn dropping_the_watcher_stops_the_thread() {
    let bench = sample();
    let collection = bench.open();
    let (sender, changes) = channel();
    let watcher = collection
        .watch(move |change| sender.send(change).unwrap_or_default())
        .unwrap();
    bench.write("a.yml", REQUEST);
    changes.recv_timeout(LONG).unwrap();
    drop(watcher);
    bench.write("b.yml", REQUEST);
    // L'émetteur disparaît avec le fil : l'attente finit d'elle-même.
    let start = std::time::Instant::now();
    while changes.recv_timeout(LONG).is_ok() {}
    assert!(start.elapsed() < LONG, "le fil tourne encore");
}

/// Aucun verrou n'est tenu pendant l'appel : l'application peut y relire et y enregistrer.
#[test]
fn the_collection_can_be_used_from_the_announcement() {
    let bench = sample();
    let collection = Arc::new(bench.open());
    let inside = Arc::clone(&collection);
    let (sender, done) = channel();
    let _watcher = collection.watch(move |change| {
        if let Change::Files(files) = change {
            let state = inside.read(&files[0]).unwrap();
            let saved = inside.save(&files[0], Some(state.hash), &json!({ "lu": 1 }));
            sender
                .send((files, matches!(saved, Ok(Saved::Written(_)))))
                .unwrap_or_default();
        }
    });
    bench.write("a.yml", REQUEST);
    assert_eq!(done.recv_timeout(LONG).unwrap(), (vec![rel("a.yml")], true));
}

/// Lancé par les tests suivants, dans son propre processus. Compte les veilles posées, puis attend un changement.
#[cfg(target_os = "linux")]
#[test]
fn child_counts_its_watches() {
    let Some(dir) = child_dir("veilles") else {
        return;
    };
    let collection = Collection::open(&dir).unwrap();
    let (sender, changes) = channel();
    let _watcher = collection
        .watch(move |change| sender.send(change).unwrap_or_default())
        .unwrap();
    let limit = fs::read_to_string(dir.join("limite")).ok();
    if limit.is_some() {
        let slowed = changes.recv_timeout(LONG).unwrap();
        assert!(
            matches!(slowed, Change::Slowed(error) if error.to_string() == "store.watch_limit seconds=5")
        );
    }
    let watches = || -> usize {
        let entries = fs::read_dir("/proc/self/fdinfo").unwrap();
        let infos = entries.filter_map(|entry| fs::read_to_string(entry.ok()?.path()).ok());
        let count = |info: String| info.matches("inotify wd:").count();
        infos.map(count).sum()
    };
    // Une limite atteinte en route rend tout : elle vaut pour tous les programmes de l'utilisateur. `notify` le fait depuis
    // son propre fil, un peu après l'annonce.
    let expected = if limit.is_some() { 0 } else { 5 };
    let end = std::time::Instant::now() + LONG;
    while watches() != expected && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(watches(), expected);
    // Deux fois : la surveillance regarde toujours une seconde fois peu après son départ.
    for round in ["a: 1\n", "a: 23\n"] {
        let mut left = ["a.yml", "Un/c.yml", "Un/Sous/d.yml", "Deux/e.yml"].to_vec();
        for path in &left {
            fs::write(dir.join(path), round).unwrap();
        }
        while !left.is_empty() {
            if let Change::Files(files) = changes.recv_timeout(LONG).unwrap() {
                left.retain(|path| !files.contains(&rel(path)));
            }
        }
    }
}

/// La racine, `Un`, `Un/Sous`, `Deux` et `environments` : un dossier de l'arbre, une veille.
#[cfg(target_os = "linux")]
fn sample_and_many_useless_folders() -> Bench {
    let bench = sample();
    bench.write("environments/Recette.yml", "variables: []\n");
    for index in 0..30 {
        bench.write(&format!("node_modules/m{index}/a.js"), "");
        bench.write(&format!(".git/objects/{index}/x"), "");
    }
    bench
}

#[cfg(target_os = "linux")]
#[test]
fn only_the_folders_of_the_tree_are_watched() {
    let bench = sample_and_many_useless_folders();
    let mut child = child(
        "store::tests::watch::child_counts_its_watches",
        "veilles",
        bench.dir.path(),
    );
    assert!(child.status().unwrap().success());
}

/// Limite réelle du système, abaissée dans un espace de noms : les changements arrivent encore, par relecture.
#[cfg(target_os = "linux")]
#[test]
fn a_system_that_refuses_to_watch_is_worked_around() {
    let bench = sample_and_many_useless_folders();
    let limited = "cat \"$IAMAPI_TEST_DIR/limite\" > /proc/sys/user/max_inotify_watches && exec \"$0\" \"$@\"";
    let direct = child(
        "store::tests::watch::child_counts_its_watches",
        "veilles",
        bench.dir.path(),
    );
    let mut command = Command::new("unshare");
    command.args(["-Ur", "sh", "-c"]);
    let possible = command
        .args(["echo 0 > /proc/sys/user/max_inotify_watches"])
        .status();
    if !possible.is_ok_and(|status| status.success()) {
        println!("SAUTÉ : ce système ne laisse pas abaisser la limite");
        return;
    }
    for limit in ["0", "3"] {
        bench.write("limite", limit);
        let mut command = Command::new("unshare");
        command
            .args(["-Ur", "sh", "-c", limited])
            .arg(direct.get_program())
            .args(direct.get_args());
        command.envs(
            direct
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        );
        assert!(command.status().unwrap().success(), "{limit}");
    }
}

/// Coût pour 5 000 requêtes dans 100 dossiers. À lancer en version optimisée.
#[test]
#[ignore = "mesure"]
fn measures_a_large_collection() {
    let bench = Bench::new();
    for index in 0..5_000 {
        bench.write(&format!("d{}/r{index}.yml", index % 100), REQUEST);
    }
    let collection = bench.open();
    let memory = || {
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let line = status
            .lines()
            .find(|line| line.starts_with("VmRSS"))
            .map(str::to_owned);
        line.unwrap_or_default()
    };
    // Temps de calcul de tous les fils, en nanosecondes.
    let cpu = || -> u64 {
        let tasks = fs::read_dir("/proc/self/task").into_iter().flatten();
        let times =
            tasks.filter_map(|task| fs::read_to_string(task.ok()?.path().join("schedstat")).ok());
        times
            .filter_map(|time| time.split(' ').next()?.parse::<u64>().ok())
            .sum()
    };
    println!("avant : {}", memory());
    let (sender, changes) = channel();
    let start = std::time::Instant::now();
    let _watcher = collection
        .watch(move |change| sender.send(change).unwrap_or_default())
        .unwrap();
    println!("démarrage : {:?}, {}", start.elapsed(), memory());
    std::thread::sleep(Duration::from_secs(1));
    let start = std::time::Instant::now();
    bench.write("d1/r1.yml", "a: 1\n");
    changes.recv_timeout(LONG).unwrap();
    println!("annonce : {:?}", start.elapsed());
    for index in 0..3_000 {
        bench.write(&format!("d{}/r{index}.yml", index % 100), "a: 2\n");
    }
    std::thread::sleep(Duration::from_secs(5));
    println!(
        "3 000 fichiers : {} annonces, {}",
        changes.try_iter().count(),
        memory()
    );
    let before = cpu();
    std::thread::sleep(Duration::from_secs(12));
    println!("12 s de repos : {} µs de calcul", (cpu() - before) / 1_000);
}
