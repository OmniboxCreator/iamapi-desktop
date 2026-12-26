//! Reconnaître un dossier, et ne pas attendre celui qui ne répond plus.

use std::fs::{self, Metadata};
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Ce qui reste d'un dossier quand il change de nom sur son disque : son numéro, et sa date de création, car ce numéro
/// peut resservir aussitôt. Une copie en a d'autres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderId {
    disk: u64,
    number: u64,
    /// `None` : ce disque ne la donne pas.
    created: Option<SystemTime>,
}

impl FolderId {
    /// Un lien n'est pas suivi : il peut mener à un partage réseau.
    pub fn of(dir: &Path) -> io::Result<Self> {
        let found = fs::symlink_metadata(dir)?;
        let (disk, number) = place(dir, &found)?;
        let created = found.created().ok();
        Ok(Self {
            disk,
            number,
            created,
        })
    }

    /// À garder d'une session à l'autre, donc sans le disque, dont le numéro change à chaque démarrage. `None` sans date de
    /// création : un dossier effacé et celui qui a repris son numéro seraient alors le même.
    pub fn lasting(&self) -> Option<String> {
        let created = self.created?.duration_since(UNIX_EPOCH).ok()?;
        Some(format!("{:x}-{:x}", self.number, created.as_nanos()))
    }
}

#[cfg(unix)]
fn place(_: &Path, found: &Metadata) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Ok((found.dev(), found.ino()))
}

#[cfg(windows)]
fn place(dir: &Path, _: &Metadata) -> io::Result<(u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    // Le premier permet d'ouvrir un dossier.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let mut options = fs::OpenOptions::new();
    options.access_mode(0);
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let found = winapi_util::file::information(&options.open(dir)?)?;
    Ok((found.volume_serial_number(), found.file_index()))
}

/// Réponse attendue d'un dossier. L'exigence est de 2 s, écran compris (D-PERF-05).
pub(crate) const RESPONSE_TIME: Duration = Duration::from_millis(1500);

/// Fait travailler un autre fil. S'il ne répond pas à temps, il est abandonné : rien n'interrompt un appel
/// système bloqué sur un partage réseau.
pub(crate) fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    within_each(limit, [work]).pop().flatten()
}

/// Comme [`within`], tous à la fois : celui qui se tait ne retarde pas les autres.
pub(crate) fn within_each<T: Send + 'static, W: FnOnce() -> T + Send + 'static>(
    limit: Duration,
    works: impl IntoIterator<Item = W>,
) -> Vec<Option<T>> {
    let start = |work: W| {
        let ((begin, begun), (answer, answered)) = (channel(), channel());
        let started = thread::Builder::new().spawn(move || {
            let _ = begin.send(Instant::now());
            let _ = answer.send(work());
        });
        started.is_ok().then_some((begun, answered))
    };
    let started: Vec<_> = works.into_iter().map(start).collect();
    let wait = |started: Option<(Receiver<Instant>, Receiver<T>)>| {
        let (begun, answered) = started?;
        // Compté depuis le début du travail : sur un poste chargé, un fil neuf attend son tour une demi-seconde et plus.
        let left = limit.saturating_sub(begun.recv().ok()?.elapsed());
        answered.recv_timeout(left).ok()
    };
    started.into_iter().map(wait).collect()
}

/// À appeler avant d'effacer `dir` pour en créer un autre à sa place. Recréé aussitôt, celui-ci reprend souvent son numéro, et
/// sa date de création, qui avance par pas de quelques millisecondes : ce serait le même dossier.
#[cfg(test)]
pub(crate) fn wait_to_replace(dir: &Path) {
    let created = |dir: &Path| fs::metadata(dir).unwrap().created().unwrap();
    let witness = || tempfile::tempdir_in(dir.parent().unwrap()).unwrap();
    while created(witness().path()) == created(dir) {
        thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_keeps_its_identity_under_another_name_and_a_new_one_does_not_get_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::create_dir(path("a")).unwrap();
        let first = FolderId::of(&path("a")).unwrap();
        assert!(first.lasting().is_some());

        fs::rename(path("a"), path("b")).unwrap();
        assert_eq!(FolderId::of(&path("b")).unwrap(), first);

        fs::create_dir(path("a")).unwrap();
        let second = FolderId::of(&path("a")).unwrap();
        assert_ne!(second, first);
        assert_ne!(second.lasting(), first.lasting());
    }

    /// Le numéro d'un dossier effacé ressert : ext4 donne souvent le même au suivant.
    #[test]
    fn a_folder_that_reuses_a_number_is_another_one() {
        let created = |seconds| FolderId {
            disk: 1,
            number: 2,
            created: Some(UNIX_EPOCH + Duration::from_secs(seconds)),
        };
        assert_ne!(created(1), created(2));
        assert_ne!(created(1).lasting(), created(2).lasting());
        let undated = FolderId {
            created: None,
            ..created(1)
        };
        assert_eq!(undated.lasting(), None);
    }

    #[test]
    fn a_silent_work_does_not_hold_back_the_others() {
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        // Bien plus que le délai, mais pas pour toujours : sans délai, le test échoue au lieu de se bloquer.
        let silent = move || blocked.recv_timeout(Duration::from_secs(20)).is_ok();
        let works: [Box<dyn FnOnce() -> bool + Send>; 3] =
            [Box::new(|| true), Box::new(silent), Box::new(|| false)];
        let answers = within_each(Duration::from_secs(5), works);
        drop(release);
        assert_eq!(answers, [Some(true), None, Some(false)]);
    }
}
