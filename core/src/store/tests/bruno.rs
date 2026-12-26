//! Niveaux à montrer au vrai Bruno, pour comparer son ordre au nôtre. À rejouer à chaque version de Bruno.

use super::create::{new_item, numbered};
use super::*;

/// Suite de nombres sans hasard : deux lancements donnent les mêmes niveaux.
fn next(state: &mut u32) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state as usize
}

/// Un niveau de départ : `seq` absents, de 1 à N, de 1000 à N, égaux, ou mêlés. `linked` : dossier remplacé par un lien.
fn level(root: &Path, style: usize, linked: Option<&str>) -> Collection {
    let collection = Collection::init(root, "Ordre").unwrap();
    for index in 0..5_usize {
        let seq = match (style + usize::from(index > 2) * (style / 5)) % 5 {
            0 => None,
            1 => Some(index + 1),
            2 => Some((index + 1) * 1_000),
            3 => Some(7),
            _ => index.is_multiple_of(2).then_some(index + 1),
        };
        let line = seq.map(|seq| format!("  seq: {seq}\n")).unwrap_or_default();
        let text = numbered(&format!("r{index}"), "0").replace("  seq: 0 # gardé\n", &line);
        fs::write(root.join(format!("r{index}.yml")), text).unwrap();
        fs::create_dir(root.join(format!("d{index}"))).unwrap();
        let text = format!("info:\n  name: d{index}\n  type: folder\n{line}");
        fs::write(root.join(format!("d{index}/folder.yml")), text).unwrap();
    }
    if let Some(linked) = linked {
        fs::create_dir(root.join("z")).unwrap();
        fs::rename(root.join(linked), root.join("z").join(linked)).unwrap();
        links::link_dir(&Path::new("z").join(linked), &root.join(linked));
    }
    collection
}

/// Écrit dans `IAMAPI_BRUNO` un dossier par cas, et `attendu.json` : les noms dans l'ordre que nous montrons.
#[test]
#[ignore = "prépare le banc Bruno"]
fn writes_levels_for_bruno() {
    let out = PathBuf::from(std::env::var_os("IAMAPI_BRUNO").unwrap());
    let mut expected = serde_json::Map::new();
    // Les douze derniers ont un dossier au bout d'un lien, qui garde son `seq`.
    for case in 0..36_usize {
        let root = out.join(format!("cas{case:02}"));
        let linked = (case >= 24).then(|| ["d1", "d2", "d4"][case % 3]);
        let collection = level(&root, case % 10, linked);
        let mut state = 7 + 1_000 * u32::try_from(case).unwrap();
        for step in 0..=case % 12 {
            let mut items = collection.tree().unwrap().items;
            items.retain(|item| Some(item.path.as_str()) != linked);
            let pick = &items[next(&mut state) % items.len()].path;
            let after = &items[next(&mut state) % items.len()].path;
            let after = (!next(&mut state).is_multiple_of(3)).then_some(after);
            match next(&mut state) % 4 {
                0 => drop(
                    collection
                        .create(
                            &rel(""),
                            after,
                            &new_item(NewKind::Request, &format!("n{step}")),
                        )
                        .unwrap(),
                ),
                1 => drop(
                    collection
                        .create(
                            &rel(""),
                            after,
                            &new_item(NewKind::Folder, &format!("N{step}")),
                        )
                        .unwrap(),
                ),
                2 => drop(collection.duplicate(pick).unwrap()),
                _ => drop(collection.relocate(pick, &rel(""), after).unwrap()),
            }
        }
        let names = collection
            .tree()
            .unwrap()
            .items
            .into_iter()
            .map(|node| node.name);
        expected.insert(format!("cas{case:02}"), names.collect::<Vec<_>>().into());
    }
    let expected = Value::Object(expected);
    fs::write(out.join("attendu.json"), expected.to_string()).unwrap();
}
