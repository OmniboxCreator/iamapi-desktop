//! `.env` tenu hors de Git (F-SEC-03) : une ligne dans le `.gitignore` de la collection, si aucune règle ne parle déjà de lui.
//!
//! Une règle qui le garde exprès (`!.env`) est un choix : elle reste. Celles du projet comptent aussi, jusqu'à la racine du dépôt.

use super::disk;
use crate::files;
use crate::net::matches_wildcard;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

pub(super) const FILE: &str = ".gitignore";
const DOTENV: &str = ".env";

/// Bien plus que nécessaire : quelques centaines de lignes au plus.
const MAX_BYTES: u64 = 1 << 20;

/// Ajoute la règle à la fin de ce fichier, ou le crée. Rend ce qu'il contient alors ; `None` : une règle y était déjà.
pub(super) fn protect(root: &Path) -> io::Result<Option<Vec<u8>>> {
    if has_rule(root) {
        return Ok(None);
    }
    let file = root.join(FILE);
    let before = match fs::symlink_metadata(&file) {
        Ok(found) if found.is_file() => Some(disk::bytes(&file, MAX_BYTES)?),
        // Un lien ferait écrire ailleurs.
        Ok(_) => return Err(ErrorKind::InvalidInput.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut text = before.clone().unwrap_or_default();
    // En UTF-16, comme en écrit PowerShell, Git ne le lit pas, et y ajouter une ligne le casserait.
    if text.contains(&0) {
        return Err(ErrorKind::InvalidData.into());
    }
    let end = if text.contains(&b'\r') { "\r\n" } else { "\n" };
    if !text.is_empty() && !text.ends_with(b"\n") {
        text.extend(end.bytes());
    }
    text.extend(DOTENV.bytes().chain(end.bytes()));
    let staged = files::stage(&file, &text)?;
    match before {
        None => staged.create()?,
        Some(before) => {
            // Changé depuis sa lecture, il n'est pas remplacé.
            if !staged.replace_if(|| Ok(fs::read(&file)? == before))? {
                return Err(ErrorKind::ResourceBusy.into());
            }
        }
    }
    Ok(Some(text))
}

/// Git suit la dernière règle du plus proche `.gitignore` qui vise ce fichier.
fn has_rule(root: &Path) -> bool {
    let is_repository = |folder: &&Path| fs::symlink_metadata(folder.join(".git")).is_ok();
    // Hors d'un dépôt, Git ne lirait aucun autre `.gitignore` que le nôtre.
    let top = root.ancestors().find(is_repository).unwrap_or(root);
    let mut path = DOTENV.to_owned();
    for folder in root.ancestors() {
        let text = disk::bytes(&folder.join(FILE), MAX_BYTES).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let mut rules = text.trim_start_matches('\u{feff}').lines().rev();
        if let Some(rule) = rules.find(|rule| aims_at(rule.trim_start_matches('!'), &path)) {
            // `!.*` garde tous les fichiers cachés sans penser à celui-ci ; `!.env` est un choix.
            return !(rule.starts_with('!') && rule.contains('*'));
        }
        let name = folder.file_name().filter(|_| folder != top);
        let Some(name) = name else { break };
        path = format!("{}/{path}", name.to_string_lossy());
    }
    false
}

/// Cette règle vise-t-elle ce fichier ? Dans le doute, non : une ligne de trop ne coûte rien, un `.env` validé par erreur, si.
fn aims_at(rule: &str, path: &str) -> bool {
    let rule = rule.trim_end();
    let rule = rule.strip_prefix("**/").unwrap_or(rule);
    // Sans barre oblique, elle vaut à tout niveau ; sinon, depuis le dossier de ce `.gitignore`.
    let (rule, path) = match rule.contains('/') {
        true => (rule.strip_prefix('/').unwrap_or(rule), path),
        false => (rule, path.rsplit('/').next().unwrap_or_default()),
    };
    let names = || rule.split('/').zip(path.split('/'));
    !rule.starts_with('#')
        && rule.split('/').count() == path.split('/').count()
        && names().all(|(rule, name)| match rule.contains('*') {
            true => matches_wildcard(rule, name),
            false => rule == name,
        })
}
