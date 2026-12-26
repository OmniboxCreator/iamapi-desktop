use super::*;
use crate::store::listing::{Found, LIMITS, Limits, MAX_DEPTH, scan};
use crate::store::tree;
use std::collections::HashSet;

/// Chemins affichés, dossiers suivis de `/`, contenu juste après son dossier.
pub(super) fn shown(nodes: &[Node]) -> Vec<String> {
    let mut paths = Vec::new();
    for node in nodes {
        let is_folder = matches!(node.kind, Kind::Folder(_));
        paths.push(format!("{}{}", node.path, if is_folder { "/" } else { "" }));
        if let Kind::Folder(items) = &node.kind {
            paths.extend(shown(items));
        }
    }
    paths
}

pub(super) fn find<'t>(nodes: &'t [Node], path: &str) -> &'t Node {
    let found = nodes.iter().find_map(|node| match &node.kind {
        _ if node.path.as_str() == path => Some(node),
        Kind::Folder(items) if path.starts_with(&format!("{}/", node.path)) => {
            Some(find(items, path))
        }
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{path} absent"))
}

/// Protocole, méthode et adresse.
fn details(node: &Node) -> [&str; 3] {
    match &node.kind {
        Kind::Request {
            protocol,
            method,
            address,
        } => [protocol, method, address].map(String::as_str),
        kind => panic!("{kind:?}"),
    }
}

#[test]
fn shows_folders_requests_and_environments_with_their_details() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/collections/boutique");
    let tree = Collection::open(&fixture).unwrap().tree().unwrap();

    assert_eq!(
        (tree.name.as_str(), tree.error.is_none()),
        ("Boutique de l'Atelier", true)
    );
    let names: Vec<_> = tree
        .environments
        .iter()
        .map(|node| node.name.as_str())
        .collect();
    let files = fs::read_dir(fixture.join("environments")).unwrap().count();
    assert_eq!(names.len(), files);
    assert!(
        tree.environments
            .iter()
            .all(|node| matches!(node.kind, Kind::Environment))
    );

    let folder = find(&tree.items, "Étage 1/Étage 2 – à côté");
    assert!(matches!(&folder.kind, Kind::Folder(items) if !items.is_empty()));
    let request = find(&tree.items, "Accueil.yml");
    assert_eq!(details(request), ["http", "GET", "{{host}}/"]);
    assert!(request.seq.is_some());
    // Aucun fichier n'est perdu, et aucun n'est en erreur.
    let requests = shown(&tree.items)
        .iter()
        .filter(|path| !path.ends_with('/'))
        .count();
    let mut folders = vec![fixture.clone()];
    let mut files = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() && name != "environments" {
                folders.push(path);
            } else if name.ends_with(".yml")
                && !["folder.yml", "opencollection.yml"].contains(&name.as_str())
            {
                files += 1;
            }
        }
    }
    assert_eq!(requests, files);
    assert!(!format!("{tree:?}").contains("Error"), "{tree:?}");
}

/// D-DATA-02 : chaque fichier reste dans l'arbre avec sa raison, et aucun n'est réécrit.
#[test]
fn an_unreadable_file_stays_in_the_tree_with_its_reason() {
    let bench = Bench::request();
    bench.write("cassé.yml", "info:\n  name: Cassé\n seq: [\n");
    bench.write("latin.yml", b"info:\n  name: Caf\xe9\n");
    bench.write("vide.yml", "");
    bench.write("liste.yml", "- 1\n");
    bench.write("docker-compose.yml", "services:\n  a:\n    image: b\n");
    bench.write("sous/folder.yml", "info: [\n");
    bench.write("sous/r.yml", REQUEST);
    bench.write("environments/Recette.yml", "name: \"x\n");
    fs::File::create(bench.path("gros.yml"))
        .unwrap()
        .set_len(yaml::MAX_BYTES as u64 + 1)
        .unwrap();
    let before = bench.files();

    let tree = bench.open().tree().unwrap();

    let error = |path: &str| find(&tree.items, path).error.as_ref().unwrap().to_string();
    assert_eq!(error("cassé.yml"), "yaml.syntax column=2 line=3");
    assert_eq!(
        error("latin.yml"),
        "store.encoding column=12 line=2 path=latin.yml"
    );
    assert_eq!(error("vide.yml"), "model.root");
    assert_eq!(error("liste.yml"), "model.root");
    assert_eq!(error("docker-compose.yml"), "model.text path=/info/type");
    assert_eq!(error("gros.yml"), "yaml.too_large size=16 values=500000");
    assert!(error("sous").starts_with("yaml.syntax"));
    assert!(
        find(&tree.items, "sous/r.yml").error.is_none(),
        "contenu du dossier gardé"
    );
    assert_eq!(find(&tree.items, "cassé.yml").name, "cassé");
    assert_eq!(
        tree.environments[0].error.as_ref().unwrap().code,
        Code::YamlSyntax
    );
    assert_eq!(bench.files(), before);
}

#[test]
fn a_folder_needs_no_folder_file_and_names_fall_back_to_the_disk() {
    let bench = Bench::request();
    bench.write("sans/b.yml", "info:\n  type: http\n");
    bench.write(
        "avec/folder.yml",
        "info:\n  name: Affiché\n  type: folder\n  seq: 3\n",
    );
    bench.write("anonyme/folder.yml", "info:\n  name: ' '\n  type: folder\n");
    bench.write(
        "nombre.YML",
        "info:\n  name: 2026\n  type: grpc\ngrpc:\n  method: /a/b\n",
    );
    bench.write("environments/Recette.yml", "name: autre\n");
    fs::create_dir(bench.path("vide")).unwrap();
    let tree = bench.open().tree().unwrap();

    let named = |path: &str| find(&tree.items, path).name.as_str();
    assert_eq!(named("sans"), "sans");
    assert_eq!(named("sans/b.yml"), "b");
    assert_eq!(
        (named("avec"), find(&tree.items, "avec").seq),
        ("Affiché", Some(3.0))
    );
    assert_eq!(named("anonyme"), "anonyme");
    assert_eq!(named("vide"), "vide");
    assert_eq!(named("nombre.YML"), "2026");
    assert_eq!(tree.environments[0].name, "Recette", "comme dans Bruno");
}

/// Un nom de 16 Mio gardé en mémoire, cité par mille liens, épuiserait la machine.
#[test]
fn an_endless_name_is_shortened() {
    let bench = Bench::new();
    let long = "é".repeat(100_000);
    let text =
        format!("info:\n  name: {long}\n  type: http\nhttp:\n  method: {long}\n  url: {long}\n");
    bench.write("a.yml", text);
    bench.write("sous/folder.yml", format!("info:\n  name: {long}\n"));
    bench.write(MANIFEST, format!("info:\n  name: {long}\n"));
    let tree = bench.open().tree().unwrap();

    let Kind::Request {
        method, address, ..
    } = &find(&tree.items, "a.yml").kind
    else {
        panic!("{tree:?}");
    };
    let expected = format!("{}…", "é".repeat(255));
    for shown in [
        &tree.name,
        &find(&tree.items, "sous").name,
        &find(&tree.items, "a.yml").name,
        method,
        address,
    ] {
        assert!(*shown == expected, "{} octets", shown.len());
    }
}

#[test]
fn leaves_out_hidden_generated_and_ignored_files() {
    let ignore = "extensions:\n  bruno:\n    ignore: [brouillons, 'sous\\tmp/', '', 3]\n";
    let bench = Bench::with(&[("opencollection.yml", ignore)]);
    for path in [
        ".git/a.yml",
        ".caché/a.yml",
        ".a.yml",
        "node_modules/a.yml",
        "x/node_modules/a.yml",
        "target/a.yml",
        "x/target/a.yml",
        ".iamapi-Xy12.tmp",
        "x/.iamapi-Xy12.tmp",
        "brouillons/a.yml",
        "sous/tmp/a.yml",
        "a.txt",
        "openapi.yaml",
        "a.yml.bak",
        "yml",
        "iamapi.json",
    ] {
        bench.write(path, REQUEST);
    }
    // Ceux-là restent : la liste part de la racine et nomme des chemins entiers.
    for path in [
        "x/brouillons/a.yml",
        "brouillons2/a.yml",
        "sous/a.yml",
        "x/opencollection.yml",
        "target.yml",
    ] {
        bench.write(path, REQUEST);
    }
    let mut paths = shown(&bench.open().tree().unwrap().items);
    paths.sort();
    let expected = [
        "brouillons2/",
        "brouillons2/a.yml",
        "sous/",
        "sous/a.yml",
        "target.yml",
        "x/",
        "x/brouillons/",
        "x/brouillons/a.yml",
        "x/opencollection.yml",
    ];
    assert_eq!(paths, expected);
}

/// `environments` à la racine n'est pas un dossier de requêtes, sauf ce que Bruno n'y lit pas comme un
/// environnement.
#[test]
fn only_the_root_environments_folder_is_special() {
    let bench = Bench::new();
    bench.write("environments/Locale.yml", "variables: []\n");
    bench.write("x/environments/a.yml", REQUEST);
    let tree = bench.open().tree().unwrap();
    assert_eq!(
        shown(&tree.items),
        ["x/", "x/environments/", "x/environments/a.yml"]
    );

    bench.write("environments/sous/a.yml", REQUEST);
    let tree = bench.open().tree().unwrap();
    assert_eq!(
        shown(&tree.items)[..2],
        ["environments/", "environments/sous/"]
    );
    assert_eq!(tree.environments.len(), 1);
}

#[test]
fn depth_and_number_of_files_are_bounded() {
    let bench = Bench::new();
    let deep = vec!["d"; MAX_DEPTH + 2].join("/");
    bench.write(&format!("{deep}/a.yml"), REQUEST);
    let tree = bench.open().tree().unwrap();
    let paths = shown(&tree.items);
    assert_eq!(
        paths.len(),
        MAX_DEPTH + 1,
        "le dossier trop profond est montré, pas lu"
    );
    let last = find(&tree.items, paths.last().unwrap().trim_end_matches('/'));
    assert_eq!(last.error.as_ref().unwrap().code, Code::StoreTooDeep);

    let root = root(&bench);
    let scanned = |entries| scan(&root, &HashSet::new(), &Limits { entries, ..LIMITS });
    assert!(scanned(LIMITS.entries).is_ok());
    // Un fichier et un dossier à la racine, puis un élément par niveau lu.
    assert!(scanned(MAX_DEPTH + 2).is_ok());
    assert_eq!(code(scanned(MAX_DEPTH + 1)), Code::StoreTooMany);
}

/// Quelques liens suffisent à multiplier les longs chemins. Un lien compte comme un fichier, sans plus : son
/// détour a sa propre limite.
#[test]
fn long_paths_count_for_more_and_links_do_not() {
    let [long, links] = [Bench::new(), Bench::new()];
    let (a, b) = ("a".repeat(200), "b".repeat(200));
    long.write(&format!("{a}/{b}/r.yml"), REQUEST);
    fs::create_dir_all(links.path("a/b/c")).unwrap();
    links::link_dir(&links.path("a/b/c"), &links.path("l"));
    // Fichier principal et `a` : un chacun ; `a/b` et `a/b/r.yml` : deux.
    // Fichier principal, `a`, `a/b`, `a/b/c` et `l` : un chacun.
    for (bench, cost) in [(long, 6), (links, 5)] {
        let root = root(&bench);
        let scanned = |entries| scan(&root, &HashSet::new(), &Limits { entries, ..LIMITS });
        assert!(scanned(cost).is_ok());
        assert_eq!(code(scanned(cost - 1)), Code::StoreTooMany);
    }
}

/// Un lien peut demander mille lectures, et une collection en contenir cent mille. Les autres fichiers restent
/// affichés.
#[test]
fn the_names_read_to_follow_links_are_bounded() {
    let bench = Bench::request();
    fs::create_dir_all(bench.path("a/b/c")).unwrap();
    for link in ["l1", "l2", "l3"] {
        links::link_dir(&bench.path("a/b/c"), &bench.path(link));
    }
    let root = root(&bench);
    let refused = |names| {
        let limits = Limits { names, ..LIMITS };
        let listing = scan(&root, &HashSet::new(), &limits).unwrap();
        assert_eq!((listing.folders.len(), listing.files.len()), (7, 1));
        let errors = listing.folders.into_iter().filter_map(|(_, error)| error);
        errors.map(|error| error.to_string()).collect::<Vec<_>>()
    };
    // Suivre `l1` : son nom, puis `a`, `b` et `c`.
    let error = |link, max| format!("store.too_many_links max={max} path={link}");
    assert_eq!(refused(9), [""; 0]);
    assert_eq!(refused(8), [error("l3", 8)]);
    assert_eq!(refused(4), [error("l2", 4), error("l3", 4)]);
}

/// Un même gros fichier, cité par mille liens, serait relu mille fois.
#[test]
fn the_volume_to_read_is_bounded() {
    let bench = Bench::new();
    for name in ["a", "b", "c"] {
        bench.write(&format!("{name}.yml"), "#".repeat(600));
    }
    fs::File::create(bench.path("b-trop gros.yml"))
        .unwrap()
        .set_len(yaml::MAX_BYTES as u64 + 1)
        .unwrap();
    let root = root(&bench);
    let scanned = |volume| {
        let limits = Limits { volume, ..LIMITS };
        let files = scan(&root, &HashSet::new(), &limits).unwrap().files;
        let refused = files.into_iter().filter_map(|file| file.place.err());
        refused.map(|error| error.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(scanned(1_800), [""; 0]);
    let expected = "store.too_much max=0 path=c.yml values=5000000";
    assert_eq!(scanned(1_799), [expected]);
}

/// Peu d'octets peuvent demander beaucoup de temps : des valeurs serrées, des alias, et tout cela dans un fichier
/// qui finit par une erreur.
#[test]
fn the_values_to_read_are_bounded() {
    let ones = "1,".repeat(98);
    let aliases = format!("a: &a [{}]\nb: [{}]\n", "1,".repeat(8), "*a,".repeat(10));
    for text in [
        format!("a: [{ones}]\n"),
        format!("a: [{ones}]\nb: [\n"),
        format!("{aliases}c: [\n"),
        aliases,
    ] {
        let bench = Bench::new();
        for n in 1..=5 {
            bench.write(&format!("{n}.yml"), &text);
        }
        let root = root(&bench);
        let files = scan(&root, &HashSet::new(), &LIMITS).unwrap().files;
        let limits = Limits {
            values: 250,
            ..LIMITS
        };
        let nodes = tree::describe_all(&root, files, &limits);
        let too_much = |node: &Node| {
            let error = node.error.as_ref();
            error.is_some_and(|error| error.code == Code::StoreTooMuch)
        };
        // Une centaine de valeurs par fichier : la limite est passée avec le troisième.
        let read: Vec<_> = nodes.iter().map(|node| !too_much(node)).collect();
        assert_eq!(read, [true, true, true, false, false], "{text}");
    }
}

/// Le chemin de leur dossier est contrôlé avant et après chaque lot : le faire pour chaque fichier rendrait l'arbre
/// quatre fois plus lent sur un partage réseau. Mais un lot est lu par un seul fil.
#[test]
fn files_are_read_in_batches_of_one_folder() {
    let file = |path: String, size| Found {
        place: Ok(PathBuf::from("/racine").join(&path)),
        path: rel(&path),
        size,
        modified: None,
    };
    let mut files: Vec<_> = (0..130).map(|n| file(format!("a/{n}.yml"), 1)).collect();
    files.extend((0..3).map(|n| file(format!("gros/{n}.yml"), 600 << 10)));
    // Deux dossiers mêlés, comme avec des liens.
    files.extend((0..10).map(|n| file(format!("{}/x{n}.yml", ["b", "c"][n % 2]), 1)));

    let batches = tree::batches(files);

    let dirs = batches.iter().map(|batch| {
        let dir = |(_, file): &(usize, Found)| file.path.parent();
        let first = dir(&batch[0]);
        assert!(batch.iter().all(|file| dir(file) == first));
        (first.to_string(), batch.len())
    });
    let expected = [
        ("a", 64),
        ("a", 64),
        ("a", 2),
        ("b", 5),
        ("c", 5),
        ("gros", 1),
        ("gros", 1),
        ("gros", 1),
    ];
    let expected = expected.map(|(dir, files)| (dir.to_owned(), files));
    assert_eq!(dirs.collect::<Vec<_>>(), expected);
}

/// Noms possibles sous Linux seulement.
#[cfg(unix)]
#[test]
fn a_name_that_cannot_be_shared_is_shown_but_not_opened() {
    use std::os::unix::ffi::OsStrExt;
    let bench = Bench::new();
    for path in ["aux.yml", "a:b.yml", r"a\b.yml", "point./r.yml"] {
        bench.write(path, REQUEST);
    }
    let foreign = std::ffi::OsStr::from_bytes(b"caf\xe9.yml");
    fs::write(bench.dir.path().join(foreign), REQUEST).unwrap();
    let collection = bench.open();
    let tree = collection.tree().unwrap();

    assert_eq!(tree.items.len(), 5, "{tree:?}");
    for node in &tree.items {
        assert_eq!(
            node.error.as_ref().unwrap().code,
            Code::StoreName,
            "{node:?}"
        );
        collection.read(&node.path).unwrap_err();
    }
}

#[cfg(unix)]
#[test]
fn a_forbidden_folder_is_shown_with_its_reason() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::request();
    fs::create_dir(bench.path("fermé")).unwrap();
    fs::set_permissions(bench.path("fermé"), fs::Permissions::from_mode(0o000)).unwrap();
    let tree = bench.open().tree().unwrap();
    assert_eq!(
        find(&tree.items, "fermé").error.as_ref().unwrap().code,
        Code::StoreRead
    );
    assert_eq!(tree.items.len(), 2);
}

/// Mesure : `cargo test --release … measures_a_tree -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn measures_a_tree_of_5000_requests() {
    let bench = Bench::new();
    let body = format!(
        "{REQUEST}  headers:\n{}",
        "    - name: X-Client\n      value: atelier\n".repeat(20)
    );
    for folder in 0..100 {
        bench.write(
            &format!("d{folder}/folder.yml"),
            format!("info:\n  name: Dossier {folder}\n  seq: {folder}\n"),
        );
        for request in 0..50 {
            bench.write(&format!("d{folder}/r{request}.yml"), &body);
        }
    }
    let collection = bench.open();
    for round in 1..=5 {
        let start = std::time::Instant::now();
        let tree = collection.tree().unwrap();
        println!(
            "lecture {round} : {:?}, {} éléments",
            start.elapsed(),
            shown(&tree.items).len()
        );
    }
}
