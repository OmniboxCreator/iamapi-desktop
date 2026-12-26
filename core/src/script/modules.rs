//! `require` d'un fichier de la collection, lu par le parent (F-SCRIPT-03).
//!
//! Seulement un `.js`, `.cjs` ou `.json`, dans le dossier de la collection et liens suivis : `require('./.env')` en révélerait un mot par son
//! erreur de syntaxe. [`Collection::read_text`] refuse déjà ce qui sort du dossier, sans rien contacter.

use super::{MAX_BODY, cited};
use crate::error::{Code, Error, Result};
use crate::store::{Collection, RelPath};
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

/// Bloquant. `name` tel que donné à `require` par un fichier du dossier `from`.
pub(super) fn load(root: &Path, from: &str, name: &str) -> Result<Module> {
    let refused = |code| Error::new(code, [("name", cited(name))]);
    let outside = || refused(Code::ScriptModuleOutside);
    let written = join(from, name).ok_or_else(outside)?;
    let collection = Collection::open(root)?;
    let mut absent = Code::ScriptModuleMissing;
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
