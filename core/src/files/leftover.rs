//! Ce qu'un arrêt brutal a laissé dans le dossier de l'utilisateur : fichier temporaire, ou dossier d'un import.
//!
//! Le nom ne suffit pas : un autre processus écrit peut-être en ce moment. **Ce qui est en cours est tenu** jusqu'à prendre son
//! nom, et le système le libère même si le processus est tué. Sous Windows, il suffit que le fichier soit ouvert. Sous Linux,
//! c'est un verrou, pris juste après la création : [`is_kept`] dit si [`sweep`] est passé entre les deux.

use super::while_held;
use std::fs::{self, DirEntry, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const PREFIX: &str = ".iamapi-";
pub(super) const SUFFIX: &str = ".tmp";

/// Nom, entre les deux, du verrou d'un dossier sous Windows : voir `lock_dir`. Il s'efface seul, sauf si ce nom est à l'utilisateur.
const DIR_LOCK: &str = "verrou";

/// Temps laissé à un autre programme pour lâcher ce qui est à effacer.
const HELD_WAIT: Duration = Duration::from_secs(10);

/// Fichier tenu dans un dossier temporaire, tant que ce dossier se remplit.
pub(crate) const HOLDER: &str = "tenu";

/// Retire de ces dossiers ce que plus personne n'écrit, sans suivre de lien. `is_cut` : un geste de ce poste y a été coupé ; la
/// copie d'un dossier, que rien ne tient, part alors aussi.
///
/// shortcut: celle qu'une autre instance ferait au même endroit, à cet instant, partirait avec elle. La tenir aussi si plusieurs
/// personnes dupliquent des dossiers dans un même partage.
pub fn sweep(dirs: &[PathBuf], is_cut: bool) {
    for dir in dirs {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        for entry in entries.filter(|entry| is_ours(&entry.file_name().to_string_lossy())) {
            // Refusé, il se retirera la prochaine fois : rien n'en dépend.
            let _ = remove(&entry, is_cut);
        }
    }
}

fn is_ours(name: &str) -> bool {
    let random = name.strip_prefix(PREFIX);
    let random = random.and_then(|name| name.strip_suffix(SUFFIX));
    let is_random = |text: &str| text.len() == 6 && text.bytes().all(|b| b.is_ascii_alphanumeric());
    random.is_some_and(|text| is_random(text) && text != DIR_LOCK)
}

fn remove(entry: &DirEntry, is_cut: bool) -> io::Result<()> {
    let (kind, path) = (entry.file_type()?, entry.path());
    if kind.is_file() {
        let _held = take(&path)?;
        return fs::remove_file(&path);
    }
    // Un lien n'est pas de nous. Reçu par Git, il mène peut-être à un partage : en chercher le contenu suffirait à le contacter.
    if !kind.is_dir() {
        return Ok(());
    }
    let holder = path.join(HOLDER);
    let is_import = fs::symlink_metadata(&holder).is_ok_and(|found| found.is_file());
    if !is_import && !is_cut {
        // Vide, c'est celui d'un import tué juste avant de le marquer, ou en finissant de l'effacer.
        return fs::remove_dir(path);
    }
    let held = is_import.then(|| take(&holder)).transpose()?;
    // Windows n'efface pas un fichier ouvert : refermé aussitôt. Ailleurs, tenu jusqu'au bout : un import qui vient de le créer le voit pris.
    let _held = held.filter(|_| cfg!(unix));
    if is_import {
        // Un antivirus relit peut-être encore ce qui vient d'être écrit.
        while_held(HELD_WAIT, || empty(&path))?;
    }
    fs::remove_dir_all(path)
}

/// Retire de ce dossier tout ce que [`HOLDER`] y marque, mais pas lui : refusé en route, le reste est encore à nous.
fn empty(dir: &Path) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        match entry.file_type()?.is_dir() {
            true => fs::remove_dir_all(entry.path())?,
            false if entry.file_name() == HOLDER => {}
            false => fs::remove_file(entry.path())?,
        }
    }
    Ok(())
}

/// Ouvre un fichier que personne ne tient.
#[cfg(unix)]
fn take(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    file.try_lock()?;
    Ok(file)
}

/// Seul à l'ouvrir. Il reste permis de l'effacer.
#[cfg(windows)]
fn take(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_DELETE: u32 = 4;
    File::options()
        .read(true)
        .write(true)
        .share_mode(FILE_SHARE_DELETE)
        .open(path)
}

/// Tient ce fichier qui vient d'être créé, jusqu'à ce qu'il se ferme. Faux : [`sweep`] l'a pris pour un reste, il est à refaire.
#[cfg(unix)]
pub(crate) fn is_kept(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Ok(false),
        // Un disque sans verrou les refuse aussi à `sweep`, qui n'y efface donc rien.
        _ => Ok(std::os::unix::fs::MetadataExt::nlink(&file.metadata()?) > 0),
    }
}

#[cfg(windows)]
pub(crate) fn is_kept(_: &File) -> io::Result<bool> {
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::stage;

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn what_a_dead_process_left_is_removed_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let own = [
            ".iamapi-notes.tmp",
            ".iamapi-verrou.tmp",
            ".iamapi-a1B2c3.tmp.bak",
            "iamapi-a1B2c3.tmp",
            "requête.yml",
        ];
        for name in own.iter().chain(&[".iamapi-a1B2c3.tmp"]) {
            fs::write(dir.path().join(name), "info:").unwrap();
        }
        let copy = dir.path().join(".iamapi-d4E5f6.tmp");
        fs::create_dir_all(copy.join("x")).unwrap();
        fs::create_dir(dir.path().join(".iamapi-g7H8i9.tmp")).unwrap();

        sweep(&[dir.path().to_owned()], false);
        let mut kept: Vec<_> = own.iter().map(|name| (*name).to_owned()).collect();
        kept.push(".iamapi-d4E5f6.tmp".to_owned());
        kept.sort();
        assert_eq!(
            names(dir.path()),
            kept,
            "un dossier plein que rien ne marque reste"
        );

        fs::write(copy.join(HOLDER), "").unwrap();
        sweep(&[dir.path().to_owned()], false);
        assert!(!copy.exists(), "celui d'un import mort part");
        fs::create_dir_all(copy.join("x")).unwrap();
        sweep(&[dir.path().to_owned()], true);
        assert!(!copy.exists(), "celui d'une copie coupée ici aussi");
    }

    /// Refusé en route, un reste d'import est encore marqué : le balayage suivant le finit.
    #[cfg(unix)]
    #[test]
    fn an_import_that_cannot_be_removed_yet_is_removed_later() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let import = dir.path().join(".iamapi-a1B2c3.tmp");
        let kept = import.join("x/Clients");
        fs::create_dir_all(&kept).unwrap();
        for file in [import.join(HOLDER), kept.join("a.yml")] {
            fs::write(file, "").unwrap();
        }
        let allow = |mode| fs::set_permissions(&kept, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o500);
        sweep(&[dir.path().to_owned()], false);
        // Administrateur, ces essais effacent tout : il n'y a rien à y voir.
        assert_eq!(import.exists(), import.join(HOLDER).exists());
        if kept.exists() {
            allow(0o700);
        }
        sweep(&[dir.path().to_owned()], false);
        assert!(!import.exists());
    }

    /// Un antivirus ouvre chaque fichier neuf, et l'effacer est refusé tant qu'il le tient.
    #[cfg(windows)]
    #[test]
    fn what_another_program_still_reads_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let import = dir.path().join(".iamapi-a1B2c3.tmp");
        fs::create_dir_all(import.join("x")).unwrap();
        fs::write(import.join(HOLDER), "").unwrap();
        let file = import.join("x").join("a.yml");
        fs::write(&file, "").unwrap();
        let reader = File::options()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| sweep(&[dir.path().to_owned()], false));
            std::thread::sleep(Duration::from_millis(300));
            assert!(import.join(HOLDER).exists(), "encore à nous");
            drop(reader);
        });
        assert!(!import.exists());
    }

    /// Une autre instance écrit : son fichier reste, et son enregistrement aboutit.
    #[test]
    fn what_is_being_written_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("requête.yml");
        let staged = stage(&path, b"neuf").unwrap();
        for is_cut in [false, true] {
            sweep(&[dir.path().to_owned()], is_cut);
        }
        assert_eq!(names(dir.path()).len(), 1);
        staged.create().unwrap();
        assert_eq!(names(dir.path()), ["requête.yml"]);
        assert_eq!(fs::read(&path).unwrap(), b"neuf");
    }

    /// Passé entre la création et le verrou, le balayage emporte un fichier neuf : celui qui l'écrit doit le voir.
    #[cfg(unix)]
    #[test]
    fn a_file_swept_before_it_was_held_is_known_to_be_lost() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".iamapi-a1B2c3.tmp");
        let file = File::create(&path).unwrap();
        let sweeping = take(&path).unwrap();
        assert!(!is_kept(&file).unwrap(), "le balayage le tient");
        fs::remove_file(&path).unwrap();
        drop(sweeping);
        assert!(!is_kept(&file).unwrap(), "il n'a plus de nom");
        assert!(is_kept(&File::create(&path).unwrap()).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_neither_followed_nor_removed() {
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::write(other.path().join(HOLDER), "").unwrap();
        let link = dir.path().join(".iamapi-a1B2c3.tmp");
        std::os::unix::fs::symlink(other.path(), &link).unwrap();
        sweep(&[dir.path().to_owned()], true);
        assert!(link.is_symlink() && other.path().join(HOLDER).exists());
    }

    /// Le dossier est réel, mais le fichier qui le dit à nous mène ailleurs : ouvert, il ferait contacter un partage.
    #[cfg(unix)]
    #[test]
    fn a_link_in_the_place_of_the_holder_is_not_opened() {
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let target = other.path().join("cible");
        fs::write(&target, "").unwrap();
        let folder = dir.path().join(".iamapi-a1B2c3.tmp");
        fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&target, folder.join(HOLDER)).unwrap();
        sweep(&[dir.path().to_owned()], false);
        assert!(folder.exists(), "rien ne dit qu'il est à nous");
        // Une copie coupée ici part, même si ce que désigne le lien est tenu : personne ne l'a regardé.
        let held = File::create(&target).unwrap();
        assert!(is_kept(&held).unwrap());
        sweep(&[dir.path().to_owned()], true);
        assert!(!folder.exists() && target.exists());
    }
}
