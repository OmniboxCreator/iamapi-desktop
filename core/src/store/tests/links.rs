//! Liens symboliques et jonctions. Une collection reçue par Git peut en contenir.

use super::*;

/// Lien vers un dossier. Sous Windows, une jonction : elle ne demande aucun droit.
#[cfg(windows)]
pub(super) fn link_dir(target: &Path, link: &Path) {
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target].map(|path| path.to_str().unwrap().replace('/', "\\")))
        .output();
    let made = made.unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
}

#[cfg(unix)]
pub(super) fn link_dir(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// Lien vers un fichier. Faux si ce compte Windows n'en a pas le droit : le test est alors sauté.
pub(super) fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    if let Err(error) = &made {
        println!("SAUTÉ : ce compte ne peut pas créer de lien ({error})");
    }
    made.is_ok()
}

/// Aucune opération n'aboutit, et le fichier visé reste intact.
fn assert_refused(bench: &Bench, path: &str, target: &Path) {
    let before = fs::read(target).unwrap();
    let base = Hash::of(std::str::from_utf8(&before).unwrap());
    let (collection, path) = (bench.open(), rel(path));
    assert_eq!(code(collection.read(&path)), Code::StoreOutside, "{path}");
    assert_eq!(code(collection.read_text(&path)), Code::StoreOutside);
    assert_eq!(
        code(collection.save(&path, Some(base), &json!({ "a": 1 }))),
        Code::StoreOutside
    );
    assert_eq!(
        code(collection.save_text(&path, Some(base), "a: 1\n")),
        Code::StoreOutside
    );
    assert_eq!(fs::read(target).unwrap(), before);
}

#[test]
fn a_folder_link_that_leaves_the_collection_is_never_followed() {
    let (bench, outside) = (Bench::new(), Bench::request());
    link_dir(outside.dir.path(), &bench.path("dehors"));

    assert_refused(&bench, "dehors/a.yml", &outside.path("a.yml"));

    let tree = bench.open().tree().unwrap();
    let [node] = tree.items.as_slice() else {
        panic!("un seul élément attendu : {tree:?}");
    };
    assert_eq!(
        (node.path.as_str(), node.name.as_str()),
        ("dehors", "dehors")
    );
    assert_eq!(node.error.as_ref().unwrap().code, Code::StoreOutside);
    assert!(matches!(&node.kind, Kind::Folder(items) if items.is_empty()));
}

/// Le dossier est remplacé par un lien alors que la collection est déjà ouverte et le chemin déjà validé.
#[test]
fn a_path_is_checked_again_at_each_use() {
    let (bench, outside) = (Bench::new(), Bench::request());
    bench.write("sous/a.yml", REQUEST);
    let (collection, path) = (bench.open(), rel("sous/a.yml"));
    let base = collection.read(&path).unwrap().hash;

    fs::remove_dir_all(bench.path("sous")).unwrap();
    link_dir(outside.dir.path(), &bench.path("sous"));

    assert_eq!(
        code(collection.save(&path, Some(base), &json!({ "a": 1 }))),
        Code::StoreOutside
    );
    assert_eq!(outside.text("a.yml"), REQUEST);
}

/// `git checkout` peut remplacer un dossier pendant que l'arbre est lu : entre son parcours et sa lecture, puis
/// entre le parcours et l'ouverture des fichiers.
#[test]
fn a_folder_replaced_while_the_tree_is_read_is_refused() {
    let (bench, outside) = (Bench::request(), Bench::request());
    bench.write("sous/a.yml", REQUEST);
    let root = root(&bench);
    let listing = listing::scan(&root, &Default::default(), &listing::LIMITS).unwrap();
    let place = root.path().join("sous");

    fs::remove_dir_all(bench.path("sous")).unwrap();
    link_dir(outside.dir.path(), &bench.path("sous"));

    let entries = listing::entries(&root, &rel("sous"), &place, 10);
    assert_eq!(code(entries), Code::StoreOutside);
    let nodes = crate::store::tree::describe_all(&root, listing.files, &listing::LIMITS);
    let errors = nodes
        .iter()
        .map(|node| Some((node.path.as_str(), node.error.as_ref()?.code)));
    let expected = Some(("sous/a.yml", Code::StoreOutside));
    assert_eq!(errors.collect::<Vec<_>>(), [None, expected]);
}

/// Le dossier est remplacé pendant la lecture d'un lot. Les fichiers suivants sont alors lus dehors : rien n'en est
/// montré. Remplacé avant, rien n'est lu. Windows, lui, refuse ce remplacement : voir `windows.rs`.
#[cfg(unix)]
#[test]
fn a_folder_replaced_while_a_batch_is_read_shows_nothing_from_outside() {
    use crate::store::tree::{batches, describe_batch};
    let (bench, outside) = (Bench::new(), Bench::request());
    bench.write("sous/a.yml", REQUEST);
    bench.write("sous/b.yml", REQUEST);
    let root = root(&bench);
    let batch = || {
        let listing = listing::scan(&root, &Default::default(), &listing::LIMITS).unwrap();
        batches(listing.files).pop().unwrap()
    };
    let [batch, late] = [batch(), batch()];
    let assert_refused = |nodes: Vec<(usize, Node)>| {
        let nodes = nodes.iter().map(|(_, node)| {
            let error = node.error.as_ref().unwrap().code;
            (node.name.as_str(), node.seq, error)
        });
        let refused = |name| (name, None, Code::StoreOutside);
        assert_eq!(nodes.collect::<Vec<_>>(), [refused("a"), refused("b")]);
    };

    assert_refused(describe_batch(&root, batch, |path, _| {
        if path.name() == "a.yml" {
            fs::remove_dir_all(bench.path("sous")).unwrap();
            link_dir(outside.dir.path(), &bench.path("sous"));
        }
        Ok(json!({ "info": { "name": "Dehors", "type": "http", "seq": 7 } }))
    }));
    assert_refused(describe_batch(&root, late, |_, _| panic!("lu dehors")));
}

/// Entre le parcours et la lecture, un lien a pris la place du fichier lui-même.
#[cfg(unix)]
#[test]
fn a_file_replaced_while_the_tree_is_read_is_refused() {
    let (bench, outside) = (Bench::request(), Bench::request());
    let root = root(&bench);
    let listing = listing::scan(&root, &Default::default(), &listing::LIMITS).unwrap();

    fs::remove_file(bench.path("a.yml")).unwrap();
    std::os::unix::fs::symlink(outside.path("a.yml"), bench.path("a.yml")).unwrap();

    let nodes = crate::store::tree::describe_all(&root, listing.files, &listing::LIMITS);
    let shown = (
        nodes[0].name.as_str(),
        nodes[0].error.as_ref().unwrap().code,
    );
    assert_eq!(shown, ("a", Code::StoreOutside));
    // Ce lien n'est pas même suivi.
    let opened = disk::open(&bench.path("a.yml"), u64::MAX).unwrap_err();
    assert_eq!(opened.kind(), io::ErrorKind::InvalidInput);
}

/// Rien n'est écrit dehors, pas même un temporaire : ce dossier l'interdit, et le dirait par une autre erreur.
#[test]
fn a_folder_replaced_before_a_save_is_refused() {
    let (bench, outside) = (Bench::new(), Bench::request());
    bench.write("sous/a.yml", REQUEST);
    let (collection, path) = (bench.open(), rel("sous/a.yml"));
    let (file, disk) = collection.load(&path).unwrap();
    let before = outside.files();
    #[cfg(unix)]
    fs::set_permissions(
        outside.dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o555),
    )
    .unwrap();

    fs::remove_dir_all(bench.path("sous")).unwrap();
    link_dir(outside.dir.path(), &bench.path("sous"));

    let refused = collection.write(&path, &file, &disk, "a: 1\n".to_owned());
    assert_eq!(code(refused), Code::StoreOutside);
    assert_eq!(outside.files(), before);
}

/// Le lien arrive à un instant quelconque de la lecture, et reste : rien de ce qui est dehors n'est jamais rendu.
#[test]
fn a_folder_replaced_at_any_time_never_gives_what_is_outside() {
    const THEIRS: &str = "dehors: 1\n";
    let outside = Bench::with(&[("a.yml", THEIRS)]);
    let mut reads = 0;
    for round in 0..100 {
        let bench = Bench::new();
        bench.write("sous/a.yml", REQUEST);
        let (collection, path) = (bench.open(), rel("sous/a.yml"));
        std::thread::scope(|scope| {
            let replaced = scope.spawn(|| {
                std::thread::sleep(Duration::from_micros(round * 7 % 500));
                // Sous Windows, refusé tant qu'un de ses fichiers est ouvert.
                while fs::rename(bench.path("sous"), bench.path("avant")).is_err() {}
                link_dir(outside.dir.path(), &bench.path("sous"));
            });
            while !replaced.is_finished() {
                if let Ok((text, _)) = collection.read_text(&path) {
                    assert_eq!(text, REQUEST);
                    reads += 1;
                }
            }
        });
        assert_eq!(code(collection.read_text(&path)), Code::StoreOutside);
    }
    println!("{reads} lectures avant les 100 remplacements");
}

#[test]
fn the_collection_itself_may_be_reached_through_a_link() {
    let (bench, elsewhere) = (Bench::request(), tempfile::tempdir().unwrap());
    let link = elsewhere.path().join("lien");
    link_dir(bench.dir.path(), &link);

    let collection = Collection::open(&link).unwrap();
    let base = collection.read(&rel("a.yml")).unwrap();
    written(collection.save(&rel("a.yml"), Some(base.hash), &json!({ "a": 1 })));

    assert_eq!(bench.text("a.yml"), "a: 1\n");
}

/// Relevé dans Bruno 4.4.0 : un dossier s'affiche autant de fois qu'un lien y mène.
///
/// Écart voulu : un lien qui ramène à un dossier ouvert au-dessus de lui reste vide ici, avec sa raison. Bruno
/// en montre encore une fois le contenu, qui figure déjà plus haut.
#[test]
fn a_link_shows_its_folder_again_unless_it_loops() {
    let bench = Bench::new();
    bench.write("b/c/r.yml", REQUEST);
    link_dir(bench.dir.path(), &bench.path("b/c/racine"));
    link_dir(&bench.path("b"), &bench.path("a"));
    // Ces deux-là se renvoient l'un à l'autre, sans qu'aucun ne contienne l'autre.
    fs::create_dir(bench.path("x")).unwrap();
    fs::create_dir(bench.path("y")).unwrap();
    link_dir(&bench.path("y"), &bench.path("x/l"));
    link_dir(&bench.path("x"), &bench.path("y/m"));

    let tree = bench.open().tree().unwrap();

    let shown = tree::shown(&tree.items);
    let expected = [
        "a/",
        "a/c/",
        "a/c/racine/",
        "a/c/r.yml",
        "b/",
        "b/c/",
        "b/c/racine/",
        "b/c/r.yml",
        "x/",
        "x/l/",
        "x/l/m/",
        "y/",
        "y/m/",
        "y/m/l/",
    ];
    assert_eq!(shown, expected);
    for path in ["a/c/racine", "b/c/racine", "x/l/m", "y/m/l"] {
        let error = tree::find(&tree.items, path).error.as_ref();
        assert_eq!(error.unwrap().code, Code::StoreLoop, "{path}");
    }
    assert!(tree::find(&tree.items, "a/c/r.yml").error.is_none());
}

/// Chaque dossier cite les cinq autres : les chemins se multiplient, pas les fichiers. Bruno 4.4.0 affiche aussi
/// cette collection.
#[test]
fn folders_that_cite_each_other_are_all_shown() {
    let bench = Bench::new();
    for n in 0..6 {
        bench.write(&format!("d{n}/r.yml"), REQUEST);
    }
    for (from, to) in (0..36).map(|n| (n / 6, n % 6)).filter(|(a, b)| a != b) {
        let [link, target] = [format!("d{from}/l{to}"), format!("d{to}")];
        link_dir(&bench.path(&target), &bench.path(&link));
    }

    let shown = tree::shown(&bench.open().tree().unwrap().items);

    // Un chemin par suite de dossiers distincts : 6 + 6·5 + 6·5·4 + …
    let requests = shown.iter().filter(|path| path.ends_with("/r.yml"));
    assert_eq!(requests.count(), 1_956);
}

/// Bien moins de 100 000 fichiers, mais plus de 100 000 noms à lire si chaque lien est suivi depuis la racine.
#[cfg(unix)]
#[test]
fn services_that_cite_common_requests_are_all_shown() {
    let bench = Bench::new();
    for request in 0..100 {
        bench.write(&format!("commun/requetes/v1/r{request}.yml"), REQUEST);
    }
    for service in 0..100 {
        let folder = bench.path(&format!("equipes/service{service}/requetes/commun"));
        fs::create_dir_all(&folder).unwrap();
        for request in 0..100 {
            let target = format!("../../../../commun/requetes/v1/r{request}.yml");
            std::os::unix::fs::symlink(target, folder.join(format!("r{request}.yml"))).unwrap();
        }
    }

    let tree = bench.open().tree().unwrap();

    let requests = tree::shown(&tree.items);
    let requests = requests.iter().filter(|path| path.ends_with(".yml"));
    assert_eq!(requests.count(), 10_100);
    assert!(!format!("{tree:?}").contains("Error"));
}

/// Relevé dans Bruno 4.4.0 : le sélecteur propose « Recette », et `commun` reste affiché.
#[test]
fn environments_may_be_a_link_to_a_folder_of_the_collection() {
    let bench = Bench::request();
    bench.write("commun/envs/Recette.yml", "variables: []\n");
    link_dir(&bench.path("commun/envs"), &bench.path("environments"));

    let tree = bench.open().tree().unwrap();

    let [environment] = tree.environments.as_slice() else {
        panic!("un environnement attendu : {tree:?}");
    };
    assert_eq!(
        (environment.name.as_str(), environment.path.as_str()),
        ("Recette", "environments/Recette.yml")
    );
    assert!(environment.error.is_none());
    assert_eq!(
        tree::shown(&tree.items),
        [
            "commun/",
            "commun/envs/",
            "commun/envs/Recette.yml",
            "a.yml"
        ]
    );
}

/// D-PERF-05 : ni sous leur nom, ni sous celui d'un lien. Bruno ne montre pas non plus l'intérieur de
/// `node_modules`.
#[test]
fn a_link_does_not_lead_into_a_folder_that_is_never_read() {
    let bench = Bench::request();
    bench.write("node_modules/paquet/n.yml", REQUEST);
    bench.write("target/debug/n.yml", REQUEST);
    for (link, target) in [
        ("deps", "node_modules"),
        ("paquet", "node_modules/paquet"),
        ("sorties", "target"),
        ("debug", "target/debug"),
    ] {
        link_dir(&bench.path(target), &bench.path(link));
    }
    assert_eq!(tree::shown(&bench.open().tree().unwrap().items), ["a.yml"]);
}

/// Un `git pull` remplace par un lien le dossier de la collection, ou celui qui le contient, alors qu'elle est
/// ouverte.
#[test]
fn a_collection_replaced_by_a_link_is_neither_read_nor_written() {
    for replaced in ["depot/api", "depot"] {
        let (bench, outside) = (Bench::with(&[]), Bench::with(&[]));
        for path in ["depot/api/opencollection.yml", "depot/api/a.yml"] {
            bench.write(path, REQUEST);
            outside.write(path, REQUEST);
        }
        let collection = Collection::open(&bench.path("depot/api")).unwrap();
        let path = rel("a.yml");
        let base = collection.read(&path).unwrap().hash;
        let before = outside.files();

        fs::remove_dir_all(bench.path(replaced)).unwrap();
        link_dir(&outside.path(replaced), &bench.path(replaced));

        let wanted = json!({ "a": 1 });
        for refused in [
            // Avant même de chercher un lien dessous : ce serait déjà contacter le serveur où celui-ci mène.
            code(crate::store::path::locate(&collection.root, &path)),
            code(collection.tree()),
            code(collection.read(&path)),
            code(collection.read_text(&path)),
            code(collection.save(&path, Some(base), &wanted)),
            code(collection.save_text(&path, Some(base), "a: 1\n")),
            code(collection.id()),
            code(collection.ensure_id()),
            code(collection.renew_id()),
        ] {
            assert_eq!(refused, Code::StoreOutside, "{replaced}");
        }
        assert_eq!(outside.files(), before, "{replaced}");
    }
}

/// Un lien est seul à mener au dossier : son contenu ne doit pas manquer.
#[test]
fn a_link_to_a_folder_that_the_tree_skips_is_followed() {
    let bench = Bench::new();
    bench.write(".commun/r.yml", REQUEST);
    link_dir(&bench.path(".commun"), &bench.path("commun"));

    assert_eq!(
        tree::shown(&bench.open().tree().unwrap().items),
        ["commun/", "commun/r.yml"]
    );
}

#[cfg(unix)]
#[test]
fn a_file_link_that_leaves_the_collection_is_never_followed() {
    use std::os::unix::fs::symlink;
    let (bench, outside) = (Bench::new(), Bench::request());
    let target = outside.path("a.yml");
    let up = format!(
        "../{}/a.yml",
        outside.dir.path().file_name().unwrap().to_str().unwrap()
    );
    symlink(&target, bench.path("absolu.yml")).unwrap();
    symlink(&up, bench.path("relatif.yml")).unwrap();
    symlink("relatif.yml", bench.path("deux temps.yml")).unwrap();
    fs::create_dir(bench.path("sous")).unwrap();
    symlink("sous/../../", bench.path("dessus")).unwrap();
    symlink("boucle.yml", bench.path("boucle.yml")).unwrap();
    let above = format!(
        "dessus/{}/a.yml",
        outside.dir.path().file_name().unwrap().to_str().unwrap()
    );

    for path in [
        "absolu.yml",
        "relatif.yml",
        "deux temps.yml",
        "boucle.yml",
        &above,
    ] {
        assert_refused(&bench, path, &target);
    }
    let tree = bench.open().tree().unwrap();
    let errors: Vec<_> = tree
        .items
        .iter()
        .filter_map(|node| Some(node.error.as_ref()?.code))
        .collect();
    assert_eq!(errors, [Code::StoreOutside; 5], "{tree:?}");
}

#[cfg(unix)]
#[test]
fn the_main_file_cannot_come_from_elsewhere() {
    let (bench, outside) = (Bench::with(&[]), Bench::new());
    let target = outside.path(MANIFEST);
    std::os::unix::fs::symlink(target, bench.path(MANIFEST)).unwrap();
    assert_eq!(code(Collection::open(bench.dir.path())), Code::StoreOutside);
}

/// Remplacer un lien par un fichier le couperait : c'est le fichier visé qui est modifié.
#[cfg(unix)]
#[test]
fn a_file_link_inside_the_collection_stays_a_link() {
    let bench = Bench::new();
    bench.write("sous/vrai.yml", REQUEST);
    std::os::unix::fs::symlink("sous/vrai.yml", bench.path("lien.yml")).unwrap();
    let absolute = bench
        .dir
        .path()
        .canonicalize()
        .unwrap()
        .join("sous/vrai.yml");
    std::os::unix::fs::symlink(absolute, bench.path("absolu.yml")).unwrap();
    let collection = bench.open();

    for (name, value) in [
        ("lien.yml", json!({ "a": 1 })),
        ("absolu.yml", json!({ "a": 2 })),
    ] {
        let base = collection.read(&rel(name)).unwrap().hash;
        written(collection.save(&rel(name), Some(base), &value));
        assert!(bench.path(name).is_symlink());
        assert_eq!(collection.read(&rel("sous/vrai.yml")).unwrap().value, value);
    }
}

/// Le nom d'un fichier de la collection est contrôlé, celui que vise un lien doit l'être aussi : sous Windows,
/// ceux-là ouvrent un flux caché ou un périphérique.
#[cfg(unix)]
#[test]
fn a_link_to_a_name_that_windows_reads_otherwise_is_refused() {
    let bench = Bench::new();
    for (link, target) in [("flux.yml", "a.yml:flux"), ("port.yml", "aux")] {
        bench.write(target, REQUEST);
        std::os::unix::fs::symlink(target, bench.path(link)).unwrap();
        assert_refused(&bench, link, &bench.path(target));
    }
}

/// Un lien livré avec la collection abîmerait sinon le dépôt : `HEAD` est du YAML valide. `git~1` est le nom court
/// que Windows donne à `.git`.
#[test]
fn nothing_leads_into_the_git_folder() {
    for git in [".git", ".GIT", "git~1", "GIT~1"] {
        let bench = Bench::new();
        let head = format!("{git}/HEAD");
        bench.write(&head, "ref: refs/heads/main\n");
        link_dir(&bench.path(git), &bench.path("depot"));
        for path in [&head, "depot/HEAD"] {
            assert_refused(&bench, path, &bench.path(&head));
        }
    }
}

/// Dans un sous-module, `.git` est un fichier.
#[cfg(unix)]
#[test]
fn a_file_link_never_leads_to_a_git_file() {
    let bench = Bench::new();
    for (link, target) in [("a.yml", "sous/.git"), ("b.yml", "sous/git~1")] {
        bench.write(target, "gitdir: ../.git/modules/sous\n");
        std::os::unix::fs::symlink(target, bench.path(link)).unwrap();
        assert_refused(&bench, link, &bench.path(target));
    }
}

/// Une cible de lien tient 4 Kio, soit plus de mille noms à résoudre, et une collection peut en enchaîner.
#[cfg(unix)]
#[test]
fn a_chain_of_endless_links_is_refused() {
    use std::os::unix::fs::symlink;
    let bench = Bench::new();
    let deep = vec!["d"; 60].join("/");
    bench.write(&format!("{deep}/r.yml"), REQUEST);
    // Un détour ordinaire, au plus profond de l'arbre.
    let up = "../".repeat(60);
    symlink(
        format!("{up}{deep}/r.yml"),
        bench.path(&format!("{deep}/lien.yml")),
    )
    .unwrap();
    let detour = "../d/".repeat(400);
    for n in 0..4 {
        symlink(
            format!("{detour}l{}", n + 1),
            bench.path(&format!("d/l{n}")),
        )
        .unwrap();
    }
    bench.write("d/r.yml", REQUEST);
    symlink("r.yml", bench.path("d/l4")).unwrap();
    symlink("d/l0", bench.path("long.yml")).unwrap();

    let collection = bench.open();
    collection.read(&rel(&format!("{deep}/lien.yml"))).unwrap();
    assert_eq!(code(collection.read(&rel("long.yml"))), Code::StoreOutside);
}
