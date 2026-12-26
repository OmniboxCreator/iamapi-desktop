use super::*;
use crate::files::{RESPONSE_TIME, within};
use std::sync::mpsc;
use std::time::Instant;

#[test]
fn any_folder_with_the_main_file_opens_and_nothing_is_written() {
    let bench = Bench::with(&[
        ("depot/README.md", "dépôt"),
        ("depot/api/tests/opencollection.yml", ""),
        ("depot/api/tests/a.yml", REQUEST),
    ]);
    let before = bench.files();

    let collection = Collection::open(&bench.path("depot/api/tests")).unwrap();
    collection.tree().unwrap();
    collection.read(&rel("a.yml")).unwrap();
    assert_eq!(collection.id().unwrap(), None);

    assert_eq!(bench.files(), before);
}

#[test]
fn a_folder_without_the_main_file_is_not_a_collection() {
    let bench = Bench::with(&[("a.yml", REQUEST)]);
    for path in ["", "absent", "a.yml"] {
        assert_eq!(
            code(Collection::open(&bench.path(path))),
            Code::StoreNotCollection,
            "{path}"
        );
    }
}

#[test]
fn a_folder_deleted_after_opening_has_no_tree() {
    let bench = Bench::request();
    let collection = bench.open();
    fs::remove_dir_all(bench.dir.path()).unwrap();
    assert_eq!(code(collection.tree()), Code::StoreNotCollection);
    assert_eq!(code(collection.read(&rel("a.yml"))), Code::StoreMissing);
}

#[test]
fn an_unreadable_main_file_is_another_error() {
    let bench = Bench::with(&[("opencollection.yml/a", "")]);
    assert_eq!(code(Collection::open(bench.dir.path())), Code::StoreKind);
}

/// Ouvrir un tube attendrait un écrivain qui ne vient pas.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_without_waiting() {
    let bench = Bench::new();
    let made = Command::new("mkfifo")
        .arg(bench.path("tube.yml"))
        .status()
        .unwrap();
    assert!(made.success());
    let collection = bench.open();
    assert_eq!(code(collection.read(&rel("tube.yml"))), Code::StoreKind);
    assert_eq!(
        code(collection.read_text(&rel("tube.yml"))),
        Code::StoreKind
    );
    let tree = collection.tree().unwrap();
    assert_eq!(tree.items[0].error.as_ref().unwrap().code, Code::StoreKind);
}

#[cfg(unix)]
#[test]
fn a_forbidden_main_file_is_unreadable_not_absent() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    let path = bench.path("opencollection.yml");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(code(Collection::open(bench.dir.path())), Code::StoreRead);
}

/// Sans quoi un `opencollection.yml` abîmé ne pourrait plus être réparé dans l'application.
#[test]
fn a_malformed_main_file_does_not_prevent_opening() {
    let bench = Bench::with(&[
        ("opencollection.yml", "info:\n  name: \"A\n"),
        ("a.yml", REQUEST),
    ]);
    let (collection, path) = (bench.open(), rel("opencollection.yml"));

    let tree = collection.tree().unwrap();
    let error = tree.error.unwrap();
    assert_eq!((error.code, tree.items.len()), (Code::YamlSyntax, 1));
    assert!(error.params.contains_key("line") && error.params.contains_key("column"));
    assert!(
        tree.name.starts_with("essai-"),
        "nom du dossier : {}",
        tree.name
    );

    let (text, hash) = collection.read_text(&path).unwrap();
    written(collection.save_text(&path, Some(hash), &text.replace("\"A", "A")));
    let tree = collection.tree().unwrap();
    assert_eq!((tree.name.as_str(), tree.error.is_none()), ("A", true));
}

/// [`Collection::open`] et [`holds`] n'atteignent un dossier que par [`reach`]. Aucun système de fichiers
/// de test ne sait se taire : la lecture bloquée est la nôtre.
#[test]
fn a_silent_folder_is_given_up() {
    assert!(RESPONSE_TIME < Duration::from_secs(2));
    let bench = Bench::new();
    let (release, blocked) = mpsc::channel::<()>();
    let given_up = reach(bench.dir.path(), move |_| {
        // Bien plus que le délai, mais pas pour toujours : sans délai, le test échoue au lieu de se bloquer.
        let _ = blocked.recv_timeout(Duration::from_secs(20));
        Ok(())
    });
    drop(release);
    assert_eq!(given_up.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(
        not_opened(io::ErrorKind::TimedOut.into()).code,
        Code::StoreUnreachable
    );
    assert_eq!(within(Duration::from_secs(60), || 3), Some(3));
}

/// À la main : `IAMAPI_TEST_UNREACHABLE` désigne un partage dont le serveur ne répond pas.
#[test]
#[ignore = "demande un partage injoignable"]
fn an_unreachable_share_answers_in_less_than_two_seconds() {
    let share = PathBuf::from(std::env::var_os("IAMAPI_TEST_UNREACHABLE").unwrap());
    let start = Instant::now();
    assert_eq!(code(Collection::open(&share)), Code::StoreUnreachable);
    let opened = start.elapsed();
    let error = holds(&share, uuid::Uuid::nil()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    println!("open : {opened:?}, holds : {:?}", start.elapsed() - opened);
    assert!(opened < Duration::from_secs(2));
}
