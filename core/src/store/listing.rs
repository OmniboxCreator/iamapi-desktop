//! Parcours du dossier : ce qu'il contient, sans ouvrir aucun fichier.

use super::path::{Root, follow, locate};
use super::{ENVIRONMENTS, MANIFEST, RelPath, SETTINGS, disk};
use crate::error::{Code, Error, Result};
use crate::{files, yaml};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, DirEntry};
use std::io;
use std::iter::successors;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Dossiers jamais lus, à tout niveau (D-PERF-05). `.git` est caché, donc écarté avec les autres.
pub(super) const SKIPPED: [&str; 2] = ["node_modules", "target"];

/// Niveaux de dossiers. Bruno s'arrête à 20.
pub(crate) const MAX_DEPTH: usize = 64;

/// Un chemin plus long compte pour plusieurs éléments : des liens peuvent le répéter.
const LONG_PATH: usize = 256;

pub(super) struct Limits {
    /// Fichiers et dossiers parcourus, de toute sorte.
    pub entries: usize,
    /// Noms résolus pour suivre les liens, tous différents au pire : 8 s sous Windows.
    pub names: usize,
    /// Octets des fichiers à lire, comptés autant de fois qu'un lien y mène.
    pub volume: u64,
    /// Valeurs lues dans ces fichiers. C'est d'elles que dépend le temps : un fichier de 3 Kio dont les alias
    /// recopient 240 000 valeurs prend 6 ms, un texte de 15 Mio 70 ms.
    pub values: usize,
}

/// Au-delà, ce n'est sans doute pas le bon dossier, ou ses liens sont faits pour épuiser la machine.
pub(super) const LIMITS: Limits = Limits {
    entries: 100_000,
    names: 500_000,
    volume: 256 << 20,
    values: 5_000_000,
};

impl Limits {
    /// Ce fichier passe la limite de volume ou de valeurs.
    pub fn too_much(&self, path: &RelPath) -> Error {
        let params = [
            ("path", path.to_string()),
            ("max", (self.volume >> 20).to_string()),
            ("values", self.values.to_string()),
        ];
        Error::new(Code::StoreTooMuch, params)
    }
}

/// Fichier ou dossier rencontré.
pub(super) struct Found {
    pub path: RelPath,
    /// Emplacement réel, ou la raison de ne pas y toucher.
    pub place: Result<PathBuf>,
    /// Octets d'un fichier.
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Found {
    /// Dossier réel qui le contient.
    pub fn dir(&self) -> Option<&Path> {
        self.place.as_ref().ok().map(|place| files::parent(place))
    }
}

pub(super) struct Listing {
    /// Chaque dossier, après celui qui le contient, et pourquoi son contenu manque.
    pub folders: Vec<(RelPath, Option<Error>)>,
    /// Emplacement réel de chaque dossier lu.
    pub places: HashMap<RelPath, PathBuf>,
    /// Fichiers `.yml`, dans l'ordre du disque.
    pub files: Vec<Found>,
}

struct Scan<'c> {
    root: &'c Root,
    ignored: &'c HashSet<String>,
    limits: &'c Limits,
    /// Dossiers à lire.
    pending: VecDeque<Found>,
    /// Emplacement réel de chaque dossier lu, pour reconnaître un lien qui ramène plus haut.
    places: HashMap<RelPath, PathBuf>,
    files: Vec<Found>,
    /// Où mène chaque chemin déjà lu pour suivre les liens du dossier en cours. Des liens voisins passent par les
    /// mêmes dossiers, et chaque lecture est un aller-retour sur un partage réseau.
    links: HashMap<PathBuf, Option<PathBuf>>,
    entries: usize,
    names: usize,
    volume: u64,
}

/// La collection entière.
pub(super) fn scan(root: &Root, ignored: &HashSet<String>, limits: &Limits) -> Result<Listing> {
    walk(root, ignored, limits, &RelPath::default(), |_| true)
}

/// Un seul dossier de l'arbre, et le `folder.yml` de ses sous-dossiers.
pub(super) fn level(
    root: &Root,
    ignored: &HashSet<String>,
    limits: &Limits,
    top: &RelPath,
) -> Result<Listing> {
    let is_hidden = |name: &str| name.starts_with('.') || SKIPPED.contains(&name);
    let mut above = successors(Some(top.clone()), |folder| Some(folder.parent())).take(top.depth());
    if above.any(|folder| is_hidden(folder.name()) || ignored.contains(folder.as_str())) {
        return Err(top.refused(Code::StoreOutside));
    }
    // `environments` n'est un dossier de l'arbre que s'il contient autre chose que des environnements.
    let is_opened = |folder: &RelPath| folder == top || folder.as_str() == ENVIRONMENTS;
    walk(root, ignored, limits, top, is_opened)
}

/// `is_opened` : ce dossier est à lire en entier. D'un autre, seul `folder.yml` compte.
fn walk(
    root: &Root,
    ignored: &HashSet<String>,
    limits: &Limits,
    top: &RelPath,
    is_opened: impl Fn(&RelPath) -> bool,
) -> Result<Listing> {
    let mut scan = Scan::new(root, ignored, limits);
    scan.enter(top)?;
    let mut folders = Vec::new();
    while let Some(Found { path, place, .. }) = scan.pending.pop_front() {
        let entries = place.and_then(|dir| {
            let entries = entries(root, &path, &dir, limits.entries)?;
            scan.places.insert(path.clone(), dir);
            Ok(entries)
        });
        let error = match entries {
            Err(error) if path == *top => return Err(not_listed(top, error)),
            Err(error) => Some(error),
            Ok(mut entries) => {
                scan.links.clear();
                if !is_opened(&path) {
                    entries.retain(|entry| entry.file_name() == SETTINGS);
                }
                entries
                    .iter()
                    .try_for_each(|entry| scan.add(&path, entry))?;
                None
            }
        };
        folders.push((path, error));
    }
    Ok(Listing {
        folders,
        places: scan.places,
        files: scan.files,
    })
}

/// Dossier supprimé, ou disque retiré depuis l'ouverture. Un chemin interdit garde sa raison.
fn not_listed(top: &RelPath, error: Error) -> Error {
    match error.code {
        _ if top.as_str().is_empty() => Error::new(Code::StoreNotCollection, []).caused_by(error),
        Code::StoreRead => top.refused(Code::StoreParentMissing).caused_by(error),
        _ => error,
    }
}

/// Contenu d'un dossier, dans l'ordre où Bruno le reçoit : Node trie les noms par octets sous Unix, et garde
/// sous Windows l'ordre du système, celui d'ici.
pub(super) fn entries(
    root: &Root,
    path: &RelPath,
    dir: &Path,
    max: usize,
) -> Result<Vec<DirEntry>> {
    if !root.still_holds(dir) {
        return Err(path.refused(Code::StoreOutside));
    }
    let entries = fs::read_dir(dir).and_then(|entries| entries.take(max + 1).collect());
    let mut entries: Vec<_> =
        entries.map_err(|error: io::Error| path.refused(Code::StoreRead).caused_by(error))?;
    if cfg!(unix) {
        entries.sort_by_cached_key(DirEntry::file_name);
    }
    Ok(entries)
}

impl<'c> Scan<'c> {
    fn new(root: &'c Root, ignored: &'c HashSet<String>, limits: &'c Limits) -> Self {
        Self {
            root,
            ignored,
            limits,
            pending: VecDeque::new(),
            places: HashMap::new(),
            files: Vec::new(),
            links: HashMap::new(),
            entries: 0,
            names: 0,
            volume: 0,
        }
    }

    /// Commence par `top`. De haut en bas, comme l'arbre : ce qu'il écarte ou montre vide, à cause d'un lien, ne s'ouvre
    /// pas ici non plus.
    fn enter(&mut self, top: &RelPath) -> Result<()> {
        let above = successors(Some(top.clone()), |folder| Some(folder.parent()));
        let above: Vec<_> = above.take(top.depth() + 1).collect();
        let mut place = PathBuf::new();
        for folder in above.into_iter().rev() {
            place = disk::exact(locate(self.root, &folder)?);
            if self.is_skipped(&place) {
                return Err(folder.refused(Code::StoreOutside));
            }
            if self.places.values().any(|above| *above == place) {
                return Err(folder.refused(Code::StoreLoop));
            }
            self.places.insert(folder, place.clone());
        }
        self.pending.push_back(Found {
            path: top.clone(),
            place: Ok(place),
            size: 0,
            modified: None,
        });
        Ok(())
    }

    /// Range un élément de `parent`, sauf s'il est sans intérêt pour l'arbre. Erreur : la collection est trop
    /// grosse.
    fn add(&mut self, parent: &RelPath, entry: &DirEntry) -> Result<()> {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let path = parent.child(&name);
        self.count(1 + path.as_str().len() / LONG_PATH)?;
        if name.starts_with('.') || self.ignored.contains(path.as_str()) {
            return Ok(());
        }
        let metadata = entry.metadata().ok();
        let is_link = metadata.as_ref().is_some_and(fs::Metadata::is_symlink);
        let place = match name {
            // Nom qui n'est pas en Unicode : `path` n'en est qu'une image.
            Cow::Owned(_) => Err(path.refused(Code::StoreName)),
            _ if is_link => self.follow(&path),
            _ => path.check().map(|()| entry.path()),
        };
        let metadata = match &place {
            Ok(real) if is_link => fs::metadata(real).ok(),
            _ => metadata,
        };
        let extension = Path::new(name.as_ref()).extension().unwrap_or_default();
        let is_yaml = extension.eq_ignore_ascii_case("yml");
        let is_dir = match &place {
            // Où mène ce lien, on ne va pas le voir.
            Err(_) if is_link => !is_yaml,
            _ => metadata.as_ref().is_some_and(fs::Metadata::is_dir),
        };
        if is_dir {
            self.add_folder(parent, path, place, is_link);
        } else if is_yaml && path.as_str() != MANIFEST {
            self.add_file(path, place, metadata);
        }
        Ok(())
    }

    fn count(&mut self, entries: usize) -> Result<()> {
        self.entries += entries;
        if self.entries <= self.limits.entries {
            return Ok(());
        }
        let max = self.limits.entries.to_string();
        Err(Error::new(Code::StoreTooMany, [("max", max)]))
    }

    /// Emplacement réel d'un lien.
    fn follow(&mut self, path: &RelPath) -> Result<PathBuf> {
        let max = self.limits.names;
        if self.names >= max {
            let params = [("path", path.to_string()), ("max", max.to_string())];
            return Err(Error::new(Code::StoreTooManyLinks, params));
        }
        follow(self.root, path, |place| {
            self.names += 1;
            let read = || fs::read_link(place).ok();
            let known = self.links.entry(place.to_owned()).or_insert_with(read);
            known.clone()
        })
    }

    fn add_file(&mut self, path: RelPath, place: Result<PathBuf>, metadata: Option<fs::Metadata>) {
        let size = metadata.as_ref().map_or(0, fs::Metadata::len);
        // Un fichier trop gros ne sera pas lu.
        if size <= yaml::MAX_BYTES as u64 {
            self.volume += size;
        }
        let place = place.and_then(|file| {
            if self.volume <= self.limits.volume {
                return Ok(file);
            }
            Err(self.limits.too_much(&path))
        });
        self.files.push(Found {
            path,
            place,
            size,
            modified: metadata.and_then(|file| file.modified().ok()),
        });
    }

    fn add_folder(
        &mut self,
        parent: &RelPath,
        path: RelPath,
        place: Result<PathBuf>,
        is_link: bool,
    ) {
        if SKIPPED.contains(&path.name()) || place.as_ref().is_ok_and(|dir| self.is_skipped(dir)) {
            return;
        }
        let place = place.and_then(|dir| {
            if path.depth() > MAX_DEPTH {
                let params = [("path", path.to_string()), ("max", MAX_DEPTH.to_string())];
                return Err(Error::new(Code::StoreTooDeep, params));
            }
            if !is_link {
                return Ok(dir);
            }
            let dir = disk::exact(dir);
            let above = successors(Some(parent.clone()), |folder| Some(folder.parent()));
            let mut above = above.take(path.depth());
            if above.any(|folder| self.places.get(&folder) == Some(&dir)) {
                return Err(path.refused(Code::StoreLoop));
            }
            Ok(dir)
        });
        self.pending.push_back(Found {
            path,
            place,
            size: 0,
            modified: None,
        });
    }

    /// Un lien ne fait pas lire non plus un dossier à écarter, ni ce qu'il contient. Bruno fait de même pour
    /// `node_modules`.
    fn is_skipped(&self, dir: &Path) -> bool {
        let inside = dir.strip_prefix(self.root.path()).unwrap_or(dir);
        inside
            .iter()
            .any(|name| SKIPPED.iter().any(|skipped| name == *skipped))
    }
}
