//! Chemins d'une collection.

use crate::error::{Code, Error, Result};
use crate::files::{RESPONSE_TIME, within};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::iter::repeat;
use std::path::{Component, Path, PathBuf};

/// Noms à résoudre pour trouver un fichier, ceux de la cible des liens compris. Un vrai chemin en demande
/// quelques dizaines ; au-delà, c'est une boucle, ou une suite de liens faite pour bloquer l'application.
const MAX_NAMES: usize = 1_000;

/// Chemin relatif au dossier de la collection, avec `/` partout. Vide : ce dossier.
///
/// Il ne sort pas de la collection et désigne le même fichier sous Linux et sous Windows : ni `..`, ni chemin
/// absolu, ni lecteur, ni partage, ni flux NTFS, ni nom réservé. Les règles de Windows valent partout, car
/// une collection se partage. Les liens dépendent du disque : [`Collection`](super::Collection) les
/// contrôle à chaque usage.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RelPath(String);

impl RelPath {
    pub fn new(path: &str) -> Result<Self> {
        let path = Self(path.to_owned());
        path.check()?;
        Ok(path)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Élément de ce dossier, contrôlé comme par [`RelPath::new`].
    pub fn join(&self, name: &str) -> Result<Self> {
        let path = self.child(name);
        path.check()?;
        Ok(path)
    }

    /// Dernier nom du chemin.
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or_default()
    }

    /// Dossier qui le contient. Celui de la racine est elle-même.
    pub fn parent(&self) -> Self {
        let parent = self.0.rsplit_once('/').map(|(parent, _)| parent);
        Self(parent.unwrap_or_default().to_owned())
    }

    /// Élément trouvé dans ce dossier. Son nom n'est pas contrôlé : l'arbre montre aussi ceux que
    /// [`locate`] refusera.
    pub(super) fn child(&self, name: &str) -> Self {
        if self.0.is_empty() {
            return Self(name.to_owned());
        }
        Self(format!("{}/{name}", self.0))
    }

    pub(crate) fn depth(&self) -> usize {
        self.names().count()
    }

    fn names(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split('/').filter(|_| !self.0.is_empty())
    }

    pub(super) fn check(&self) -> Result<()> {
        for name in self.names() {
            if matches!(name, "" | "." | "..") {
                return Err(self.refused(Code::StoreOutside));
            }
            if !is_portable(name) {
                return Err(self.refused(Code::StoreName));
            }
        }
        Ok(())
    }

    pub(super) fn refused(&self, code: Code) -> Error {
        Error::new(code, [("path", self.0.clone())])
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Windows lit-il ce nom tel quel ? Il retire les points et les espaces de la fin, coupe à `:` et `\`, et
/// ouvre un périphérique pour `CON` comme pour `con.yml`.
pub(super) fn is_portable(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    let numbered = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    let is_port = numbered.is_some_and(|port| {
        matches!(
            port,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
    });
    let is_device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    );
    !name.contains([':', '\\', '\0']) && !name.ends_with(['.', ' ']) && !is_port && !is_device
}

/// Dossier de la collection, et de quoi voir qu'un autre a pris sa place.
#[derive(Clone)]
pub(super) struct Root {
    /// Dossier réel : ni lien, ni `..`.
    path: PathBuf,
    /// Où mène chaque dossier de ce chemin, du plus haut à la collection, s'il est un lien. D'un chemin réel,
    /// aucun ne l'est, sauf sous Windows un disque monté dans un dossier.
    links: Vec<Option<PathBuf>>,
}

/// Fait travailler un autre fil sur la collection du dossier `dir`. `TimedOut` si ce dossier ne répond pas.
///
/// C'est la seule façon d'obtenir un [`Root`] : aucun appelant ne peut oublier le délai.
pub(super) fn reach<T: Send + 'static>(
    dir: &Path,
    work: impl FnOnce(Root) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let dir = dir.to_owned();
    let answer = within(RESPONSE_TIME, move || work(Root::find(&dir)?));
    answer.unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()))
}

impl Root {
    fn find(dir: &Path) -> io::Result<Self> {
        let path = fs::canonicalize(dir)?;
        let links = from_top(&path).map(|dir| fs::read_link(dir).ok()).collect();
        Ok(Self { path, links })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `place`, le dossier lui-même ou un emplacement rendu par [`locate`], n'a-t-il toujours aucun lien ? À
    /// demander juste avant d'y toucher : un `git pull` a pu remplacer par un lien n'importe quel dossier du
    /// chemin, au-dessus de la collection compris.
    ///
    /// Du plus haut au plus bas, jusqu'au premier lien : lire ce qui est dessous le suivrait.
    pub fn still_holds(&self, place: &Path) -> bool {
        let links = self.links.iter().map(Option::as_deref);
        from_top(place)
            .zip(links.chain(repeat(None)))
            .all(|(dir, link)| fs::read_link(dir).ok().as_deref() == link)
    }

    /// Lit dans `dir`, si aucun lien n'y mène, avant comme après. `None` sinon : ce qui a été lu a pu venir d'ailleurs.
    ///
    /// Sous Windows, `dir` est tenu ouvert entre-temps : ni lui, ni un dossier qui le contient ne peut céder sa place à un
    /// lien, qui ferait contacter un partage réseau.
    pub fn read_in<T>(&self, dir: &Path, read: impl FnOnce() -> T) -> Option<T> {
        if !self.still_holds(dir) {
            return None;
        }
        // Un lien a pu arriver avant qu'il ne soit tenu, plus après.
        let held = hold(dir);
        if held.is_some() {
            return self.still_holds(dir).then(read);
        }
        let found = read();
        self.still_holds(dir).then_some(found)
    }
}

/// Tant que le fichier rendu reste ouvert, `dir` et les dossiers qui le contiennent ne changent pas de nom et ne
/// s'effacent pas. Ses fichiers, si.
#[cfg(windows)]
fn hold(dir: &Path) -> Option<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let mut options = File::options();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    options.open(dir).ok()
}

/// Personne d'autre n'y est contacté : rien à tenir.
#[cfg(unix)]
fn hold(_: &Path) -> Option<File> {
    None
}

fn from_top(place: &Path) -> impl Iterator<Item = &Path> {
    let dirs: Vec<_> = place.ancestors().collect();
    dirs.into_iter().rev()
}

/// Emplacement réel de `path` dans `root`. Aucun lien n'y reste : c'est ce chemin qu'il faut ouvrir.
///
/// Les liens sont lus un à un, jamais suivis : sous Windows, suivre celui qui mène à `\\serveur\partage`
/// suffit à lui envoyer une preuve du mot de passe de la session.
///
/// shortcut: un lien posé entre le dernier contrôle et l'ouverture est suivi, et un `git checkout` au même
/// instant y suffit. Cet intervalle est de quelques microsecondes, sauf sous Linux pour un lot de fichiers
/// ([`Root::read_in`]). Un partage réseau peut alors être contacté sous Windows, ou un fichier à nous créé dehors ; aucun n'y
/// est remplacé. Ce qui est lu ainsi est jeté si le lien est encore là au contrôle suivant : un programme qui le pose puis le
/// retire à temps fait passer le contenu du dehors pour celui de la collection. Ouvrir dossier par dossier (`openat`) si ce
/// cas compte.
pub(super) fn locate(root: &Root, path: &RelPath) -> Result<PathBuf> {
    // Lire un lien sous un dossier devenu lui-même un lien contacterait déjà le serveur où il mène.
    if !root.still_holds(&root.path) {
        return Err(path.refused(Code::StoreOutside));
    }
    follow(root, path, |place| fs::read_link(place).ok())
}

/// Comme [`locate`], dans un dossier que l'appelant vient de contrôler. `read_link` : où mène ce chemin, si
/// c'est un lien.
pub(super) fn follow(
    root: &Root,
    path: &RelPath,
    mut read_link: impl FnMut(&Path) -> Option<PathBuf>,
) -> Result<PathBuf> {
    path.check()?;
    let outside = || path.refused(Code::StoreOutside);
    let mut names = 0;
    let mut found = root.path.clone();
    let mut pending: Vec<OsString> = path.names().rev().map(OsString::from).collect();
    while let Some(name) = pending.pop() {
        names += 1;
        if names + pending.len() > MAX_NAMES || is_git(&name) {
            return Err(outside());
        }
        if name == ".." {
            if found == root.path || !found.pop() {
                return Err(outside());
            }
            continue;
        }
        found.push(name);
        let Some(target) = read_link(&found) else {
            continue;
        };
        found.pop();
        let mut target = target.as_path();
        if target.is_absolute() {
            target = strip_root(target, &root.path).ok_or_else(outside)?;
            root.path.clone_into(&mut found);
        }
        for part in target.components().rev() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => pending.push(part.as_os_str().into()),
                Component::Normal(name) if name.to_str().is_some_and(is_portable) => {
                    pending.push(name.into());
                }
                _ => return Err(outside()),
            }
        }
    }
    Ok(found)
}

/// Dossier interne de Git, son nom court sous Windows compris. Aucun fichier de la collection n'y est, et y
/// écrire abîmerait le dépôt.
fn is_git(name: &OsStr) -> bool {
    [".git", "git~1"]
        .iter()
        .any(|git| name.eq_ignore_ascii_case(git))
}

/// Suite d'un lien absolu qui reste dans `root`. Sous Windows, l'un et l'autre portent ou non `\\?\`, et la casse
/// ne compte pas. Une ressemblance de trop serait sans danger : la suite repart de `root`.
fn strip_root<'t>(target: &'t Path, root: &Path) -> Option<&'t Path> {
    let lower = |name: Component| name.as_os_str().to_string_lossy().to_lowercase();
    let mut rest = plain(target).components();
    for expected in plain(root).components() {
        let name = rest.next()?;
        if name != expected && !(cfg!(windows) && lower(name) == lower(expected)) {
            return None;
        }
    }
    Some(rest.as_path())
}

fn plain(path: &Path) -> &Path {
    let short = path.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    short.map_or(path, Path::new)
}
