//! Un seul enregistrement : ce qu'il écrit, ce qu'il refuse, ce qu'il laisse intact.

use super::*;
use std::time::SystemTime;

/// Même objet, une autre méthode.
fn posted(value: &Value) -> Value {
    let mut value = value.clone();
    value["http"]["method"] = json!("POST");
    value
}

#[test]
fn changes_one_line_and_gives_the_new_state() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();

    let now = written(collection.save(&path, Some(before.hash), &posted(&before.value)));

    let expected = REQUEST.replace("GET", "POST");
    assert_eq!(bench.text("a.yml"), expected);
    assert_eq!(
        (now.value["http"]["method"].as_str(), now.hash),
        (Some("POST"), Hash::of(&expected))
    );
    let again = bench.open().read(&path).unwrap();
    assert_eq!((again.value, again.hash), (now.value, now.hash));
    assert_eq!(collection.read_text(&path).unwrap(), (expected, now.hash));
}

/// D-PERF-05 : ni date changée, ni fichier à nous dans une collection qu'on n'a fait que lire.
#[test]
fn an_unchanged_file_is_not_touched() {
    let bench = Bench::request();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(bench.path("a.yml"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    let before = bench.files();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let state = collection.read(&path).unwrap();

    assert!(matches!(
        collection.save(&path, Some(state.hash), &state.value),
        Ok(Saved::Unchanged)
    ));
    assert!(matches!(
        collection.save_text(&path, Some(state.hash), REQUEST),
        Ok(Saved::Unchanged)
    ));

    assert_eq!(bench.files(), before);
}

/// docs/05, « Identité de la collection » : la première écriture la crée.
#[test]
fn the_first_write_gives_the_collection_its_identity() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    written(collection.save(&path, Some(before.hash), &posted(&before.value)));
    assert!(collection.id().unwrap().is_some());

    // Une identité illisible ne fait pas échouer l'enregistrement, et reste en place.
    bench.write("iamapi.json", "{");
    let now = collection.read(&path).unwrap();
    written(collection.save(&path, Some(now.hash), &before.value));
    assert_eq!(
        (
            bench.text("a.yml").as_str(),
            bench.text("iamapi.json").as_str()
        ),
        (REQUEST, "{")
    );
}

/// D-GIT-02
#[test]
fn a_file_changed_elsewhere_is_a_conflict_and_stays_as_it_is() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    let theirs = REQUEST.replace("/a\n", "/b # pull\n");
    bench.write("a.yml", &theirs);

    let saved = collection
        .save(&path, Some(before.hash), &posted(&before.value))
        .unwrap();
    let Saved::Conflict { disk: Some(disk) } = saved else {
        panic!("{saved:?}");
    };
    assert_eq!(disk.value["http"]["url"], "http://127.0.0.1:9/b");
    let saved = collection
        .save_text(&path, Some(before.hash), "a: 1\n")
        .unwrap();
    let Saved::Conflict {
        disk: Some((text, hash)),
    } = saved
    else {
        panic!("{saved:?}");
    };
    assert_eq!((text, hash), (theirs.clone(), disk.hash));
    assert_eq!(bench.text("a.yml"), theirs);
    assert!(!bench.path("iamapi.json").exists());

    // Après comparaison, l'appelant repart de ce qui est sur le disque.
    written(collection.save(&path, Some(disk.hash), &posted(&disk.value)));
    assert_eq!(bench.text("a.yml"), theirs.replace("GET", "POST"));
}

/// Un `git pull` en conflit laisse des marques dans le fichier : dire la ligne, ne rien écrire.
#[test]
fn a_file_broken_elsewhere_gives_its_error() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    let broken = format!("<<<<<<< HEAD\n{REQUEST}=======\n");
    bench.write("a.yml", &broken);

    let refused = collection
        .save(&path, Some(before.hash), &posted(&before.value))
        .unwrap_err();

    assert_eq!(refused.code, Code::YamlSyntax);
    assert_eq!(bench.text("a.yml"), broken);
}

/// Disparu, il n'est pas recréé : l'appelant pose d'abord la question, puis enregistre sans base.
#[test]
fn a_deleted_file_is_a_conflict_and_is_recreated_only_on_request() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    fs::remove_file(bench.path("a.yml")).unwrap();

    let saved = collection.save(&path, Some(before.hash), &json!({}));
    assert!(matches!(saved, Ok(Saved::Conflict { disk: None })));
    let saved = collection.save_text(&path, Some(before.hash), "a: 1\n");
    assert!(matches!(saved, Ok(Saved::Conflict { disk: None })));
    assert_eq!(code(collection.read(&path)), Code::StoreMissing);
    assert_eq!(bench.files().len(), 1);

    let now = written(collection.save(&path, None, &before.value));
    assert_eq!(
        (&now.value, now.hash),
        (&before.value, Hash::of(bench.text("a.yml")))
    );
    assert!(collection.id().unwrap().is_some());
}

/// Un collègue l'a remis entre-temps, ou une autre fenêtre l'a créé : son contenu est rendu, pas remplacé.
#[test]
fn a_file_expected_to_be_new_never_replaces_another() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));

    let saved = collection.save(&path, None, &json!({ "a": 1 })).unwrap();
    let Saved::Conflict { disk: Some(disk) } = saved else {
        panic!("{saved:?}");
    };
    assert_eq!(disk.hash, Hash::of(REQUEST));
    let saved = collection.save_text(&path, None, "a: 1\n").unwrap();
    assert!(matches!(saved, Saved::Conflict { disk: Some((text, _)) } if text == REQUEST));
    assert_eq!(bench.text("a.yml"), REQUEST);
    assert_eq!(bench.files().len(), 2);
}

#[test]
fn a_new_file_is_presented_as_bruno_does_and_can_be_taken_back() {
    let bench = Bench::new();
    fs::create_dir(bench.path("sous")).unwrap();
    let (collection, path) = (bench.open(), rel("sous/folder.yml"));
    let value =
        json!({ "info": { "name": "Sous", "type": "folder" }, "request": { "auth": "inherit" } });

    let now = written(collection.save(&path, None, &value));

    let expected = "info:\n  name: Sous\n  type: folder\n\nrequest:\n  auth: inherit\n";
    assert_eq!(bench.text("sous/folder.yml"), expected);
    let other = written(collection.save(&path, Some(now.hash), &json!({ "a": 1 })));
    written(collection.save(&path, Some(other.hash), &value));
    assert_eq!(bench.text("sous/folder.yml"), expected);
    // Du texte brut aussi, même illisible.
    written(collection.save_text(&rel("sous/b.yml"), None, "a: [\n"));
    assert_eq!(bench.text("sous/b.yml"), "a: [\n");
}

/// docs/06 : l'interface propose alors un autre emplacement.
#[test]
fn a_file_whose_folder_is_gone_says_so() {
    let bench = Bench::request();
    let collection = bench.open();
    for (path, parent) in [("sous/a.yml", "sous"), ("a.yml/b.yml", "a.yml")] {
        let error = collection.save(&rel(path), None, &json!({ "a": 1 }));
        let error = error.unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("store.parent_missing path={parent}")
        );
        let error = collection.save_text(&rel(path), None, "a: 1\n");
        assert_eq!(code(error), Code::StoreParentMissing);
    }
    assert_eq!(bench.files().len(), 2);
}

/// Deux programmes créent le même fichier : un seul y parvient, l'autre voit son contenu.
#[test]
fn two_threads_never_create_the_same_file() {
    let bench = Bench::new();
    let collections = [bench.open(), bench.open()];
    for round in 0..50 {
        let path = rel(&format!("{round}.yml"));
        let start = std::sync::Barrier::new(2);
        let create = |who: usize| {
            start.wait();
            let wanted = json!({ "who": who });
            matches!(
                collections[who].save(&path, None, &wanted),
                Ok(Saved::Written(_))
            )
        };
        let wrote = std::thread::scope(|scope| {
            let threads = [0, 1].map(|who| scope.spawn(move || create(who)));
            threads.map(|thread| thread.join().unwrap())
        });
        assert_ne!(wrote[0], wrote[1], "tour {round}");
        assert_eq!(
            bench.text(path.as_str()),
            format!("who: {}\n", usize::from(wrote[1]))
        );
    }
}

#[test]
fn an_edit_that_yaml_cannot_reproduce_writes_nothing() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    let mut deep = json!(1);
    for _ in 0..=yaml::MAX_DEPTH {
        deep = json!([deep]);
    }
    for (wanted, expected) in [
        (json!({ "k".repeat(2_000): 1 }), Code::YamlNotReproduced),
        (json!({ "a": deep }), Code::YamlTooDeep),
    ] {
        assert_eq!(
            code(collection.save(&path, Some(before.hash), &wanted)),
            expected
        );
    }
    assert_eq!(bench.text("a.yml"), REQUEST);
    assert_eq!(bench.files().len(), 2, "ni temporaire, ni identité");
}

/// C'est ainsi qu'on répare un fichier, en une ou plusieurs fois.
#[test]
fn a_raw_text_is_saved_even_when_it_is_not_yaml() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    bench.write("a.yml", "a: [\r\n");
    let (text, hash) = collection.read_text(&path).unwrap();
    assert_eq!(text, "a: [\r\n");
    assert_eq!(
        code(collection.save(&path, Some(hash), &json!({ "a": 1 }))),
        Code::YamlSyntax
    );

    let (_, hash) = written(collection.save_text(&path, Some(hash), "a: [1\n"));
    let (text, hash) = written(collection.save_text(&path, Some(hash), "a: [1]\n"));

    assert_eq!(
        (text.as_str(), bench.text("a.yml").as_str()),
        ("a: [1]\n", "a: [1]\n")
    );
    written(collection.save(&path, Some(hash), &json!({ "a": [1, 2] })));
    assert_eq!(bench.text("a.yml"), "a: [1, 2]\n");
}

#[test]
fn a_file_that_is_not_utf8_says_where() {
    let bench = Bench::new();
    bench.write("a.yml", b"a: 1\nb: \xc3\xa9t\xe9\n");
    for error in [
        bench.open().read(&rel("a.yml")).unwrap_err(),
        bench.open().read_text(&rel("a.yml")).unwrap_err(),
    ] {
        assert_eq!(
            error.to_string(),
            "store.encoding column=6 line=2 path=a.yml"
        );
    }
}

/// Ce fichier creux de 2 Tio ne tient dans aucune mémoire.
#[cfg(unix)]
#[test]
fn an_enormous_file_is_refused() {
    let bench = Bench::new();
    fs::File::create(bench.path("a.yml"))
        .unwrap()
        .set_len(1 << 41)
        .unwrap();
    assert_eq!(code(bench.open().read(&rel("a.yml"))), Code::YamlTooLarge);
    assert_eq!(
        code(bench.open().read_text(&rel("a.yml"))),
        Code::YamlTooLarge
    );
}

/// Avant d'ouvrir le fichier : la lecture s'arrête aussi à la limite, mais une fois 16 Mio chargés.
#[test]
fn a_file_is_measured_before_being_opened() {
    let bench = Bench::new();
    bench.write("a.yml", "0123456789");
    let refused = disk::open(&bench.path("a.yml"), 9).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::FileTooLarge);
    disk::open(&bench.path("a.yml"), 10).unwrap();
}

#[test]
fn a_text_that_could_not_be_read_back_is_refused() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let hash = collection.read(&path).unwrap().hash;
    let limit = "#".repeat(yaml::MAX_BYTES);
    assert_eq!(
        code(collection.save_text(&path, Some(hash), &format!("{limit}#"))),
        Code::YamlTooLarge
    );
    assert_eq!(bench.text("a.yml"), REQUEST);
    written(collection.save_text(&path, Some(hash), &limit));
    collection.read_text(&path).unwrap();
}

#[test]
fn a_read_only_file_is_left_as_it_is() {
    let bench = Bench::request();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    let writable = fs::metadata(bench.path("a.yml")).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(bench.path("a.yml"), locked).unwrap();

    let refused = collection.save(&path, Some(before.hash), &posted(&before.value));

    assert_eq!(code(refused), Code::StoreWrite);
    assert_eq!(bench.text("a.yml"), REQUEST);
    assert_eq!(bench.files().len(), 2);
    fs::set_permissions(bench.path("a.yml"), writable).unwrap();
}

#[test]
fn windows_line_endings_are_kept() {
    let bench = Bench::new();
    let text = REQUEST.replace('\n', "\r\n");
    bench.write("a.yml", &text);
    let (collection, path) = (bench.open(), rel("a.yml"));
    let before = collection.read(&path).unwrap();
    let now = written(collection.save(&path, Some(before.hash), &posted(&before.value)));
    assert_eq!(bench.text("a.yml"), text.replace("GET", "POST"));
    written(collection.save(&path, Some(now.hash), &before.value));
    assert_eq!(bench.text("a.yml"), text);
}

/// Ni valeur ni extrait de fichier dans ce qui s'affiche ou se journalise.
#[test]
fn no_error_nor_debug_output_shows_the_content() {
    let bench = Bench::new();
    let texts: [&[u8]; 4] = [
        b"a: sentinelle\n b: [\n",
        b"a: sentinelle \xff\n",
        b"sentinelle\n",
        b"a: sentinelle\n",
    ];
    for text in texts {
        bench.write("a.yml", text);
        let collection = bench.open();
        let read = format!("{:?}", collection.read(&rel("a.yml")));
        let tree = format!("{:?}", collection.tree());
        assert!(
            !read.contains("sentinelle") && !tree.contains("sentinelle"),
            "{read} {tree}"
        );
        if let Ok((text, hash)) = collection.read_text(&rel("a.yml")) {
            let saved = collection.save_text(&rel("a.yml"), Some(hash), &format!("{text}#"));
            assert_eq!(format!("{saved:?}"), "Ok(Written(..))");
            let saved = collection.save_text(&rel("a.yml"), Some(hash), "");
            assert_eq!(format!("{saved:?}"), "Ok(Conflict { .. })");
        }
    }
    bench.write("a.yml", REQUEST.replace("/a\n", "/a?cle=sentinelle\n"));
    let tree = bench.open().tree().unwrap();
    assert!(!format!("{tree:?}").contains("sentinelle"), "{tree:?}");
}
