//! Outils communs aux tests du module.
//!
//! - `YAML_TEST_SECONDS=60` : chaque propriété pendant 60 secondes au lieu de 256 tirages.
//! - `YAML_TEST_OUTPUT=<dossier>` : y écrit les textes produits, un objet JSON par ligne.
//!
//! Les deux à la fois, puis relecture par npm `yaml` :
//! `scripts/w . 'DUREE=60 scripts/juge-yaml/juger'`.

use super::*;
use serde_json::json;
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufWriter, Write};

mod bodies;
mod cases;
mod edits;
mod flow;
mod neighbours;
pub(crate) mod ops;
mod properties;
mod reading;
mod refusals;
mod styled;
pub(crate) mod sweep;
mod values;

/// Fichier d'enregistrements, un objet JSON par ligne. Sans `YAML_TEST_OUTPUT`, n'écrit rien.
struct Output(Option<RefCell<BufWriter<File>>>);

impl Output {
    fn open(name: &str) -> Self {
        Self(std::env::var("YAML_TEST_OUTPUT").ok().map(|dir| {
            let file = File::create(format!("{dir}/{name}.jsonl")).unwrap();
            RefCell::new(BufWriter::new(file))
        }))
    }

    fn write(&self, record: impl FnOnce() -> Value) {
        if let Self(Some(file)) = self {
            writeln!(file.borrow_mut(), "{}", record()).unwrap();
        }
    }
}

fn edit(text: &str, change: impl Fn(&mut Value)) -> String {
    let mut value = parse(text).unwrap();
    change(&mut value);
    patch(text, &value).unwrap()
}

/// La modification remplace `from` par `to` et ne touche rien d'autre.
fn check(text: &str, change: impl Fn(&mut Value), from: &str, to: &str) {
    assert_eq!(text.matches(from).count(), 1, "repère ambigu : {from:?}");
    assert_eq!(edit(text, change), text.replacen(from, to, 1));
}

fn list(value: &mut Value) -> &mut Vec<Value> {
    value.as_array_mut().unwrap()
}

fn remove(value: &mut Value, key: &str) {
    value.as_object_mut().unwrap().shift_remove(key).unwrap();
}
