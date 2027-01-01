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
        let found = lines(&text)?.into_iter();
        let found: HashMap<_, _> = found.filter(|(key, _)| wanted.contains(key)).collect();
        let absent = names.iter().filter(|name| !found.contains_key(&***name));
        let absent: Vec<_> = absent.map(String::as_str).collect();
        if !absent.is_empty() {
            let names = [("names", absent.join(", "))];
            return Err(Error::new(Code::VarsDotenvKeys, names));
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

/// Clés que nomme ce script.
pub(super) fn named(code: &str) -> Vec<String> {
    let after = |mark: &str| -> Vec<&str> {
        let found = code.match_indices(mark);
        found.map(|(at, _)| &code[at + mark.len()..]).collect()
    };
    let read = after("getProcessEnv(").into_iter();
    let read = read.filter_map(|rest| rest.trim_start().strip_prefix(['\'', '"', '`']));
    let names = after("process.env.").into_iter().chain(read).map(|rest| {
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        rest[..end.unwrap_or(rest.len())].to_owned()
    });
    names.filter(|name| valid(name)).collect()
}

/// Clés du fichier. Aucune s'il n'y en a pas.
pub(super) fn keys(store: &Collection) -> Result<HashSet<String>> {
    match store.dotenv() {
        Ok(text) => {
            let lines = lines(&text)?.into_iter();
            Ok(lines.map(|(key, _)| key.to_owned()).collect())
        }
        Err(error) if error.code == Code::StoreMissing => Ok(HashSet::new()),
        Err(error) => Err(error),
    }
}

/// Clés et valeurs, dans l'ordre du fichier.
fn lines(text: &str) -> Result<Vec<(&str, &str)>> {
    let invalid = || Error::new(Code::VarsDotenv, []);
    let mut found = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        let key = key.trim();
        let value = literal(value.trim()).filter(|_| valid(key));
        found.push((key, value.ok_or_else(invalid)?));
    }
    Ok(found)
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
