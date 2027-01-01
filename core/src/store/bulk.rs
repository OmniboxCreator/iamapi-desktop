//! Créer d'un coup un dossier et tout ce qu'il contient, pour un import ; en jeter plusieurs éléments, pour l'annuler.
//!
//! [`Collection::create`] relit le dossier à chaque élément : 1 000 requêtes au même endroit demanderaient 500 000 lectures.
//! Ici, tout s'écrit dans un dossier caché, qui ne prend son nom qu'une fois complet et posé sur le disque. Une panne en
//! route ne laisse donc rien dans l'arbre : ni fichier, ni dossier à moitié rempli.

use super::gesture::set_info;
use super::name::fold;
use super::place::{split_extension, take_name};
use super::rank;
use super::save::refused;
use super::tree;
use super::{Collection, ENVIRONMENTS, Hash, MANIFEST, RelPath, Rewritten, Writes, path};
use super::{identity, ignore};
use crate::error::{Code, Error, Result};
use crate::{files, yaml};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::iter::successors;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::thread;
use std::time::Duration;
use tempfile::TempDir;

/// Fils d'écriture. Là où chaque fichier attend le disque, ensemble ils n'attendent presque pas plus longtemps.
///
/// Sous Windows, l'antivirus relit chaque fichier neuf à sa fermeture, l'un après l'autre, et c'est lui qui prend presque tout le
/// temps, que l'on attende le disque ou non. Mesures dans docs/05, « Import de 10 000 requêtes ».
const WRITERS: usize = if IS_GROUPED { 32 } else { 128 };

/// Linux pose tout le volume d'un coup. 10 000 fichiers posés un à un : 1 300 attentes du disque, de 2 à 20 s selon ce qu'il fait
/// d'autre ; ensemble : 4 attentes, de 0,5 à 2 s.
const IS_GROUPED: bool = cfg!(target_os = "linux");

/// Attente avant de nommer le dossier : sous Windows, un antivirus tient un moment les fichiers qui viennent d'être écrits.
const HELD_WAIT: Duration = Duration::from_secs(10);

/// Fichier à créer, à cette place exacte : un nom déjà pris est une erreur.
pub struct NewFile {
    pub path: RelPath,
    pub value: Value,
}

/// Une écriture qui peut durer, suivie et arrêtée depuis un autre fil.
#[derive(Default)]
pub struct Progress {
    /// Fichiers écrits.
    pub written: AtomicUsize,
    /// Levé, elle s'arrête : `store.cancelled`, et il n'en reste rien.
    pub stop: AtomicBool,
}

/// Dossier entier et posé sur le disque, encore caché : il ne lui manque que son nom. L'abandonner l'efface.
pub struct StagedFolder {
    hidden: Hidden,
    created: Vec<Rewritten>,
}

impl StagedFolder {
    /// Où il est d'ici là. En prenant son nom, il reste le même pour le système : de quoi le reconnaître ensuite.
    pub fn path(&self) -> PathBuf {
        self.hidden.folder()
    }
}

impl Collection {
    /// Crée la collection `files` dans `root`, un dossier absent. Le premier est `opencollection.yml`.
    ///
    /// Rend aussi l'empreinte de chaque fichier, `iamapi.json` compris, en dernier : intact, il peut être retiré.
    pub fn init_with(root: &Path, files: &[NewFile]) -> Result<(Self, Vec<Rewritten>)> {
        Self::init_staged(root, Self::stage_new(root, files, &Progress::default())?)
    }

    /// Première moitié de [`Collection::init_with`] : tout écrire, à côté de `root`.
    pub fn stage_new(root: &Path, files: &[NewFile], progress: &Progress) -> Result<StagedFolder> {
        let parent = files::parent(root);
        fs::create_dir_all(parent).map_err(unwritten)?;
        let hidden = Hidden::new(parent).map_err(unwritten)?;
        let mut created = hidden.fill(&RelPath::default(), files, progress)?;
        // À côté de sa place définitive : les mêmes règles valent pour les deux. Refusé, ce sera refait, et dit, au premier secret.
        if let Ok(Some(rules)) = ignore::protect(&hidden.folder()) {
            created.push(Rewritten {
                path: RelPath::default().child(ignore::FILE),
                before: None,
                after: Hash::of(rules),
            });
        }
        Ok(StagedFolder { hidden, created })
    }

    /// Seconde moitié : la nommer, et l'ouvrir.
    pub fn init_staged(root: &Path, staged: StagedFolder) -> Result<(Self, Vec<Rewritten>)> {
        let StagedFolder {
            hidden,
            mut created,
        } = staged;
        hidden.name(root).map_err(|error| match error.kind() {
            ErrorKind::AlreadyExists | ErrorKind::DirectoryNotEmpty => {
                Error::new(Code::StoreExists, []).caused_by(error)
            }
            _ => unwritten(error),
        })?;
        let collection = Self::open(root)?;
        // Voir `init` : sans identité, la collection s'ouvre quand même.
        let _ = collection.ensure_id();
        if let Ok(identity) = fs::read(root.join(identity::FILE)) {
            created.push(Rewritten {
                path: RelPath::default().child(identity::FILE),
                before: None,
                after: Hash::of(identity),
            });
        }
        Ok((collection, created))
    }

    /// Crée un dossier et tout son contenu à la fin de celui qui le contient, ou un seul environnement. Le premier de
    /// `files` est le `folder.yml` de ce dossier ; tous les autres y sont.
    ///
    /// Rend chaque fichier créé, puis les voisins renumérotés, dont [`Rewritten::before`] n'est pas vide. Pas `iamapi.json`, s'il
    /// manquait : c'est l'identité de la collection, pas une partie de l'import. L'annuler ne doit pas la retirer.
    pub fn create_all(&self, files: &[NewFile]) -> Result<Vec<Rewritten>> {
        self.create_staged(files, self.stage(files, &Progress::default())?)
    }

    /// Première moitié de [`Collection::create_all`] : tout écrire, sauf le premier de `files`, qui dépend des voisins. Ne tient
    /// rien : des milliers de fichiers peuvent prendre du temps. `None` : un environnement, qui tient en un seul.
    pub fn stage(&self, files: &[NewFile], progress: &Progress) -> Result<Option<StagedFolder>> {
        let folder = files.first().map(|first| first.path.parent());
        let Some(folder) = folder.filter(|folder| folder.as_str() != ENVIRONMENTS) else {
            return Ok(None);
        };
        let dir = self.level_of_tree(&folder.parent())?.dir;
        self.check_holds(&folder, &dir)?;
        let hidden = Hidden::new(&dir).map_err(|error| refused(&folder, error))?;
        let created = hidden.fill(&folder, &files[1..], progress)?;
        Ok(Some(StagedFolder { hidden, created }))
    }

    /// Seconde moitié, courte : `staged` prend sa place.
    pub fn create_staged(
        &self,
        files: &[NewFile],
        staged: Option<StagedFolder>,
    ) -> Result<Vec<Rewritten>> {
        let Some(first) = files.first() else {
            return Ok(Vec::new());
        };
        self.whole(|writes| match staged {
            Some(staged) => self.name_folder(writes, first, staged),
            None => self.create_one_environment(writes, first),
        })
    }

    /// Comme [`Collection::trash_with`] pour chacun, en ne relisant un dossier qu'une fois si ses éléments se suivent. S'arrête au
    /// premier refus : ce qui était déjà parti l'est, le reste est en place.
    pub fn trash_all(
        &self,
        paths: &[RelPath],
        bin: impl Fn(&Path) -> io::Result<()>,
    ) -> Result<()> {
        let mut writes = self.lock();
        for near in paths.chunk_by(|a, b| a.parent() == b.parent()) {
            let level = self.level(&near[0].parent())?;
            let nodes = level.items.iter().chain(&level.environments);
            let known: HashSet<_> = nodes.map(|node| &node.path).collect();
            for path in near {
                let place = level.dir.join(path.name());
                if !known.contains(path) || path.as_str() == ENVIRONMENTS {
                    return Err(path.refused(Code::StoreMissing));
                }
                if fs::read_link(&place).is_ok() {
                    return Err(path.refused(Code::StoreLink));
                }
                self.discard(path, &place, &bin)?;
                writes.leave(&place, None);
            }
        }
        Ok(())
    }

    /// Noms qu'un nouvel élément de ce dossier ne peut pas prendre. Le dossier des environnements naît avec le premier.
    pub fn names(&self, folder: &RelPath) -> Result<Vec<String>> {
        let ignored = tree::ignored(&tree::manifest(&self.root)?.0);
        let within = |path: &String| {
            let rest = match folder.as_str() {
                "" => path.as_str(),
                folder => path.strip_prefix(folder)?.strip_prefix('/')?,
            };
            rest.split('/').next().map(str::to_owned)
        };
        // Un dossier qui prendrait ce nom disparaîtrait de l'arbre, en tout ou en partie.
        let ignored = ignored.iter().filter_map(within);
        let dir = path::locate(&self.root, folder)?;
        self.check_holds(folder, &dir)?;
        let entries = fs::read_dir(dir).and_then(|entries| {
            let name = |entry: io::Result<fs::DirEntry>| Ok(entry?.file_name());
            entries.map(name).collect::<io::Result<Vec<_>>>()
        });
        let entries = match entries {
            Err(error)
                if error.kind() == ErrorKind::NotFound && folder.as_str() == ENVIRONMENTS =>
            {
                Vec::new()
            }
            entries => entries
                .map_err(|error| folder.refused(Code::StoreParentMissing).caused_by(error))?,
        };
        let names = entries
            .iter()
            .map(|name| name.to_string_lossy().into_owned());
        Ok(names.chain(ignored).collect())
    }

    fn create_one_environment(
        &self,
        writes: &mut Writes,
        file: &NewFile,
    ) -> Result<Vec<Rewritten>> {
        let (stem, _) = split_extension(file.path.name(), false);
        let done = self.create_environment(writes, stem, file.value.clone())?;
        if done.path != file.path {
            // `whole` retire celui qui vient d'être créé.
            return Err(taken(&file.path));
        }
        let place = path::locate(&self.root, &file.path)?;
        let after = Hash::of(self.bytes(&file.path, &place)?);
        Ok(vec![Rewritten {
            path: done.path,
            before: None,
            after,
        }])
    }

    /// Écrit le `folder.yml`, dont le `seq` dépend des voisins, et donne au dossier préparé sa place dans `dir`.
    fn name_folder(
        &self,
        writes: &mut Writes,
        first: &NewFile,
        staged: StagedFolder,
    ) -> Result<Vec<Rewritten>> {
        let StagedFolder {
            hidden,
            mut created,
        } = staged;
        let dir = files::parent(hidden.dir.path()).to_owned();
        let folder = first.path.parent();
        let parent = folder.parent();
        let refused = |error| refused(&folder, error);
        let level = self.level_of_tree(&parent)?;
        let mut value = first.value.clone();
        let node = tree::describe(first.path.clone(), Ok(value.clone()));
        let ranks = rank::insert(&level.items, &node, &node.name, level.items.len());
        set_info(&mut value, "seq", ranks.own.into())?;
        let first = NewFile {
            path: first.path.clone(),
            value,
        };
        let mut done = hidden.fill(&folder, &[first], &Progress::default())?;
        done.append(&mut self.renumber(writes, ranks.others)?);
        let _lock = files::lock_dir(&dir).map_err(refused)?;
        // Le nom a été choisi avant : un autre programme a pu le prendre, à la casse près.
        let is_same = |name: &String| fold(name) == fold(folder.name());
        if level.dir != dir || self.names(&parent)?.iter().any(is_same) {
            return Err(taken(&folder));
        }
        self.check_holds(&parent, &dir)?;
        let place = dir.join(folder.name());
        hidden.name(&place).map_err(refused)?;
        // Rien au départ : ce n'est l'œuvre de personne d'autre.
        writes.moved.push((None, Some(place)));
        // Voir `write`.
        let _ = self.ensure_id();
        done.append(&mut created);
        Ok(done)
    }
}

/// La collection elle-même n'a pas pu s'écrire.
fn unwritten(error: io::Error) -> Error {
    let manifest = RelPath::default().child(MANIFEST);
    manifest.refused(Code::StoreWrite).caused_by(error)
}

fn taken(path: &RelPath) -> Error {
    let cause = io::Error::from(ErrorKind::AlreadyExists);
    path.refused(Code::StoreWrite).caused_by(cause)
}

/// Dossier en préparation, dans un autre qui le cache. Abandonné, il disparaît avec son contenu.
struct Hidden {
    /// Dit qu'il se remplit encore ([`files::sweep`]). Se ferme avant que le dossier ne s'efface.
    _holder: fs::File,
    dir: TempDir,
}

impl Hidden {
    fn new(dir: &Path) -> io::Result<Self> {
        let mut hidden = tempfile::Builder::new();
        let dir = hidden.prefix(".iamapi-").suffix(".tmp").tempdir_in(dir)?;
        let holder = files::creation(true)
            .create_new(true)
            .open(dir.path().join(files::HOLDER))?;
        if !files::is_kept(&holder)? {
            return Err(ErrorKind::WouldBlock.into());
        }
        let hidden = Self {
            _holder: holder,
            dir,
        };
        // Le dossier caché est réservé à son propriétaire ; celui-ci a les droits d'un dossier ordinaire.
        fs::create_dir(hidden.folder())?;
        Ok(hidden)
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("x")
    }

    /// Écrit ces fichiers, tous sous `top`, et attend qu'ils soient sur le disque.
    fn fill(
        &self,
        top: &RelPath,
        files: &[NewFile],
        progress: &Progress,
    ) -> Result<Vec<Rewritten>> {
        let folder = self.folder();
        let place = |path: &RelPath| {
            let names = path.as_str().split('/').skip(top.depth());
            names.fold(folder.clone(), |dir, name| dir.join(name))
        };
        // Dans l'ordre des chemins : un dossier vient avant ceux qu'il contient.
        let dirs: BTreeSet<_> = folders_of(files, top)?.iter().map(place).collect();
        for dir in &dirs {
            fs::create_dir_all(dir).map_err(|error| refused(top, error))?;
        }
        // Un seul n'a pas à attendre ce que d'autres programmes écrivent.
        let is_grouped = IS_GROUPED && files.len() > 1;
        let write = |file: &NewFile| {
            if progress.stop.load(Relaxed) {
                return Err(Error::new(Code::StoreCancelled, []));
            }
            let text = yaml::emit(&file.value)?;
            let written = write_new(&place(&file.path), text.as_bytes(), !is_grouped);
            written.map_err(|error| refused(&file.path, error))?;
            progress.written.fetch_add(1, Relaxed);
            Ok(Rewritten {
                path: file.path.clone(),
                before: None,
                after: Hash::of(&text),
            })
        };
        let created = in_parallel(files, write)?;
        match is_grouped {
            true => sync_volume(&folder).map_err(|error| refused(top, error))?,
            false => dirs.iter().for_each(|dir| files::sync(dir)),
        }
        Ok(created)
    }

    /// Donne son nom au dossier, si personne ne l'a pris. Un dossier vide peut être remplacé, et lui seul.
    fn name(self, place: &Path) -> io::Result<()> {
        files::while_held(HELD_WAIT, || take_name(&self.folder(), place))?;
        files::sync(files::parent(place));
        Ok(())
    }
}

/// Dossiers de ces fichiers, `top` compris. Tous doivent être sous lui.
fn folders_of(files: &[NewFile], top: &RelPath) -> Result<HashSet<RelPath>> {
    let mut dirs = HashSet::new();
    for file in files {
        file.path.check()?;
        let inside = file.path.as_str().strip_prefix(top.as_str());
        if !inside.is_some_and(|rest| top.depth() == 0 || rest.starts_with('/')) {
            return Err(file.path.refused(Code::StoreOutside));
        }
        let above = successors(Some(file.path.parent()), |dir| Some(dir.parent()));
        dirs.extend(above.take(file.path.depth() - top.depth()));
    }
    Ok(dirs)
}

fn write_new(place: &Path, bytes: &[u8], is_synced: bool) -> io::Result<()> {
    let mut file = files::creation(false).create_new(true).open(place)?;
    file.write_all(bytes)?;
    match is_synced {
        true => file.sync_all(),
        false => Ok(()),
    }
}

/// Attend que tout ce qui est écrit sur le volume de `dir` soit sur le disque.
#[cfg(target_os = "linux")]
fn sync_volume(dir: &Path) -> io::Result<()> {
    Ok(rustix::fs::syncfs(fs::File::open(dir)?)?)
}

/// Voir [`IS_GROUPED`].
#[cfg(not(target_os = "linux"))]
fn sync_volume(_: &Path) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

/// Applique `work` à chaque élément, sur plusieurs fils, et rend les résultats dans l'ordre, ou une des erreurs.
fn in_parallel<T: Sync, U: Send>(
    items: &[T],
    work: impl Fn(&T) -> Result<U> + Sync,
) -> Result<Vec<U>> {
    let size = items.len().div_ceil(WRITERS).max(1);
    let work = &work;
    thread::scope(|scope| {
        let parts = items.chunks(size);
        let writers = parts.map(|part| scope.spawn(move || part.iter().map(work).collect()));
        let writers: Vec<_> = writers.collect();
        let mut done = Vec::with_capacity(items.len());
        for writer in writers {
            let part: Result<Vec<U>> = match writer.join() {
                Ok(part) => part,
                Err(panic) => std::panic::resume_unwind(panic),
            };
            done.append(&mut part?);
        }
        Ok(done)
    })
}
