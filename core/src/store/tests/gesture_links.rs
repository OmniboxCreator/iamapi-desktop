//! Ce qu'un geste ne doit ni toucher, ni emporter, ni faire disparaître.

use super::create::{new_item, numbered, shown};
use super::linked_neighbours::settings;
use super::*;
use crate::store::place::Target;
#[cfg(unix)]
use crate::store::save::create_checked;
use crate::store::save::refused;
use crate::store::{copy, tree as shown_tree};
use std::cell::Cell;

const SECRET: &str = "contenu du poste";

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
    fs::set_permissions(path, mode).unwrap();
}

fn code_of(done: Result<Done>) -> String {
    done.unwrap_err().to_string()
}

/// Un geste écrirait dans le fichier visé : il changerait de nom ou de place un autre dossier. Et s'il est dehors, le
/// regarder suffit, sous Windows, à contacter le serveur où il mène.
#[test]
fn a_folder_whose_settings_are_a_link_is_left_alone() {
    let (bench, outside) = (Bench::new(), Bench::with(&[("x.yml", SECRET)]));
    bench.write(
        "B/folder.yml",
        "info:\n  name: B\n  type: folder\n  seq: 5\n",
    );
    bench.write("C/r.yml", REQUEST);
    let inside = Path::new("..").join("B").join("folder.yml");
    for (folder, target) in [("A", inside), ("D", outside.path("x.yml"))] {
        bench.write(&format!("{folder}/r.yml"), REQUEST);
        if !links::link_file(&target, &bench.path(&format!("{folder}/folder.yml"))) {
            return;
        }
        let collection = bench.open();
        let before = bench.files();
        let refused = format!("store.link path={folder}/folder.yml");
        let path = rel(folder);
        assert_eq!(code_of(collection.rename(&path, "Nouveau")), refused);
        assert_eq!(
            code_of(collection.relocate(&path, &rel("C"), None)),
            refused
        );
        assert_eq!(code_of(collection.duplicate(&path)), refused);
        assert_eq!(bench.files(), before);
        // Rien n'y est écrit : il peut aller à la corbeille.
        collection
            .trash_with(&path, |place| fs::remove_dir_all(place))
            .unwrap();
        assert!(!bench.path(folder).exists() && bench.path("B/folder.yml").exists());
    }
}

/// La copie d'un dossier dure. Un `git pull` peut y poser un lien entre-temps : ce qu'il désigne, une clé privée par
/// exemple, partirait au dépôt avec la copie.
#[test]
fn a_link_put_in_a_folder_being_copied_is_never_followed() {
    let outside = Bench::with(&[("id_prive.txt", SECRET), ("r.yml", SECRET)]);
    let bench = Bench::new();
    bench.write("A/sous/r.yml", REQUEST);
    (0..1_500).for_each(|n| bench.write(&format!("A/r{n}.yml"), REQUEST));
    let collection = bench.open();
    let copy_has_begun = || {
        let mut entries = fs::read_dir(bench.dir.path()).unwrap().flatten();
        let hidden =
            entries.find(|entry| entry.file_name().to_string_lossy().starts_with(".iamapi-"));
        hidden.is_some_and(|dir| {
            fs::read_dir(dir.path()).is_ok_and(|mut inside| inside.next().is_some())
        })
    };
    let copied = std::thread::scope(|scope| {
        let copy = scope.spawn(|| collection.duplicate(&rel("A")));
        while !copy_has_begun() && !copy.is_finished() {}
        // Sous Windows, refusé tant qu'un de ses fichiers est ouvert.
        while fs::rename(bench.path("A/sous"), bench.path("ailleurs")).is_err() {}
        links::link_dir(outside.dir.path(), &bench.path("A/sous"));
        #[cfg(unix)]
        for n in 0..1_500 {
            fs::remove_file(bench.path(&format!("A/r{n}.yml"))).unwrap();
            std::os::unix::fs::symlink(outside.path("r.yml"), bench.path(&format!("A/r{n}.yml")))
                .unwrap();
        }
        copy.join().unwrap()
    });
    println!("{copied:?}");
    // Un lien recopié en lien n'apporte rien : seuls comptent les fichiers.
    let mut folders = vec![bench.path("A (2)")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                assert_ne!(
                    fs::read(entry.path()).unwrap(),
                    SECRET.as_bytes(),
                    "{entry:?}"
                );
            }
        }
    }
}

/// Le lien arrive juste après un contrôle : ce qui a été lu par lui est refusé par le suivant.
#[test]
fn what_was_read_through_a_link_is_not_kept() {
    // Juste avant de lister `A`, juste avant de copier `A/r.yml`.
    for late in ["A", "A/r.yml"] {
        let (bench, outside) = (Bench::new(), Bench::with(&[("r.yml", SECRET)]));
        bench.write("A/r.yml", REQUEST);
        fs::create_dir(bench.path("copie")).unwrap();
        let collection = bench.open();
        let root = collection.root.path();
        let is_replaced = Cell::new(false);
        let check = |path: &RelPath, place: &Path| {
            let checked = collection.check_holds(path, place);
            if path.as_str() == late && !is_replaced.replace(true) {
                fs::rename(bench.path("A"), bench.path("avant")).unwrap();
                links::link_dir(outside.dir.path(), &bench.path("A"));
            }
            checked
        };
        let copied = copy::folder(&root.join("A"), &root.join("copie"), &rel("A"), check);
        assert!(is_replaced.get());
        assert_eq!(copied.unwrap_err().code, Code::StoreOutside, "{late}");
    }
    // Chaque lecture, d'un dossier ou d'un fichier, est entre deux contrôles.
    let bench = Bench::new();
    bench.write("A/r.yml", REQUEST);
    fs::create_dir(bench.path("copie")).unwrap();
    let checked = std::cell::RefCell::new(Vec::new());
    let check = |path: &RelPath, _: &Path| {
        checked.borrow_mut().push(path.to_string());
        Ok(())
    };
    copy::folder(&bench.path("A"), &bench.path("copie"), &rel("A"), check).unwrap();
    assert_eq!(*checked.borrow(), ["A", "A", "A/r.yml", "A/r.yml"]);
}

/// Le lien arrive une fois le contenu prêt, juste avant que le fichier ne prenne son nom. Windows refuse de déplacer un
/// dossier où un fichier est ouvert.
#[cfg(unix)]
#[test]
fn a_new_file_does_not_take_its_name_through_a_link() {
    let (bench, outside) = (Bench::new(), Bench::with(&[]));
    bench.write("sous/a.yml", REQUEST);
    let (collection, path) = (bench.open(), rel("sous/x.yml"));
    let place = collection.root.path().join("sous/x.yml");
    let checks = Cell::new(0);
    let check = || {
        checks.set(checks.get() + 1);
        if checks.get() == 2 {
            fs::rename(bench.path("sous"), bench.path("avant")).unwrap();
            links::link_dir(outside.dir.path(), &bench.path("sous"));
        }
        let checked = collection.check_holds(&path, &place);
        checked.map_err(io::Error::other)
    };
    let created = create_checked(&place, b"x", None, check);
    assert_eq!(
        refused(&path, created.unwrap_err()).code,
        Code::StoreOutside
    );
    assert!(outside.files().is_empty());
}

/// Visible, une copie à moitié faite serait relue par l'application, ou emportée par un `git add`.
#[test]
fn a_copy_is_hidden_until_it_is_complete() {
    let bench = Bench::new();
    bench.write("A/r.yml", REQUEST);
    let collection = bench.open();
    let (parent, before) = (rel(""), shown(&collection));
    let level = shown_tree::level(&collection.root, &parent).unwrap();
    let target = Target {
        parent: &parent,
        level: &level,
        stem: "A",
        extension: "",
        first: 2,
        own: None,
        folder: None,
    };
    let during = Cell::new(Vec::new());
    let change = |_: &mut Value, _: &str, _| {
        during.set(shown(&collection));
        Ok(())
    };
    let copy = collection.copy_folder(&mut collection.lock(), &level.items[0], &target, change);
    assert_eq!(during.take(), before);
    assert_eq!(copy.unwrap().as_str(), "A (2)");
    assert_eq!(bench.text("A (2)/r.yml"), REQUEST);
}

type Write = fn(&Collection, &Target, &Node, &Path) -> Result<()>;

/// Chaque façon d'écrire d'un geste, dans `sous` ou depuis lui.
const WRITES: [(&str, Write); 11] = [
    ("lire", |collection, _, _, dir| {
        collection
            .bytes(&rel("sous/a.yml"), &dir.join("a.yml"))
            .map(drop)
    }),
    ("créer un fichier", |collection, target, _, _| {
        let content = |_: &str, _| Ok(b"x".to_vec());
        collection
            .add_file(&mut collection.lock(), target, None, content)
            .map(drop)
    }),
    ("créer sans réserver", |collection, _, _, dir| {
        let path = rel("sous/x.yml");
        let made = collection.create_new(&path, &dir.join("x.yml"), b"x", None);
        made.map_err(|error| refused(&path, error))
    }),
    ("créer un dossier", |collection, target, _, _| {
        collection
            .add_folder(&mut collection.lock(), target, "a: 1\n")
            .map(drop)
    }),
    ("faire entrer un fichier", |collection, target, _, _| {
        let level = shown_tree::level(&collection.root, &rel("ici"))?;
        let file = level.items.last().unwrap();
        let change = |_: &mut Value, _: &str| Ok(());
        collection
            .move_file(&mut collection.lock(), file, target, change)
            .map(drop)
    }),
    ("faire entrer", |collection, target, _, _| {
        collection
            .move_folder(&mut collection.lock(), &rel("ici/e"), target)
            .map(drop)
    }),
    ("faire entrer sans réserver", |collection, _, _, dir| {
        let from = collection.root.path().join("ici/e");
        collection.rename_to_free(&rel("ici/e"), &from, &dir.join("x"))
    }),
    ("faire sortir", |collection, _, _, dir| {
        let to = collection.root.path().join("ici/x");
        collection.rename_to_free(&rel("sous/d"), &dir.join("d"), &to)
    }),
    ("copier", |collection, target, node, _| {
        let change = |_: &mut Value, _: &str, _| Ok(());
        collection
            .copy_folder(&mut collection.lock(), node, target, change)
            .map(drop)
    }),
    ("retirer", |collection, _, _, dir| {
        let path = rel("sous/a.yml");
        let removed = collection.remove_moved(&path, &dir.join("a.yml"), REQUEST.as_bytes());
        removed.map_err(|error| refused(&path, error))
    }),
    ("jeter", |collection, _, _, dir| {
        let bin = |place: &Path| fs::remove_file(place);
        collection.discard(&rel("sous/a.yml"), &dir.join("a.yml"), bin)
    }),
];

/// Le dossier devient un lien pendant le geste, une fois lu : chaque écriture le revérifie. Sans cela, toutes
/// réussiraient, dehors. Sous Unix, y jeter un simple coup d'œil donnerait une autre erreur.
#[test]
fn every_write_checks_again_where_it_lands() {
    for (name, write) in WRITES {
        let (bench, outside) = (Bench::new(), Bench::with(&[]));
        for file in ["a.yml", "d/r.yml"] {
            bench.write(&format!("sous/{file}"), REQUEST);
            outside.write(file, REQUEST);
        }
        bench.write("ici/e/r.yml", REQUEST);
        bench.write("ici/f.yml", REQUEST);
        let collection = bench.open();
        let parent = rel("sous");
        let level = shown_tree::level(&collection.root, &parent).unwrap();
        let node = level
            .items
            .iter()
            .find(|node| node.path.as_str() == "sous/d");
        let target = Target {
            parent: &parent,
            level: &level,
            stem: "x",
            extension: "",
            first: 1,
            own: None,
            folder: None,
        };
        fs::rename(bench.path("sous"), bench.path("avant")).unwrap();
        links::link_dir(outside.dir.path(), &bench.path("sous"));
        let before = (
            outside.files(),
            bench.path("ici").read_dir().unwrap().count(),
        );

        #[cfg(unix)]
        set_mode(outside.dir.path(), 0);
        let done = write(&collection, &target, node.unwrap(), &level.dir);
        #[cfg(unix)]
        set_mode(outside.dir.path(), 0o755);

        assert_eq!(code(done), Code::StoreOutside, "{name}");
        let after = (
            outside.files(),
            bench.path("ici").read_dir().unwrap().count(),
        );
        assert_eq!(after, before, "{name}");
    }
}

/// Sur un disque qui distingue la casse, `a.yml` et `A.yml` sont deux fichiers. Le second arrive pendant que le
/// renommage attend le verrou du dossier.
#[cfg(unix)]
#[test]
fn a_change_of_case_never_replaces_the_file_of_another() {
    for folder in [false, true] {
        let bench = Bench::new();
        let (path, theirs) = if folder {
            ("a", "A/x")
        } else {
            ("a.yml", "A.yml")
        };
        bench.write(if folder { "a/r.yml" } else { "a.yml" }, REQUEST);
        let collection = bench.open();
        let held = crate::files::lock_dir(bench.dir.path()).unwrap();
        let done = std::thread::scope(|scope| {
            let renamed = scope.spawn(|| collection.rename(&rel(path), "A"));
            std::thread::sleep(Duration::from_millis(300));
            bench.write(theirs, "travail d'un autre");
            drop(held);
            renamed.join().unwrap()
        });
        println!("{done:?}");
        assert_eq!(bench.text(theirs), "travail d'un autre");
        let ours = bench
            .files()
            .into_iter()
            .filter(|(_, text, _)| text.ends_with(b"/a\n"));
        assert_eq!(ours.count(), 1);
    }
}

/// Le même, arrivé juste après le choix du nom.
#[cfg(unix)]
#[test]
fn two_names_that_differ_by_case_are_two_files() {
    let bench = Bench::request();
    bench.write("A.yml", "travail d'un autre");
    let collection = bench.open();
    let place = |path: &str| collection.root.path().join(path);
    let renamed = collection.rename_to_free(&rel("a.yml"), &place("a.yml"), &place("A.yml"));
    assert_eq!(code(renamed), Code::StoreWrite);
    assert_eq!(bench.text("A.yml"), "travail d'un autre");
    assert_eq!(bench.text("a.yml"), REQUEST);
}

/// Le dossier des environnements ne se range pas ailleurs : ils disparaîtraient tous.
#[test]
fn the_folder_of_the_environments_does_not_move() {
    let bench = Bench::request();
    bench.write("environments/Prod.yml", "variables: []\n");
    bench.write("environments/divers/r.yml", REQUEST);
    fs::create_dir(bench.path("Un")).unwrap();
    let collection = bench.open();
    assert!(shown(&collection).contains(&"environments/".to_owned()));
    let before = bench.files();
    let path = rel("environments");
    let refused = "store.place path=environments";
    assert_eq!(code_of(collection.rename(&path, "Autre")), refused);
    assert_eq!(code_of(collection.duplicate(&path)), refused);
    assert_eq!(
        code_of(collection.relocate(&path, &rel("Un"), None)),
        refused
    );
    let thrown = collection.trash_with(&path, |_| panic!("rien ne doit être jeté"));
    assert_eq!(thrown.unwrap_err().to_string(), refused);
    assert_eq!(bench.files(), before);
}

/// `extensions.bruno.ignore` cite des chemins : un dossier qui prend un de ces noms perdrait à l'écran ce qu'il contient.
#[test]
fn no_gesture_hides_what_a_folder_contains() {
    let ignore = "extensions:\n  bruno:\n    ignore: [api/brouillons, api/absent, Deux/api/r.yml, dossier/deja, autre/deja]\n";
    let bench = Bench::with(&[("opencollection.yml", ignore)]);
    bench.write("v2/brouillons/r.yml", REQUEST);
    bench.write("v2/r.yml", REQUEST);
    bench.write("sans/r.yml", REQUEST);
    bench.write("dossier/deja/r.yml", REQUEST);
    fs::create_dir(bench.path("Deux")).unwrap();
    let collection = bench.open();
    let requests = |collection: &Collection| {
        let shown = shown(collection).into_iter();
        shown.filter(|path| path.ends_with(".yml")).count()
    };
    let before = requests(&collection);

    let done = collection.rename(&rel("v2"), "api").unwrap();
    assert_eq!(done.path.as_str(), "api (2)");
    let done = collection.rename(&done.path, "v3").unwrap();
    assert_eq!(done.path.as_str(), "v3");
    // Rien de lui n'y serait caché, ou l'était déjà.
    let done = collection.rename(&rel("sans"), "api").unwrap();
    assert_eq!(done.path.as_str(), "api");
    let done = collection.relocate(&done.path, &rel("Deux"), None).unwrap();
    assert_eq!(done.path.as_str(), "Deux/api (2)");
    let done = collection.rename(&rel("dossier"), "autre").unwrap();
    assert_eq!(done.path.as_str(), "autre");
    assert_eq!(requests(&collection), before);
}

/// Le chemin demandé est ordinaire, l'endroit où il mène ne l'est pas : ce qu'on y créerait n'apparaîtrait jamais, et
/// `opencollection.yml` y deviendrait une requête comme une autre.
#[test]
fn a_link_does_not_give_access_to_what_the_tree_leaves_out() {
    let bench = Bench::request();
    fs::create_dir_all(bench.path("node_modules/p")).unwrap();
    links::link_dir(
        &bench.path("node_modules").canonicalize().unwrap(),
        &bench.path("deps"),
    );
    links::link_dir(
        &bench.path("node_modules/p").canonicalize().unwrap(),
        &bench.path("environments"),
    );
    links::link_dir(&bench.dir.path().canonicalize().unwrap(), &bench.path("d"));
    let collection = bench.open();
    let before = bench.files_here();
    let create =
        |parent: &str, kind| code_of(collection.create(&rel(parent), None, &new_item(kind, "x")));
    assert_eq!(
        create("", NewKind::Environment),
        "store.outside path=environments"
    );
    assert_eq!(create("deps", NewKind::Request), "store.outside path=deps");
    assert_eq!(create("deps/p", NewKind::Folder), "store.outside path=deps");
    assert_eq!(create("d", NewKind::Request), "store.loop path=d");
    for path in ["d/opencollection.yml", "d/a.yml", "d/d/a.yml"] {
        let path = rel(path);
        let refused = "store.loop path=d";
        assert_eq!(code_of(collection.rename(&path, "x")), refused);
        assert_eq!(code_of(collection.relocate(&path, &rel(""), None)), refused);
        let thrown = collection.trash_with(&path, |_| panic!("rien ne doit être jeté"));
        assert_eq!(thrown.unwrap_err().to_string(), refused);
    }
    assert_eq!(bench.files_here(), before);
}

/// Une requête de ce texte et un dossier dont `info` est mal typé, parmi d'autres.
fn mistyped(info: &str, text: &str) -> Bench {
    let bench = Bench::new();
    bench.write("a.yml", text);
    bench.write("Un/folder.yml", format!("info: {info}\ndocs: x\n"));
    for (name, seq) in [("b", "1"), ("c", "2")] {
        bench.write(&format!("{name}.yml"), numbered(name, seq));
        let text = settings(name, &format!("  seq: {seq}\n"));
        bench.write(&format!("{name}/folder.yml"), text);
    }
    bench
}

/// `info` mal typé : un nom ou un `seq` écrit dedans effacerait ce qu'il contient.
#[test]
fn a_file_whose_info_is_not_an_object_keeps_every_byte() {
    for info in ["À ne pas perdre", "[1, 2]", "42"] {
        let text = format!("info: {info}\nhttp:\n  method: GET\n  url: http://127.0.0.1:9/\n");
        let bench = mistyped(info, &text);
        let collection = bench.open();
        let tree = collection.tree().unwrap();
        for path in ["a.yml", "Un"] {
            let error = tree::find(&tree.items, path).error.as_ref().unwrap();
            assert_eq!(error.to_string(), "model.object path=/info", "{info}");
        }
        collection.relocate(&rel("c.yml"), &rel(""), None).unwrap();
        collection.relocate(&rel("c"), &rel(""), None).unwrap();
        assert_eq!(bench.text("a.yml"), text);
        let copy = collection.duplicate(&rel("a.yml")).unwrap().path;
        let moved = collection.relocate(&copy, &rel("b"), None).unwrap().path;
        let named = collection.rename(&moved, "Nouveau").unwrap().path;
        assert_eq!(bench.text(named.as_str()), text);
        let folder = collection.rename(&rel("Un"), "Deux").unwrap().path;
        assert_eq!(
            bench.text(&format!("{folder}/folder.yml")),
            format!("info: {info}\ndocs: x\n")
        );

        // Le nom de la collection non plus.
        let manifest = format!("info: {info}\nextensions:\n  bruno:\n    ignore: [b]\n");
        bench.write("opencollection.yml", &manifest);
        assert_eq!(
            code_of(collection.rename(&rel(""), "Boutique")),
            "model.object path=/info"
        );
        assert_eq!(bench.text("opencollection.yml"), manifest);
        let tree = collection.tree().unwrap();
        assert_eq!(tree.error.unwrap().code, Code::ModelObject);
        assert!(
            tree.items.iter().all(|node| node.path.as_str() != "b"),
            "la liste reste lue"
        );
    }
    // Vide, il n'y a rien à perdre.
    let bench = Bench::with(&[("opencollection.yml", ""), ("a.yml", "info:\nhttp: {}\n")]);
    bench.open().rename(&rel("a.yml"), "b").unwrap();
    assert!(bench.text("b.yml").contains("name: b"));
}

/// « Parti » doit être vrai : l'application ferme alors les onglets, et peut oublier les secrets.
#[cfg(unix)]
#[test]
fn an_element_still_there_is_never_said_to_be_gone() {
    use std::os::unix::ffi::OsStrExt;
    let bench = Bench::new();
    // `é` en Latin-1 : l'arbre n'en montre qu'une image.
    let latin = bench
        .dir
        .path()
        .join(std::ffi::OsStr::from_bytes(b"caf\xe9.yml"));
    fs::write(&latin, REQUEST).unwrap();
    bench.write("sous/a.yml", REQUEST);
    let collection = bench.open();
    let path = collection.tree().unwrap().items.pop().unwrap().path;
    assert_eq!(path.as_str(), "caf\u{fffd}.yml");
    for bin in [|place: &Path| fs::remove_file(place), |_: &Path| Ok(())] {
        let thrown = collection.trash_with(&path, bin);
        assert_eq!(code(thrown), Code::StoreName);
    }
    assert!(latin.exists());

    // Refusé, puis illisible : le partage est perdu, par exemple.
    let thrown = collection.trash_with(&rel("sous/a.yml"), |_| {
        set_mode(&bench.path("sous"), 0);
        Err(io::ErrorKind::PermissionDenied.into())
    });
    set_mode(&bench.path("sous"), 0o755);
    assert_eq!(code(thrown), Code::StoreNoTrash);
    assert!(bench.path("sous/a.yml").exists());

    // Refusé, mais parti ailleurs entre-temps : la corbeille ne l'a pas.
    let thrown = collection.trash_with(&rel("sous/a.yml"), |_| {
        fs::rename(bench.path("sous"), bench.path("ailleurs")).unwrap();
        Err(io::ErrorKind::NotFound.into())
    });
    assert_eq!(code(thrown), Code::StoreMissing);
}

/// Les droits de l'original se posent en dernier, sinon rien ne pourrait plus s'écrire dans la copie, ni l'effacer.
#[cfg(unix)]
#[test]
fn a_read_only_folder_is_copied_with_its_rights() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    bench.write(
        "Un/folder.yml",
        "info:\n  name: Un\n  type: folder\n  seq: 1000\n",
    );
    bench.write("Un/sous/r.yml", REQUEST);
    for path in ["Un/sous", "Un"] {
        set_mode(&bench.path(path), 0o555);
    }
    let done = bench.open().duplicate(&rel("Un"));
    let mode = |path: &str| {
        fs::metadata(bench.path(path))
            .map(|dir| dir.permissions().mode() & 0o777)
            .unwrap_or_default()
    };
    let modes = ["Un (2)", "Un (2)/sous"].map(mode);
    let names: Vec<_> = fs::read_dir(bench.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    for path in ["Un", "Un/sous", "Un (2)", "Un (2)/sous"] {
        if bench.path(path).exists() {
            set_mode(&bench.path(path), 0o755);
        }
    }
    assert_eq!(done.unwrap().path.as_str(), "Un (2)");
    assert_eq!(modes, [0o555, 0o555]);
    assert!(
        !names
            .iter()
            .any(|name| name.to_string_lossy().starts_with('.')),
        "{names:?}"
    );
}

/// La lecture seule protège l'original. Sa copie reçoit son nom et son `seq`, comme celle d'une requête protégée.
#[test]
fn a_folder_whose_settings_are_read_only_is_copied() {
    let bench = Bench::new();
    bench.write("Un/folder.yml", settings("Un", "  seq: 1000\n"));
    bench.write("Un/r.yml", REQUEST);
    let set = |is_readonly| set_readonly(&bench.path("Un/folder.yml"), is_readonly);
    set(true);
    let before = bench.files();
    let done = bench.open().duplicate(&rel("Un"));
    let after = bench.files();
    set(false);
    assert_eq!(done.unwrap().path.as_str(), "Un (2)");
    let copy = settings("Un (2)", "  seq: 2000\n");
    assert_eq!(bench.text("Un (2)/folder.yml"), copy);
    assert_eq!(bench.text("Un (2)/r.yml"), REQUEST);
    assert!(before.iter().all(|file| after.contains(file)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(bench.path("Un (2)/folder.yml")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o222, 0, "ses droits aussi");
    }
}

/// Un nombre entre parenthèses n'est pas toujours un numéro de copie, et le nom entier est dans le fichier : l'arbre
/// n'en montre que 255 caractères.
#[test]
fn a_copy_keeps_the_whole_name() {
    let long = format!("{} FIN", "é".repeat(300));
    for (name, copy, file) in [
        (
            "Rapport (2024)",
            "Rapport (2024) (2)",
            "Rapport (2024) (2).yml",
        ),
        (
            "Connexion (401)",
            "Connexion (401) (2)",
            "Connexion (401) (2).yml",
        ),
        ("Étape (3)", "Étape (4)", "Étape (4).yml"),
        ("Étape (1)", "Étape (1) (2)", "Étape (1) (2).yml"),
        (
            &long,
            &format!("{long} (2)"),
            &format!("{} (2).yml", "é".repeat(50)),
        ),
    ] {
        let bench = Bench::new();
        let collection = bench.open();
        let path = collection
            .create(&rel(""), None, &new_item(NewKind::Request, name))
            .unwrap()
            .path;
        let done = collection.duplicate(&path).unwrap();
        assert_eq!(done.path.as_str(), file);
        assert_eq!(
            collection.read(&done.path).unwrap().value["info"]["name"],
            *copy
        );
    }
    // Le numéro du fichier n'est pas celui du nom : le nom ne perd rien.
    let bench = Bench::new();
    bench.write("a (2).yml", numbered("Rapport (12)", "1000"));
    let done = bench.open().duplicate(&rel("a (2).yml")).unwrap();
    assert_eq!(done.path.as_str(), "a (3).yml");
    assert!(bench.text("a (3).yml").contains("name: Rapport (12) (3)\n"));
}

/// Valider sans rien changer un nom affiché en abrégé ne coupe pas celui du fichier.
#[test]
fn an_abridged_name_typed_back_changes_nothing() {
    let bench = Bench::request();
    let collection = bench.open();
    collection.rename(&rel("a.yml"), &"é".repeat(300)).unwrap();
    let node = collection.tree().unwrap().items.pop().unwrap();
    assert_eq!(node.name.chars().count(), 256);
    let before = bench.files();
    let done = collection.rename(&node.path, &node.name).unwrap();
    assert_eq!((done.path, done.rewritten.len()), (node.path, 0));
    assert_eq!(bench.files(), before);
}

/// Un dossier de ce nom empêcherait de créer l'identité, et donc de rattacher un secret.
#[test]
fn a_folder_never_takes_the_name_of_the_identity() {
    let bench = Bench::new();
    let collection = bench.open();
    let done = collection
        .create(&rel(""), None, &new_item(NewKind::Folder, "iamapi.json"))
        .unwrap();
    assert_eq!(done.path.as_str(), "iamapi.json (2)");
    assert!(collection.id().unwrap().is_some());
}
