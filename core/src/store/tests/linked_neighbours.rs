//! Placer un élément à côté d'un lien : y écrire changerait un autre dossier.

use super::create::{new_item, numbered, shown};
use super::*;

/// Donner un `seq` à un voisin qui est un lien changerait l'ordre du dossier où il mène.
#[test]
fn a_neighbour_that_is_a_link_is_never_renumbered() {
    let bench = Bench::new();
    for (name, seq) in [
        ("a", 1),
        ("b", 3),
        ("Autre/x", 1),
        ("Autre/y", 2),
        ("Autre/z", 3),
    ] {
        bench.write(&format!("{name}.yml"), numbered("r", &seq.to_string()));
    }
    for (name, seq) in [
        ("d1", 1),
        ("d2", 3),
        ("Autre/e1", 1),
        ("Autre/e2", 2),
        ("Autre/e3", 3),
    ] {
        let text = format!(
            "info:\n  name: {}\n  type: folder\n  seq: {seq}\n",
            &name[name.len() - 2..]
        );
        bench.write(&format!("{name}/folder.yml"), text);
    }
    links::link_dir(
        &bench.path("Autre/e2").canonicalize().unwrap(),
        &bench.path("lien"),
    );
    links::link_file(&Path::new("Autre").join("y.yml"), &bench.path("lien.yml"));
    let collection = bench.open();
    let inside = |shown: Vec<String>| -> Vec<_> {
        shown
            .into_iter()
            .filter(|path| path.starts_with("Autre/"))
            .collect()
    };
    let before = inside(shown(&collection));

    for (after, kind) in [("a.yml", NewKind::Request), ("d1", NewKind::Folder)] {
        let done = collection.create(&rel(""), Some(&rel(after)), &new_item(kind, "neuf"));
        for file in done.unwrap().rewritten {
            assert!(!file.path.as_str().starts_with("lien"), "{}", file.path);
        }
    }

    assert_eq!(inside(shown(&collection)), before);
    assert_eq!(bench.text("Autre/y.yml"), numbered("r", "2"));
    assert!(bench.text("Autre/e2/folder.yml").ends_with("seq: 2\n"));
}

/// Dossiers du premier niveau, dans l'ordre affiché.
pub(super) fn folders(collection: &Collection) -> String {
    let shown = shown(collection).into_iter();
    let folders = shown.filter_map(|path| Some(path.strip_suffix('/')?.to_owned()));
    let folders: Vec<_> = folders.filter(|path| !path.contains('/')).collect();
    folders.join(" ")
}

pub(super) fn settings(name: &str, seq: &str) -> String {
    format!("info:\n  name: {name}\n  type: folder\n{seq}")
}

/// Crée `neuf` ou `b`, copie `d1`, ou déplace le dossier `path`.
fn play(collection: &Collection, path: &str, after: Option<&str>) -> Result<Done> {
    let (top, after) = (rel(""), after.map(rel));
    match path {
        "neuf" | "b" => collection.create(&top, after.as_ref(), &new_item(NewKind::Folder, path)),
        "d1 (2)" => collection.duplicate(&rel("d1")),
        _ => collection.relocate(&rel(path), &top, after.as_ref()),
    }
}

/// Numéroté par Bruno, ce niveau n'a plus de nombre libre avant le lien : l'élément va quand même où il est demandé.
#[test]
fn a_folder_goes_where_asked_on_either_side_of_a_link() {
    // `z` : le dossier qui contient l'original, numéroté lui aussi ou non.
    for z in ["  seq: 6\n", ""] {
        for (path, after, expected) in [
            ("neuf", Some("d1"), "d1 neuf d2 d3 d4 d5 z"),
            // Son nom ne va qu'avec celui du suivant.
            ("b", Some("d1"), "d1 b d2 d3 d4 d5 z"),
            ("neuf", Some("d2"), "d1 d2 neuf d3 d4 d5 z"),
            ("neuf", Some("d3"), "d1 d2 d3 neuf d4 d5 z"),
            ("d1 (2)", None, "d1 d1 (2) d2 d3 d4 d5 z"),
            ("d5", None, "d5 d1 d2 d3 d4 z"),
            ("d5", Some("d1"), "d1 d5 d2 d3 d4 z"),
            ("d1", Some("d3"), "d2 d3 d1 d4 d5 z"),
        ] {
            let bench = Bench::new();
            for (path, seq) in [("d1", 1), ("d2", 2), ("z/d3", 3), ("d4", 4), ("d5", 5)] {
                let text = settings(rel(path).name(), &format!("  seq: {seq}\n"));
                bench.write(&format!("{path}/folder.yml"), text);
            }
            bench.write("z/folder.yml", settings("z", z));
            let target = bench.path("z/d3").canonicalize().unwrap();
            links::link_dir(&target, &bench.path("d3"));
            let collection = bench.open();
            assert_eq!(folders(&collection), "d1 d2 d3 d4 d5 z");
            play(&collection, path, after).unwrap();
            assert_eq!(folders(&collection), expected);
            let link = bench.text("z/d3/folder.yml");
            assert_eq!(link, settings("d3", "  seq: 3\n"));
        }
    }
}

/// Parmi des dossiers sans `seq`, un rang est une place : en ajouter une ne renumérote pas pour autant ce qui est ailleurs.
#[test]
fn a_link_among_folders_without_number_keeps_its_own() {
    for (is_folder_linked, path, after, expected) in [
        (true, "neuf", Some("A"), "A neuf lien B C Z"),
        (true, "C", None, "C A lien B Z"),
        (false, "neuf", Some("A"), "A neuf lien B C Z"),
        (false, "C", None, "C A lien B Z"),
    ] {
        let bench = Bench::new();
        for name in ["A", "B", "C"] {
            fs::create_dir(bench.path(name)).unwrap();
        }
        for (name, seq) in [("un", 1), ("zed", 2), ("deux", 3)] {
            let text = settings(name, &format!("  seq: {seq}\n"));
            bench.write(&format!("Z/{name}/folder.yml"), text);
        }
        if is_folder_linked {
            let target = bench.path("Z/zed").canonicalize().unwrap();
            links::link_dir(&target, &bench.path("lien"));
        } else {
            fs::create_dir(bench.path("lien")).unwrap();
            let target: PathBuf = ["..", "Z", "zed", "folder.yml"].iter().collect();
            if !links::link_file(&target, &bench.path("lien/folder.yml")) {
                return;
            }
        }
        let collection = bench.open();
        assert_eq!(folders(&collection), "A lien B C Z");
        let rewritten = play(&collection, path, after).unwrap().rewritten;
        assert_eq!(folders(&collection), expected);
        let is_link = |file: &Rewritten| file.path.as_str().starts_with("lien");
        assert!(!rewritten.iter().any(is_link));
        let link = bench.text("Z/zed/folder.yml");
        assert_eq!(link, settings("zed", "  seq: 2\n"));
    }
}

/// Des noms qui ne sont pas dans l'ordre : celui de la copie ne va qu'avec celui de l'original.
#[test]
fn a_copy_stays_next_to_its_original_before_a_link() {
    let bench = Bench::new();
    for (path, seq) in [("m", 1), ("c", 2), ("z/x", 3), ("z", 4)] {
        let text = settings(rel(path).name(), &format!("  seq: {seq}\n"));
        bench.write(&format!("{path}/folder.yml"), text);
    }
    let target = bench.path("z/x").canonicalize().unwrap();
    links::link_dir(&target, &bench.path("x"));
    let collection = bench.open();
    collection.duplicate(&rel("m")).unwrap();
    assert_eq!(folders(&collection), "m m (2) c x z");
}
