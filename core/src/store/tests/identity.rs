use super::*;
use crate::files::wait_to_replace;
use std::collections::HashSet;
use uuid::Uuid;

const FILE: &str = "iamapi.json";
const ID: Uuid = Uuid::from_u128(0x3f1d_6c1e_8a5b_4f0e_9c77_0d2f_5b1a_6e42);

#[test]
fn an_identity_is_created_once_and_read_back() {
    let bench = Bench::new();
    let collection = bench.open();
    assert_eq!(collection.id().unwrap(), None);
    assert!(!bench.path(FILE).exists());

    let id = collection.ensure_id().unwrap();

    assert_eq!(bench.text(FILE), format!("{{\n  \"id\": \"{id}\"\n}}\n"));
    let before = bench.files();
    assert_eq!(collection.ensure_id().unwrap(), id);
    assert_eq!(bench.open().id().unwrap(), Some(id));
    assert_eq!(
        bench.files(),
        before,
        "rien n'est réécrit ni laissé derrière"
    );
}

/// « À la première écriture » (docs/05), quel que soit le geste.
#[test]
fn every_gesture_that_writes_creates_the_identity() {
    use super::create::new_item;
    let gestures: [fn(&Collection) -> Result<Done>; 9] = [
        |collection| collection.create(&rel(""), None, &new_item(NewKind::Request, "x")),
        |collection| collection.create(&rel(""), None, &new_item(NewKind::Folder, "x")),
        |collection| collection.create(&rel(""), None, &new_item(NewKind::Environment, "x")),
        |collection| collection.rename(&rel("a.yml"), "x"),
        // Sans `folder.yml` : rien n'est écrit, son nom seul change.
        |collection| collection.rename(&rel("Un"), "x"),
        |collection| collection.duplicate(&rel("a.yml")),
        |collection| collection.duplicate(&rel("Un")),
        |collection| collection.relocate(&rel("a.yml"), &rel("Un"), None),
        |collection| collection.relocate(&rel("Un"), &rel("Deux"), None),
    ];
    for (rank, play) in gestures.into_iter().enumerate() {
        let bench = Bench::request();
        bench.write("Un/r.yml", REQUEST);
        bench.write("Deux/r.yml", REQUEST);
        play(&bench.open()).unwrap();
        assert!(bench.path(FILE).exists(), "geste {rank}");
    }
}

#[test]
fn renewing_keeps_the_other_fields() {
    let bench = Bench::new();
    bench.write(
        FILE,
        format!(r#"{{"futur":[1,{{"a":"é"}}],"id":"{ID}","note":"x"}}"#),
    );

    let id = bench.open().renew_id().unwrap();

    assert_ne!(id, ID);
    let expected = json!({ "futur": [1, { "a": "é" }], "id": id.to_string(), "note": "x" });
    assert_eq!(
        serde_json::from_str::<Value>(&bench.text(FILE)).unwrap(),
        expected
    );
    assert!(
        bench.text(FILE).find("futur") < bench.text(FILE).find("id"),
        "ordre gardé"
    );
    let fresh = Bench::new();
    let id = fresh.open().renew_id().unwrap();
    assert_eq!(fresh.open().id().unwrap(), Some(id));
}

/// Le remplacer couperait la collection de ses secrets, sans que personne ne l'ait demandé.
#[test]
fn an_unreadable_identity_is_an_error_and_is_never_replaced() {
    let bench = Bench::new();
    let collection = bench.open();
    let conflict = format!("<<<<<<< HEAD\n{{\"id\": \"{ID}\"}}\n=======\n");
    let huge = format!("{{\"id\": \"{ID}\", \"x\": \"{}\"}}", "a".repeat(70_000));
    for text in [
        "",
        "{",
        "{}",
        "[]",
        "null",
        r#"{"id":3}"#,
        r#"{"id":"abc"}"#,
        &conflict,
        &huge,
    ] {
        bench.write(FILE, text);
        let shown = &text[..text.len().min(20)];
        assert_eq!(code(collection.id()), Code::StoreIdentity, "{shown}");
        assert_eq!(code(collection.ensure_id()), Code::StoreIdentity, "{shown}");
        assert_eq!(code(collection.renew_id()), Code::StoreIdentity, "{shown}");
        assert_eq!(bench.text(FILE), text);
        // Pour le coffre aussi : « non » donnerait les secrets à une copie.
        holds(bench.dir.path(), ID).unwrap_err();
    }
}

#[test]
fn another_folder_says_whether_it_holds_this_identity() {
    let bench = Bench::new();
    bench.write(FILE, format!(r#"{{"id":"{ID}"}}"#));
    assert!(holds(bench.dir.path(), ID).unwrap());
    assert!(!holds(bench.dir.path(), Uuid::from_u128(7)).unwrap());

    fs::remove_file(bench.path(FILE)).unwrap();
    for path in ["", "absent"] {
        let error = holds(&bench.path(path), ID).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "{path}");
    }
}

/// Git enlève `iamapi.json` en passant à une branche qui ne l'a pas, ou avec `git stash -u`. Une autre identité
/// couperait la collection de ses secrets, et mettrait les deux branches en conflit. Pas d'identité du tout les
/// couperait aussi, jusqu'au prochain enregistrement.
#[test]
fn an_identity_that_vanishes_during_the_session_comes_back_as_it_was() {
    let text = format!("{{\"note\": \"é\",\r\n \"id\": \"{ID}\"}}");
    let bench = Bench::request();
    bench.write(FILE, &text);
    let (collection, path) = (bench.open(), rel("a.yml"));
    let mut state = collection.read(&path).unwrap();
    for n in 0..2 {
        // Au premier tour, personne n'a encore demandé l'identité.
        fs::remove_file(bench.path(FILE)).unwrap();
        assert_eq!(collection.id().unwrap(), Some(ID));
        assert!(
            !bench.path(FILE).exists(),
            "demander l'identité n'écrit rien"
        );
        state = written(collection.save(&path, Some(state.hash), &json!({ "n": n })));
        assert_eq!(bench.text(FILE), text);
        assert_eq!(collection.id().unwrap(), Some(ID));
    }

    fs::remove_file(bench.path(FILE)).unwrap();
    let renewed = collection.renew_id().unwrap();
    let kept: Value = serde_json::from_str(&bench.text(FILE)).unwrap();
    assert_eq!(kept, json!({ "note": "é", "id": renewed.to_string() }));
    fs::remove_file(bench.path(FILE)).unwrap();
    assert_eq!(collection.id().unwrap(), Some(renewed));
    assert_eq!(collection.ensure_id().unwrap(), renewed);
    assert_eq!(bench.open().id().unwrap(), Some(renewed));

    let fresh = Bench::new();
    let collection = fresh.open();
    let id = collection.ensure_id().unwrap();
    fs::remove_file(fresh.path(FILE)).unwrap();
    assert_eq!(collection.ensure_id().unwrap(), id);
}

/// Un `git pull` peut apporter l'UUID d'un collègue : l'identité est celle du disque, pas celle de l'ouverture.
#[test]
fn an_identity_replaced_during_the_session_is_the_one_on_the_disk() {
    let bench = Bench::new();
    bench.write(FILE, format!(r#"{{"id":"{ID}"}}"#));
    let collection = bench.open();
    assert_eq!(collection.id().unwrap(), Some(ID));
    let other = Uuid::from_u128(7);
    bench.write(FILE, format!(r#"{{"id":"{other}"}}"#));
    assert_eq!(collection.id().unwrap(), Some(other));
    assert_eq!(collection.ensure_id().unwrap(), other);
}

/// Git enlève un fichier, il ne remplace pas le dossier de la collection. Un autre dossier mis à sa place aurait sinon son
/// identité, donc ses secrets, et la garderait une fois enregistré.
#[test]
fn another_folder_put_in_place_does_not_take_the_identity() {
    for is_deleted in [false, true] {
        let bench = Bench::with(&[("api/opencollection.yml", ""), ("api/a.yml", REQUEST)]);
        let root = bench.path("api");
        let collection = Collection::open(&root).unwrap();
        let id = collection.ensure_id().unwrap();
        wait_to_replace(&root);
        match is_deleted {
            true => fs::remove_dir_all(&root).unwrap(),
            false => fs::rename(&root, bench.path("ailleurs")).unwrap(),
        }
        // Un disque débranché, dont le point de montage reste ou non : la collection n'a pas changé.
        assert_eq!(collection.id().unwrap(), Some(id));
        fs::create_dir(&root).unwrap();
        assert_eq!(collection.id().unwrap(), Some(id));
        bench.write("api/opencollection.yml", "");
        bench.write("api/a.yml", REQUEST);
        assert_eq!(collection.id().unwrap(), None, "{is_deleted}");

        let base = collection.read(&rel("a.yml")).unwrap().hash;
        written(collection.save(&rel("a.yml"), Some(base), &json!({ "a": 1 })));
        let own = Collection::open(&root).unwrap().id().unwrap().unwrap();
        assert_ne!(own, id, "{is_deleted}");
        // La sienne lui revient comme à toute autre.
        fs::remove_file(root.join(FILE)).unwrap();
        assert_eq!(collection.id().unwrap(), Some(own));
        if is_deleted {
            continue;
        }

        // Le premier dossier revient avec son identité, et la garde si Git lui en retire le fichier.
        fs::rename(&root, bench.path("autre")).unwrap();
        fs::rename(bench.path("ailleurs"), &root).unwrap();
        assert_eq!(collection.id().unwrap(), Some(id));
        fs::remove_file(root.join(FILE)).unwrap();
        assert_eq!(collection.id().unwrap(), Some(id));
    }
}

/// Un lien livré avec la collection ferait sinon écrire au premier enregistrement le fichier qu'il désigne, dans
/// `.git` par exemple.
#[cfg(unix)]
#[test]
fn an_identity_is_not_written_through_a_link() {
    for target in [".git/shallow", "ailleurs.json"] {
        let bench = Bench::request();
        fs::create_dir(bench.path(".git")).unwrap();
        std::os::unix::fs::symlink(target, bench.path(FILE)).unwrap();
        let (collection, path) = (bench.open(), rel("a.yml"));
        assert_eq!(code(collection.id()), Code::StoreIdentity, "{target}");
        assert_eq!(code(collection.renew_id()), Code::StoreIdentity, "{target}");
        let base = collection.read(&path).unwrap().hash;
        written(collection.save(&path, Some(base), &json!({ "a": 1 })));
        assert!(!bench.path(target).exists(), "{target}");
    }
}

/// Une collection hostile prendrait sinon l'identité, donc les secrets, d'une autre.
#[cfg(unix)]
#[test]
fn an_identity_is_not_borrowed_from_another_folder() {
    let (bench, other) = (Bench::new(), Bench::new());
    other.write(FILE, format!(r#"{{"id":"{ID}"}}"#));
    std::os::unix::fs::symlink(other.path(FILE), bench.path(FILE)).unwrap();
    assert_eq!(code(bench.open().id()), Code::StoreIdentity);
    assert_eq!(code(bench.open().renew_id()), Code::StoreIdentity);
    holds(bench.dir.path(), ID).unwrap_err();
    assert_eq!(other.text(FILE), format!(r#"{{"id":"{ID}"}}"#));
}

#[test]
fn threads_that_start_together_get_the_same_identity() {
    for _ in 0..30 {
        let bench = Bench::new();
        let start = std::sync::Barrier::new(6);
        let ids: HashSet<Uuid> = std::thread::scope(|scope| {
            let ask = || {
                let collection = bench.open();
                start.wait();
                collection.ensure_id().unwrap()
            };
            let threads: Vec<_> = (0..6).map(|_| scope.spawn(ask)).collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        assert_eq!(ids, HashSet::from([bench.open().id().unwrap().unwrap()]));
    }
}

/// Lancé par le test suivant dans quatre processus.
#[test]
fn child_asks_for_the_identity() {
    let Some(dir) = child_dir("identité") else {
        return;
    };
    let collection = Collection::open(&dir).unwrap();
    while !dir.join("départ").exists() {
        std::hint::spin_loop();
    }
    println!("identité={}", collection.ensure_id().unwrap());
}

#[test]
fn processes_that_start_together_get_the_same_identity() {
    let test = "store::tests::identity::child_asks_for_the_identity";
    for _ in 0..5 {
        let bench = Bench::new();
        let spawn = |_| {
            child(test, "identité", bench.dir.path())
                .stdout(std::process::Stdio::piped())
                .spawn()
        };
        let children: Vec<_> = (0..4).map(spawn).collect::<io::Result<_>>().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        bench.write("départ", "");
        let id = |child: std::process::Child| {
            let output = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
            let id = output
                .split("identité=")
                .nth(1)
                .unwrap_or_else(|| panic!("{output}"));
            Uuid::parse_str(id.split_whitespace().next().unwrap()).unwrap()
        };
        let ids: HashSet<Uuid> = children.into_iter().map(id).collect();
        assert_eq!(ids, HashSet::from([bench.open().id().unwrap().unwrap()]));
    }
}

/// D-SEC-05, avec le vrai coffre : une copie n'a pas les secrets, un dossier renommé les garde.
#[test]
fn the_vault_tells_a_copy_from_a_renamed_folder() {
    use crate::vault::{Attachment, Secret, Vault};
    let home = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let folder = home.path().join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(MANIFEST), "").unwrap();
        folder
    };
    let original = folder("original");
    let id = Collection::open(&original).unwrap().ensure_id().unwrap();
    let mut vault =
        Vault::open_with_passphrase(&home.path().join("coffre"), Secret::new("phrase")).unwrap();
    let mut attach = |path: &Path| vault.attach(id, path, |known| holds(known, id)).unwrap();
    let Attachment::New(owner) = attach(&original) else {
        panic!("collection inconnue du coffre");
    };
    vault
        .set(&owner, "", "jeton", Secret::new("valeur"))
        .unwrap();

    let copy = folder("copie");
    fs::copy(original.join(FILE), copy.join(FILE)).unwrap();
    let mut attach = |path: &Path| vault.attach(id, path, |known| holds(known, id)).unwrap();
    assert!(matches!(attach(&copy), Attachment::Copy(copied) if copied.verified));

    let fresh = Collection::open(&copy).unwrap().renew_id().unwrap();
    assert!(!holds(&copy, id).unwrap() && holds(&copy, fresh).unwrap());

    let renamed = home.path().join("renommé");
    fs::rename(&original, &renamed).unwrap();
    let attached = attach(&renamed);
    let Attachment::Moved { owner, .. } = attached else {
        panic!("dossier renommé sur place : {attached:?}");
    };
    let secret = vault.get(&owner, "", "jeton").unwrap().unwrap();
    assert_eq!(secret.expose(), "valeur");
}

/// Juste après un changement de branche, avant tout enregistrement.
#[test]
fn the_vault_still_gives_the_secrets_of_a_collection_whose_identity_has_just_vanished() {
    use crate::vault::{Attachment, Secret, Vault};
    let (bench, home) = (Bench::new(), tempfile::tempdir().unwrap());
    let collection = bench.open();
    let mut vault =
        Vault::open_with_passphrase(&home.path().join("coffre"), Secret::new("phrase")).unwrap();
    let attach = |vault: &mut Vault| {
        let id = collection.id().unwrap().unwrap();
        let attached = vault.attach(id, bench.dir.path(), |path| holds(path, id));
        attached.unwrap()
    };
    collection.ensure_id().unwrap();
    // Le coffre ne retient une collection qu'à son premier secret.
    let Attachment::New(owner) = attach(&mut vault) else {
        panic!("collection inconnue du coffre");
    };
    let secret = Secret::new("valeur");
    vault.set(&owner, "", "jeton", secret).unwrap();

    fs::remove_file(bench.path(FILE)).unwrap();

    let Attachment::Known(owner) = attach(&mut vault) else {
        panic!("collection connue du coffre");
    };
    let secret = vault.get(&owner, "", "jeton").unwrap().unwrap();
    assert_eq!(secret.expose(), "valeur");
}
