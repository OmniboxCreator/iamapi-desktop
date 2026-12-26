//! Lecture bornée d'un fichier ordinaire. Un tube bloquerait, un fichier énorme épuiserait la mémoire.

use super::RelPath;
use super::path::Root;
use crate::error::{Code, Error, Result};
use crate::{files, yaml};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Ce n'est pas un fichier ordinaire. Le système ne rend pas cette erreur pour nos chemins, sans octet nul.
const NOT_A_FILE: ErrorKind = ErrorKind::InvalidInput;

/// Attente d'un fichier que Windows refuse de lire, car un programme l'écrit sans le partager. Brève : un accès
/// interdit pour de bon y ressemble.
const HELD_WAIT: Duration = Duration::from_millis(200);

/// Ouvre un fichier ordinaire de `max` octets au plus. La taille est vérifiée avant de rien lire, et un lien
/// posé depuis à cette place n'est pas suivi.
pub(super) fn open(file: &Path, max: u64) -> io::Result<File> {
    let metadata = fs::symlink_metadata(file)?;
    if !metadata.is_file() {
        return Err(NOT_A_FILE.into());
    }
    if metadata.len() > max {
        return Err(ErrorKind::FileTooLarge.into());
    }
    File::open(file)
}

/// Contenu d'un fichier ordinaire de `max` octets au plus, même s'il grossit pendant la lecture.
pub(super) fn bytes(file: &Path, max: u64) -> io::Result<Vec<u8>> {
    files::while_held(HELD_WAIT, || {
        let mut bytes = Vec::new();
        open(file, max)?.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            return Err(ErrorKind::FileTooLarge.into());
        }
        Ok(bytes)
    })
}

/// Nom exact de `file`, un chemin sans lien. Sous Windows, sa casse peut différer : enregistrer `A.yml` ne doit
/// pas renommer `a.yml`.
///
/// Un autre chemin est refusé : d'un fichier remplacé à l'instant, Windows rend `C:\$Extend\$Deleted\…`.
pub(super) fn exact(file: PathBuf) -> PathBuf {
    let letters = |path: &Path| path.to_string_lossy().to_lowercase();
    match fs::canonicalize(&file) {
        Ok(found) if letters(&found) == letters(&file) => found,
        _ => file,
    }
}

/// Texte de `file`, un emplacement rendu par [`locate`](super::path::locate). `path` : son nom dans une erreur.
pub(super) fn text(root: &Root, file: &Path, path: &RelPath) -> Result<String> {
    let check = || match root.still_holds(files::parent(file)) {
        true => Ok(()),
        false => Err(path.refused(Code::StoreOutside)),
    };
    check()?;
    let text = text_in_checked_dir(file, path);
    // Un lien posé entre-temps a pu mener dehors : ce qui vient d'être lu ne compte alors pas.
    check()?;
    text
}

/// Comme [`text`], si l'appelant contrôle lui-même le dossier de `file` avant et après
/// ([`Root::still_holds`]). Seul un lien à la place du fichier est vu ici.
pub(super) fn text_in_checked_dir(file: &Path, path: &RelPath) -> Result<String> {
    let bytes = bytes(file, yaml::MAX_BYTES as u64);
    if fs::read_link(file).is_ok() {
        return Err(path.refused(Code::StoreOutside));
    }
    let bytes = bytes.map_err(|error| read_error(error, path))?;
    String::from_utf8(bytes).map_err(|error| {
        let valid = error.utf8_error().valid_up_to();
        let valid = String::from_utf8_lossy(&error.as_bytes()[..valid]);
        let last = valid.rsplit('\n').next().unwrap_or_default();
        let params = [
            ("path", path.to_string()),
            ("line", (valid.matches('\n').count() + 1).to_string()),
            ("column", (last.chars().count() + 1).to_string()),
        ];
        Error::new(Code::StoreEncoding, params)
    })
}

pub(super) fn read_error(error: io::Error, path: &RelPath) -> Error {
    let code = match error.kind() {
        ErrorKind::NotFound => Code::StoreMissing,
        ErrorKind::FileTooLarge => return yaml::too_large(),
        NOT_A_FILE => Code::StoreKind,
        _ => Code::StoreRead,
    };
    Error::new(code, [("path", path.to_string())]).caused_by(error)
}
