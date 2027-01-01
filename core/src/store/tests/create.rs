//! Nouvelle collection, nouveaux éléments.

use super::*;
use proptest::prelude::*;

pub(super) fn new_item(kind: NewKind, name: &str) -> NewItem {
    let value = match kind {
        NewKind::Request => json!({
            "info": { "type": "http" },
            "http": { "method": "GET", "url": "http://127.0.0.1:9/" }
        }),
        NewKind::Folder => json!({}),
        NewKind::Environment => json!({ "variables": [] }),
    };
    NewItem {
        kind,
        name: name.to_owned(),
        value,
    }
}

fn request(name: &str) -> NewItem {
    new_item(NewKind::Request, name)
}

/// Requête de ce `seq`, avec un commentaire que rien ne doit effacer.
pub(super) fn numbered(name: &str, seq: &str) -> String {
    format!(
        "info:\n  name: {name}\n  type: http\n  seq: {seq} # gardé\n\nhttp:\n  method: GET\n  url: http://127.0.0.1:9/{name}\n"
    )
}

pub(super) fn shown(collection: &Collection) -> Vec<String> {
    tree::shown(&collection.tree().unwrap().items)
}

const ROOT: &str = "";

fn root_path() -> RelPath {
    rel(ROOT)
}

#[test]
fn a_new_request_goes_last_with_its_name_and_its_number() {
    let bench = Bench::new();
    let collection = bench.open();

    let first = collection
        .create(&root_path(), None, &request("Liste / tous"))
        .unwrap();
    let second = collection
        .create(&root_path(), None, &request("Détail"))
        .unwrap();

    assert_eq!(
        (first.path.as_str(), second.path.as_str()),
        ("Liste - tous.yml", "Détail.yml")
    );
    assert!(first.rewritten.is_empty() && second.rewritten.is_empty());
    assert_eq!(
        bench.text("Liste - tous.yml"),
        "info:\n  name: Liste / tous\n  type: http\n  seq: 1000\n\nhttp:\n  method: GET\n  url: http://127.0.0.1:9/\n"
    );
    assert!(bench.text("Détail.yml").contains("seq: 2000"));
    assert_eq!(shown(&collection), ["Liste - tous.yml", "Détail.yml"]);
    assert!(collection.id().unwrap().is_some());
}

/// D-GIT-01 : le nouveau fichier est le seul écrit.
#[test]
fn a_request_placed_between_two_others_writes_only_itself() {
    let bench = Bench::new();
    bench.write(
        "iamapi.json",
        r#"{"id":"b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"}"#,
    );
    for (name, seq) in [("a", "1000"), ("b", "2000")] {
        bench.write(&format!("{name}.yml"), numbered(name, seq));
    }
    let before = bench.files();
    let collection = bench.open();

    let done = collection
        .create(&root_path(), Some(&rel("a.yml")), &request("x"))
        .unwrap();

    assert!(bench.text("x.yml").contains("seq: 1500"));
    assert_eq!(shown(&collection), ["a.yml", "x.yml", "b.yml"]);
    assert!(done.rewritten.is_empty());
    let after: Vec<_> = bench
        .files()
        .into_iter()
        .filter(|(path, ..)| !path.ends_with("x.yml"))
        .collect();
    assert_eq!(after, before);
}

/// Intervalle épuisé : le voisin réécrit garde tout le reste, et ses empreintes sont rendues.
#[test]
fn a_neighbour_that_gives_way_is_reported() {
    let bench = Bench::new();
    for (name, seq) in [("a", "1"), ("b", "2"), ("c", "9")] {
        bench.write(&format!("{name}.yml"), numbered(name, seq));
    }
    let collection = bench.open();
    let done = collection
        .create(&root_path(), Some(&rel("a.yml")), &request("x"))
        .unwrap();

    assert_eq!(shown(&collection), ["a.yml", "x.yml", "b.yml", "c.yml"]);
    let [
        Rewritten {
            path,
            before,
            after,
        },
    ] = done.rewritten.as_slice()
    else {
        panic!("{done:?}");
    };
    assert_eq!(path.as_str(), "b.yml");
    assert_eq!(*before, Some(Hash::of(numbered("b", "2"))));
    assert_eq!(*after, Hash::of(bench.text("b.yml")));
    assert_eq!(
        bench.text("b.yml").replace("seq: 6 ", "seq: 2 "),
        numbered("b", "2")
    );
}

/// Le processus coupé entre deux écritures, l'ordre d'avant reste celui de l'écran : le dernier voisin monte d'abord, le
/// premier descend d'abord.
#[test]
fn neighbours_give_way_without_passing_each_other() {
    for (seqs, after, expected) in [
        ([1, 2, 3, 40, 50, 60], "a.yml", ["c.yml", "b.yml"]),
        ([1, 5, 6, 7, 8, 9], "c.yml", ["b.yml", "c.yml"]),
    ] {
        let bench = Bench::new();
        for (name, seq) in ["a", "b", "c", "d", "e", "f"].iter().zip(seqs) {
            bench.write(&format!("{name}.yml"), numbered(name, &seq.to_string()));
        }
        let done = bench
            .open()
            .create(&root_path(), Some(&rel(after)), &request("x"));
        let rewritten = done.unwrap().rewritten;
        let paths: Vec<_> = rewritten.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, expected);
    }
}

/// Sans `auth`, le dossier couperait l'authentification de ses requêtes (docs/06).
#[test]
fn a_new_folder_inherits_the_authentication() {
    let bench = Bench::new();
    let collection = bench.open();
    let folder = collection
        .create(&root_path(), None, &new_item(NewKind::Folder, "Clients"))
        .unwrap();
    assert_eq!(folder.path.as_str(), "Clients");
    assert_eq!(
        bench.text("Clients/folder.yml"),
        "info:\n  name: Clients\n  type: folder\n  seq: 1000\n\nrequest:\n  auth: inherit\n"
    );
    // Celui d'un import garde ses réglages : ici, aucune authentification.
    let imported = NewItem {
        value: json!({ "request": { "headers": [] }, "docs": "Lu" }),
        ..new_item(NewKind::Folder, "Importé")
    };
    let inside = collection.create(&folder.path, None, &imported).unwrap();
    assert_eq!(inside.path.as_str(), "Clients/Importé");
    let text = bench.text("Clients/Importé/folder.yml");
    assert!(
        !text.contains("inherit") && text.contains("docs: Lu"),
        "{text}"
    );

    let request = collection
        .create(&inside.path, None, &request("Liste"))
        .unwrap();
    assert_eq!(request.path.as_str(), "Clients/Importé/Liste.yml");
    assert_eq!(
        shown(&collection),
        ["Clients/", "Clients/Importé/", "Clients/Importé/Liste.yml"]
    );
}

/// Un dossier fait à la main n'a pas de `folder.yml`. S'il faut lui donner un rang, il en reçoit un qui ne change rien à
/// ses requêtes.
#[test]
fn a_folder_file_added_for_an_order_changes_nothing_else() {
    let bench = Bench::new();
    bench.write(
        "a/folder.yml",
        "info:\n  name: a\n  type: folder\n  seq: 1\n",
    );
    bench.write(
        "b/folder.yml",
        "info:\n  name: b\n  type: folder\n  seq: 2\n",
    );
    bench.write(
        "c/folder.yml",
        "info:\n  name: c\n  type: folder\n  seq: 3\n",
    );
    fs::create_dir(bench.path("z")).unwrap();
    let collection = bench.open();
    assert_eq!(shown(&collection), ["a/", "b/", "c/", "z/"]);

    let done = collection
        .relocate(&rel("a"), &root_path(), Some(&rel("c")))
        .unwrap();

    assert_eq!(shown(&collection), ["b/", "c/", "a/", "z/"]);
    let added = done
        .rewritten
        .iter()
        .find(|file| file.path.as_str() == "z/folder.yml");
    assert_eq!(added.unwrap().before, None);
    let text = bench.text("z/folder.yml");
    let start = "info:\n  name: z\n  type: folder\n  seq: ";
    assert!(
        text.starts_with(start) && text.ends_with("\n\nrequest:\n  auth: inherit\n"),
        "{text}"
    );
}

/// Bruno montre le nom du fichier : le champ `name` dit la même chose.
#[test]
fn an_environment_bears_the_name_of_its_file() {
    let bench = Bench::new();
    let collection = bench.open();
    // Dossier et place n'ont pas de sens pour lui.
    let missing = rel("absent/x.yml");
    let done = collection.create(
        &rel("absent"),
        Some(&missing),
        &new_item(NewKind::Environment, "Recette: EU"),
    );
    assert_eq!(done.unwrap().path.as_str(), "environments/Recette- EU.yml");
    assert_eq!(
        bench.text("environments/Recette- EU.yml"),
        "name: Recette- EU\nvariables: []\n"
    );
    let again = collection
        .create(
            &root_path(),
            None,
            &new_item(NewKind::Environment, "recette- eu"),
        )
        .unwrap();
    assert_eq!(again.path.as_str(), "environments/recette- eu (2).yml");
    let names: Vec<_> = collection
        .tree()
        .unwrap()
        .environments
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(names, ["Recette- EU", "recette- eu (2)"]);
}

/// Windows confond `Environments` et `environments` : l'environnement y deviendrait une requête.
#[test]
fn an_environment_is_never_created_among_requests() {
    let bench = Bench::new();
    bench.write("Environments/r.yml", REQUEST);
    let collection = bench.open();
    let before = bench.files();
    let create =
        |name| collection.create(&root_path(), None, &new_item(NewKind::Environment, name));
    let refused = create("Prod").unwrap_err().to_string();
    assert_eq!(refused, "store.name path=Environments");
    assert_eq!(bench.files(), before);

    collection.rename(&rel("Environments"), "Divers").unwrap();
    create("Prod").unwrap();
    // Un disque qui les distingue peut avoir les deux.
    if cfg!(unix) {
        bench.write("ENVIRONMENTS/r.yml", REQUEST);
    }
    create("Recette").unwrap();
    let environments = collection.tree().unwrap().environments;
    let names: Vec<_> = environments.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, ["Prod", "Recette"]);
}

/// Windows ne distingue pas `Liste` de `LISTE`, ni certains outils les deux écritures de `é`.
#[test]
fn a_homonym_takes_another_file_and_keeps_its_name() {
    let bench = Bench::new();
    bench.write("Été.yml", numbered("Été", "1000"));
    fs::create_dir(bench.path("Notes.yml")).unwrap();
    let collection = bench.open();
    for (name, file) in [
        ("ÉTÉ", "ÉTÉ (2).yml"),
        ("E\u{301}te\u{301}", "Été (3).yml"),
        ("notes", "notes (2).yml"),
        ("folder", "folder (2).yml"),
        ("OpenCollection", "OpenCollection (2).yml"),
        ("con", "_con.yml"),
        (".caché", "caché.yml"),
    ] {
        let done = collection
            .create(&root_path(), None, &request(name))
            .unwrap();
        assert_eq!(done.path.as_str(), file);
        assert_eq!(
            tree::find(&collection.tree().unwrap().items, file).name,
            name
        );
    }
    assert_eq!(bench.text("Été.yml"), numbered("Été", "1000"));
}

/// Un nom que l'arbre écarte ferait disparaître l'élément à peine créé.
#[test]
fn a_new_element_is_always_shown() {
    let ignore = "extensions:\n  bruno:\n    ignore: [brouillons, sous/tmp]\n";
    let bench = Bench::with(&[("opencollection.yml", ignore)]);
    fs::create_dir(bench.path("sous")).unwrap();
    let collection = bench.open();
    for (parent, name, path) in [
        ("", "target", "target (2)"),
        ("", "Node_Modules", "Node_Modules (2)"),
        ("", "environments", "environments (2)"),
        ("", "brouillons", "brouillons (2)"),
        ("sous", "tmp", "sous/tmp (2)"),
        ("sous", "brouillons", "sous/brouillons"),
    ] {
        let done = collection
            .create(&rel(parent), None, &new_item(NewKind::Folder, name))
            .unwrap();
        assert_eq!(done.path.as_str(), path);
        assert_eq!(
            tree::find(&collection.tree().unwrap().items, path).name,
            name
        );
    }
}

#[test]
fn what_cannot_be_created_is_refused_and_writes_nothing() {
    let bench = Bench::request();
    bench.write(".caché/a.yml", REQUEST);
    bench.write("environments/Recette.yml", "variables: []\n");
    let collection = bench.open();
    let before = bench.files();
    let create = |parent: &str, after: Option<&str>, item: &NewItem| {
        let after = after.map(rel);
        code(collection.create(&rel(parent), after.as_ref(), item))
    };
    assert_eq!(create("", None, &request(" \t")), Code::StoreBlankName);
    assert_eq!(
        create("absent", None, &request("x")),
        Code::StoreParentMissing
    );
    assert_eq!(
        create("a.yml", None, &request("x")),
        Code::StoreParentMissing
    );
    assert_eq!(
        create("environments", None, &request("x")),
        Code::StorePlace
    );
    assert_eq!(create(".caché", None, &request("x")), Code::StoreOutside);
    assert_eq!(create(".git", None, &request("x")), Code::StoreOutside);
    assert_eq!(
        create("", Some("absent.yml"), &request("x")),
        Code::StoreMissing
    );
    assert_eq!(
        create("", Some("opencollection.yml"), &request("x")),
        Code::StoreMissing
    );
    let list = NewItem {
        value: json!([]),
        ..request("x")
    };
    assert_eq!(create("", None, &list), Code::ModelRoot);
    let mut deep = json!(1);
    for _ in 0..yaml::MAX_DEPTH {
        deep = json!([deep]);
    }
    let deep = NewItem {
        value: json!({ "info": { "type": "http" }, "x": deep }),
        ..request("x")
    };
    assert_eq!(create("", None, &deep), Code::YamlTooDeep);
    assert_eq!(bench.files(), before);
}

#[test]
fn nothing_is_created_behind_a_link_that_leaves() {
    let (bench, outside) = (Bench::new(), Bench::new());
    fs::create_dir(bench.path("dossier")).unwrap();
    links::link_dir(outside.dir.path(), &bench.path("dehors"));
    links::link_dir(
        &bench.path("dossier").canonicalize().unwrap(),
        &bench.path("dedans"),
    );
    let collection = bench.open();
    let refused = collection.create(&rel("dehors"), None, &request("x"));
    assert_eq!(code(refused), Code::StoreOutside);
    assert_eq!(outside.files().len(), 1);

    let done = collection
        .create(&rel("dedans"), None, &request("x"))
        .unwrap();
    assert_eq!(done.path.as_str(), "dedans/x.yml");
    assert!(bench.path("dossier/x.yml").exists());

    // `environments` aussi peut être un lien.
    links::link_dir(outside.dir.path(), &bench.path("environments"));
    let refused = collection.create(&root_path(), None, &new_item(NewKind::Environment, "x"));
    assert_eq!(code(refused), Code::StoreOutside);
    assert_eq!(outside.files().len(), 1);
}

const CREATED: usize = 40;

/// Lancé par le test suivant dans deux processus : crée des requêtes de même nom, à la casse près.
#[test]
fn child_creates_the_same_name() {
    for (role, name) in [("minuscules", "liste"), ("majuscules", "LISTE")] {
        let Some(dir) = child_dir(role) else {
            continue;
        };
        let collection = Collection::open(&dir).unwrap();
        for index in 0..CREATED {
            let mut item = request(name);
            item.value["http"]["url"] = format!("http://127.0.0.1:9/{name}/{index}").into();
            collection.create(&root_path(), None, &item).unwrap();
        }
    }
}

#[test]
fn two_processes_never_take_the_same_name() {
    let bench = Bench::new();
    let test = "store::tests::create::child_creates_the_same_name";
    let children = ["minuscules", "majuscules"]
        .map(|role| child(test, role, bench.dir.path()).spawn().unwrap());
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let tree = bench.open().tree().unwrap();
    let mut addresses: Vec<_> = tree
        .items
        .iter()
        .map(|node| match &node.kind {
            Kind::Request { address, .. } => address.clone(),
            _ => panic!("{node:?}"),
        })
        .collect();
    addresses.sort();
    addresses.dedup();
    assert_eq!(addresses.len(), 2 * CREATED);
    let mut files: Vec<_> = tree
        .items
        .iter()
        .map(|node| node.path.as_str().to_lowercase())
        .collect();
    files.sort();
    files.dedup();
    assert_eq!(
        files.len(),
        2 * CREATED,
        "deux noms que Windows confondrait"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]
    /// Le nom est rendu tel quel, quel qu'il soit, et l'élément est toujours dans l'arbre.
    #[test]
    fn any_name_is_shown_as_typed(names in prop::collection::vec("\\PC{1,12}|[ -~]{1,12}|\\s\\PC", 1..4)) {
        let bench = Bench::new();
        let collection = bench.open();
        for name in names.iter().filter(|name| !name.trim().is_empty()) {
            for kind in [NewKind::Request, NewKind::Folder] {
                let done = collection.create(&root_path(), None, &new_item(kind, name)).unwrap();
                let tree = collection.tree().unwrap();
                prop_assert_eq!(&tree::find(&tree.items, done.path.as_str()).name, name);
            }
        }
    }
}

mod init {
    use super::*;

    /// Relevé dans Bruno 4.4.0, à part son `.gitignore`, qui écarte aussi ce qu'IamApi ne lit pas.
    #[test]
    fn a_new_collection_is_written_as_bruno_does() {
        let dir = tempfile::tempdir().unwrap();
        for (path, name) in [("Clients/Sous", "Clients : EU"), ("vide", "Vide")] {
            let root = dir.path().join(path);
            if path == "vide" {
                fs::create_dir(&root).unwrap();
            }
            let collection = Collection::init(&root, name).unwrap();
            assert_eq!(collection.tree().unwrap().name, name);
            assert!(collection.id().unwrap().is_some());
            let mut files: Vec<_> = fs::read_dir(&root)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            files.sort();
            assert_eq!(files, [".gitignore", "iamapi.json", "opencollection.yml"]);
            assert_eq!(
                fs::read_to_string(root.join(".gitignore")).unwrap(),
                ".env\n"
            );
        }
        let text = fs::read_to_string(dir.path().join("vide/opencollection.yml")).unwrap();
        assert_eq!(
            text,
            "opencollection: 1.0.0\n\ninfo:\n  name: Vide\nbundled: false\nextensions:\n  bruno:\n    ignore:\n      - node_modules\n      - .git\n"
        );
    }

    /// Le dépôt d'un projet, par exemple. Rien de ce qui s'y trouve ne change, identité comprise : `.env` y est déjà hors de Git.
    #[test]
    fn an_existing_folder_keeps_what_it_contains() {
        let bench = Bench::with(&[
            ("README.md", "lu"),
            (".git/config", "x"),
            (".gitignore", ".env\n"),
            (
                "iamapi.json",
                r#"{"id":"b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"}"#,
            ),
        ]);
        let before = bench.files();
        let collection = Collection::init(bench.dir.path(), "Projet").unwrap();
        assert_eq!(
            collection.id().unwrap().unwrap().to_string(),
            "b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"
        );
        let after: Vec<_> = bench
            .files()
            .into_iter()
            .filter(|(path, ..)| !path.ends_with(MANIFEST))
            .collect();
        assert_eq!(after, before);
    }

    #[test]
    fn an_existing_collection_is_never_replaced() {
        let bench = Bench::new();
        bench.write("fichier", "x");
        let before = bench.files();
        assert_eq!(
            code(Collection::init(bench.dir.path(), "x")),
            Code::StoreExists
        );
        assert_eq!(
            code(Collection::init(bench.dir.path(), " ")),
            Code::StoreBlankName
        );
        assert_eq!(
            code(Collection::init(&bench.path("fichier"), "x")),
            Code::StoreWrite
        );
        // Même illisible, ou réduite à un lien mort.
        bench.write("opencollection.yml", "[");
        assert_eq!(
            code(Collection::init(bench.dir.path(), "x")),
            Code::StoreExists
        );
        assert_eq!(bench.text("opencollection.yml"), "[");
        assert_eq!(bench.files().len(), before.len());
    }
}
