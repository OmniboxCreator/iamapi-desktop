//! Un geste qui échoue en route est défait : qui reçoit une erreur n'a rien à mettre à jour.

use super::create::{new_item, numbered};
use super::watch::Quiet;
use super::*;
use crate::store::undo::Step;

const IDENTITY: &str = r#"{"id":"b7a0f3c4-52d1-4c7e-8f7b-9e21c4a7d655"}"#;

fn folder(name: &str, seq: u32) -> String {
    format!("info:\n  name: {name}\n  type: folder\n  seq: {seq}\n")
}

fn sample() -> Bench {
    let bench = Bench::new();
    bench.write("iamapi.json", IDENTITY);
    bench
}

/// Chaque fichier et son contenu : un fichier remis en place a une autre date.
fn contents(bench: &Bench) -> Vec<(PathBuf, String)> {
    let files = bench.files().into_iter();
    files
        .map(|(path, text, _)| (path, String::from_utf8(text).unwrap()))
        .collect()
}

/// Le dossier change de place avant que son `folder.yml` ne refuse. Resté là-bas, il laisserait brouillons, onglets et
/// secrets attachés à un chemin disparu.
#[test]
fn a_folder_whose_settings_cannot_change_comes_back() {
    let bench = sample();
    bench.write("Un/folder.yml", folder("Un", 1000));
    bench.write("Un/r.yml", REQUEST);
    bench.write("Deux/Z/folder.yml", folder("Z", 1000));
    set_readonly(&bench.path("Un/folder.yml"), true);
    let collection = bench.open();
    let before = contents(&bench);
    let play = |name: &str| match name {
        "" => collection.relocate(&rel("Un"), &rel("Deux"), None),
        name => collection.rename(&rel("Un"), name),
    };
    for name in ["Trois", "UN", ""] {
        let refused = play(name).unwrap_err().to_string();
        assert_eq!(refused, "store.write path=Un/folder.yml", "{name}");
        assert_eq!(contents(&bench), before, "{name}");
    }
    set_readonly(&bench.path("Un/folder.yml"), false);
    assert_eq!(play("Trois").unwrap().path.as_str(), "Trois");
}

/// Sinon chaque essai laisserait un environnement de plus, et des citations à moitié changées.
#[test]
fn an_environment_that_a_file_still_cites_keeps_its_name() {
    let bench = sample();
    let default = "extensions:\n  bruno:\n    presets:\n      defaultEnvironment: Base\n";
    bench.write("opencollection.yml", default);
    bench.write("environments/Base.yml", "variables: []\n");
    for name in ["Accord", "Recette", "Zone"] {
        bench.write(
            &format!("environments/{name}.yml"),
            "extends: Base # gardé\n",
        );
    }
    set_readonly(&bench.path("environments/Recette.yml"), true);
    let collection = bench.open();
    let before = contents(&bench);
    for name in ["Socle", "Socle", "BASE"] {
        let refused = collection.rename(&rel("environments/Base.yml"), name);
        let refused = refused.unwrap_err().to_string();
        assert_eq!(refused, "store.write path=environments/Recette.yml");
        assert_eq!(contents(&bench), before, "{name}");
    }
    set_readonly(&bench.path("environments/Recette.yml"), false);
    let done = collection.rename(&rel("environments/Base.yml"), "Socle");
    assert_eq!(done.unwrap().path.as_str(), "environments/Socle.yml");
}

/// Les voisins déjà renumérotés reprennent leur `seq` : l'application, qui n'en a pas reçu la liste, tomberait sinon en
/// faux conflit sur ses documents ouverts.
#[test]
fn neighbours_already_renumbered_take_their_number_back() {
    for refused in ["b.yml", "d.yml"] {
        let bench = sample();
        for (name, seq) in [
            ("a", "1"),
            ("b", "2"),
            ("c", "3"),
            ("d", "4"),
            ("Un/x", "1"),
        ] {
            bench.write(&format!("{name}.yml"), numbered(name, seq));
        }
        set_readonly(&bench.path(refused), true);
        let collection = bench.open();
        let known = collection.read(&rel("c.yml")).unwrap();
        let before = contents(&bench);
        let after = rel("a.yml");
        for done in [
            collection.create(&rel(""), Some(&after), &new_item(NewKind::Request, "neuve")),
            collection.duplicate(&after),
            collection.relocate(&rel("Un/x.yml"), &rel(""), Some(&after)),
        ] {
            let error = done.unwrap_err().to_string();
            assert_eq!(error, format!("store.write path={refused}"));
        }
        assert_eq!(contents(&bench), before);
        written(collection.save(&rel("c.yml"), Some(known.hash), &json!({ "a": 1 })));
        set_readonly(&bench.path(refused), false);
    }
}

/// L'ancien fichier ne peut pas être retiré : le nouveau l'est, et les voisins renumérotés pour lui aussi.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_leave_its_folder_moves_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let bench = sample();
    bench.write("Un/r.yml", REQUEST);
    bench.write("Deux/a.yml", numbered("a", "1"));
    bench.write("Deux/b.yml", numbered("b", "2"));
    let collection = bench.open();
    let before = contents(&bench);
    let mode = |mode| fs::set_permissions(bench.path("Un"), fs::Permissions::from_mode(mode));
    mode(0o555).unwrap();
    let after = rel("Deux/a.yml");
    let done = collection.relocate(&rel("Un/r.yml"), &rel("Deux"), Some(&after));
    mode(0o755).unwrap();
    assert_eq!(done.unwrap_err().to_string(), "store.write path=Un/r.yml");
    assert_eq!(contents(&bench), before);
}

/// Rien n'a changé pour l'utilisateur : ses documents ouverts n'ont pas à être relus.
#[test]
fn a_gesture_undone_is_not_the_work_of_another() {
    let bench = sample();
    for (name, seq) in [("a", "1"), ("b", "2"), ("c", "3"), ("Un/x", "7")] {
        bench.write(&format!("{name}.yml"), numbered(name, seq));
    }
    bench.write("Un/folder.yml", folder("Un", 1000));
    for path in ["b.yml", "Un/folder.yml"] {
        set_readonly(&bench.path(path), true);
    }
    let collection = bench.open();
    let mut quiet = Quiet::new(&collection);
    let item = new_item(NewKind::Request, "neuve");
    collection
        .create(&rel(""), Some(&rel("a.yml")), &item)
        .unwrap_err();
    collection.rename(&rel("Un"), "Deux").unwrap_err();
    assert_eq!(quiet.files(), [""; 0]);
    set_readonly(&bench.path("b.yml"), false);
    set_readonly(&bench.path("Un/folder.yml"), false);
}

/// Ce qui ne revient pas n'est plus à nous : l'application l'apprend par la surveillance.
#[test]
fn what_cannot_be_undone_is_announced() {
    let bench = sample();
    bench.write("Un/x.yml", REQUEST);
    bench.write("a.yml", REQUEST);
    let collection = bench.open();
    let place = |path: &str| collection.root.path().join(path);
    let mut quiet = Quiet::new(&collection);
    let undo = |step| {
        let error = rel("Deux/folder.yml").refused(Code::StoreWrite);
        let error = collection.undo(&mut collection.lock(), step, error);
        error.to_string()
    };

    // Le nom quitté est repris par un autre.
    collection.rename(&rel("Un"), "Deux").unwrap();
    bench.write("Un/autre.yml", REQUEST);
    let error = undo(Step::Moved {
        from: rel("Un"),
        to: rel("Deux"),
        old: place("Un"),
        new: place("Deux"),
    });
    assert_eq!(error, "store.write path=Deux/folder.yml", "il est resté là");
    assert_eq!(quiet.files(), ["Deux/x.yml", "Un/autre.yml", "Un/x.yml"]);

    // Un autre programme écrit par-dessus ce que nous venons d'écrire, ou de créer.
    let hash = collection.read(&rel("a.yml")).unwrap().hash;
    written(collection.save_text(&rel("a.yml"), Some(hash), "a: 1\n"));
    written(collection.save_text(&rel("b.yml"), None, "b: 1\n"));
    for path in ["a.yml", "b.yml"] {
        bench.write(path, "autre: 1\n");
    }
    undo(Step::Rewrote {
        path: rel("a.yml"),
        file: place("a.yml"),
        before: REQUEST.to_owned(),
        after: "a: 1\n".to_owned(),
    });
    undo(Step::Created {
        path: rel("b.yml"),
        file: place("b.yml"),
        bytes: b"b: 1\n".to_vec(),
    });
    for path in ["a.yml", "b.yml"] {
        assert_eq!(bench.text(path), "autre: 1\n");
    }
    assert_eq!(quiet.files(), ["a.yml", "b.yml"]);
}

/// Lancé par le test suivant dans son propre processus, qui a son propre disque de 256 Kio.
#[cfg(target_os = "linux")]
#[test]
fn child_fills_its_disk() {
    use std::io::Write;
    let Some(dir) = child_dir("disque plein") else {
        return;
    };
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("opencollection.yml", "");
    write("iamapi.json", IDENTITY);
    write("Un/folder.yml", &folder("Un", 1000));
    write("environments/Base.yml", "variables: []\n");
    write("environments/Accord.yml", "extends: Base\n");
    let collection = Collection::open(&dir).unwrap();
    let mut filler = fs::File::create(dir.join("bourre")).unwrap();
    while filler.write_all(&[0; 4096]).is_ok() {}

    let refused = collection.rename(&rel("Un"), "Trois").unwrap_err();
    assert_eq!(refused.to_string(), "store.write path=Un/folder.yml");
    assert!(dir.join("Un/folder.yml").exists() && !dir.join("Trois").exists());

    // Place pour le nouvel environnement, pas pour ceux qui le citent.
    let size = filler.metadata().unwrap().len();
    filler.set_len(size - 4096).unwrap();
    let refused = collection.rename(&rel("environments/Base.yml"), "Socle");
    let refused = refused.unwrap_err().to_string();
    assert_eq!(refused, "store.write path=environments/Accord.yml");
    let names = fs::read_dir(dir.join("environments")).unwrap();
    let mut names: Vec<_> = names.map(|entry| entry.unwrap().file_name()).collect();
    names.sort();
    assert_eq!(names, ["Accord.yml", "Base.yml"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_undoes_the_gesture() {
    let dir = tempfile::tempdir().unwrap();
    let mount = "mount -t tmpfs -o size=256k disque \"$IAMAPI_TEST_DIR\"";
    let own_disk = |script: &str| {
        let mut command = Command::new("unshare");
        command.args(["-Urm", "sh", "-c", script]);
        command.env("IAMAPI_TEST_DIR", dir.path());
        command
    };
    if !own_disk(mount)
        .status()
        .is_ok_and(|status| status.success())
    {
        println!("SAUTÉ : ce système ne laisse pas monter un disque");
        return;
    }
    let test = "store::tests::undo::child_fills_its_disk";
    let status = own_disk(&format!("{mount} && exec \"$0\" \"$@\""))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("IAMAPI_TEST_ROLE", "disque plein")
        .status();
    assert!(status.unwrap().success());
}
