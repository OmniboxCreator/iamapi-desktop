//! Critère (c) de la phase 1 : couper le processus pendant une écriture ne perd aucun fichier.

use super::*;
use std::process::Stdio;

const KILLS: u64 = 40;

/// Contenu numéro `n`. Sa longueur varie : un mélange de deux versions se verrait.
fn version(n: u64, size: usize) -> String {
    let lines = size * (1 + n as usize % 5);
    format!(
        "n: {n}\ncorps: |\n{}",
        format!("  ligne {n}\n").repeat(lines)
    )
}

/// Numéro du contenu sur le disque, qui doit être entier.
fn current(bench: &Bench, size: usize) -> u64 {
    let text = bench.text("a.yml");
    let first = text.lines().next().unwrap_or_default();
    let n = first.strip_prefix("n: ").and_then(|n| n.parse().ok());
    let n = n.unwrap_or_else(|| panic!("fichier abîmé, {} octets : {first:.40}", text.len()));
    assert!(
        text == version(n, size),
        "contenu {n} incomplet : {} octets",
        text.len()
    );
    n
}

/// Lancé par les tests suivants, puis tué. Enregistre des objets.
#[test]
fn child_saves_values_until_it_is_killed() {
    let Some(dir) = child_dir("objets") else {
        return;
    };
    let (collection, path) = (Collection::open(&dir).unwrap(), rel("a.yml"));
    let mut state = collection.read(&path).unwrap();
    loop {
        let n = state.value["n"].as_u64().unwrap() + 1;
        let wanted = yaml::parse(&version(n, 5)).unwrap();
        state = written(collection.save(&path, Some(state.hash), &wanted));
    }
}

/// Même chose avec du texte brut, bien plus gros : le temps passe surtout à écrire.
#[test]
fn child_saves_texts_until_it_is_killed() {
    let Some(dir) = child_dir("textes") else {
        return;
    };
    let (collection, path) = (Collection::open(&dir).unwrap(), rel("a.yml"));
    let (text, mut hash) = collection.read_text(&path).unwrap();
    let mut n: u64 = text[3..].lines().next().unwrap().parse().unwrap();
    loop {
        n += 1;
        hash = written(collection.save_text(&path, Some(hash), &version(n, 5_000))).1;
    }
}

/// Temporaires présents : une écriture est en cours, ou a été coupée.
fn temporaries(bench: &Bench) -> Vec<PathBuf> {
    let entries = fs::read_dir(bench.dir.path()).unwrap();
    let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
    paths
        .filter(|path| path.extension().is_some_and(|end| end == "tmp"))
        .collect()
}

/// Tue l'enfant à des instants variés : une fois sur deux au hasard, sinon dès qu'une écriture commence.
/// Rend le nombre de coupures tombées au milieu d'une écriture.
fn kill_repeatedly(test: &str, role: &str, size: usize) -> usize {
    let bench = Bench::new();
    bench.write("a.yml", version(0, size));
    let mut interrupted = 0;
    for kill in 0..KILLS {
        let before = current(&bench, size);
        let mut child = child(test, role, bench.dir.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        while current(&bench, size) == before || (kill % 2 == 0 && temporaries(&bench).is_empty()) {
            assert!(
                child.try_wait().unwrap().is_none(),
                "l'enfant s'est arrêté seul"
            );
        }
        if kill % 2 == 1 {
            std::thread::sleep(Duration::from_micros(kill * 7_919 % 30_000));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        current(&bench, size);
        // Un temporaire resté là prouve que la coupure est tombée au milieu d'une écriture.
        let left = temporaries(&bench);
        interrupted += left.len();
        left.iter().for_each(|path| fs::remove_file(path).unwrap());
    }
    assert!(bench.open().read(&rel("a.yml")).is_ok());
    let saves = current(&bench, size);
    println!(
        "{role} : {KILLS} coupures, dont {interrupted} en pleine écriture, sur {saves} enregistrements"
    );
    interrupted
}

#[test]
fn a_killed_process_leaves_the_old_or_the_new_content() {
    kill_repeatedly(
        "store::tests::kill::child_saves_values_until_it_is_killed",
        "objets",
        5,
    );
    let test = "store::tests::kill::child_saves_texts_until_it_is_killed";
    let interrupted = kill_repeatedly(test, "textes", 5_000);
    assert!(
        interrupted > 0,
        "aucune coupure en pleine écriture : ce test ne prouve rien"
    );
}

const MARKS: usize = 6;

/// Lancé par le test suivant, puis tué. Déplace, renomme et duplique sans fin.
#[test]
fn child_plays_gestures_until_it_is_killed() {
    let Some(dir) = child_dir("gestes") else {
        return;
    };
    let collection = Collection::open(&dir).unwrap();
    let folders = [rel("a"), rel("b")];
    for n in 0.. {
        let [from, to] = [&folders[n % 2], &folders[(n + 1) % 2]];
        let tree = collection.tree().unwrap();
        let Kind::Folder(items) = &tree::find(&tree.items, from.as_str()).kind else {
            panic!("{from}");
        };
        for item in items {
            let moved = collection.relocate(&item.path, to, None).unwrap().path;
            collection.rename(&moved, &format!("n{n}")).unwrap();
        }
        let copy = collection.duplicate(to).unwrap().path;
        let bin = |place: &Path| fs::remove_dir_all(place);
        collection.trash_with(&copy, bin).unwrap();
    }
}

/// Fichiers qui portent chaque marque. Tous doivent être entiers.
fn marked(bench: &Bench) -> Vec<Vec<PathBuf>> {
    let mut marked = vec![Vec::new(); MARKS];
    for (path, text, _) in bench.files() {
        let text = String::from_utf8(text).unwrap();
        let mark = text
            .lines()
            .last()
            .and_then(|line| line.strip_prefix("  url: marque-"));
        match mark {
            Some(mark) => marked[mark.parse::<usize>().unwrap()].push(path),
            None => {
                let name = path.file_name().unwrap().to_str().unwrap();
                // Un temporaire coupé peut être vide : il est caché, et n'est jamais relu.
                let is_known = [SETTINGS, MANIFEST, "iamapi.json"].contains(&name);
                assert!(
                    is_known || name.starts_with(".iamapi-"),
                    "{path:?} : {text}"
                );
            }
        }
    }
    marked
}

/// Fichiers et dossiers temporaires laissés par une coupure au milieu d'un geste.
fn hidden(bench: &Bench) -> Vec<PathBuf> {
    let folders = ["", "a", "b"].map(|name| fs::read_dir(bench.path(name)).unwrap());
    let paths = folders
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()));
    let is_hidden = |path: &PathBuf| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(".iamapi-"))
    };
    paths.filter(is_hidden).collect()
}

/// Des requêtes à déplacer entre `a` et `b`, chacune avec sa marque.
fn marks() -> Bench {
    let bench = Bench::new();
    fs::create_dir(bench.path("b")).unwrap();
    for mark in 0..MARKS {
        let info = format!("info:\n  name: r{mark}\n  type: http");
        let text = format!("{info}\nhttp:\n  url: marque-{mark}\n");
        bench.write(&format!("a/r{mark}.yml"), text);
    }
    bench
}

/// « Au pire il en reste deux » : tué à tout instant, un geste ne perd aucun fichier et n'en laisse aucun à moitié.
#[test]
fn a_killed_gesture_never_loses_a_file() {
    let bench = marks();
    let (mut twice, mut interrupted) = (0, 0);
    for kill in 0..KILLS {
        let test = "store::tests::kill::child_plays_gestures_until_it_is_killed";
        let mut child = child(test, "gestes", bench.dir.path());
        let mut child = child.stdout(Stdio::null()).spawn().unwrap();
        // Dès qu'une écriture commence, puis tout de suite ou un peu plus tard.
        while hidden(&bench).is_empty() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "l'enfant s'est arrêté seul"
            );
        }
        if kill % 2 == 1 {
            std::thread::sleep(Duration::from_micros(kill * 7_919 % 40_000));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let left = hidden(&bench);
        interrupted += left.len();
        for path in left {
            fs::remove_dir_all(&path)
                .or_else(|_| fs::remove_file(&path))
                .unwrap();
        }
        // Une copie finie, mais pas encore jetée.
        for name in ["a (2)", "b (2)"] {
            let _ = fs::remove_dir_all(bench.path(name));
        }
        for files in marked(&bench) {
            assert!((1..=2).contains(&files.len()), "{files:?}");
            twice += files.len() - 1;
            files[1..]
                .iter()
                .for_each(|file| fs::remove_file(file).unwrap());
        }
    }
    println!(
        "gestes : {KILLS} coupures, dont {interrupted} en pleine écriture et {twice} fichiers en double"
    );
    assert!(
        interrupted > 0,
        "aucune coupure au milieu d'un geste : ce test ne prouve rien"
    );
}
