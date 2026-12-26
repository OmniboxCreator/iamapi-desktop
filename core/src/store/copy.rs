//! Copie d'un dossier, fichiers de toute sorte compris.

use super::RelPath;
use super::save::refused;
use crate::error::{Code, Error, Result};
use std::fs::{self, Permissions};
use std::io;
use std::path::{Path, PathBuf};

/// Droits de l'original de chaque dossier de la copie, celui qui contient avant ceux qu'il contient.
pub(super) type Rights = Vec<(PathBuf, Permissions)>;

/// Copie le contenu de `from` dans `to`, un dossier vide. `path` : nom de `from` dans une erreur. Les droits des dossiers
/// restent à rendre : dans un dossier en lecture seule, rien ne pourrait plus s'écrire ni s'effacer.
///
/// `check` refuse un emplacement où mène un lien. La copie dure, et un `git pull` peut en poser un à tout moment : chaque
/// dossier et chaque fichier est contrôlé avant, pour ne pas suivre le lien, et après, pour ne rien garder de ce qui a été
/// lu par lui.
///
/// Laisse de côté `.git`, qui ferait croire à deux dépôts, ce qui se régénère, et nos fichiers temporaires.
pub(super) fn folder(
    from: &Path,
    to: &Path,
    path: &RelPath,
    check: impl Fn(&RelPath, &Path) -> Result<()>,
) -> Result<Rights> {
    let mut folders = vec![(from.to_owned(), to.to_owned(), path.clone())];
    let mut rights = Vec::new();
    while let Some((dir, to, path)) = folders.pop() {
        check(&path, &dir)?;
        let listed = list(&dir);
        check(&path, &dir)?;
        let (permissions, entries) = listed.map_err(|error| unreadable(&path, error))?;
        for entry in entries {
            let name = entry.file_name();
            let text = name.to_string_lossy();
            let is_ours = text.starts_with(".iamapi-") && text.ends_with(".tmp");
            if is_ours || matches!(&*text, ".git" | "node_modules" | "target") {
                continue;
            }
            let (from, to, path) = (entry.path(), to.join(&name), path.child(&text));
            let kind = entry
                .file_type()
                .map_err(|error| unreadable(&path, error))?;
            if kind.is_dir() {
                fs::create_dir(&to).map_err(|error| refused(&path, error))?;
                folders.push((from, to, path));
                continue;
            }
            // Un lien est recopié, pas suivi : c'est son dossier qui ne doit pas en être un.
            let place = if kind.is_symlink() { &dir } else { &from };
            check(&path, place)?;
            let copied = copy(kind, &from, &to, &path);
            check(&path, place)?;
            copied?;
        }
        rights.push((to, permissions));
    }
    Ok(rights)
}

/// Rend ses droits à chaque dossier de la copie, passée de `hidden` à `place`, les plus profonds d'abord. Un disque qui n'en
/// gère pas les refuse : ils sont alors les mêmes partout. Sous Windows, la lecture seule d'un dossier n'a pas de sens.
pub(super) fn restore(rights: Rights, hidden: &Path, place: &Path) {
    for (folder, permissions) in rights.into_iter().rev().filter(|_| cfg!(unix)) {
        let folder = super::undo::follow(&folder, hidden, place);
        let _ = folder.map(|folder| fs::set_permissions(folder, permissions));
    }
}

fn list(dir: &Path) -> io::Result<(Permissions, Vec<fs::DirEntry>)> {
    let permissions = fs::symlink_metadata(dir)?.permissions();
    Ok((permissions, fs::read_dir(dir)?.collect::<io::Result<_>>()?))
}

fn copy(kind: fs::FileType, from: &Path, to: &Path, path: &RelPath) -> Result<()> {
    if kind.is_symlink() {
        return link(from, to, path);
    }
    if !kind.is_file() {
        return Err(path.refused(Code::StoreKind));
    }
    fs::copy(from, to)
        .map(drop)
        .map_err(|error| refused(path, error))
}

fn unreadable(path: &RelPath, error: io::Error) -> Error {
    path.refused(Code::StoreRead).caused_by(error)
}

/// Même lien, vers la même cible : relatif, il vaut encore dans la copie, voisine de l'original.
#[cfg(unix)]
fn link(from: &Path, to: &Path, path: &RelPath) -> Result<()> {
    let linked = fs::read_link(from).and_then(|target| std::os::unix::fs::symlink(target, to));
    linked.map_err(|error| refused(path, error))
}

/// Windows réserve les liens aux administrateurs, et recréer une jonction demanderait du code `unsafe`.
#[cfg(windows)]
fn link(_from: &Path, _to: &Path, path: &RelPath) -> Result<()> {
    Err(path.refused(Code::StoreLink))
}
