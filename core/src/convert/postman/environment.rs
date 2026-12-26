//! Environnement, ou variables globales : les deux exports ont la même forme.

use super::{
    Hider, Import, ImportKind, Mask, Notes, check_secrets, cite, declare, name, note, note_dynamic,
    redeclared, variables,
};
use crate::error::Result;
use crate::model::Environment;
use crate::yaml;
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) fn read(source: &Value) -> Result<Import> {
    let mut taken = HashSet::new();
    cite(source, &mut taken);
    let mut hider = Hider::new(&taken);
    let mut notes = Notes::default();
    let environment = Environment {
        name: Some("".into()),
        variables: variables(
            &source["values"],
            &redeclared(source),
            &mut hider,
            &mut notes,
        ),
        ..Environment::default()
    };
    let names: Vec<_> = environment
        .variables
        .iter()
        .map(|variable| variable.name.to_string())
        .collect();
    let mut value = environment.to_value();
    hider.document(&mut value);
    check_secrets(hider.found.len())?;
    let mut entries = Vec::with_capacity(names.len() + 1);
    let mut top = note(0, name(&source["name"], &Mask::new(&hider.found)));
    let lines = value["variables"].as_array().into_iter().flatten();
    for (name, written) in names.into_iter().zip(lines) {
        let mut line = note(0, super::short(&name));
        let mut notes = Notes::default();
        note_dynamic(&written["value"], &mut notes);
        line.reasons = notes.list;
        entries.push(line);
    }
    let secrets = hider.found;
    let mut file = json!({ "request": { "variables": value["variables"].take() } });
    declare(&mut file, "request", &secrets);
    value["variables"] = file["request"]["variables"].take();
    if value["variables"].is_null() {
        value["variables"] = Value::Array(Vec::new());
    }
    yaml::emit(&value)?;
    top.value = value;
    top.secrets = secrets;
    top.reasons = notes.list;
    entries.insert(0, top);
    Ok(Import::new(ImportKind::PostmanEnvironment, 0, entries))
}
