//! Lecture sur accord explicite. Ni accès aux variables du processus, ni expansion du texte.
use super::{Context, Prepared};
use crate::error::{Code, Error, Result};
use crate::store::Collection;
use crate::vars::VarValue;
use crate::vault::Secret;
use std::collections::{HashMap, HashSet};

fn valid(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

impl Prepared {
    /// Noms simples, sans leur préfixe, pour la demande d’accord.
    pub fn dotenv_names(&self) -> impl Iterator<Item = &str> {
        self.resolved
            .missing
            .iter()
            .filter_map(|one| one.name.strip_prefix("process.env."))
            .filter(|name| valid(name))
    }
}

impl Context {
    /// Seules les variables nommées deviennent des secrets de cet envoi. Un accord du
    /// coffre ne leur est jamais applicable, même pour une variable du même nom.
    pub fn read_dotenv(&mut self, store: &Collection, names: &[String]) -> Result<()> {
        let invalid = || Error::new(Code::VarsDotenv, []);
        let wanted: HashSet<_> = names.iter().map(String::as_str).collect();
        if wanted.is_empty() || wanted.iter().any(|name| !valid(name)) {
            return Err(invalid());
        }
        let text = store.dotenv()?;
        let mut found = HashMap::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (key, value) = line.split_once('=').ok_or_else(invalid)?;
            let key = key.trim();
            let value = literal(value.trim())
                .filter(|_| valid(key))
                .ok_or_else(invalid)?;
            if wanted.contains(key) {
                found.insert(key, value);
            }
        }
        if found.len() != wanted.len() {
            return Err(invalid());
        }
        for (key, value) in found {
            let value = VarValue::Secret(Secret::new(value.to_owned()), None);
            self.scopes
                .dotenv
                .insert(format!("process.env.{key}"), value);
        }
        Ok(())
    }
}

// shortcut: une ligne par valeur, sans échappements. Refuser les formes ambiguës
// jusqu’à disposer d’un lecteur multiligne sans expansion des variables du poste.
fn literal(text: &str) -> Option<&str> {
    if let Some(quote @ ('\'' | '"' | '`')) = text.chars().next() {
        let (value, rest) = text[1..].split_once(quote)?;
        let rest = rest.trim_start();
        return (rest.is_empty() || rest.starts_with('#')).then_some(value);
    }
    Some(text.split('#').next()?.trim_end())
}
