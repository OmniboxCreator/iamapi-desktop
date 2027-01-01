//! Coffre de Postman : `{{vault:nom}}` dans les textes, `pm.vault` dans les scripts. Un export de collection ne porte pas ses valeurs.
//!
//! Chacun devient ici une variable secrète de la collection, `vault_nom`. Le préfixe la distingue de la variable `nom`, que Postman lit à
//! part.

use serde_json::Value;
use std::collections::BTreeSet;

const PREFIX: &str = "vault:";

/// Variable qui en tient lieu. `scripts/vault.js` fait de même pour un nom calculé.
///
/// shortcut: deux noms qui ne diffèrent que par un signe refusé, `a b` et `a.b`, donnent la même variable ; les numéroter si une vraie
/// collection en a.
pub(super) fn variable(name: &str) -> String {
    let is_kept = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let kept = name.trim().chars();
    let kept = kept.map(|c| if is_kept(c) { c } else { '_' });
    format!("vault_{}", kept.collect::<String>())
}

/// Remplace chaque `{{vault:nom}}` du fichier, scripts compris, et relève ces variables. La profondeur est celle qu'a bornée
/// [`crate::convert::Import::read`].
pub(super) fn rename(value: &mut Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| rename(item, found)),
        Value::Object(fields) => fields.values_mut().for_each(|field| rename(field, found)),
        Value::String(text) if text.contains(PREFIX) => *text = renamed(text, found),
        _ => {}
    }
}

fn renamed(text: &str, found: &mut BTreeSet<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let (before, inside) = rest.split_at(start + 2);
        out.push_str(before);
        rest = inside;
        let cited = inside.find("}}").map(|end| inside.split_at(end));
        let named = cited.and_then(|(cited, after)| {
            let name = cited.trim().strip_prefix(PREFIX)?;
            (!name.trim().is_empty()).then_some((name, after))
        });
        if let Some((name, after)) = named {
            let variable = variable(name);
            out.push_str(&variable);
            found.insert(variable);
            rest = after;
        }
    }
    out + rest
}
