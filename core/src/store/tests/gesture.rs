//! Renommer, dupliquer, déplacer, jeter.

use super::create::{new_item, numbered, shown};
use super::*;
use std::cell::{Cell, RefCell};

fn folder(name: &str, seq: &str) -> String {
    format!(
        "info:\n  name: {name}\n  type: folder\n  seq: {seq}\n\nrequest:\n  auth: inherit # gardé\n"
    )
}

/// Deux dossiers et trois requêtes, numérotés de 1000 en 1000.
fn sample() -> Bench {
    let bench = Bench::new();
    bench.write("Un/folder.yml", folder("Un", "1000"));
    bench.write("Un/r.yml", numbered("r", "1000"));
    bench.write("Un/notes.txt", "x");
    bench.write("Deux/folder.yml", folder("Deux", "2000"));
    for (name, seq) in [("a", "1000"), ("b", "2000"), ("c", "3000")] {
        bench.write(&format!("{name}.yml"), numbered(name, seq));
    }
    bench
}

fn paths(done: &Done) -> Vec<&str> {
    done.rewritten
        .iter()
        .map(|file| file.path.as_str())
        .collect()
}

fn name_of(collection: &Collection, path: &str) -> String {
    tree::find(&collection.tree().unwrap().items, path)
        .name
        .clone()
}

#[test]
fn renaming_a_request_changes_its_line_and_its_file() {
    let bench = sample();
    let collection = bench.open();

    let done = collection
        .rename(&rel("b.yml"), "Détail / complet")
        .unwrap();

    assert_eq!(done.path.as_str(), "Détail - complet.yml");
    let text = numbered("b", "2000");
    let expected = text.replace("name: b\n", "name: Détail / complet\n");
    assert_eq!(bench.text("Détail - complet.yml"), expected);
    let rewritten = Rewritten {
        path: done.path.clone(),
        before: Some(Hash::of(text)),
        after: Hash::of(expected),
    };
    assert_eq!(done.rewritten, [rewritten]);
    assert_eq!(
        shown(&collection),
        [
            "Un/",
            "Un/r.yml",
            "Deux/",
            "a.yml",
            "Détail - complet.yml",
            "c.yml"
        ]
    );

    // Le nom d'une autre : deux requêtes de même nom, deux fichiers.
    let done = collection.rename(&rel("c.yml"), "A").unwrap();
    assert_eq!(done.path.as_str(), "A (2).yml");
    assert_eq!(bench.text("a.yml"), numbered("a", "1000"));
}

#[test]
fn the_same_name_changes_nothing() {
    let bench = sample();
    bench.write("environments/Recette.yml", "variables: []\n");
    let before = bench.files();
    let collection = bench.open();
    for (path, name) in [
        ("a.yml", "a"),
        ("Un", "Un"),
        ("environments/Recette.yml", "Recette"),
    ] {
        let done = collection.rename(&rel(path), name).unwrap();
        assert_eq!((done.path.as_str(), done.rewritten.len()), (path, 0));
    }
    let done = collection.relocate(&rel("b.yml"), &rel(""), Some(&rel("a.yml")));
    assert!(done.unwrap().rewritten.is_empty());
    // Pas même `iamapi.json`, que Git montrerait dans une collection venue de Bruno.
    assert_eq!(bench.files(), before);
}

/// Windows prend `Liste.yml` et `liste.yml` pour le même fichier : créer l'un puis retirer l'autre perdrait tout.
#[test]
fn a_change_of_case_alone_works_everywhere() {
    let bench = sample();
    bench.write("environments/recette.yml", "variables: []\n");
    bench.write(
        "environments/autre.yml",
        "extends: recette\nvariables: []\n",
    );
    let collection = bench.open();
    for (path, name, expected) in [
        ("a.yml", "A", "A.yml"),
        ("Un", "UN", "UN"),
        (
            "environments/recette.yml",
            "Recette",
            "environments/Recette.yml",
        ),
    ] {
        let done = collection.rename(&rel(path), name).unwrap();
        assert_eq!(done.path.as_str(), expected);
        let parent = bench.path(expected).parent().unwrap().to_owned();
        let names: Vec<_> = fs::read_dir(parent)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        let name = rel(expected).name().to_owned();
        assert!(names.contains(&name), "{names:?}");
        let same = names
            .iter()
            .filter(|other| other.to_lowercase() == name.to_lowercase());
        assert_eq!(same.count(), 1, "{names:?}");
    }
    assert_eq!(
        bench.text("A.yml"),
        numbered("a", "1000").replace("name: a\n", "name: A\n")
    );
    assert_eq!(name_of(&collection, "UN"), "UN");
    assert_eq!(bench.text("UN/r.yml"), numbered("r", "1000"));
    assert_eq!(
        bench.text("environments/autre.yml"),
        "extends: Recette\nvariables: []\n"
    );
}

#[test]
fn renaming_a_folder_moves_all_it_contains() {
    let bench = sample();
    let collection = bench.open();
    let done = collection.rename(&rel("Un"), "Clients: EU").unwrap();
    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("Clients- EU", vec!["Clients- EU/folder.yml"])
    );
    assert_eq!(
        bench.text("Clients- EU/folder.yml"),
        folder("Un", "1000").replace("name: Un\n", "name: \"Clients: EU\"\n")
    );
    assert_eq!(bench.text("Clients- EU/notes.txt"), "x");
    assert!(!bench.path("Un").exists());

    // Même dossier, autre nom affiché.
    let done = collection.rename(&done.path, "Clients? EU").unwrap();
    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("Clients- EU", vec!["Clients- EU/folder.yml"])
    );
    assert_eq!(name_of(&collection, "Clients- EU"), "Clients? EU");
}

/// Un dossier fait à la main reste sans `folder.yml` tant que son propre nom suffit.
#[test]
fn a_folder_file_is_added_only_when_the_name_needs_it() {
    let bench = Bench::new();
    bench.write("x/r.yml", REQUEST);
    let collection = bench.open();
    let done = collection.rename(&rel("x"), "Clients").unwrap();
    assert!(done.rewritten.is_empty() && !bench.path("Clients/folder.yml").exists());
    let done = collection.rename(&rel("Clients"), "A/B").unwrap();
    assert_eq!(done.rewritten[0].before, None);
    assert_eq!(
        bench.text("A-B/folder.yml"),
        "info:\n  name: A/B\n  type: folder\n\nrequest:\n  auth: inherit\n"
    );
}

/// Le chemin vide est celui de la collection : son dossier ne bouge pas.
#[test]
fn renaming_the_collection_changes_its_file_only() {
    let bench = Bench::with(&[("opencollection.yml", "# Équipe\ninfo:\n  name: Essai\n")]);
    let collection = bench.open();
    let done = collection.rename(&rel(""), "Boutique").unwrap();
    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("", vec!["opencollection.yml"])
    );
    assert_eq!(
        bench.text("opencollection.yml"),
        "# Équipe\ninfo:\n  name: Boutique\n"
    );
    assert!(
        collection
            .rename(&rel(""), "Boutique")
            .unwrap()
            .rewritten
            .is_empty()
    );
    assert_eq!(
        code(collection.rename(&rel(""), "\n")),
        Code::StoreBlankName
    );
}

const DEFAULT_ENVIRONMENT: &str =
    "extensions:\n  bruno:\n    presets:\n      defaultEnvironment: Base # par défaut\n";

/// Un environnement, et tout ce qui peut le citer.
fn environments() -> Bench {
    let bench = Bench::with(&[("opencollection.yml", DEFAULT_ENVIRONMENT)]);
    bench.write(
        "environments/Base.yml",
        "name: Base\nvariables: [] # gardé\n",
    );
    bench.write(
        "environments/Recette.yml",
        "extends: Base # parent\nvariables: []\n",
    );
    bench.write("environments/Deux.yml", "extends:\n  - Autre\n  - Base\n");
    bench.write("environments/Autre.yml", "extends: base\n");
    bench.write("environments/Cassé.yml", "extends: Base\n a: [\n");
    bench
}

/// Sinon `extends` désignerait un environnement qui n'existe plus.
#[test]
fn what_cites_an_environment_follows_its_new_name() {
    let bench = environments();
    let collection = bench.open();

    let done = collection
        .rename(&rel("environments/Base.yml"), "Socle/1")
        .unwrap();

    assert_eq!(done.path.as_str(), "environments/Socle-1.yml");
    assert_eq!(
        bench.text("environments/Socle-1.yml"),
        "name: Socle-1\nvariables: [] # gardé\n"
    );
    assert!(!bench.path("environments/Base.yml").exists());
    assert_eq!(
        bench.text("environments/Recette.yml"),
        "extends: Socle-1 # parent\nvariables: []\n"
    );
    assert_eq!(
        bench.text("environments/Deux.yml"),
        "extends:\n  - Autre\n  - Socle-1\n"
    );
    assert_eq!(bench.text("environments/Autre.yml"), "extends: base\n");
    assert_eq!(
        bench.text("environments/Cassé.yml"),
        "extends: Base\n a: [\n"
    );
    assert_eq!(
        bench.text("opencollection.yml"),
        DEFAULT_ENVIRONMENT.replace(": Base", ": Socle-1")
    );
    let mut rewritten = paths(&done);
    rewritten.sort_unstable();
    let expected = [
        "environments/Deux.yml",
        "environments/Recette.yml",
        "environments/Socle-1.yml",
        "opencollection.yml",
    ];
    assert_eq!(rewritten, expected);
}

/// Une copie n'a pas les secrets de l'original et ne change aucun environnement.
#[test]
fn duplicating_puts_a_copy_right_after() {
    let bench = sample();
    bench.write("environments/Recette.yml", "name: Recette\nvariables: []\n");
    bench.write("environments/Autre.yml", "extends: Recette\n");
    let collection = bench.open();

    let first = collection.duplicate(&rel("a.yml")).unwrap();
    let second = collection.duplicate(&first.path).unwrap();

    assert_eq!(
        (first.path.as_str(), second.path.as_str()),
        ("a (2).yml", "a (3).yml")
    );
    let expected = numbered("a", "1500").replace("name: a\n", "name: a (2)\n");
    assert_eq!(bench.text("a (2).yml"), expected);
    assert_eq!(
        shown(&collection)[3..],
        ["a.yml", "a (2).yml", "a (3).yml", "b.yml", "c.yml"]
    );
    assert!(first.rewritten.is_empty() && second.rewritten.is_empty());

    let done = collection
        .duplicate(&rel("environments/Recette.yml"))
        .unwrap();
    assert_eq!(done.path.as_str(), "environments/Recette (2).yml");
    assert_eq!(
        bench.text(done.path.as_str()),
        "name: Recette (2)\nvariables: []\n"
    );
    assert_eq!(bench.text("environments/Autre.yml"), "extends: Recette\n");
    assert!(done.rewritten.is_empty());
}

#[test]
fn duplicating_a_folder_copies_files_of_every_kind() {
    let bench = sample();
    for path in [
        "Un/Sous/x.yml",
        "Un/Sous/données.bin",
        "Un/.gitignore",
        "Un/.git/config",
        "Un/node_modules/a.js",
        "Un/target/x",
        "Un/.iamapi-Ab.tmp",
    ] {
        bench.write(path, path.as_bytes());
    }
    fs::create_dir(bench.path("Un/vide")).unwrap();
    let collection = bench.open();

    let done = collection.duplicate(&rel("Un")).unwrap();

    assert_eq!(done.path.as_str(), "Un (2)");
    assert_eq!(bench.text("Un (2)/folder.yml"), folder("Un (2)", "1500"));
    for path in [
        "r.yml",
        "notes.txt",
        "Sous/x.yml",
        "Sous/données.bin",
        ".gitignore",
    ] {
        assert_eq!(
            bench.text(&format!("Un (2)/{path}")),
            bench.text(&format!("Un/{path}"))
        );
    }
    assert!(bench.path("Un (2)/vide").is_dir());
    for path in [".git", "node_modules", "target", ".iamapi-Ab.tmp"] {
        assert!(bench.path("Un").join(path).exists() && !bench.path("Un (2)").join(path).exists());
    }
    assert_eq!(linked_neighbours::folders(&collection), "Un Un (2) Deux");
    let names: Vec<_> = fs::read_dir(bench.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        !names
            .iter()
            .any(|name| name.to_string_lossy().starts_with('.')),
        "{names:?}"
    );
}

/// Un lien recopié en fichier doublerait ce qu'il désigne ; suivi hors du dossier, il ferait entrer autre chose.
#[cfg(unix)]
#[test]
fn a_link_inside_a_copied_folder_stays_a_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (bench, outside) = (sample(), Bench::request());
    symlink("../a.yml", bench.path("Un/lien.yml")).unwrap();
    symlink(outside.dir.path(), bench.path("Un/dehors")).unwrap();
    fs::set_permissions(bench.path("Un"), fs::Permissions::from_mode(0o750)).unwrap();
    let collection = bench.open();
    collection.duplicate(&rel("Un")).unwrap();
    assert_eq!(
        fs::read_link(bench.path("Un (2)/lien.yml")).unwrap(),
        Path::new("../a.yml")
    );
    assert_eq!(
        fs::read_link(bench.path("Un (2)/dehors")).unwrap(),
        outside.dir.path()
    );
    let mode = fs::metadata(bench.path("Un (2)"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o750);
}

/// Un dossier d'équipe reste ouvert à l'équipe.
#[cfg(unix)]
#[test]
fn a_moved_or_copied_file_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let bench = sample();
    fs::set_permissions(bench.path("a.yml"), fs::Permissions::from_mode(0o660)).unwrap();
    let collection = bench.open();
    let copy = collection.duplicate(&rel("a.yml")).unwrap().path;
    let moved = collection.rename(&rel("a.yml"), "Autre").unwrap().path;
    let moved = collection
        .relocate(&moved, &rel("Deux"), None)
        .unwrap()
        .path;
    for path in [copy, moved] {
        let mode = fs::metadata(bench.path(path.as_str()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o660, "{path}");
    }
}

/// Un `git pull` écrit l'ancien fichier juste après sa copie : il porte le travail d'un autre, il reste.
#[test]
fn an_old_file_changed_during_its_move_is_not_removed() {
    let bench = sample();
    let collection = bench.open();
    let place = root(&bench).path().join("a.yml");
    let copied = numbered("a", "1000").into_bytes();
    bench.write("a.yml", "changé");
    collection
        .remove_moved(&rel("a.yml"), &place, &copied)
        .unwrap_err();
    assert_eq!(bench.text("a.yml"), "changé");
    collection
        .remove_moved(&rel("a.yml"), &place, "changé".as_bytes())
        .unwrap();
    assert!(!bench.path("a.yml").exists());
}

#[cfg(windows)]
#[test]
fn a_folder_that_contains_a_junction_is_not_copied_by_halves() {
    let bench = sample();
    links::link_dir(&bench.path("Deux"), &bench.path("Un/jonction"));
    let before = bench.files();
    let error = bench.open().duplicate(&rel("Un")).unwrap_err();
    assert_eq!(error.to_string(), "store.link path=Un/jonction");
    assert_eq!(bench.files(), before);
    assert_eq!(fs::read_dir(bench.dir.path()).unwrap().count(), 6);
}

#[test]
fn moving_in_the_same_folder_changes_the_order_only() {
    let bench = sample();
    let collection = bench.open();
    let relocate = |path: &str, after: Option<&str>| {
        collection
            .relocate(&rel(path), &rel(""), after.map(rel).as_ref())
            .unwrap()
    };
    // Première place, puis derrière un autre, puis derrière un dossier : la première place aussi.
    let done = relocate("c.yml", None);
    assert_eq!((done.path.as_str(), paths(&done)), ("c.yml", vec!["c.yml"]));
    assert_eq!(shown(&collection)[3..], ["c.yml", "a.yml", "b.yml"]);
    assert_eq!(bench.text("c.yml"), numbered("c", "500"));
    relocate("c.yml", Some("a.yml"));
    assert_eq!(shown(&collection)[3..], ["a.yml", "c.yml", "b.yml"]);
    relocate("b.yml", Some("Deux"));
    assert_eq!(shown(&collection)[3..], ["b.yml", "a.yml", "c.yml"]);
    let done = relocate("Un", Some("Deux"));
    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("Un", vec!["Un/folder.yml"])
    );
    assert_eq!(shown(&collection)[..3], ["Deux/", "Un/", "Un/r.yml"]);

    // Là où ils sont déjà.
    let before = bench.files();
    for (path, after) in [
        ("b.yml", None),
        ("b.yml", Some("b.yml")),
        ("c.yml", Some("a.yml")),
        ("c.yml", Some("c.yml")),
        ("Deux", None),
        ("Un", Some("a.yml")),
    ] {
        assert!(
            relocate(path, after).rewritten.is_empty(),
            "{path} {after:?}"
        );
    }
    assert_eq!(bench.files(), before);
}

#[test]
fn moving_to_another_folder_takes_everything_along() {
    let bench = sample();
    bench.write("Deux/a.yml", numbered("autre", "1000"));
    bench.write("Deux/b.yml", numbered("dernière", "2000"));
    let collection = bench.open();

    let done = collection
        .relocate(&rel("a.yml"), &rel("Deux"), Some(&rel("Deux/a.yml")))
        .unwrap();

    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("Deux/a (2).yml", vec!["Deux/a (2).yml"])
    );
    assert_eq!(bench.text("Deux/a (2).yml"), numbered("a", "1500"));
    assert_eq!(bench.text("Deux/a.yml"), numbered("autre", "1000"));
    assert!(!bench.path("a.yml").exists());

    let done = collection.relocate(&rel("Un"), &rel("Deux"), None).unwrap();
    assert_eq!(
        (done.path.as_str(), paths(&done)),
        ("Deux/Un", vec![]),
        "déjà à 1000 : rien à récrire"
    );
    assert_eq!(bench.text("Deux/Un/notes.txt"), "x");
    let expected = [
        "Deux/",
        "Deux/Un/",
        "Deux/Un/r.yml",
        "Deux/a.yml",
        "Deux/a (2).yml",
        "Deux/b.yml",
        "b.yml",
        "c.yml",
    ];
    assert_eq!(shown(&collection), expected);
    let done = collection
        .relocate(&rel("Deux/Un/r.yml"), &rel(""), Some(&rel("c.yml")))
        .unwrap();
    assert_eq!(done.path.as_str(), "r.yml");
    assert_eq!(shown(&collection).last().unwrap(), "r.yml");
}

#[test]
fn an_impossible_move_is_refused_and_writes_nothing() {
    let bench = sample();
    bench.write("Un/Sous/r.yml", REQUEST);
    bench.write("environments/Recette.yml", "variables: []\n");
    links::link_dir(
        &bench.path("Un/Sous").canonicalize().unwrap(),
        &bench.path("lien"),
    );
    let collection = bench.open();
    let before = bench.files();
    let relocate = |path: &str, parent: &str, after: Option<&str>| {
        code(collection.relocate(&rel(path), &rel(parent), after.map(rel).as_ref()))
    };
    assert_eq!(relocate("Un", "Un", None), Code::StorePlace);
    assert_eq!(relocate("Un", "Un/Sous", None), Code::StorePlace);
    assert_eq!(
        relocate("Un", "lien", None),
        Code::StorePlace,
        "le même, par un lien"
    );
    assert_eq!(relocate("a.yml", "environments", None), Code::StorePlace);
    assert_eq!(
        relocate("environments/Recette.yml", "Un", None),
        Code::StorePlace
    );
    assert_eq!(relocate("a.yml", "absent", None), Code::StoreParentMissing);
    assert_eq!(relocate("absent.yml", "", None), Code::StoreMissing);
    assert_eq!(relocate("a.yml", "Un", Some("b.yml")), Code::StoreMissing);
    assert_eq!(bench.files(), before);
}

/// Seuls les éléments de l'arbre et les environnements se renomment, se déplacent ou se jettent.
#[test]
fn the_files_of_the_collection_itself_are_out_of_reach() {
    let bench = sample();
    bench.write(
        "iamapi.json",
        r#"{"id":"b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"}"#,
    );
    bench.write(".caché/a.yml", REQUEST);
    links::link_dir(
        &bench.path("Un").canonicalize().unwrap(),
        &bench.path("lien"),
    );
    let collection = bench.open();
    let before = bench.files();
    let never = |_: &Path| -> io::Result<()> { panic!("rien ne doit être jeté") };
    let (top, deux) = (rel(""), rel("Deux"));
    for (path, expected) in [
        ("opencollection.yml", Code::StoreMissing),
        ("iamapi.json", Code::StoreMissing),
        ("Un/folder.yml", Code::StoreMissing),
        ("Un/notes.txt", Code::StoreMissing),
        ("environments", Code::StoreMissing),
        (".caché", Code::StoreMissing),
        (".caché/a.yml", Code::StoreOutside),
        (".git", Code::StoreMissing),
        ("lien", Code::StoreLink),
    ] {
        let path = rel(path);
        assert_eq!(code(collection.rename(&path, "x")), expected, "{path}");
        assert_eq!(code(collection.duplicate(&path)), expected, "{path}");
        let relocated = collection.relocate(&path, &deux, None);
        assert_eq!(code(relocated), expected, "{path}");
        let thrown = collection.trash_with(&path, never);
        assert_eq!(code(thrown), expected, "{path}");
    }
    assert_eq!(code(collection.duplicate(&top)), Code::StoreMissing);
    let relocated = collection.relocate(&top, &deux, None);
    assert_eq!(code(relocated), Code::StoreMissing);
    let thrown = collection.trash_with(&top, never);
    assert_eq!(code(thrown), Code::StoreMissing);
    assert_eq!(bench.files(), before);
}

/// D-DATA-03 : un échec de lecture ne provoque jamais une écriture de contenu. Le fichier, lui, se range.
#[test]
fn an_unreadable_file_keeps_every_byte() {
    let bench = sample();
    let texts: [(&str, &[u8]); 3] = [
        ("cassé.yml", b"info: [\n"),
        ("latin.yml", b"info:\n  name: Caf\xe9\n"),
        ("compose.yml", b"services:\n  a: 1\n"),
    ];
    for (path, text) in texts {
        bench.write(path, text);
    }
    bench.write("Un/folder.yml", "info: [\n");
    let collection = bench.open();
    for (path, text) in texts {
        let copy = collection.duplicate(&rel(path)).unwrap().path;
        let moved = collection.relocate(&copy, &rel("Deux"), None).unwrap();
        let renamed = collection.rename(&moved.path, "Nouveau").unwrap();
        assert!(moved.rewritten.is_empty() && renamed.rewritten.is_empty());
        assert_eq!(fs::read(bench.path(renamed.path.as_str())).unwrap(), text);
        assert_eq!(fs::read(bench.path(path)).unwrap(), text);
        let error = collection.relocate(&rel(path), &rel(""), Some(&rel("c.yml")));
        assert!(error.is_err(), "sa place ne peut pas s'écrire");
    }
    let folder = collection.duplicate(&rel("Un")).unwrap().path;
    let folder = collection
        .relocate(&folder, &rel("Deux"), None)
        .unwrap()
        .path;
    let folder = collection.rename(&folder, "Trois").unwrap().path;
    assert_eq!(folder.as_str(), "Deux/Trois");
    assert_eq!(bench.text("Deux/Trois/folder.yml"), "info: [\n");
    assert_eq!(bench.text("Deux/Trois/r.yml"), numbered("r", "1000"));
}

/// docs/05, « Enregistrer » : la mémoire de la session suit le fichier.
#[test]
fn a_value_put_back_after_a_folder_was_renamed_gives_the_original_text_back() {
    let bench = sample();
    let collection = bench.open();
    let text = "http:\n  headers: # à revoir\n    - name: X\n      value: 1\n  method: GET\n";
    bench.write("Un/r.yml", text);
    let before = collection.read(&rel("Un/r.yml")).unwrap();
    let mut without = before.value.clone();
    without["http"]
        .as_object_mut()
        .unwrap()
        .shift_remove("headers");
    let now = written(collection.save(&rel("Un/r.yml"), Some(before.hash), &without));
    assert!(!bench.text("Un/r.yml").contains("à revoir"));

    collection.rename(&rel("Un"), "Autre").unwrap();
    written(collection.save(&rel("Autre/r.yml"), Some(now.hash), &before.value));

    assert_eq!(bench.text("Autre/r.yml"), text);
}

#[test]
fn an_element_goes_to_the_trash_or_stays() {
    let bench = sample();
    let collection = bench.open();
    let bin = tempfile::tempdir().unwrap();
    let thrown = RefCell::new(Vec::new());
    let to_bin = |place: &Path| {
        let name = place.file_name().unwrap();
        thrown.borrow_mut().push(name.to_owned());
        fs::rename(place, bin.path().join(name))
    };
    collection.trash_with(&rel("a.yml"), to_bin).unwrap();
    collection.trash_with(&rel("Un"), to_bin).unwrap();
    assert_eq!(*thrown.borrow(), ["a.yml", "Un"]);
    assert!(bin.path().join("Un/notes.txt").exists());
    assert_eq!(shown(&collection), ["Deux/", "b.yml", "c.yml"]);

    // Refusée, ou menteuse : dans les deux cas l'élément est là, et on le dit.
    let before = bench.files();
    let refuse = |_: &Path| Err(io::ErrorKind::Unsupported.into());
    for error in [
        collection.trash_with(&rel("Deux"), refuse),
        collection.trash_with(&rel("Deux"), |_| Ok(())),
    ] {
        assert_eq!(error.unwrap_err().to_string(), "store.no_trash path=Deux");
    }
    assert_eq!(bench.files(), before);

    // Lu par un autre programme, il part dès que celui-ci a fini.
    let readings = Cell::new(3);
    let held = |place: &Path| match readings.replace(readings.get() - 1) {
        1 => to_bin(place),
        _ => Err(io::ErrorKind::WouldBlock.into()),
    };
    collection.trash_with(&rel("Deux"), held).unwrap();
    assert_eq!(shown(&collection), ["b.yml", "c.yml"]);
}

/// Bibliothèque réelle, corbeille du test : elle suit `XDG_DATA_HOME`, donné à un processus enfant. Sous Windows, la
/// corbeille ne se déplace pas : rien n'y est essayé.
#[cfg(target_os = "linux")]
#[test]
fn child_uses_the_system_trash() {
    let Some(dir) = child_dir("corbeille") else {
        return;
    };
    let collection = Collection::open(&dir.join("collection")).unwrap();
    collection.trash(&rel("a.yml")).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn the_system_trash_receives_the_file() {
    let bench = Bench::new();
    bench.write("collection/opencollection.yml", "");
    bench.write("collection/a.yml", REQUEST);
    let mut child = child(
        "store::tests::gesture::child_uses_the_system_trash",
        "corbeille",
        bench.dir.path(),
    );
    let status = child
        .env("XDG_DATA_HOME", bench.path("données"))
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(bench.text("données/Trash/files/a.yml"), REQUEST);
    assert!(
        bench
            .text("données/Trash/info/a.yml.trashinfo")
            .contains("collection/a.yml")
    );
    assert!(!bench.path("collection/a.yml").exists());
}

/// Un autre programme prend le nom entre notre choix et le renommage. Sous Windows, `fs::rename` seul remplacerait le
/// fichier par le dossier.
#[test]
fn a_moved_folder_never_replaces_what_took_its_name() {
    let bench = sample();
    bench.write("plein/x", "x");
    bench.write("fichier", "x");
    fs::create_dir(bench.path("vide")).unwrap();
    let collection = bench.open();
    let root = root(&bench).path().to_owned();
    let before = bench.files();
    for taken in ["plein", "fichier", "vide"] {
        let moved = collection.rename_to_free(&rel("Un"), &root.join("Un"), &root.join(taken));
        assert_eq!(code(moved), Code::StoreWrite, "{taken}");
    }
    assert_eq!(bench.files(), before);
    assert!(bench.path("vide").is_dir());
    collection
        .rename_to_free(&rel("Un"), &root.join("Un"), &root.join("libre"))
        .unwrap();
    assert_eq!(bench.text("libre/notes.txt"), "x");
    assert!(!bench.path("Un").exists());
}

/// Un nouvel élément prend une place exacte même parmi des voisins sans `seq`.
#[test]
fn a_folder_goes_where_asked_among_folders_without_number() {
    let bench = Bench::new();
    for name in ["a", "b", "c"] {
        fs::create_dir(bench.path(name)).unwrap();
    }
    let collection = bench.open();
    let done = collection
        .create(&rel(""), Some(&rel("a")), &new_item(NewKind::Folder, "z"))
        .unwrap();
    assert!(done.rewritten.is_empty());
    assert_eq!(shown(&collection), ["a/", "z/", "b/", "c/"]);
    collection.relocate(&rel("c"), &rel(""), None).unwrap();
    assert_eq!(shown(&collection), ["c/", "a/", "z/", "b/"]);
}
