//! Ce que seul Windows sait faire : casse, chemins longs, fichiers tenus ouverts.

use super::*;
use crate::files;
use std::os::windows::fs::OpenOptionsExt;
use std::time::Instant;

const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;

fn hold(bench: &Bench, share: u32) -> fs::File {
    let mut options = fs::File::options();
    options
        .read(true)
        .share_mode(share)
        .open(bench.path("a.yml"))
        .unwrap()
}

/// Un éditeur ou un antivirus tient le fichier un instant, sans partager sa suppression.
#[test]
fn a_file_held_for_a_moment_is_saved_once_released() {
    for share in [SHARE_READ | SHARE_WRITE, SHARE_READ] {
        let bench = Bench::request();
        let (collection, path) = (bench.open(), rel("a.yml"));
        let base = collection.read(&path).unwrap().hash;
        let held = hold(&bench, share);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                drop(held);
            });
            written(collection.save(&path, Some(base), &json!({ "a": 1 })));
        });
        assert_eq!(bench.text("a.yml"), "a: 1\n");
    }
}

/// Beaucoup de programmes écrivent un fichier sans le partager du tout. L'arbre est relu à ce moment-là.
/// Plusieurs essais : sur une machine chargée, le fichier peut être rendu trop tard.
#[test]
fn a_file_being_written_is_read_once_released() {
    let bench = Bench::request();
    let collection = bench.open();
    let is_read = |_| {
        let held = hold(&bench, 0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(40));
                drop(held);
            });
            collection.tree().unwrap().items[0].error.is_none()
        })
    };
    assert!((0..10).any(is_read));
    let _held = hold(&bench, 0);
    assert_eq!(code(collection.read(&rel("a.yml"))), Code::StoreRead);
}

#[test]
fn a_file_held_for_good_is_left_as_it_is() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let base = collection.read(&path).unwrap().hash;
    let held = hold(&bench, SHARE_READ | SHARE_WRITE);
    let start = Instant::now();
    let refused = collection
        .save(&path, Some(base), &json!({ "a": 1 }))
        .unwrap_err();
    let cause = std::error::Error::source(&refused).unwrap();
    println!("abandon après {:?} : {cause}", start.elapsed());
    assert_eq!(refused.code, Code::StoreWrite);
    drop(held);
    assert_eq!(
        (bench.text("a.yml").as_str(), bench.files().len()),
        (REQUEST, 2)
    );
}

/// Le nom sur le disque garde sa casse : sans quoi Git verrait un renommage.
#[test]
fn a_name_is_found_whatever_its_case() {
    let bench = Bench::request();
    bench.write("Sous/b.yml", REQUEST);
    let collection = bench.open();
    for (asked, real) in [("A.YML", "a.yml"), ("sous/B.yml", "Sous/b.yml")] {
        let before = collection.read(&rel(real)).unwrap();
        let now = written(collection.save(&rel(asked), Some(before.hash), &json!({ "a": 1 })));
        let tree = tree::shown(&collection.tree().unwrap().items);
        assert!(tree.iter().any(|path| path == real), "{tree:?}");
        // La mémoire de la session est celle du fichier, pas de l'écriture de son nom.
        written(collection.save(&rel(real), Some(now.hash), &before.value));
        assert_eq!(bench.text(real), REQUEST);
    }
}

/// Windows ne distingue pas la casse : ce lien reste dans la collection.
#[test]
fn a_junction_written_in_another_case_stays_inside() {
    let bench = Bench::new();
    bench.write("Dossier/r.yml", REQUEST);
    let folder = bench.path("Dossier").canonicalize().unwrap();
    let folder = folder.to_str().unwrap().trim_start_matches(r"\\?\");
    links::link_dir(Path::new(&folder.to_uppercase()), &bench.path("jonction"));
    links::link_dir(
        Path::new(&folder.to_uppercase()),
        &bench.path("Dossier/boucle"),
    );

    let tree = bench.open().tree().unwrap();

    let expected = [
        "Dossier/",
        "Dossier/boucle/",
        "Dossier/r.yml",
        "jonction/",
        "jonction/boucle/",
        "jonction/r.yml",
    ];
    assert_eq!(tree::shown(&tree.items), expected);
    assert!(tree::find(&tree.items, "jonction/r.yml").error.is_none());
}

/// Au-delà de 260 caractères, Windows demande une écriture spéciale du chemin.
#[test]
fn long_paths_are_read_and_saved() {
    let bench = Bench::new();
    let root = bench.dir.path().canonicalize().unwrap();
    let folder = vec!["un dossier au nom assez long pour déborder".to_owned(); 8].join("/");
    let deep = root.join(folder.replace('/', "\\"));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("a.yml"), REQUEST).unwrap();
    let path = rel(&format!("{folder}/a.yml"));
    assert!(path.as_str().len() > 260);

    let collection = bench.open();
    let paths = tree::shown(&collection.tree().unwrap().items);
    assert_eq!(paths.last().map(String::as_str), Some(path.as_str()));
    let base = collection.read(&path).unwrap().hash;
    written(collection.save(&path, Some(base), &json!({ "a": 1 })));
    assert_eq!(collection.read(&path).unwrap().value, json!({ "a": 1 }));
}

/// Bruno reçoit les fichiers dans l'ordre du système, sans distinction de casse, et le garde à égalité.
#[test]
fn requests_of_equal_rank_follow_the_order_of_the_system() {
    let bench = Bench::new();
    for name in ["é", "B", "a", "10", "2", "Z", "c", "1", "É2", "a b"] {
        bench.write(
            &format!("{name}.yml"),
            format!("info:\n  name: '{name}'\n  type: http\n"),
        );
    }
    let tree = bench.open().tree().unwrap();
    let names: Vec<_> = tree.items.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(
        names,
        ["1", "10", "2", "a b", "a", "B", "c", "Z", "é", "É2"]
    );
}

/// Un lien posé pendant la lecture d'un lot ferait contacter le partage où il mène. Tant qu'elle dure, ni le dossier, ni
/// celui qui le contient ne cède sa place. Ses fichiers, si : un `git checkout` les remplace.
#[test]
fn a_folder_cannot_be_replaced_while_a_batch_is_read() {
    use crate::store::tree::{batches, describe_batch};
    let bench = Bench::new();
    for name in ["a", "b"] {
        bench.write(&format!("sous/deux/{name}.yml"), REQUEST);
    }
    let root = root(&bench);
    let listing = listing::scan(&root, &Default::default(), &listing::LIMITS).unwrap();
    let batch = batches(listing.files).pop().unwrap();
    let folder = bench.path("sous/deux");
    let nodes = describe_batch(&root, batch, |_, file| {
        for folder in ["sous/deux", "sous"] {
            fs::rename(bench.path(folder), bench.path("ailleurs")).unwrap_err();
        }
        fs::remove_file(file).unwrap();
        fs::remove_dir(&folder).unwrap_err();
        Ok(json!({ "info": { "type": "http" } }))
    });
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|(_, node)| node.error.is_none()));
    fs::remove_dir(&folder).unwrap();
}

/// Suivre ce lien enverrait au serveur une preuve du mot de passe de la session.
#[test]
fn a_link_to_a_network_share_is_refused() {
    let bench = Bench::new();
    for (name, target) in [
        ("a.yml", r"\\127.0.0.1\absent\a.yml"),
        ("b.yml", r"\??\UNC\127.0.0.1\absent\b.yml"),
    ] {
        if let Err(error) = std::os::windows::fs::symlink_file(target, bench.path(name)) {
            println!("SAUTÉ : ce compte ne peut pas créer de lien ({error})");
            return;
        }
        assert_eq!(
            code(bench.open().read(&rel(name))),
            Code::StoreOutside,
            "{target}"
        );
    }
    let tree = bench.open().tree().unwrap();
    assert!(
        tree.items
            .iter()
            .all(|node| node.error.as_ref().unwrap().code == Code::StoreOutside)
    );
}

/// Le verrou s'efface à sa fermeture : pas ce que viserait un lien de même nom, livré avec la collection.
#[test]
fn a_link_in_place_of_the_lock_does_not_delete_its_target() {
    let (bench, outside) = (Bench::request(), Bench::request());
    let link = bench.path(".iamapi-verrou.tmp");
    if let Err(error) = std::os::windows::fs::symlink_file(outside.path("a.yml"), link) {
        println!("SAUTÉ : ce compte ne peut pas créer de lien ({error})");
        return;
    }
    let (collection, path) = (bench.open(), rel("a.yml"));
    let base = collection.read(&path).unwrap().hash;
    written(collection.save(&path, Some(base), &json!({ "a": 1 })));
    assert_eq!(
        (outside.text("a.yml").as_str(), bench.text("a.yml").as_str()),
        (REQUEST, "a: 1\n")
    );
}

const LOCK: &str = ".iamapi-verrou.tmp";

/// Le verrou est un fichier. Une collection peut contenir quelque chose de ce nom : rien ne doit l'effacer, et
/// il ne doit pas empêcher d'enregistrer.
#[test]
fn whatever_bears_the_name_of_the_lock_is_kept_and_does_not_block() {
    for kind in ["dossier", "jonction", "fichier", "lecture seule"] {
        let (bench, outside) = (Bench::request(), Bench::request());
        let lock = bench.path(LOCK);
        match kind {
            "dossier" => bench.write(&format!("{LOCK}/x"), "gardé"),
            "jonction" => links::link_dir(outside.dir.path(), &lock),
            _ => bench.write(LOCK, "gardé"),
        }
        if kind == "lecture seule" {
            set_readonly(&lock, true);
        }
        let before = fs::symlink_metadata(&lock).unwrap();
        let (collection, path) = (bench.open(), rel("a.yml"));
        let base = collection.read(&path).unwrap().hash;

        written(collection.save(&path, Some(base), &json!({ "a": 1 })));

        let after = fs::symlink_metadata(&lock).unwrap();
        assert_eq!(after.file_type(), before.file_type(), "{kind}");
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        assert_eq!(outside.files().len(), 2, "{kind}");
        // Il sert alors lui-même de verrou.
        let held = files::lock_dir(bench.dir.path()).unwrap();
        let refused = files::lock_dir(bench.dir.path()).unwrap_err();
        println!("{kind}, verrou tenu : {refused:?}");
        drop(held);
        files::lock_dir(bench.dir.path()).unwrap();
        if kind == "lecture seule" {
            set_readonly(&lock, false);
        }
    }
}

/// Tenu par un éditeur, l'ancien fichier ne peut pas être retiré : le nouveau l'est, et rien n'a changé.
#[test]
fn a_file_held_for_good_is_not_moved_by_halves() {
    let bench = Bench::request();
    fs::create_dir(bench.path("sous")).unwrap();
    let collection = bench.open();
    let before = bench.files();
    let held = hold(&bench, SHARE_READ | SHARE_WRITE);
    let renamed = collection.rename(&rel("a.yml"), "Autre");
    assert_eq!(code(renamed), Code::StoreWrite);
    let moved = collection.relocate(&rel("a.yml"), &rel("sous"), None);
    assert_eq!(code(moved), Code::StoreWrite);
    drop(held);
    assert_eq!(bench.files(), before);
    collection.rename(&rel("a.yml"), "Autre").unwrap();
}

/// Un antivirus ouvre chaque fichier neuf, notre temporaire compris, sans partager sa suppression.
#[test]
fn a_new_file_held_for_a_moment_is_created_once_released() {
    let bench = Bench::new();
    let path = bench.path("a.yml");
    let staged = files::stage(&path, b"a: 1\n").unwrap();
    let mut entries = fs::read_dir(bench.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let temporary = entries.find(|path| path.extension().is_some_and(|end| end == "tmp"));
    let mut options = fs::File::options();
    options.read(true).share_mode(SHARE_READ | SHARE_WRITE);
    let held = options.open(temporary.unwrap()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        staged.create().unwrap();
    });
    assert_eq!(bench.text("a.yml"), "a: 1\n");
    // Un nom pris n'est pas un fichier tenu : la réponse est la même, et immédiate.
    let taken = files::stage(&path, b"a: 2\n")
        .unwrap()
        .create()
        .unwrap_err();
    assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        (bench.text("a.yml").as_str(), bench.files().len()),
        ("a: 1\n", 2)
    );
}

/// Un fichier ouvert empêche Windows de déplacer son dossier. Rien ne change, et l'erreur le dit.
#[test]
fn a_folder_that_contains_an_open_file_stays_where_it_is() {
    let bench = Bench::new();
    bench.write("un/r.yml", REQUEST);
    fs::create_dir(bench.path("deux")).unwrap();
    let collection = bench.open();
    let before = bench.files();
    let held = fs::File::options()
        .read(true)
        .share_mode(SHARE_READ | SHARE_WRITE)
        .open(bench.path("un/r.yml"))
        .unwrap();
    let error = collection.rename(&rel("un"), "Autre").unwrap_err();
    assert_eq!(error.to_string(), "store.write path=un");
    let moved = collection.relocate(&rel("un"), &rel("deux"), None);
    assert_eq!(code(moved), Code::StoreWrite);
    drop(held);
    assert_eq!(bench.files(), before);
    collection.rename(&rel("un"), "Autre").unwrap();
    assert_eq!(bench.text("Autre/r.yml"), REQUEST);
}

/// Une veille par dossier bloquerait celui qui le contient : la nôtre n'en pose qu'une, sur la racine.
#[test]
fn a_watched_folder_can_still_be_renamed() {
    let bench = Bench::new();
    bench.write("un/deux/trois/r.yml", REQUEST);
    let collection = bench.open();
    let _watcher = collection.watch(|_| {}).unwrap();
    fs::rename(bench.path("un"), bench.path("autre")).unwrap();
    collection.rename(&rel("autre/deux"), "Encore").unwrap();
    fs::remove_dir_all(bench.path("autre")).unwrap();
}

/// Le dossier du test, vu par le partage d'administration de cette machine : un partage réseau n'a pas toutes les façons
/// de renommer d'un disque local.
#[test]
fn a_network_share_accepts_every_gesture() {
    let bench = Bench::new();
    bench.write("un/r.yml", REQUEST);
    bench.write("a.yml", REQUEST);
    fs::create_dir(bench.path("deux")).unwrap();
    let local = bench.dir.path().canonicalize().unwrap();
    let local = local.to_str().unwrap().trim_start_matches(r"\\?\");
    let share = format!(r"\\127.0.0.1\{}", local.replacen(':', "$", 1));
    let collection = match Collection::open(Path::new(&share)) {
        Ok(collection) => collection,
        Err(error) => return println!("SAUTÉ : partage d'administration inaccessible ({error})"),
    };
    let (sender, changes) = std::sync::mpsc::channel();
    let watcher = collection.watch(move |change| sender.send(change).unwrap_or_default());
    let _watcher = watcher.unwrap();

    collection.rename(&rel("un"), "Autre").unwrap();
    collection.rename(&rel("Autre"), "AUTRE").unwrap();
    let copy = collection.duplicate(&rel("AUTRE")).unwrap().path;
    collection.relocate(&copy, &rel("deux"), None).unwrap();
    collection.rename(&rel("a.yml"), "b").unwrap();
    collection
        .relocate(&rel("b.yml"), &rel("deux"), None)
        .unwrap();

    assert_eq!(bench.text("AUTRE/r.yml"), REQUEST);
    assert_eq!(bench.text("deux/AUTRE (2)/r.yml"), REQUEST);
    assert!(bench.path("deux/b.yml").exists() && !bench.path("a.yml").exists());
    bench.write("dehors.yml", REQUEST);
    let is_announced =
        |change| matches!(change, Change::Files(files) if files == [rel("dehors.yml")]);
    while !is_announced(changes.recv_timeout(Duration::from_secs(60)).unwrap()) {}
    println!("partage essayé : {share}");
}
