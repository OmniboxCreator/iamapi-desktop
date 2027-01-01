//! Création groupée : un import entier, ou rien.

use super::watch::Quiet;
use super::*;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

fn request(name: &str, seq: u32) -> Value {
    json!({
        "info": { "name": name, "type": "http", "seq": seq },
        "http": { "method": "GET", "url": "http://127.0.0.1:9/" },
    })
}

fn folder(name: &str) -> Value {
    json!({ "info": { "name": name, "type": "folder", "seq": 0 }, "request": { "auth": "inherit" } })
}

fn new(path: &str, value: Value) -> NewFile {
    NewFile {
        path: rel(path),
        value,
    }
}

/// Dossier `Achats` et son contenu, dans `parent`.
fn purchases(parent: &str) -> Vec<NewFile> {
    let at = |path: &str| format!("{parent}Achats/{path}");
    vec![
        new(&at("folder.yml"), folder("Achats")),
        new(&at("b.yml"), request("b", 1000)),
        new(&at("a.yml"), request("a", 2000)),
        new(&at("Retours/folder.yml"), folder("Retours")),
        new(&at("Retours/c.yml"), request("c", 1000)),
    ]
}

fn collection() -> NewFile {
    new(
        "opencollection.yml",
        json!({ "opencollection": "1.0.0", "info": { "name": "Achats" } }),
    )
}

/// Tous les noms du dossier, cachés compris.
fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Arrêtée avant ou pendant l'écriture : rien n'en reste, et la suivante aboutit.
#[test]
fn a_stopped_writing_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Achats");
    let files: Vec<_> = (0..500)
        .map(|n| match n {
            0 => collection(),
            n => new(&format!("{n}.yml"), request(&n.to_string(), n)),
        })
        .collect();
    let progress = Progress::default();
    let stopped = std::thread::scope(|scope| {
        let writing = scope.spawn(|| Collection::stage_new(&root, &files, &progress));
        // Pas avant le premier fichier : c'est pendant l'écriture que l'on y renonce.
        while progress.written.load(Relaxed) == 0 {
            std::thread::yield_now();
        }
        progress.stop.store(true, Relaxed);
        writing.join().unwrap()
    });
    match stopped {
        Err(error) => assert_eq!(error.code, Code::StoreCancelled),
        // Un disque plus rapide que ce fil : elle est complète, et abandonnée.
        Ok(staged) => drop(staged),
    }
    assert_eq!(names(dir.path()), [""; 0]);
    let refused = Collection::stage_new(&root, &files, &progress);
    assert_eq!(refused.err().unwrap().code, Code::StoreCancelled);
    assert_eq!(names(dir.path()), [""; 0]);

    let progress = Progress::default();
    let staged = Collection::stage_new(&root, &files, &progress).unwrap();
    assert_eq!(progress.written.load(Relaxed), files.len());
    Collection::init_staged(&root, staged).unwrap();
    assert_eq!(names(dir.path()), ["Achats"]);
}

#[test]
fn a_new_collection_is_written_at_once_with_its_identity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pas encore/Achats");
    let mut files = vec![collection()];
    files.extend(purchases(""));

    let (collection, created) = Collection::init_with(&root, &files).unwrap();

    assert!(collection.id().unwrap().is_some());
    assert_eq!(
        names(&root),
        [".gitignore", "Achats", "iamapi.json", "opencollection.yml"]
    );
    assert_eq!(
        names(root.parent().unwrap()),
        ["Achats"],
        "le dossier caché est parti"
    );
    assert_eq!(
        create::shown(&collection),
        [
            "Achats/",
            "Achats/Retours/",
            "Achats/Retours/c.yml",
            "Achats/b.yml",
            "Achats/a.yml"
        ]
    );
    // De quoi reconnaître un fichier que personne n'a touché, et tous y sont : rien d'autre n'est sur le disque.
    let paths = files.iter().map(|file| file.path.as_str());
    let expected: Vec<_> = paths.chain([".gitignore", "iamapi.json"]).collect();
    let found: Vec<_> = created.iter().map(|one| one.path.as_str()).collect();
    assert_eq!(found, expected);
    for one in &created {
        let bytes = fs::read(root.join(one.path.as_str())).unwrap();
        assert_eq!((one.before, one.after), (None, Hash::of(&bytes)));
    }
    // Les droits sont ceux d'un dossier ordinaire, pas ceux du dossier caché.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let plain = dir.path().join("témoin");
        fs::create_dir(&plain).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&root), mode(&plain));
    }
}

#[test]
fn a_new_collection_never_takes_an_existing_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Achats");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("notes.txt"), "à garder").unwrap();

    let error = Collection::init_with(&root, &[collection()]).err().unwrap();

    assert_eq!(error.code, Code::StoreExists);
    assert_eq!(names(&root), ["notes.txt"]);
    assert_eq!(names(dir.path()), ["Achats"]);
    let file = dir.path().join("fichier");
    fs::write(&file, "à garder").unwrap();
    assert_eq!(
        Collection::init_with(&file, &[collection()])
            .err()
            .unwrap()
            .code,
        Code::StoreExists
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "à garder");
}

/// À la fin de son dossier, comme un élément créé seul.
#[test]
fn a_folder_goes_last_among_its_neighbours() {
    let bench = Bench::with(&[
        ("opencollection.yml", "info:\n  name: Essai\n"),
        ("d/folder.yml", "info:\n  name: d\n  type: folder\n"),
        (
            "d/z/folder.yml",
            "info:\n  name: z\n  type: folder\n  seq: 7\n",
        ),
        ("d/r.yml", REQUEST),
    ]);
    let collection = bench.open();

    let created = collection.create_all(&purchases("d/")).unwrap();

    let shown = create::shown(&collection);
    let own: Vec<_> = shown
        .iter()
        .filter(|path| path.matches('/').count() < 3)
        .collect();
    assert_eq!(
        own,
        [
            "d/",
            "d/z/",
            "d/Achats/",
            "d/Achats/b.yml",
            "d/Achats/a.yml",
            "d/r.yml"
        ]
    );
    let new: Vec<_> = created.iter().filter(|one| one.before.is_none()).collect();
    assert_eq!(new.len(), 5);
    for one in &created {
        assert_eq!(
            collection.read(&one.path).unwrap().hash,
            one.after,
            "{}",
            one.path
        );
    }
    assert!(collection.id().unwrap().is_some());
}

/// Un nom pris entre le plan et l'écriture, même à la casse près : rien n'est écrit, rien n'est remplacé.
#[test]
fn a_name_taken_in_the_meantime_stops_everything() {
    for taken in ["Achats", "ACHATS"] {
        let bench = Bench::new();
        bench.write(&format!("{taken}/à garder.txt"), "x");
        let collection = bench.open();
        let before = bench.files();

        let error = collection.create_all(&purchases("")).err().unwrap();

        assert_eq!(error.to_string(), "store.write path=Achats", "{taken}");
        assert_eq!(bench.files(), before);
        assert_eq!(names(bench.dir.path()), [taken, "opencollection.yml"]);
    }
}

/// Panne en route : un fichier impossible à écrire, après des centaines d'autres.
#[test]
fn a_failure_halfway_leaves_nothing_behind() {
    let bench = Bench::new();
    bench.write(
        "voisin/folder.yml",
        "info:\n  name: voisin\n  type: folder\n",
    );
    let collection = bench.open();
    let before = bench.files();
    let mut files = purchases("");
    files.extend((0..300).map(|n| new(&format!("Achats/r{n}.yml"), request("r", 1000))));
    // Ce nom est aussi celui d'un dossier.
    files.push(new("Achats/Retours", request("x", 1000)));

    let error = collection.create_all(&files).err().unwrap();

    assert_eq!(error.code, Code::StoreWrite);
    assert_eq!(bench.files(), before);
    assert_eq!(names(bench.dir.path()), ["opencollection.yml", "voisin"]);
}

#[test]
fn an_environment_is_created_under_its_exact_name() {
    let bench = Bench::new();
    let collection = bench.open();
    // Au plus long, avec un numéro : le raccourcir encore en changerait.
    let path = format!("environments/{} (2).yml", "é".repeat(50));
    let environment = || new(&path, json!({ "name": "x", "variables": [] }));

    let created = collection.create_all(&[environment()]).unwrap();

    assert_eq!(created[0].path.as_str(), path);
    assert_eq!(
        collection.read(&created[0].path).unwrap().hash,
        created[0].after
    );
    let before = bench.files();
    let error = collection.create_all(&[environment()]).err().unwrap();
    assert_eq!(error.code, Code::StoreWrite);
    assert_eq!(
        bench.files(),
        before,
        "ni remplacé, ni créé sous un autre nom"
    );
}

#[test]
fn a_name_that_windows_refuses_or_a_wrong_place_writes_nothing() {
    let bench = Bench::new();
    let collection = bench.open();
    let before = bench.files();
    let mut files = purchases("");
    files.push(NewFile {
        path: rel("Achats").child("con.yml"),
        value: request("x", 1),
    });
    let error = collection.create_all(&files).err().unwrap();
    assert_eq!(error.code, Code::StoreName);
    assert_eq!(names(bench.dir.path()), ["opencollection.yml"]);

    // Voisin du dossier à créer, pas dedans.
    for path in ["autre.yml", "Achats 2/a.yml"] {
        let mut files = purchases("");
        files.push(new(path, request("x", 1)));
        let error = collection.create_all(&files).err().unwrap();
        assert_eq!(error.code, Code::StoreOutside, "{path}");
        assert_eq!(names(bench.dir.path()), ["opencollection.yml"]);
    }

    // Une requête parmi les environnements en deviendrait un.
    let files = [new("environments/x/folder.yml", folder("x"))];
    let error = collection.create_all(&files).err().unwrap();
    assert_eq!(error.code, Code::StorePlace);
    assert_eq!(bench.files(), before);
}

/// Les noms pris comprennent ce qui n'est pas dans l'arbre, et ce que la collection fait ignorer.
#[test]
fn taken_names_include_what_the_tree_does_not_show() {
    let bench = Bench::with(&[
        (
            "opencollection.yml",
            "info:\n  name: x\nextensions:\n  bruno:\n    ignore: [cache, d/tmp/vieux, autre/x]\n",
        ),
        ("d/a.yml", REQUEST),
        ("d/notes.txt", ""),
        ("d/.caché", ""),
    ]);
    let collection = bench.open();
    let names = |path: &str| {
        let mut names = collection.names(&rel(path)).unwrap();
        names.sort();
        names
    };
    assert_eq!(names("d"), [".caché", "a.yml", "notes.txt", "tmp"]);
    assert_eq!(
        names(""),
        ["autre", "cache", "d", "d", "opencollection.yml"]
    );
    assert_eq!(names("environments"), [""; 0]);
}

/// Un import n'est l'œuvre de personne d'autre : la surveillance annonce l'arbre, pas les fichiers.
#[test]
fn our_own_files_are_not_announced_as_those_of_another() {
    let bench = Bench::request();
    let collection = bench.open();
    let mut quiet = Quiet::new(&collection);

    let created = collection.create_all(&purchases("")).unwrap();

    assert_eq!(quiet.files(), [""; 0]);
    // Modifié ensuite par un autre, un de ces fichiers est annoncé.
    bench.write("Achats/b.yml", REQUEST);
    assert_eq!(quiet.files(), ["Achats/b.yml"]);
    assert_ne!(
        collection.read(&rel("Achats/b.yml")).unwrap().hash,
        created[1].after
    );
}

/// 10 000 requêtes, dont 1 000 dans un même dossier : moins de 10 s sur le worker, et dans la VM Windows si elle est au calme,
/// voir `WRITERS`. Sur un vrai disque :
/// `TMPDIR=~/… cargo test -p iamapi-core bulk::measure -- --ignored --nocapture`
///
/// Trois imports de suite, chacun mis à la corbeille ensuite.
#[test]
#[ignore = "mesure"]
fn measure_ten_thousand_requests() {
    let mut files = vec![collection()];
    for rank in 0..91 {
        let count = if rank == 0 { 1_000 } else { 100 };
        files.push(new(&format!("d{rank}/folder.yml"), folder("d")));
        files.extend((0..count).map(|n| new(&format!("d{rank}/r{n}.yml"), request("r", 1000 * n))));
    }
    let dir = tempfile::tempdir().unwrap();
    for name in ["un", "deux", "trois"] {
        let start = Instant::now();
        let root = dir.path().join(name);
        let (_, created) = Collection::init_with(&root, &files).unwrap();
        eprintln!("{} fichiers : {:?}", created.len(), start.elapsed());
        fs::rename(&root, dir.path().join(format!("corbeille-{name}"))).unwrap();
    }
}

/// Annuler un import : chaque élément part, d'où qu'il soit ; au premier refus, le reste est en place et la surveillance le sait.
#[test]
fn several_items_are_trashed_in_one_go_up_to_the_first_refusal() {
    let bench = Bench::new();
    let files = [
        "d/folder.yml",
        "d/a.yml",
        "d/b.yml",
        "e/c.yml",
        "f.yml",
        "environments/x.yml",
    ];
    for path in files {
        bench.write(path, "info:\n  type: http\n");
    }
    let collection = bench.open();
    let bin = tempfile::tempdir().unwrap();
    let throw = |place: &Path| fs::rename(place, bin.path().join(place.file_name().unwrap()));
    let paths = |all: &[&str]| all.iter().map(|path| rel(path)).collect::<Vec<_>>();

    let first = paths(&["d/a.yml", "d/b.yml", "e", "environments/x.yml"]);
    collection.trash_all(&first, throw).unwrap();
    let left = |path: &str| bench.path(path).exists();
    assert!(!left("d/a.yml") && !left("d/b.yml") && !left("e") && !left("environments/x.yml"));
    assert!(left("d/folder.yml") && left("f.yml"));

    let refused = collection.trash_all(&paths(&["f.yml", "absent.yml", "d"]), throw);
    assert_eq!(refused.unwrap_err().code, Code::StoreMissing);
    assert!(!left("f.yml") && left("d"));
    for own in ["d/folder.yml", "opencollection.yml", "environments"] {
        assert!(
            collection.trash_all(&paths(&[own]), throw).is_err(),
            "{own}"
        );
        assert!(left(own));
    }
}
