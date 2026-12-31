//! `require` d'un fichier de la collection, lu par le parent (F-SCRIPT-03).
//!
//! Seulement un `.js`, `.cjs` ou `.json`, dans le dossier de la collection et liens suivis : `require('./.env')` en révélerait un mot par son
//! erreur de syntaxe. [`Collection::read_text`] refuse déjà ce qui sort du dossier, sans rien contacter.

use super::{MAX_BODY, cited};
use crate::error::{Code, Error, Result};
use crate::store::{Collection, RelPath};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Essayées dans cet ordre, comme Node.
const SUFFIXES: [&str; 5] = ["", ".js", ".cjs", ".json", "/index.js"];
const EXTENSIONS: [&str; 3] = ["js", "cjs", "json"];

pub(super) struct Module {
    /// Emplacement réel : deux écritures du même fichier donnent le même module.
    pub path: RelPath,
    pub text: String,
}

/// Les paquets non embarqués sont cherchés seulement dans le node_modules de la collection.
fn package_path(root: &Path, collection: &Collection, name: &str) -> Result<String> {
    let refused = |code| Error::new(code, [("name", cited(name))]);
    if name.is_empty() || RelPath::new(name).is_err() {
        return Err(refused(Code::ScriptLibrary));
    }
    let package = format!("node_modules/{name}");
    if name.split('/').count() > 1 + usize::from(name.starts_with('@')) {
        return Ok(package);
    }
    let manifest = RelPath::new(&format!("{package}/package.json"))?;
    let text = match collection.read_text(&manifest) {
        Ok((text, _)) => text,
        Err(error) if matches!(error.code, Code::StoreMissing | Code::StoreKind) => {
            return Ok(package);
        }
        Err(error) if error.code == Code::StoreOutside => {
            return Err(refused(Code::ScriptModuleOutside));
        }
        Err(error) => return Err(error),
    };
    if text.len() > MAX_BODY {
        return Err(super::relay::too_large());
    }
    if !real(root, &manifest).is_some_and(|path| path.name().ends_with(".json")) {
        return Err(refused(Code::ScriptModuleKind));
    }
    let metadata = crate::json::read(text.trim_start_matches('\u{feff}'))
        .map_err(|_| refused(Code::ScriptModuleKind))?;
    let main = metadata["main"].as_str().unwrap_or("index.js");
    join(&package, main).ok_or_else(|| refused(Code::ScriptModuleOutside))
}

/// Bloquant. `name` tel que donné à `require` par un fichier du dossier `from`.
pub(super) fn load(root: &Path, from: &str, name: &str) -> Result<Module> {
    let refused = |code| Error::new(code, [("name", cited(name))]);
    let outside = || refused(Code::ScriptModuleOutside);
    let collection = Collection::open(root)?;
    let (written, mut absent) =
        if name.starts_with(['.', '/', '\\']) || name.as_bytes().get(1) == Some(&b':') {
            (
                join(from, name).ok_or_else(outside)?,
                Code::ScriptModuleMissing,
            )
        } else {
            (package_path(root, &collection, name)?, Code::ScriptLibrary)
        };
    for suffix in SUFFIXES {
        // Un nom que Windows lirait autrement n'est essayé nulle part.
        let path = format!("{written}{suffix}");
        let path = RelPath::new(path.trim_start_matches('/')).map_err(|_| outside())?;
        let text = match collection.read_text(&path) {
            Ok((text, _)) => text,
            Err(error) => match error.code {
                Code::StoreMissing | Code::StoreKind => continue,
                // `notes.txt/index.js` : un fichier n'est pas un dossier.
                _ if absent == Code::ScriptModuleKind => break,
                Code::StoreOutside => return Err(outside().caused_by(error)),
                _ => return Err(error),
            },
        };
        let Some(path) = real(root, &path) else {
            absent = Code::ScriptModuleKind;
            continue;
        };
        if text.len() > MAX_BODY {
            return Err(super::relay::too_large());
        }
        return Ok(Module { path, text });
    }
    Err(refused(absent))
}

/// Un de ces scripts, ou un module de la collection qu'il charge, contient ce mot. Un nom de module calculé ne se suit pas. Bloquant.
pub(crate) fn mention<'c>(
    codes: impl Iterator<Item = &'c str>,
    root: Option<&Path>,
    word: &str,
) -> bool {
    let mut waiting: Vec<_> = codes
        .map(|code| (RelPath::default(), code.to_owned()))
        .collect();
    let mut seen = HashSet::new();
    while let Some((folder, code)) = waiting.pop() {
        if code.contains(word) {
            return true;
        }
        let names = root.into_iter().flat_map(|root| {
            let names = required(&code);
            names.filter_map(|name| load(root, folder.as_str(), name).ok())
        });
        let new = names.filter(|one| seen.insert(one.path.clone()));
        waiting.extend(new.map(|one| (one.path.parent(), one.text)));
    }
    false
}

/// Fichiers que ce code nomme à `require`. Les paquets, eux, ne connaissent pas `bru`.
fn required(code: &str) -> impl Iterator<Item = &str> {
    let calls = code.match_indices("require(");
    let names = calls.filter_map(|(at, call)| {
        let given = code[at + call.len()..].trim_start();
        let quote = given
            .chars()
            .next()
            .filter(|one| ['\'', '"', '`'].contains(one))?;
        given[1..].split(quote).next()
    });
    names.filter(|name| name.starts_with('.'))
}

/// Chemin écrit, relatif à la collection. `None` : il est absolu, ou remonte au-dessus d'elle.
fn join(from: &str, name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    if name.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').filter(|part| !part.is_empty()).collect();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Où mène vraiment ce chemin, si c'est un fichier que `require` peut lire : ni caché, ni d'une autre extension.
fn real(root: &Path, path: &RelPath) -> Option<RelPath> {
    let root = fs::canonicalize(root).ok()?;
    let file = fs::canonicalize(root.join(path.as_str())).ok()?;
    let is_code = file.extension().is_some_and(|extension| {
        let mut known = EXTENSIONS.iter();
        known.any(|known| extension.eq_ignore_ascii_case(known))
    });
    let mut names = Vec::new();
    for part in file.strip_prefix(root).ok()? {
        names.push(part.to_str().filter(|name| !name.starts_with('.'))?);
    }
    RelPath::new(&names.join("/")).ok().filter(|_| is_code)
}
