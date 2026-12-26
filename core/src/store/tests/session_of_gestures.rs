//! Longues suites de gestes au hasard, contre un modèle qui tient en une liste.

use super::create::{new_item, shown};
use super::*;
use crate::store::order;
use proptest::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
enum Gesture {
    Create(NewKind, usize, Option<usize>, usize),
    Rename(usize, usize),
    Duplicate(usize),
    Relocate(usize, usize, Option<usize>),
    Trash(usize),
}

/// Peu de noms, souvent voisins : les homonymes sont la règle.
const NAMES: [&str; 7] = ["Liste", "liste", "É", "e\u{301}", "a/b", "folder", "10"];

fn gesture() -> impl Strategy<Value = Gesture> {
    let kind = prop::sample::select(vec![NewKind::Request, NewKind::Request, NewKind::Folder]);
    let any = 0..100_usize;
    prop_oneof![
        3 => (kind, any.clone(), prop::option::of(any.clone()), 0..NAMES.len())
            .prop_map(|(kind, parent, after, name)| Gesture::Create(kind, parent, after, name)),
        2 => (any.clone(), 0..NAMES.len()).prop_map(|(item, name)| Gesture::Rename(item, name)),
        1 => any.clone().prop_map(Gesture::Duplicate),
        4 => (any.clone(), any.clone(), prop::option::of(any.clone()))
            .prop_map(|(item, parent, after)| Gesture::Relocate(item, parent, after)),
        1 => any.prop_map(Gesture::Trash),
    ]
}

/// Contenu du dossier `parent`, dans l'ordre affiché : chemin, groupe et nom.
fn level(collection: &Collection, parent: &RelPath) -> Vec<(RelPath, u8, String)> {
    let tree = collection.tree().unwrap();
    let items = match parent.as_str() {
        "" => &tree.items,
        path => match &tree::find(&tree.items, path).kind {
            Kind::Folder(items) => items,
            kind => panic!("{kind:?}"),
        },
    };
    let items = items.iter();
    items
        .map(|node| (node.path.clone(), order::group(node), node.name.clone()))
        .collect()
}

/// Nombre de fois que chaque marque figure dans le dossier : une requête perdue ou dédoublée se voit.
fn marks(bench: &Bench) -> BTreeMap<String, usize> {
    let mut marks = BTreeMap::new();
    for (path, text, _) in bench.files() {
        let text = String::from_utf8(text).unwrap();
        if let Some((_, mark)) = text.split_once("marque-") {
            let mark: String = mark.chars().take_while(char::is_ascii_digit).collect();
            *marks.entry(mark).or_insert(0) += 1;
        }
        assert!(!path.to_string_lossy().contains(".iamapi-"), "{path:?}");
    }
    marks
}

fn hashes(bench: &Bench) -> BTreeMap<String, Hash> {
    let root = bench.dir.path();
    let files = bench.files().into_iter().map(|(path, text, _)| {
        let path = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        (path, Hash::of(text))
    });
    files.collect()
}

struct Run {
    bench: Bench,
    collection: Collection,
    played: usize,
}

impl Run {
    fn pick(&self, nth: usize, is_folder: bool) -> Option<RelPath> {
        let paths = shown(&self.collection).into_iter();
        let paths = paths.filter(|path| !is_folder || path.ends_with('/'));
        let mut paths: Vec<_> = paths.map(|path| rel(path.trim_end_matches('/'))).collect();
        if is_folder {
            paths.push(rel(""));
        }
        (!paths.is_empty()).then(|| paths[nth % paths.len()].clone())
    }

    /// Un voisin de ce dossier, s'il en faut un et s'il y en a.
    fn after(&self, parent: &RelPath, nth: Option<usize>) -> Option<RelPath> {
        let level = level(&self.collection, parent);
        let nth = nth.filter(|_| !level.is_empty())?;
        Some(level[nth % level.len()].0.clone())
    }

    /// `before` : contenu du dossier avant le geste. L'élément doit suivre `after`, sans quitter son groupe, et rien
    /// d'autre ne doit bouger.
    fn check_order(
        &self,
        before: &[(RelPath, u8, String)],
        old: Option<&RelPath>,
        done: &RelPath,
        after: Option<&RelPath>,
        is_new: bool,
    ) {
        let now = level(&self.collection, &done.parent());
        let own = now.iter().find(|(path, ..)| path == done).unwrap().clone();
        let mut expected: Vec<_> = before
            .iter()
            .filter(|(path, ..)| Some(path) != old)
            .cloned()
            .collect();
        let at = match after {
            Some(after) if Some(after) == old => {
                before.iter().position(|(path, ..)| path == after).unwrap()
            }
            Some(after) => {
                expected
                    .iter()
                    .position(|(path, ..)| path == after)
                    .unwrap()
                    + 1
            }
            None if is_new => expected.len(),
            None => 0,
        };
        let first = expected
            .iter()
            .take_while(|(_, group, _)| *group < own.1)
            .count();
        let last = expected
            .iter()
            .take_while(|(_, group, _)| *group <= own.1)
            .count();
        expected.insert(at.clamp(first, last), own);
        assert_eq!(now, expected);
    }

    /// Joue un geste, s'il a un sens, et contrôle la place de l'élément. `None` : rien à contrôler de plus.
    fn play(&mut self, gesture: &Gesture) -> Option<Done> {
        match gesture {
            Gesture::Create(kind, parent, after, name) => {
                Some(self.create(*kind, &self.pick(*parent, true)?, *after, NAMES[*name]))
            }
            Gesture::Rename(item, name) => {
                Some(self.rename(&self.pick(*item, false)?, NAMES[*name]))
            }
            Gesture::Duplicate(item) => {
                let path = self.pick(*item, false)?;
                let before = level(&self.collection, &path.parent());
                let done = self.collection.duplicate(&path).unwrap();
                self.check_order(&before, None, &done.path, Some(&path), true);
                Some(done)
            }
            Gesture::Relocate(item, parent, after) => {
                let (path, parent) = (self.pick(*item, false)?, self.pick(*parent, true)?);
                self.relocate(&path, &parent, *after)
            }
            Gesture::Trash(item) => {
                let path = self.pick(*item, false)?;
                let bin = |place: &Path| match place.is_dir() {
                    true => fs::remove_dir_all(place),
                    false => fs::remove_file(place),
                };
                self.collection.trash_with(&path, bin).unwrap();
                assert!(!self.bench.path(path.as_str()).exists());
                None
            }
        }
    }

    fn create(&self, kind: NewKind, parent: &RelPath, after: Option<usize>, name: &str) -> Done {
        let after = self.after(parent, after);
        let before = level(&self.collection, parent);
        let mut item = new_item(kind, name);
        if kind == NewKind::Request {
            item.value["http"]["url"] = format!("marque-{}", self.played).into();
        }
        let done = self
            .collection
            .create(parent, after.as_ref(), &item)
            .unwrap();
        self.check_order(&before, None, &done.path, after.as_ref(), true);
        assert_eq!(self.name(&done.path), name);
        done
    }

    fn rename(&self, path: &RelPath, name: &str) -> Done {
        // Sans `seq`, un dossier se range par son nom : lui seul peut changer de place.
        let others = |own: &RelPath| {
            let level = level(&self.collection, &path.parent()).into_iter();
            level
                .map(|(path, ..)| path)
                .filter(|path| path != own)
                .collect::<Vec<_>>()
        };
        let before = others(path);
        let done = self.collection.rename(path, name).unwrap();
        assert_eq!(self.name(&done.path), name);
        assert_eq!(others(&done.path), before);
        done
    }

    fn relocate(&self, path: &RelPath, parent: &RelPath, after: Option<usize>) -> Option<Done> {
        let after = self.after(parent, after);
        let before = level(&self.collection, parent);
        let done = self.collection.relocate(path, parent, after.as_ref());
        if format!("{parent}/").starts_with(&format!("{path}/")) {
            assert_eq!(code(done), Code::StorePlace);
            return None;
        }
        let done = done.unwrap();
        self.check_order(&before, Some(path), &done.path, after.as_ref(), false);
        Some(done)
    }

    /// Les requêtes d'avant y sont toutes, en un seul exemplaire hors duplication, avec la nouvelle.
    fn play_and_check(&mut self, gesture: &Gesture) {
        self.played += 1;
        let (mut expected, before) = (marks(&self.bench), hashes(&self.bench));
        let Some(done) = self.play(gesture) else {
            return;
        };
        if matches!(gesture, Gesture::Create(NewKind::Request, ..)) {
            expected.insert(self.played.to_string(), 1);
        }
        let now = marks(&self.bench);
        match gesture {
            Gesture::Duplicate(_) => assert!(now.keys().eq(expected.keys())),
            _ => assert_eq!(now, expected),
        }
        self.check_report(&before, &done);
    }

    fn name(&self, path: &RelPath) -> String {
        tree::find(&self.collection.tree().unwrap().items, path.as_str())
            .name
            .clone()
    }

    /// Les fichiers dits réécrits le sont, avec les bonnes empreintes, et aucun autre n'a changé.
    fn check_report(&self, before: &BTreeMap<String, Hash>, done: &Done) {
        let now = hashes(&self.bench);
        for file in &done.rewritten {
            assert_eq!(now[file.path.as_str()], file.after);
            assert_ne!(file.before, Some(file.after));
            assert!(
                file.before
                    .is_none_or(|old| before.values().any(|hash| *hash == old))
            );
        }
        let reported = |path: &String| {
            done.rewritten
                .iter()
                .any(|file| file.path.as_str() == *path)
        };
        for (path, hash) in &now {
            let is_changed = before.get(path).is_some_and(|before| before != hash);
            assert!(
                !is_changed || reported(path),
                "{path} changé sans être annoncé"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(windows) { 25 } else { 120 }))]
    #[test]
    fn every_gesture_does_what_was_asked_and_nothing_else(
        gestures in prop::collection::vec(gesture(), 1..25)
    ) {
        // Deux dossiers faits à la main, deux requêtes numérotées par Bruno et une sans numéro.
        let bench = Bench::new();
        fs::create_dir(bench.path("m")).unwrap();
        bench.write("s/folder.yml", "info:\n  name: s\n  type: folder\n  seq: 1\n");
        for (name, seq) in [("x", "  seq: 1\n"), ("y", "  seq: 2\n"), ("z", "")] {
            bench.write(&format!("{name}.yml"), format!("info:\n  type: http\n{seq}http:\n  url: marque-9{}\n", name.as_bytes()[0]));
        }
        let collection = bench.open();
        let mut run = Run { bench, collection, played: 0 };
        for gesture in &gestures {
            run.play_and_check(gesture);
        }
    }
}
