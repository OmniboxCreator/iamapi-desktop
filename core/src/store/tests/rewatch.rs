//! La surveillance reste attachée au bon dossier, quoi qu'il arrive à celui qu'elle regardait.

use super::create::numbered;
use super::watch::Watched;
use super::*;

/// Les veilles d'un dossier déplacé meurent, celles de ses sous-dossiers aussi, même si le nom est aussitôt repris.
#[test]
fn a_folder_replaced_at_once_is_still_watched_all_the_way_down() {
    for is_same in [false, true] {
        let bench = Bench::new();
        bench.write("api/a.yml", REQUEST);
        bench.write("api/sous/r.yml", REQUEST);
        let watched = Watched::new(bench);
        let bench = &watched.bench;
        fs::rename(bench.path("api"), bench.path("autre")).unwrap();
        if is_same {
            fs::rename(bench.path("autre"), bench.path("api")).unwrap();
        } else {
            bench.write("api/a.yml", REQUEST);
            bench.write("api/sous/r.yml", REQUEST);
        }
        watched.settle();
        // Sans témoin, qui ferait tout relire.
        bench.write("api/sous/r.yml", numbered("r", "3000"));
        let files = watched.files_until("api/sous/r.yml");
        assert_eq!(files, ["api/sous/r.yml"], "{is_same}");
    }
}

/// `mv depot ancien && git clone … depot` : le dossier de la collection n'est plus celui qu'on surveille.
#[test]
fn a_root_replaced_by_another_folder_is_watched_in_its_turn() {
    // Sous Windows, notre veille interdit de renommer ce qui la contient, pas elle.
    let replaced = if cfg!(windows) { "depot/api" } else { "depot" };
    let bench = Bench::with(&[]);
    let write = || {
        bench.write("depot/api/opencollection.yml", "");
        bench.write("depot/api/sous/r.yml", REQUEST);
    };
    write();
    let collection = Collection::open(&bench.path("depot/api")).unwrap();
    let (watched, bench) = (Watched::over(Bench::with(&[]), collection), &bench);
    // Le second regard du départ verrait sinon ce qui suit.
    watched.settle();
    fs::rename(bench.path(replaced), bench.path("ancien")).unwrap();
    write();
    bench.write("depot/api/neuf.yml", REQUEST);
    watched.files_until("neuf.yml");
    watched.settle();
    bench.write("depot/api/sous/r.yml", numbered("r", "3000"));
    assert_eq!(watched.files_until("sous/r.yml"), ["sous/r.yml"]);
}

/// Le dossier qui a pris la place n'a jamais eu cette identité. S'il la reçoit ensuite, elle est nouvelle pour lui : c'est au
/// coffre de dire si c'est une copie.
#[test]
fn an_identity_found_in_another_folder_is_a_new_one() {
    let id = uuid::Uuid::from_u128(7);
    let identity = format!(r#"{{"id":"{id}"}}"#);
    let bench = Bench::with(&[
        ("api/opencollection.yml", ""),
        ("api/iamapi.json", &identity),
    ]);
    let collection = Collection::open(&bench.path("api")).unwrap();
    let watched = Watched::over(Bench::with(&[]), collection);
    watched.settle();
    fs::rename(bench.path("api"), bench.path("ancien")).unwrap();
    bench.write("api/opencollection.yml", "");
    bench.write("api/a.yml", REQUEST);
    watched.files_until("a.yml");
    watched.settle();

    bench.write("api/iamapi.json", &identity);

    let told = std::iter::from_fn(|| watched.changes.recv_timeout(watch::LONG).ok());
    let mut told = told.filter_map(|change| match change {
        Change::Identity { new_id } => Some(new_id),
        _ => None,
    });
    assert_eq!(told.next(), Some(Some(id)));
}

/// Un lien a pris la place du dossier, ou de celui qui le contient : tout appel le refuse, la surveillance le dit, et
/// personne ne le suit.
#[test]
fn a_root_replaced_by_a_link_stops_everything() {
    let replaced: &[&str] = if cfg!(windows) {
        &["depot/api"]
    } else {
        &["depot/api", "depot"]
    };
    for replaced in replaced {
        let (bench, outside) = (Bench::with(&[]), Bench::with(&[]));
        bench.write("depot/api/opencollection.yml", "");
        outside.write("opencollection.yml", "");
        outside.write("api/opencollection.yml", "");
        let collection = Collection::open(&bench.path("depot/api")).unwrap();
        let watched = Watched::over(Bench::with(&[]), collection);
        watched.settle();
        fs::rename(bench.path(replaced), bench.path("ancien")).unwrap();
        links::link_dir(outside.dir.path(), &bench.path(replaced));
        let stopped = std::iter::from_fn(|| watched.changes.recv_timeout(watch::LONG).ok()).last();
        assert!(
            matches!(&stopped, Some(Change::Stopped(error)) if error.code == Code::StoreOutside),
            "{replaced} : {stopped:?}"
        );
    }
}

/// « L'abandonner arrête tout » : l'application a pu fermer la collection entre deux annonces d'une même liste.
#[test]
fn nothing_is_announced_once_the_watcher_is_dropped() {
    let bench = Bench::request();
    let collection = bench.open();
    let watcher = Arc::new(Mutex::new(None::<Watcher>));
    let (sender, changes) = std::sync::mpsc::channel();
    let inside = Arc::clone(&watcher);
    *watcher.lock().unwrap() = Some(
        collection
            .watch(move |change| {
                drop(inside.lock().unwrap().take());
                sender.send(format!("{change:?}")).unwrap_or_default();
            })
            .unwrap(),
    );
    // Deux annonces : l'arbre, puis le fichier.
    bench.write("a.yml", "a: 1\n");
    let changes: Vec<_> = std::iter::from_fn(|| changes.recv_timeout(watch::LONG).ok()).collect();
    assert_eq!(changes, ["Tree"]);
}

/// Des liens à longs détours, livrés avec la collection, rendent chaque relevé lent.
#[cfg(unix)]
fn slow_to_look_at() -> Bench {
    let bench = Bench::request();
    fs::create_dir(bench.path("d")).unwrap();
    let detour = "../d/".repeat(240);
    for (folder, link) in (0..2_000).map(|n| (n / 100, n % 100)) {
        fs::create_dir_all(bench.path(&format!("f{folder}"))).unwrap();
        let link = bench.path(&format!("f{folder}/l{link}.yml"));
        std::os::unix::fs::symlink(format!("{detour}../a.yml"), link).unwrap();
    }
    bench
}

/// Enregistrer n'attend pas la fin d'un relevé.
#[cfg(unix)]
#[test]
fn a_slow_look_at_the_folder_does_not_hold_the_writes() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
    let bench = slow_to_look_at();
    let (collection, path) = (bench.open(), rel("a.yml"));
    let signals = std::sync::mpsc::channel().0;
    let mut eye = crate::store::watch::Eye::new(&collection, signals).unwrap();
    // Rang du relevé commencé en dernier, et du dernier fini.
    let (begun, ended) = (AtomicU32::new(0), AtomicU32::new(0));
    let (is_seen, end) = (
        AtomicBool::new(false),
        std::time::Instant::now() + watch::LONG,
    );
    let mut hash = collection.read(&path).unwrap().hash;
    let mut save = |n: u32| {
        let saved = collection.save(&path, Some(hash), &json!({ "a": n }));
        hash = written(saved).hash;
    };
    std::thread::scope(|scope| {
        let looks = scope.spawn(|| {
            let mut looks = 1..;
            while !is_seen.load(SeqCst) && std::time::Instant::now() < end {
                let look = looks.next().unwrap();
                begun.store(look, SeqCst);
                eye.changes(&Default::default()).unwrap();
                ended.store(look, SeqCst);
            }
        });
        let mut n = 0;
        while !is_seen.load(SeqCst) && !looks.is_finished() {
            let look = begun.load(SeqCst);
            // Un verrou tenu jusqu'au bout laisserait passer l'un avant le relevé, l'autre après, mais il serait alors fini.
            for _ in 0..2 {
                save(n);
                n += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            let is_running = look > 0 && begun.load(SeqCst) == look && ended.load(SeqCst) != look;
            is_seen.store(is_running, SeqCst);
        }
    });
    let is_seen = is_seen.into_inner();
    assert!(is_seen, "aucun enregistrement n'a fini pendant un relevé");
}

/// Une exécution qui écrit une variable après chaque requête, par exemple : ses écritures tombent dans chaque relevé, et ce
/// qu'un autre programme a changé doit être annoncé quand même.
#[test]
fn endless_writes_do_not_put_off_an_announcement() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let bench = Bench::request();
    (0..300).for_each(|n| bench.write(&format!("d{}/r{n}.yml", n % 10), REQUEST));
    let (collection, path) = (bench.open(), rel("a.yml"));
    let signals = std::sync::mpsc::channel().0;
    let mut eye = crate::store::watch::Eye::new(&collection, signals).unwrap();
    let is_over = AtomicBool::new(false);
    let end = std::time::Instant::now() + watch::LONG;
    let (missed, late) = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut hash = collection.read(&path).unwrap().hash;
            for n in (0..).take_while(|_| !is_over.load(SeqCst)) {
                let saved = collection.save(&path, Some(hash), &json!({ "a": n }));
                hash = written(saved).hash;
                // Sinon le verrou passerait d'un enregistrement au suivant.
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let mut look = || eye.changes(&Default::default()).unwrap().is_none();
        let (mut missed, mut late) = (0, 0);
        while missed < 10 && std::time::Instant::now() < end {
            if look() {
                missed += 1;
                late += usize::from(look());
            }
        }
        is_over.store(true, SeqCst);
        (missed, late)
    });
    assert!(missed > 0, "aucun relevé manqué : ce test ne prouve rien");
    assert_eq!(late, 0, "un second relevé manqué de suite");
}

/// Lancé par le test suivant dans son propre processus, qui sera suspendu. Écrit chaque fichier annoncé dans un journal.
#[cfg(target_os = "linux")]
#[test]
fn child_writes_down_what_is_announced() {
    use std::io::Write;
    let Some(dir) = child_dir("journal") else {
        return;
    };
    let collection = Collection::open(&dir.join("collection")).unwrap();
    let mut log = fs::File::create(dir.join("journal")).unwrap();
    let (sender, changes) = std::sync::mpsc::channel();
    let _watcher = collection
        .watch(move |change| sender.send(change).unwrap_or_default())
        .unwrap();
    writeln!(log, "prêt").unwrap();
    while let Ok(change) = changes.recv_timeout(watch::LONG) {
        if let Change::Files(files) = change {
            files
                .iter()
                .for_each(|file| writeln!(log, "{file}").unwrap());
        }
    }
}

/// Des événements sont perdus quand la file du système déborde. Aucun dossier ne doit rester muet ensuite.
#[cfg(target_os = "linux")]
#[test]
fn events_lost_by_the_system_leave_no_folder_unwatched() {
    const FOLDERS: usize = 20;
    let bench = Bench::with(&[("collection/opencollection.yml", "")]);
    let path = |n: usize| format!("d{n}/sous/r.yml");
    let write = |n: usize, text: &str| bench.write(&format!("collection/{}", path(n)), text);
    (0..FOLDERS).for_each(|n| write(n, REQUEST));
    let test = "store::tests::rewatch::child_writes_down_what_is_announced";
    let mut child = child(test, "journal", bench.dir.path()).spawn().unwrap();
    let until = |is_done: &dyn Fn(&str) -> bool| {
        let end = std::time::Instant::now() + watch::LONG;
        while !is_done(&fs::read_to_string(bench.path("journal")).unwrap_or_default()) {
            assert!(std::time::Instant::now() < end, "aucune annonce");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    until(&|log| log.contains("prêt"));
    let signal = |name: &str| {
        let sent = Command::new("kill")
            .args([name, &child.id().to_string()])
            .status();
        assert!(sent.unwrap().success());
    };
    signal("-STOP");
    let size = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events").unwrap();
    // En alternance : le système réunit deux événements identiques qui se suivent.
    for n in 0..size.trim().parse::<usize>().unwrap() {
        fs::write(bench.path(&format!("collection/x{}", n % 2)), "").unwrap();
    }
    for n in 0..FOLDERS {
        fs::remove_dir_all(bench.path(&format!("collection/d{n}"))).unwrap();
        write(n, "a: 1\n");
    }
    signal("-CONT");
    until(&|log| (0..FOLDERS).all(|n| log.contains(&path(n))));
    // Les annonces de ce qui précède peuvent encore suivre : seul un contenu lu après elles prouve la surveillance.
    std::thread::sleep(Duration::from_secs(1));
    let seen = fs::read_to_string(bench.path("journal")).unwrap().len();
    (0..FOLDERS).for_each(|n| write(n, "a: 23\n"));
    until(&|log| (0..FOLDERS).all(|n| log[seen..].contains(&path(n))));
    child.kill().unwrap();
    child.wait().unwrap();
}
