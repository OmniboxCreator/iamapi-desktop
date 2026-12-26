//! Dossier de données de l'utilisateur : où il est, à qui il est lisible, et qui l'emploie (docs/05, « Données hors
//! collection »). Tout ce que l'application écrit de son propre chef est dedans, sauf les fichiers d'une collection.

use crate::api::Failure;
use iamapi_core::files;
use std::fs;
use std::fs::{File, Metadata, OpenOptions, TryLockError};
use std::io;
use std::io::Write;
#[cfg(windows)]
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// La démonstration n'a rien à faire dans les données de l'application.
const DEMO: &str = "iamapi-demo";

/// Fichier permanent. Sous Windows, il contient aussi la liste de droits donnée au dossier, avec son chemin.
const LOCK: &str = "verrou";

const JOURNAL: &str = "journal.txt";

/// Le journal ne grossit pas au-delà : la moitié la plus ancienne est retirée.
const MAX_JOURNAL: u64 = 1 << 20;
const MAX_LINE: usize = 4 << 10;

/// Dossier prêt, réservé à cette application tant que cette valeur existe.
pub struct DataDir {
    path: PathBuf,
    /// Aucune autre fenêtre ne l'emploie. Faux : ce disque n'a pas de verrou, rien ne le prouve.
    pub is_alone: bool,
    /// D'autres comptes peuvent peut-être le lire.
    pub shared: Option<Failure>,
    /// Le système le libère même si le processus est tué.
    #[cfg_attr(unix, expect(dead_code, reason = "tenu, jamais relu"))]
    lock: File,
}

#[derive(Debug)]
pub enum Refused {
    /// Une autre fenêtre l'emploie déjà.
    Busy,
    /// Lecture seule, accès refusé, ou un fichier porte ce nom.
    Unusable,
}

/// `None` : ni dossier portable, ni dossier personnel. Le même que celui de la commande, sauf pour la démonstration.
pub fn find() -> Option<PathBuf> {
    let dir = files::data_dir()?;
    Some(if cfg!(demo) {
        dir.with_file_name(DEMO)
    } else {
        dir
    })
}

impl DataDir {
    pub fn open(path: &Path) -> Result<Self, Refused> {
        let unusable = |_: io::Error| Refused::Unusable;
        files::create_private_dir(path).map_err(unusable)?;
        let mut lock = open_private(&path.join(LOCK)).map_err(unusable)?;
        let is_alone = match lock.try_lock() {
            Err(TryLockError::WouldBlock) => return Err(Refused::Busy),
            // Un système de fichiers sans verrou : mieux vaut démarrer que refuser.
            Err(TryLockError::Error(_)) => false,
            Ok(()) => true,
        };
        let shared = keep_private(path, &mut lock).err();
        let shared = shared.map(|_| Failure::ui("ui.data_shared"));
        Ok(Self {
            path: path.to_owned(),
            is_alone,
            shared,
            lock,
        })
    }

    /// Relit les droits du dossier, et les repose si un autre compte y a accès. Rend l'échec à signaler.
    ///
    /// Sous Linux, l'ouverture l'a déjà fait. Sous Windows, c'est un programme à lancer : après la première image.
    pub fn check(&self) -> Option<Failure> {
        #[cfg(windows)]
        if windows::keep(&self.path, &self.lock).is_err() {
            return Some(Failure::ui("ui.data_shared"));
        }
        None
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Une ligne du journal local, dans le dossier de données `dir`. `message` : sans secret ni contenu de requête. Un journal
/// impossible à écrire n'empêche rien.
pub fn journal(dir: &Path, message: &str) {
    let message = message.replace(['\n', '\r'], " ");
    let end = message.floor_char_boundary(MAX_LINE);
    let file = dir.join(JOURNAL);
    let size = fs::metadata(&file).map_or(0, |file| file.len());
    if size > MAX_JOURNAL {
        let text = fs::read(&file).unwrap_or_default();
        let _ = files::write_private(&file, &text[text.len() / 2..]);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let _ = append_private(&file)
        .and_then(|mut file| writeln!(file, "{} {}", now.as_secs(), &message[..end]));
}

/// Ouvre un fichier, créé lisible par son seul propriétaire.
pub fn open_private(path: &Path) -> io::Result<File> {
    private(OpenOptions::new().read(true).write(true), path)
}

pub fn append_private(path: &Path) -> io::Result<File> {
    private(OpenOptions::new().append(true), path)
}

fn private(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.open(path)
}

/// Ce qui reste d'un dossier quand il change de nom ou de place sur son disque : son numéro, et sa date de création, car ce
/// numéro peut resservir. Une copie en a d'autres. `None` : ce disque ne les donne pas.
pub fn identity(dir: &Path) -> Option<String> {
    let found = fs::metadata(dir).ok()?;
    let created = found.created().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let number = number(dir, &found).ok()?;
    Some(format!("{number:x}-{:x}", created.as_nanos()))
}

#[cfg(unix)]
fn number(_: &Path, found: &Metadata) -> io::Result<u64> {
    Ok(std::os::unix::fs::MetadataExt::ino(found))
}

#[cfg(windows)]
fn number(dir: &Path, _: &Metadata) -> io::Result<u64> {
    use std::os::windows::fs::OpenOptionsExt;
    // Sans lui, un dossier ne s'ouvre pas.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut options = OpenOptions::new();
    let options = options
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    Ok(winapi_util::file::information(&options.open(dir)?)?.file_index())
}

/// Sous Linux, relu à chaque démarrage. Un disque sans droits (clé USB en FAT) les refuse ou les ignore.
#[cfg(unix)]
fn keep_private(path: &Path, _: &mut File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = || Ok::<_, io::Error>(fs::metadata(path)?.permissions().mode() & 0o077);
    if mode()? != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    match mode()? {
        0 => Ok(()),
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

/// Sous Windows, un dossier jamais vu à cet endroit est rendu privé tout de suite. Pour les autres, voir
/// [`DataDir::check`] : lancer un programme du système prend 50 ms.
#[cfg(windows)]
fn keep_private(path: &Path, lock: &mut File) -> io::Result<()> {
    match windows::known(lock)?.starts_with(&windows::here(path)) {
        true => Ok(()),
        false => windows::restrict(path, lock),
    }
}

/// Liste de droits d'un dossier. Aucun paquet courant et maintenu n'en propose sans `unsafe` à nous (décembre 2026) :
/// `icacls` et `whoami` sont livrés avec Windows depuis toujours et n'exigent aucun droit.
#[cfg(windows)]
mod windows {
    use super::*;
    use std::env;
    use std::ffi::OsStr;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    /// Sinon une console noire s'affiche un instant.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Ce que [`restrict`] a gardé dans le verrou : le dossier, puis ses droits. Vide s'il n'est pas allé au bout.
    pub fn known(mut lock: &File) -> io::Result<Vec<u8>> {
        let mut known = Vec::new();
        lock.rewind()?;
        lock.read_to_end(&mut known)?;
        Ok(known)
    }

    pub fn here(dir: &Path) -> Vec<u8> {
        [dir.as_os_str().as_encoded_bytes(), b"\n"].concat()
    }

    /// Le dossier et sa liste de droits, telle que `icacls` l'affiche : la même qu'après [`restrict`], ou quelqu'un l'a
    /// changée. Une copie remise à la même place reprend les droits de son parent.
    fn now(dir: &Path) -> io::Result<Vec<u8>> {
        let rights = run("icacls.exe", &[dir.as_os_str()])?;
        Ok([here(dir), rights.into_bytes()].concat())
    }

    pub fn keep(dir: &Path, lock: &File) -> io::Result<()> {
        match now(dir)? == known(lock)? {
            true => Ok(()),
            false => restrict(dir, lock),
        }
    }

    /// Donne tout à l'utilisateur, à lui seul. Ce qui sera créé dedans en hérite.
    ///
    /// Le dossier se ferme d'abord, et ne se rouvre pas : un seul fichier peut refuser, s'il a été créé par un
    /// administrateur, et l'échec ne doit pas laisser tout le reste aux droits du dossier parent.
    pub fn restrict(dir: &Path, mut lock: &File) -> io::Result<()> {
        lock.set_len(0)?;
        let user = run(
            "whoami.exe",
            &["/user", "/fo", "csv", "/nh"].map(OsStr::new),
        )?;
        // "poste\nom","S-1-5-21-…"
        let id = user.trim().trim_end_matches('"').rsplit('"').next();
        let id = id.filter(|id| id.starts_with("S-1-"));
        let id = format!("*{}", id.ok_or(io::ErrorKind::InvalidData)?);
        let grant = format!("{id}:(OI)(CI)F");
        let icacls = |on: &Path, args: &[&str]| {
            let args = args.iter().map(OsStr::new);
            let args: Vec<_> = [on.as_os_str()].into_iter().chain(args).collect();
            run("icacls.exe", &args)
        };
        let close = || icacls(dir, &["/inheritance:r", "/grant:r", &grant]);
        close()?;
        let mut rights = now(dir)?;
        // Des droits donnés un par un à d'autres comptes : `/grant:r` ne remplace que ceux de l'utilisateur. Seul `/reset`
        // les retire, et il rend un instant les droits du parent, qui ne permettent pas toujours de refermer. Le
        // propriétaire, lui, le peut toujours.
        if String::from_utf8_lossy(&rights).matches(":(").count() > 1 {
            // Ce qui refuse ici refusera aussi plus bas, où cela se dit.
            let _ = icacls(dir, &["/setowner", &id, "/t", "/c", "/q"]);
            let reset = icacls(dir, &["/reset", "/q"]);
            close()?;
            reset?;
            rights = now(dir)?;
        }
        icacls(&dir.join("*"), &["/reset", "/t", "/c", "/q"])?;
        lock.rewind()?;
        lock.write_all(&rights)
    }

    /// Par son chemin absolu : un programme de même nom, posé à côté de l'exécutable, serait lancé à sa place.
    fn run(program: &str, args: &[&OsStr]) -> io::Result<String> {
        let system = env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
        let program = Path::new(&system).join("System32").join(program);
        let mut command = Command::new(program);
        let done = command
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        // Avec `/c`, `icacls` continue après un refus et rend 0 : seule la sortie d'erreur le dit.
        if !done.status.success() || !done.stderr.is_empty() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
