//! Écriture sûre : un fichier est remplacé en entier ou pas du tout.
//!
//! Le nouveau contenu est écrit dans un fichier temporaire du même dossier (`.iamapi-*.tmp`), forcé
//! sur le disque, puis renommé. Un échec ne touche pas la cible et retire le temporaire ; seul un
//! arrêt brutal peut en laisser un, que [`sweep`] retire.
//!
//! **Lien symbolique** : l'écriture est refusée quand la cible en est un. Le remplacer couperait le
//! lien à l'insu de l'utilisateur ; le suivre laisserait une collection reçue par Git faire écrire
//! hors de son dossier. Les dossiers parents, eux, peuvent être des liens.
//!
//! **Lecture seule** : refusée aussi, avec `PermissionDenied`. Sans ce contrôle, le renommage passerait
//! outre sous Unix, où il ne dépend que des droits du dossier.
//!
//! **Fichier tenu ouvert** : sous Windows, un programme qui ne partage pas la suppression (éditeur,
//! antivirus, sauvegarde) empêche le renommage, celui du temporaire compris. Il est retenté pendant une seconde.

mod data;
mod folder;
mod leftover;

pub(crate) use data::PORTABLE;
pub use data::{VAULT, data_dir};
#[cfg(test)]
pub(crate) use folder::wait_to_replace;
pub(crate) use folder::{FolderId, RESPONSE_TIME, within, within_each};
pub use leftover::sweep;
pub(crate) use leftover::{HOLDER, is_kept};

use std::borrow::Cow;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::NamedTempFile;

/// Attente d'un fichier tenu par un autre programme, et pause entre deux essais.
const HELD_WAIT: Duration = Duration::from_secs(1);
const HELD_PAUSE: Duration = Duration::from_millis(10);

/// Attente d'un dossier réservé par un autre de nos processus. Il le tient le temps d'écrire un fichier, mais peut le reprendre
/// aussitôt : sur un poste chargé, une seconde n'a pas toujours suffi pour passer entre deux.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// Remplace ou crée `path`. Un fichier existant garde ses droits et, si l'utilisateur en est membre, son
/// groupe. Son propriétaire devient celui qui écrit ; ses ACL ne sont pas reprises.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    stage(path, bytes)?.replace_if(|| Ok(true)).map(drop)
}

/// Comme [`write_atomic`], pour un fichier lisible par son seul propriétaire (D-SEC-03) : `0600`,
/// dossiers manquants créés en `0700`. Sous Windows, les droits sont ceux du dossier de données.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    create_private_dir(parent(path))?;
    prepare(path, |file| file.write_all(bytes), true, None)?
        .replace_if(|| Ok(true))
        .map(drop)
}

/// Windows rend un chemin réel sous la forme `\\?\C:\…`, que personne n'écrit. Le même, comme un utilisateur l'écrirait : c'est
/// sous cette forme que deux chemins se comparent.
pub fn plain(path: &Path) -> Cow<'_, Path> {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    let Some(short) = short else {
        return path.into();
    };
    match short.strip_prefix(r"UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")).into(),
        None => Path::new(short).into(),
    }
}

/// Chemin à montrer.
pub fn shown(path: &Path) -> String {
    plain(path).to_string_lossy().into_owned()
}

/// Contenu déjà sur le disque, sous un nom temporaire voisin de sa cible. Abandonné, il disparaît.
pub struct Staged {
    temporary: NamedTempFile,
    path: PathBuf,
}

/// Prépare le contenu de `path`, un fichier ordinaire : il ne reste qu'à le renommer.
pub fn stage(path: &Path, bytes: &[u8]) -> io::Result<Staged> {
    stage_like(path, bytes, None)
}

/// Comme [`stage`], pour un fichier neuf qui prend les droits et le groupe de `like`.
pub fn stage_like(path: &Path, bytes: &[u8], like: Option<&Path>) -> io::Result<Staged> {
    prepare(path, |file| file.write_all(bytes), false, like)
}

/// Copie un fichier reçu d'un serveur là où l'utilisateur l'a choisi, comme [`write_atomic`] mais de fichier à fichier :
/// sa taille ne compte pas. Sous Windows, il porte la marque Internet qu'y mettent les navigateurs.
pub fn save_received(received: &Path, path: &Path) -> io::Result<()> {
    let mut received = File::open(received)?;
    let staged = prepare(
        path,
        |file| io::copy(&mut received, file).map(drop),
        false,
        None,
    )?;
    #[cfg(windows)]
    {
        let mut mark = staged.temporary.path().as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        // Un disque qui ne sait pas la garder (clé USB en FAT) ne doit pas empêcher d'enregistrer.
        let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    staged.replace_if(|| Ok(true)).map(drop)
}

impl Staged {
    /// Met ce contenu à la place de la cible si `is_expected` l'accepte, juste avant le renommage et à
    /// chaque nouvel essai. Sinon rend `false`, sans rien changer.
    pub fn replace_if(self, is_expected: impl Fn() -> io::Result<bool>) -> io::Result<bool> {
        let done = while_held(HELD_WAIT, || {
            let accepted = is_expected()?;
            if accepted {
                // Plutôt que `persist` : sous Windows, `rename` remplace un fichier qu'un lecteur tient ouvert.
                fs::rename(self.temporary.path(), &self.path)?;
            }
            Ok(accepted)
        })?;
        sync_dir(&self.path);
        Ok(done)
    }

    /// Crée la cible. `AlreadyExists` si elle existe, même créée à l'instant par un autre processus.
    pub fn create(self) -> io::Result<()> {
        let mut pending = Some(self.temporary);
        while_held(HELD_WAIT, || {
            // Vide seulement une fois la cible créée.
            let Some(temporary) = pending.take() else {
                return Ok(());
            };
            let refused = temporary.persist_noclobber(&self.path).err();
            refused.map_or(Ok(()), |refused| {
                pending = Some(refused.file);
                Err(refused.error)
            })
        })?;
        sync_dir(&self.path);
        Ok(())
    }
}

/// Recommence pendant `wait` au plus, tant qu'un autre programme tient ce qu'il faut.
pub(crate) fn while_held<T>(
    wait: Duration,
    mut attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let deadline = Instant::now() + wait;
    loop {
        match attempt() {
            Err(error) if is_held(&error) && Instant::now() < deadline => {
                std::thread::sleep(HELD_PAUSE);
            }
            done => return done,
        }
    }
}

/// Verrou pris. Sous Windows, accès refusé, partage ou verrou : le code ne dit pas si c'est passager.
fn is_held(error: &io::Error) -> bool {
    let is_refused = matches!(error.raw_os_error(), Some(5 | 32 | 33));
    error.kind() == io::ErrorKind::WouldBlock || cfg!(windows) && is_refused
}

/// Réserve un dossier entre les processus qui passent par ici, tant que le fichier rendu reste ouvert.
/// Même tué, un processus le libère. Un système de fichiers sans verrou est accepté tel quel.
pub fn lock_dir(dir: &Path) -> io::Result<File> {
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match while_held(HELD_WAIT, || try_lock_dir(dir)) {
            Err(error) if is_locked(&error) && Instant::now() < deadline => {}
            done => return done,
        }
    }
}

/// Tenu par un autre à coup sûr. Un accès refusé, lui, peut l'être pour toujours : attendre plus n'y changerait rien.
fn is_locked(error: &io::Error) -> bool {
    let is_shared = matches!(error.raw_os_error(), Some(32 | 33));
    error.kind() == io::ErrorKind::WouldBlock || cfg!(windows) && is_shared
}

#[cfg(unix)]
fn try_lock_dir(dir: &Path) -> io::Result<File> {
    let dir = File::open(dir)?;
    match dir.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err(io::ErrorKind::WouldBlock.into()),
        _ => Ok(dir),
    }
}

/// Un dossier ne se verrouille pas : c'est un fichier que Windows n'ouvre qu'une fois, et efface à sa
/// fermeture. Un verrou sur le fichier visé empêcherait les autres programmes de le lire.
///
/// Une collection peut contenir un fichier, un dossier ou un lien de ce nom. Il est alors ouvert lui-même, sans
/// être suivi ni effacé, et sert de verrou.
#[cfg(windows)]
fn try_lock_dir(dir: &Path) -> io::Result<File> {
    use io::ErrorKind::{AlreadyExists, NotFound, PermissionDenied, WouldBlock};
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let lock = dir.join(".iamapi-verrou.tmp");
    let mut options = creation(false);
    options.create_new(true).share_mode(0);
    options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT);
    // Accès refusé : c'est aussi la réponse de Windows quand un dossier porte ce nom.
    let refused = match options.open(&lock) {
        Err(error) if matches!(error.kind(), AlreadyExists | PermissionDenied) => error,
        done => return done,
    };
    let mut options = OpenOptions::new();
    options.read(true).share_mode(0);
    // Le premier permet d'ouvrir un dossier.
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    options
        .open(&lock)
        .map_err(|error| match (error.kind(), refused.kind()) {
            // Libéré, donc effacé, à l'instant.
            (NotFound, AlreadyExists) => WouldBlock.into(),
            (NotFound, _) => refused,
            _ => error,
        })
}

fn sync_dir(path: &Path) {
    sync(parent(path));
}

/// Pose sur le disque les noms que contient `dir`. Les fichiers sont déjà en place, et certains systèmes de fichiers refusent
/// cette opération.
pub(crate) fn sync(dir: &Path) {
    #[cfg(unix)]
    let _ = File::open(dir).and_then(|dir| dir.sync_all());
    #[cfg(not(unix))]
    let _ = dir;
}

/// Crée `dir` et ses parents manquants en `0700`. Un dossier existant n'est pas modifié.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(dir)
}

/// Options d'ouverture d'un fichier à créer, réservé à son propriétaire si `private`.
pub(crate) fn creation(private: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if private { 0o600 } else { 0o666 });
    #[cfg(not(unix))]
    let _ = private;
    options
}

fn prepare(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    private: bool,
    like: Option<&Path>,
) -> io::Result<Staged> {
    let existing = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => {
            return Err(io::Error::other("la cible est un lien symbolique"));
        }
        Ok(metadata) if metadata.permissions().readonly() => {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            like.map(fs::metadata).transpose()?
        }
        Err(error) => return Err(error),
    };
    // Retiré du disque à sa libération, donc à chaque sortie en erreur.
    let mut temporary = loop {
        let mut made = tempfile::Builder::new();
        let made = made.prefix(leftover::PREFIX).suffix(leftover::SUFFIX);
        let made = made.make_in(parent(path), |name| {
            creation(private).create_new(true).open(name)
        })?;
        if is_kept(made.as_file())? {
            break made;
        }
    };
    #[cfg(unix)]
    if let Some(existing) = existing.filter(|_| !private) {
        let group = std::os::unix::fs::MetadataExt::gid(&existing);
        // Échoue si l'utilisateur n'est pas du groupe : le fichier prend alors le sien.
        let _ = std::os::unix::fs::fchown(temporary.as_file(), None, Some(group));
        // Déjà les bons sur un partage ou un disque FAT ouvert à tous, où seul root peut les changer.
        if temporary.as_file().metadata()?.permissions() != existing.permissions() {
            temporary
                .as_file()
                .set_permissions(existing.permissions())?;
        }
    }
    // Sous Windows, le seul droit à recopier serait « lecture seule », refusé plus haut.
    #[cfg(not(unix))]
    let _ = existing;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    Ok(Staged {
        temporary,
        path: path.to_owned(),
    })
}

/// Dossier qui contient `path`, `.` pour un nom seul.
pub(crate) fn parent(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        std::os::unix::fs::PermissionsExt::mode(&fs::metadata(path).unwrap().permissions()) & 0o777
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        let permissions = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn a_real_windows_path_is_shown_as_it_is_written() {
        for (real, written) in [
            (r"\\?\C:\notes\a.txt", r"C:\notes\a.txt"),
            (r"\\?\UNC\serveur\partage\a.txt", r"\\serveur\partage\a.txt"),
            (r"\\serveur\partage\a.txt", r"\\serveur\partage\a.txt"),
            ("/home/a/é.txt", "/home/a/é.txt"),
        ] {
            assert_eq!(shown(Path::new(real)), written);
        }
    }

    #[test]
    fn creates_then_replaces_and_leaves_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("requête.yml");

        write_atomic(&path, b"un contenu assez long").unwrap();
        write_atomic(&path, b"court").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"court");
        assert_eq!(names(dir.path()), ["requête.yml"]);
    }

    #[test]
    fn a_received_file_is_copied_byte_for_byte_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let (received, path) = (dir.path().join("reçu"), dir.path().join("choisi.json"));
        let bytes: Vec<u8> = (0..300_000_u32).flat_map(u32::to_le_bytes).collect();
        fs::write(&received, &bytes).unwrap();
        fs::write(&path, "ancien").unwrap();

        save_received(&dir.path().join("absent"), &path).unwrap_err();
        // Lire un dossier échoue une fois la copie commencée, comme un disque plein.
        #[cfg(unix)]
        save_received(dir.path(), &path).unwrap_err();
        assert_eq!(fs::read(&path).unwrap(), b"ancien");
        assert_eq!(names(dir.path()), ["choisi.json", "reçu"]);

        save_received(&received, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(names(dir.path()), ["choisi.json", "reçu"]);
        #[cfg(windows)]
        assert_eq!(
            fs::read_to_string(dir.path().join("choisi.json:Zone.Identifier")).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\n"
        );
    }

    #[test]
    fn a_failed_replacement_keeps_the_target_and_removes_the_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cible");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("contenu"), "intact").unwrap();

        for write in [write_atomic, write_private] {
            write(&path, b"nouveau").unwrap_err();
        }

        assert_eq!(names(dir.path()), ["cible"]);
        assert_eq!(fs::read(path.join("contenu")).unwrap(), b"intact");
    }

    /// Un lecteur voit l'ancien contenu ou le nouveau, jamais un mélange ni un fichier vide. Sous
    /// Windows, le remplacement doit aussi réussir pendant que le lecteur tient le fichier ouvert.
    #[test]
    fn a_reader_never_sees_a_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fichier");
        let versions = [vec![b'a'; 300_000], vec![b'b'; 200_000]];
        write_atomic(&path, &versions[0]).unwrap();
        let done = AtomicBool::new(false);

        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut reads = 0;
                while !done.load(Ordering::Relaxed) || reads == 0 {
                    assert!(versions.contains(&fs::read(&path).unwrap()));
                    reads += 1;
                }
            });
            let written = (0..200).try_for_each(|i| write_atomic(&path, &versions[i % 2]));
            done.store(true, Ordering::Relaxed);
            reader.join().unwrap();
            written.unwrap();
        });
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_refused_and_left_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let (target, link) = (dir.path().join("ailleurs"), dir.path().join("lien"));
        fs::write(&target, "intact").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let dangling = dir.path().join("orphelin");
        std::os::unix::fs::symlink(dir.path().join("absent"), &dangling).unwrap();

        for write in [write_atomic, write_private] {
            write(&link, b"nouveau").unwrap_err();
            write(&dangling, b"nouveau").unwrap_err();
        }

        assert_eq!(fs::read(&target).unwrap(), b"intact");
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(names(dir.path()), ["ailleurs", "lien", "orphelin"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_existing_file_keeps_its_mode_and_a_new_one_follows_the_umask() {
        let dir = tempfile::tempdir().unwrap();
        let (script, new, plain) = (
            dir.path().join("script"),
            dir.path().join("nouveau"),
            dir.path().join("témoin"),
        );
        fs::write(&script, "").unwrap();
        set_mode(&script, 0o751);
        fs::write(&plain, "").unwrap();

        write_atomic(&script, b"x").unwrap();
        write_atomic(&new, b"x").unwrap();

        assert_eq!(mode(&script), 0o751);
        assert_eq!(mode(&new), mode(&plain));
    }

    /// Comme une écriture ordinaire, et comme sous Windows : renommer ne contourne pas la protection.
    #[test]
    fn a_read_only_file_is_refused_and_left_as_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("protégé");
        fs::write(&path, "intact").unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut locked = writable.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked).unwrap();

        for write in [write_atomic, write_private] {
            let refused = write(&path, b"nouveau").unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        }

        assert_eq!(fs::read(&path).unwrap(), b"intact");
        assert_eq!(names(dir.path()), ["protégé"]);
        fs::set_permissions(&path, writable).unwrap();
        write_atomic(&path, b"nouveau").unwrap();
    }

    /// Sans second groupe, il n'y a rien à vérifier : l'utilisateur ne peut pas en donner un autre.
    #[cfg(unix)]
    #[test]
    fn an_existing_file_keeps_its_group() {
        use std::os::unix::fs::{MetadataExt, chown};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("équipe");
        fs::write(&path, "").unwrap();
        let own = fs::metadata(&path).unwrap().gid();
        let groups = std::process::Command::new("id").arg("-G").output().unwrap();
        let groups = String::from_utf8(groups.stdout).unwrap();
        let mut groups = groups.split_whitespace().map(|gid| gid.parse().unwrap());
        let Some(team) = groups.find(|gid| *gid != own) else {
            return;
        };
        chown(&path, None, Some(team)).unwrap();
        set_mode(&path, 0o660);

        write_atomic(&path, b"x").unwrap();

        assert_eq!(fs::metadata(&path).unwrap().gid(), team);
        assert_eq!(mode(&path), 0o660);
    }

    #[cfg(unix)]
    #[test]
    fn a_private_file_and_its_new_folders_are_for_the_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        set_mode(dir.path(), 0o755);
        let path = dir.path().join("iamapi/données/coffre");

        write_private(&path, b"1").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&dir.path().join("iamapi")), 0o700);
        assert_eq!(mode(&dir.path().join("iamapi/données")), 0o700);
        assert_eq!(mode(dir.path()), 0o755);

        set_mode(&path, 0o644);
        write_private(&path, b"2").unwrap();
        assert_eq!(mode(&path), 0o600, "droits trop larges resserrés");
    }

    /// Un autre processus écrit fichier sur fichier : le verrou se libère, mais plus tard qu'un simple fichier tenu.
    #[test]
    fn a_folder_reserved_for_longer_than_a_held_file_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let held = lock_dir(dir.path()).unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| lock_dir(dir.path()));
            std::thread::sleep(HELD_WAIT + Duration::from_millis(500));
            drop(held);
            waiting.join().unwrap().unwrap();
        });
    }

    #[test]
    fn a_bare_file_name_is_written_in_the_current_folder() {
        assert_eq!(parent(Path::new("fichier")), Path::new("."));
        assert_eq!(parent(Path::new("a/fichier")), Path::new("a"));
    }
}
