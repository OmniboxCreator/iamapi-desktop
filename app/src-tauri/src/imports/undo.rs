//! Annuler un import : jeter ce qu'il a créé, sauf ce que quelqu'un a modifié depuis, et ses secrets avec.
//!
//! Le disque fait foi, pas l'arbre montré : un fichier ajouté à l'instant, ou que l'arbre ne montre pas (`.git`), garde le dossier
//! qui le contient. **Le moins d'éléments possible** : un dossier intact part entier. Chacun est un appel à la corbeille du
//! système, et l'utilisateur les y retrouve sous leur nom.
//!
//! **Un brouillon garde sa place**, même sans fichier : disparu, son dossier reste ; jamais enregistré, la collection que l'import a
//! créée. Rien ne part sans se dire : ce qui a été renommé hors de l'application se reconnaît à son contenu, et reste. Ce que quelqu'un
//! a supprimé, lui, n'a plus que des secrets à oublier.

use super::{Arrived, gone};
use crate::api::*;
use crate::collections::{MANIFEST, Space};
use crate::data;
use crate::db::Change;
use crate::documents::file_of;
use crate::gestures::{Thrown, alone};
use crate::routes::rerouted;
use crate::shell::{Shell, hold};
use iamapi_core::error::Code;
use iamapi_core::store::{Collection as Store, Hash, RelPath as StorePath};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, FileType};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::thread;
use std::time::Duration;

const SETTINGS: &str = "folder.yml";
const IDENTITY: &str = "iamapi.json";
const IGNORE: &str = ".gitignore";
const ENVIRONMENTS: &str = "environments";

/// Sous Windows, une surveillance qui vient de s'arrêter tient encore un instant le dossier.
const ATTEMPTS: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

/// Tri de ce qu'il y a dans la collection.
struct Sorting<'a> {
    root: &'a Path,
    store: &'a Store,
    made: &'a HashMap<String, Hash>,
    is_new: bool,
    /// Fichiers dont un document ouvert a un brouillon, et que le tri n'a pas encore vus.
    drafts: BTreeSet<String>,
    /// Fichiers de l'import qui sont à leur place.
    seen: HashSet<String>,
    /// Éléments que l'import ne connaît pas.
    strangers: Vec<String>,
    /// Éléments intacts, un dossier plutôt que son contenu.
    thrown: Vec<StorePath>,
    kept: Vec<RelPath>,
}

/// Ce que l'annulation retire, puis ce qui reste.
enum Sorted {
    /// La collection entière, que l'import a créée et où rien n'a changé.
    Whole,
    Parts(Thrown, Vec<RelPath>),
}

impl Shell {
    /// Pendant qu'il s'écrit : l'écriture s'arrête, `import_apply` rejette avec `ui.cancelled`, et il n'en reste rien. Trop tard, il
    /// s'annule comme un import fini.
    pub fn import_undo(self: &Arc<Self>, plan: ImportId) -> Result<Vec<RelPath>, Failure> {
        let writing = hold(&self.imports).writing.clone();
        let writing = writing.filter(|(id, _)| *id == plan);
        if let Some((_, progress)) = &writing {
            progress.stop.store(true, Relaxed);
        }
        let _alone = hold(&self.importing);
        let done = hold(&self.imports).done.clone();
        let arrived = match done.filter(|done| done.id == plan) {
            Some(arrived) => arrived,
            None if writing.is_some() => return Ok(Vec::new()),
            None => return Err(gone()),
        };
        let space = self.space(&arrived.collection)?;
        // Un enregistrement en cours finit d'abord, et rien ne change ensuite.
        let still = alone(&space.moving);
        self.still_open(&space)?;
        let kept = match self.sorted(&space, &arrived)? {
            Sorted::Whole => {
                self.trash_collection(&space)?;
                Vec::new()
            }
            Sorted::Parts(thrown, kept) => {
                self.throw(&space, still, thrown)?;
                kept
            }
        };
        hold(&self.imports).done = None;
        Ok(kept)
    }

    fn sorted(&self, space: &Space, arrived: &Arrived) -> Result<Sorted, Failure> {
        let (store, drafts): (_, BTreeSet<_>) = {
            let inside = self.ready(space)?;
            // Jamais enregistré, un document n'a de place que dans la collection.
            let place = |kind, path: Option<StorePath>| match path {
                Some(path) => file_of(kind, &path).map(|file| file.to_string()).ok(),
                None => Some(MANIFEST.to_owned()),
            };
            let open = inside.docs.values();
            let open = open.filter(|doc| doc.state() != DocState::Saved);
            let open = open.filter_map(|doc| {
                let file = place(doc.kind, doc.path.clone())?;
                // Un onglet qui montre encore ce que l'import avait écrit n'a rien à garder.
                let made = arrived.made.get(&file);
                let is_as_made = doc.remains().is_some_and(|hash| made == Some(&hash));
                (!is_as_made).then_some(file)
            });
            let kept = inside.waiting.values().filter(|row| row.draft.is_some());
            let kept = kept.filter_map(|row| {
                let path = row.path.as_deref().map(StorePath::new).transpose();
                place(row.kind, path.ok()?)
            });
            (Arc::clone(inside.store()?), open.chain(kept).collect())
        };
        let root = space.root.as_deref().unwrap_or(Path::new(""));
        if drafts.is_empty() && arrived.is_deleted(root) {
            return Ok(Sorted::Whole);
        }
        let mut sorting = Sorting {
            root,
            store: &store,
            made: &arrived.made,
            is_new: arrived.is_new,
            drafts,
            seen: HashSet::new(),
            strangers: Vec::new(),
            thrown: Vec::new(),
            kept: Vec::new(),
        };
        if sorting.folder("") && arrived.is_new {
            return Ok(Sorted::Whole);
        }
        let gone = sorting.deleted();
        let thrown = Thrown {
            paths: sorting.thrown,
            gone,
            forgets: arrived.has_secrets,
        };
        Ok(Sorted::Parts(thrown, sorting.kept))
    }

    /// shortcut: tuée entre la corbeille et SQLite, la collection revient « injoignable » au démarrage, et ses secrets restent au
    /// coffre sans que rien ne les cite. Noter ce geste comme les autres si le cas se présente.
    fn trash_collection(self: &Arc<Self>, space: &Arc<Space>) -> Result<(), Failure> {
        let root = space.root.as_deref().unwrap_or(Path::new(""));
        // À l'ouverture, un autre fil le demande peut-être encore ; une fois ce dossier parti, plus personne ne le dirait. Un coffre
        // que rien n'a ouvert, lui, n'a pas de secret de cet import.
        let mut owner = None;
        if self.if_open(|_| ()).is_some() {
            // Refusé avant de rien jeter : un secret encore en route arriverait après coup, sans que rien ne le cite.
            self.settle_first()?;
            owner = self.owner(space).ok();
        }
        *hold(&space.watcher) = None;
        let is_gone = (0..ATTEMPTS).any(|attempt| {
            if attempt > 0 {
                thread::sleep(PAUSE);
            }
            let _ = self.host.trash(root);
            fs::symlink_metadata(root).is_err()
        });
        if !is_gone {
            self.watch_again(space);
            let path = root.display().to_string();
            return Err(Failure::ui(Code::StoreNoTrash.as_str()).with("path", path));
        }
        {
            let mut inside = space.lock();
            let ids: Vec<_> = inside
                .docs
                .keys()
                .chain(inside.waiting.keys())
                .cloned()
                .collect();
            ids.iter()
                .for_each(|id| self.drop_document(&mut inside, id));
        }
        if let Some(owner) = owner {
            let all = |scope: &str, name: &str| Some((scope.to_owned(), name.to_owned()));
            if let Some(Err(error)) = self.if_open(|vault| vault.transfer(&owner, None, all)) {
                self.fail(error.into());
            }
        }
        // Un envoi qui finit de s'arrêter la tient encore.
        space.jar.clear();
        hold(&space.tokens).clear();
        self.keep([Ok(Change::no_collection(root))]);
        hold(&self.spaces).retain(|other| !Arc::ptr_eq(other, space));
        Ok(())
    }
}

impl Sorting<'_> {
    /// Vrai : ce dossier et tout son contenu viennent de l'import, et rien n'y a changé.
    fn folder(&mut self, path: &str) -> bool {
        let Ok(entries) = fs::read_dir(self.root.join(path)) else {
            return false;
        };
        // L'import a écrit les réglages de chaque dossier qu'il a créé : les autres étaient là avant lui.
        let is_made = |path: &str| self.made.contains_key(&format!("{path}/{SETTINGS}"));
        let mut is_whole = ["", ENVIRONMENTS].contains(&path) || is_made(path);
        let mut own = Vec::new();
        for entry in entries {
            let entry = entry.and_then(|entry| Ok((entry.file_name(), entry.file_type()?)));
            let Ok((name, kind)) = entry else {
                is_whole = false;
                continue;
            };
            let name = name.to_string_lossy();
            let path = match path {
                "" => name.to_string(),
                folder => format!("{folder}/{name}"),
            };
            match self.is_intact(&path, kind) {
                // Ni réglages d'un dossier, ni place des environnements, ni ce qui va à la collection : ils partent avec le dossier, ou pas
                // du tout.
                true if ![SETTINGS, MANIFEST, IDENTITY, IGNORE, ENVIRONMENTS].contains(&&*name) => {
                    own.extend(StorePath::new(&path));
                }
                true => {}
                false => is_whole = false,
            }
        }
        is_whole &= !self.holds_a_lone_draft(path);
        if !is_whole || path == ENVIRONMENTS {
            self.thrown.extend(own);
        }
        is_whole
    }

    /// Reste-t-il un brouillon dont le fichier n'est plus dans ce dossier ? Tout ce qu'il contient a déjà été vu.
    fn holds_a_lone_draft(&mut self, path: &str) -> bool {
        let is_inside = |file: &str| path.is_empty() || rerouted(file, path, "").is_some();
        let lone = self.drafts.iter().filter(|file| is_inside(file));
        let lone: Vec<_> = lone.cloned().collect();
        for file in &lone {
            self.drafts.remove(file);
            // Dans une collection qui existait, seul ce qui vient de l'import se dit.
            if self.is_new || self.made.contains_key(file) {
                self.kept.push(element_of(file));
            }
        }
        !lone.is_empty()
    }

    /// Ce qui manque à sa place a pu être renommé hors de l'application : à dire, sinon l'import passerait pour annulé. Rend ce qui a
    /// été supprimé, un dossier plutôt que son contenu.
    ///
    /// shortcut: sorti de la collection, un élément passe pour supprimé, et ses secrets s'oublient. Le demander d'abord si le cas se
    /// présente.
    fn deleted(&mut self) -> Vec<(DocKind, String)> {
        let made = self.made.iter();
        let mut lost: HashMap<_, _> = made
            .filter(|(path, _)| !self.seen.contains(*path))
            .collect();
        if lost.is_empty() {
            return Vec::new();
        }
        let contents = lost.values().map(|hash| **hash).collect();
        let mut elsewhere = HashSet::new();
        for path in std::mem::take(&mut self.strangers) {
            let mut found = HashSet::new();
            self.find_in(&path, &contents, &mut found);
            if !found.is_empty() && !self.is_new {
                self.kept.push(RelPath(path));
            }
            elsewhere.extend(found);
        }
        let kept: HashSet<_> = self.kept.iter().cloned().collect();
        lost.retain(|path, hash| {
            let is_absent = |error: std::io::Error| error.kind() == ErrorKind::NotFound;
            let is_deleted = fs::symlink_metadata(self.root.join(path)).is_err_and(is_absent);
            if !is_deleted {
                // Dans un dossier qui ne se laisse pas lire.
                self.kept.push(element_of(path));
            }
            is_deleted && !elsewhere.contains(*hash) && !kept.contains(&element_of(path))
        });
        elements_of(&lost.into_keys().collect(), self.made)
    }

    /// Ceux de ces contenus que porte cet élément, ou ce qu'il contient. Aucun lien n'est suivi, et ni `.git` ni `node_modules` n'est
    /// à lire.
    fn find_in(&self, path: &str, contents: &HashSet<Hash>, found: &mut HashSet<Hash>) {
        let name = path.rsplit('/').next().unwrap_or_default();
        if name.starts_with('.') || name == "node_modules" {
            return;
        }
        let place = self.root.join(path);
        let Ok(kind) = fs::symlink_metadata(&place).map(|found| found.file_type()) else {
            return;
        };
        if kind.is_file() {
            found.extend(self.content(path).filter(|hash| contents.contains(hash)));
            return;
        }
        let entries = kind.is_dir().then(|| fs::read_dir(place));
        let entries = entries.and_then(Result::ok).into_iter().flatten().flatten();
        for entry in entries {
            let name = entry.file_name();
            self.find_in(
                &format!("{path}/{}", name.to_string_lossy()),
                contents,
                found,
            );
        }
    }

    fn content(&self, path: &str) -> Option<Hash> {
        let path = StorePath::new(path).ok()?;
        Some(self.store.read_text(&path).ok()?.1)
    }

    fn is_intact(&mut self, path: &str, kind: FileType) -> bool {
        if kind.is_dir() {
            let inside = format!("{path}/");
            if self.made.keys().any(|made| made.starts_with(&inside)) {
                return self.folder(path);
            }
            // Rien de l'import : le montrer suffit, sans y entrer.
            self.drafts.retain(|file| !file.starts_with(&inside));
            return self.leave(path);
        }
        let has_draft = self.drafts.remove(path);
        let Some(made) = self.made.get(path) else {
            return self.leave(path);
        };
        self.seen.insert(path.to_owned());
        // `iamapi.json` n'est pas à l'utilisateur : le changer n'est pas modifier l'import.
        let is_same = path == IDENTITY || kind.is_file() && self.content(path) == Some(*made);
        if is_same && !has_draft {
            return true;
        }
        self.kept.push(element_of(path));
        false
    }

    /// Ajouté depuis. Dans une collection qui existait, il n'a rien à voir avec l'import, sauf si celui-ci y a perdu quelque chose.
    fn leave(&mut self, path: &str) -> bool {
        if self.is_new {
            self.kept.push(RelPath(path.to_owned()));
        }
        self.strangers.push(path.to_owned());
        false
    }
}

impl Arrived {
    /// La collection qu'il a créée a-t-elle été supprimée ? Renommée, elle serait à côté. Sur un disque débranché, ou retiré de sa
    /// place, le dossier qui la contenait ne serait plus le même.
    fn is_deleted(&self, root: &Path) -> bool {
        let Some((folder, parent)) = &self.place else {
            return false;
        };
        let is_absent = fs::symlink_metadata(root).is_err_and(|e| e.kind() == ErrorKind::NotFound);
        let around = root.parent().unwrap_or(Path::new(""));
        let is_other = |entry: std::io::Result<fs::DirEntry>| {
            entry.is_ok_and(|entry| {
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                !is_folder || data::identity(&entry.path()).as_ref() != Some(folder)
            })
        };
        is_absent
            && data::identity(around).as_ref() == Some(parent)
            && fs::read_dir(around).is_ok_and(|mut entries| entries.all(is_other))
    }
}

/// Dossiers qui contiennent cet élément, du plus proche au plus lointain.
fn folders_of(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').rev().map(|(at, _)| &path[..at])
}

/// Éléments de ces fichiers supprimés, parmi ceux de l'import. Un dossier vaut pour ce qu'il contenait ; où quelque chose reste, il garde
/// ses secrets, que ce reste emploie peut-être.
fn elements_of(deleted: &HashSet<&String>, made: &HashMap<String, Hash>) -> Vec<(DocKind, String)> {
    let left = made.keys().filter(|file| !deleted.contains(file));
    let held: HashSet<_> = left.flat_map(|file| folders_of(file)).collect();
    let elements = deleted.iter();
    let elements = elements.filter_map(|file| Some((kind_of(file)?, element_of(file).0)));
    let mut elements: Vec<_> = elements.collect();
    elements.retain(|(kind, path)| *kind != DocKind::Folder || !held.contains(&**path));
    let folders = elements.iter().filter(|(kind, _)| *kind == DocKind::Folder);
    let folders: HashSet<_> = folders.map(|(_, path)| path.clone()).collect();
    elements.retain(|(_, path)| !folders_of(path).any(|folder| folders.contains(folder)));
    elements
}

/// Nature de l'élément qui porte ce fichier. `None` : la collection.
fn kind_of(file: &str) -> Option<DocKind> {
    match file.rsplit_once('/') {
        _ if [MANIFEST, IDENTITY, IGNORE].contains(&file) => None,
        Some((_, SETTINGS)) => Some(DocKind::Folder),
        Some((ENVIRONMENTS, _)) => Some(DocKind::Environment),
        _ => Some(DocKind::Request),
    }
}

/// Élément de l'arbre qui porte ce fichier.
fn element_of(file: &str) -> RelPath {
    let folder = file.strip_suffix(SETTINGS);
    let folder = folder.and_then(|path| path.strip_suffix('/'));
    RelPath(folder.unwrap_or(file).to_owned())
}
