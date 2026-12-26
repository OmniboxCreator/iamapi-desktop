//! Un import que l'arrêt de l'application a coupé : entier au démarrage suivant, secrets compris, ou défait (docs/06, section 3).

use super::bench::*;
use super::imports::{check_secrecy, in_folder, new_collection, path, shop};
use crate::api::*;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Ce que l'arrêt laisse entre deux étapes, rejoué une par une : fichiers écrits ou non, secrets encore à part.
#[test]
fn an_import_cut_at_any_step_is_whole_or_gone_at_the_next_start() {
    for is_written in [false, true] {
        let bench = Bench::new();
        let collection = bench.open_fixture("minimale");
        let plan = bench.pick(&shop(), Some(&collection), "");
        bench.apply(&plan).unwrap().unwrap();
        let landing = json!({ "id": "essai", "root": bench.path("minimale"), "top": "Achats", "has_secrets": true });
        bench.cut_before_the_end(&collection, landing);
        if !is_written {
            remove(&bench.path("minimale/Achats"));
        }

        let bench = bench.restarted();
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        bench.until(|| bench.shell.landings.lock().unwrap().is_empty() && bench.is_settled());
        let expected = if is_written {
            in_folder("Achats")
        } else {
            Vec::new()
        };
        assert_eq!(bench.values(&collection), expected);
        assert!(bench.waits_for_nothing());
    }
}

impl Bench {
    /// Comme si l'arrêt était tombé avant la note de fin de cet import : ses secrets sont encore à part.
    fn cut_before_the_end(&self, collection: &Collection, landing: Value) {
        self.until(|| self.is_settled());
        let space = self.shell.space(&collection.id).unwrap();
        self.until(|| space.lock().owner.is_some());
        let owner = space.lock().owner.clone().unwrap();
        let own = self.shell.own_owner().unwrap();
        let apart =
            |scope: &str, name: &str| Some((format!("import/essai/{scope}"), name.to_owned()));
        let moved =
            |vault: &mut iamapi_core::vault::Vault| vault.transfer(&owner, Some(&own), apart);
        self.shell.vault(moved).unwrap();
        self.shell
            .db
            .set_note("imports", &json!([landing]))
            .unwrap();
    }

    fn finishes_its_imports(&self) {
        self.until(|| self.shell.landings.lock().unwrap().is_empty() && self.is_settled());
        assert!(self.waits_for_nothing());
    }
}

/// Un import n'attend personne pour écrire ses milliers de fichiers, et ne retient donc personne : seul le nom de son dossier demande
/// que rien d'autre ne cherche un chemin. Noté juste avant ce nom, le numéro du dossier est bien celui qu'il garde ensuite.
#[test]
fn everything_is_written_and_its_number_noted_before_the_collection_waits() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    let space = bench.shell.space(&collection.id).unwrap();
    let top = bench.path("minimale/Achats");
    let noted = || {
        let landing = bench.shell.landings.lock().unwrap().first().cloned()?;
        let landing = serde_json::to_value(landing).unwrap();
        landing["mark"].as_str().map(str::to_owned)
    };
    // Ce que tient une requête qui s'ouvre ou s'enregistre.
    let still = crate::collections::still(&space.moving);
    std::thread::scope(|scope| {
        let import = scope.spawn(|| bench.apply(&plan).unwrap().unwrap());
        bench.until(|| noted().is_some());
        let noted = noted();
        assert!(!top.exists());
        let hidden = files(&bench.path("minimale")).into_iter();
        let hidden = hidden.filter(|file| file.to_string_lossy().contains(".iamapi-"));
        // Son témoin, et tout sauf le `folder.yml` dont le rang dépend des voisins.
        assert_eq!(hidden.count(), 7);
        drop(still);
        import.join().unwrap();
        assert_eq!(crate::data::identity(&top), noted);
    });
}

/// Coupé juste après avoir pris son nom, puis renommé avant le démarrage suivant : ses secrets retrouvent ses fichiers.
#[test]
fn an_import_renamed_before_the_next_start_keeps_its_secrets() {
    let mark = |place: &Path| crate::data::identity(place);
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let plan = bench.pick(&shop(), Some(&collection), "Verbes");
    bench.apply(&plan).unwrap().unwrap();
    let (from, to) = (
        bench.path("boutique/Verbes/Achats"),
        bench.path("boutique/Verbes/Ventes"),
    );
    let landing = json!({ "id": "essai", "root": bench.path("boutique"), "top": "Verbes/Achats", "has_secrets": true, "mark": mark(&from) });
    bench.cut_before_the_end(&collection, landing);
    let bench = bench.restarted_after(|| rename(&from, &to));
    bench.finishes_its_imports();
    assert_eq!(bench.values(&collection), in_folder("Verbes/Ventes"));

    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    let result = bench.apply(&plan).unwrap().unwrap();
    let (from, to) = (bench.path("ici/Achats"), bench.path("ici/Ventes"));
    let landing = json!({ "id": "essai", "root": from, "top": null, "has_secrets": true, "mark": mark(&from) });
    bench.cut_before_the_end(&bench.collection(&result.collection), landing);
    let bench = bench.restarted_after(|| rename(&from, &to));
    bench.finishes_its_imports();
    let spaces = bench.shell.spaces.lock().unwrap().clone();
    let space = spaces.iter().find(|one| one.root.as_deref() == Some(&*to));
    let here = bench.collection(space.unwrap().id.as_ref().unwrap());
    assert_eq!(bench.values(&here), new_collection());
}

/// Coupée entre son nom et la fin, une collection neuve laisse à côté d'elle un dossier caché, où aucune collection n'est ouverte.
#[test]
fn nothing_is_left_beside_a_new_collection() {
    for is_there in [true, false] {
        let bench = Bench::new();
        let plan = bench.pick(&shop(), None, "");
        let result = bench.apply(&plan).unwrap().unwrap();
        let root = bench.path("ici/Achats");
        let landing = json!({ "id": "essai", "root": root, "top": null, "has_secrets": true });
        bench.cut_before_the_end(&bench.collection(&result.collection), landing);
        let left = bench.path("ici/.iamapi-a1B2c3.tmp");
        fs::create_dir(&left).unwrap();
        fs::write(left.join("tenu"), "").unwrap();
        let bench = bench.restarted_after(|| {
            if !is_there {
                remove(&root);
            }
        });
        bench.finishes_its_imports();
        assert!(!left.exists(), "en place : {is_there}");
        assert_eq!(root.exists(), is_there);
    }
}

/// Tuée pendant l'annulation : ce qui est déjà à la corbeille emporte ses secrets, ce qui n'y est pas encore garde les siens.
#[test]
fn an_undo_cut_halfway_leaves_each_item_whole_or_gone() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    bench.until(|| bench.is_settled());
    let doc = bench.doc(&collection, "Achats/État.yml");
    let space = bench.shell.space(&collection.id).unwrap();
    {
        let mut inside = space.lock();
        let both = [
            (DocKind::Request, "Achats/État.yml"),
            (DocKind::Folder, "Achats/Stock"),
        ];
        inside.choices.thrown = both.map(|(kind, path)| (kind, path.to_owned())).into();
        inside.choices.in_gesture = true;
        bench.shell.keep_collection(&space, &inside);
    }
    fs::remove_file(bench.path("minimale/Achats/État.yml")).unwrap();
    drop(space);

    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    let mut left = in_folder("Achats");
    left.retain(|(scope, _)| !scope.ends_with("État.yml"));
    assert_eq!(bench.values(&collection), left);
    assert_eq!(
        bench.shell.doc_read(doc.id).unwrap_err().code,
        "ui.doc_gone"
    );
}

const ROLE: &str = "IAMAPI_TEST_IMPORTER";

/// Rôle de l'enfant : importe sans fin, dans une collection qui existe puis dans une neuve, jusqu'à ce qu'on le tue.
#[test]
fn importer() {
    let Some(dir) = std::env::var_os(ROLE).map(PathBuf::from) else {
        return;
    };
    let bench = Bench::on(Home::at(dir), Ring::shared());
    let collection = bench.open_fixture("minimale");
    println!("prêt");
    for turn in 0..u32::MAX {
        let to = (turn % 2 == 0).then_some(&collection);
        let plan = bench.pick(&shop(), to, "");
        let plan = bench.shell.import_place(
            plan.id,
            to.map(|one| one.id.clone()),
            path(""),
            format!("Import {turn}"),
        );
        bench.apply(&plan.unwrap()).unwrap();
        println!("import {turn}");
    }
}

/// Lance l'enfant, attend tant d'imports et de millisecondes, et le tue.
fn killed_after(home: &Home, turns: usize, delay: u64) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::landed::importer", "--nocapture"])
        .env(ROLE, &home.0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let is_told = |line: &String| line.contains("prêt") || line.contains("import ");
    let mut lines = lines.map_while(Result::ok).filter(is_told);
    lines.nth(turns).unwrap();
    std::thread::sleep(Duration::from_millis(delay));
    child.kill().unwrap();
    child.wait().unwrap();
}

/// Tuée pour de bon, à un moment quelconque : chaque import est entier, secrets compris, ou n'a rien laissé, nulle part.
#[test]
fn an_import_killed_at_any_moment_is_whole_or_gone() {
    let mut cut = 0;
    for (turns, delay) in (0..12).map(|n| (n % 4, 5 * n as u64)) {
        let home = Home::new();
        killed_after(&home, turns, delay);
        cut += usize::from(is_cut(&home));
        let bench = Bench::on(home, Ring::shared());
        bench.until(|| bench.shell.landings.lock().unwrap().is_empty() && bench.is_settled());
        let spaces = bench.shell.spaces.lock().unwrap().clone();
        for space in &spaces {
            bench.until(|| space.lock().state != CollectionState::Loading);
        }
        let open: Vec<_> = spaces
            .iter()
            .map(|space| space.describe(&space.lock()))
            .collect();
        let at = |root: &Path| open.iter().find(|one| Path::new(&one.root) == root);
        let existing = at(&bench.path("minimale")).unwrap();
        let tops = bench.tree(existing).into_iter();
        let tops = tops.filter(|path| path.starts_with("Import") && !path.contains('/'));
        let mut wanted: Vec<_> = tops.flat_map(|name| in_folder(&name)).collect();
        wanted.sort();
        assert_eq!(
            all_values(&bench, existing),
            wanted,
            "{turns} imports, {delay} ms"
        );
        for new in fs::read_dir(bench.path("ici")).into_iter().flatten() {
            let root = new.unwrap().path();
            let one = at(&root).unwrap_or_else(|| panic!("{} n'est pas ouverte", root.display()));
            assert_eq!(
                bench.values(one),
                new_collection(),
                "{turns} imports, {delay} ms"
            );
        }
        assert!(bench.waits_for_nothing());
        let is_left = |file: &PathBuf| file.to_string_lossy().contains(".iamapi-");
        bench.until(|| !files(&bench.dir.0).iter().any(is_left));
        check_secrecy(&bench, &());
    }
    println!("tuée {cut} fois sur 12 au milieu d'un import");
}

/// Un import était-il commencé, et pas fini, quand l'application est morte ?
fn is_cut(home: &Home) -> bool {
    let base = rusqlite::Connection::open(home.0.join("données/iamapi.sqlite")).unwrap();
    let query = "SELECT count(*) FROM note WHERE name IN ('imports', 'trajets') AND value != '[]'";
    base.query_row(query, [], |row| row.get::<_, i64>(0))
        .unwrap()
        > 0
}

/// Sans identité, la collection n'a aucun secret, et rien à attendre.
fn all_values(bench: &Bench, collection: &Collection) -> Vec<(String, String)> {
    let space = bench.shell.space(&collection.id).unwrap();
    let home = bench.shell.home(&space, &space.lock());
    home.map(|_| bench.values(collection)).unwrap_or_default()
}
