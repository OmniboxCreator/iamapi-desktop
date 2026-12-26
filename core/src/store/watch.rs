//! Surveillance du dossier : ce que d'autres programmes y changent.
//!
//! Le système dit seulement que quelque chose a bougé. Ce qui a changé se lit sur le disque, en comparant les noms,
//! les tailles et les dates à ceux du relevé précédent. Un événement perdu, un dossier entier déplacé ou un
//! `git checkout` de milliers de fichiers se traitent donc de la même façon : une annonce, avec la liste.
//!
//! **Le relevé se prend sans verrou** : il dure, dans une grosse collection, et un enregistrement ne doit pas l'attendre.
//! Si nous écrivons entre-temps, il ne vaut rien. Le suivant tient alors le verrou : sinon des écritures régulières
//! repousseraient l'annonce sans fin.
//!
//! **Aucun dossier inutile n'est surveillé** (D-PERF-05). Sous Linux, une veille est posée sur chaque dossier de
//! l'arbre : ni `.git`, ni `node_modules`, ni un dossier ignoré, ni rien au bout d'un lien qui sort. Sous Windows,
//! une seule veille couvre toute la racine : une par dossier empêcherait de renommer celui qui le contient. Ce qui
//! vient de `.git` ou de `node_modules` est alors écarté à l'arrivée.
//!
//! shortcut: sur un partage réseau, Linux n'annonce que ce que ce poste y change. Relire toutes les [`PULSE`] aussi
//! dans ce cas si une équipe travaille ainsi.

use super::listing::{self, LIMITS, Listing, SKIPPED};
use super::path::{Root, locate};
use super::{Collection, Hash, MANIFEST, RelPath, Writes, disk, identity, tree, undo};
use crate::error::{Code, Error, Result};
use crate::files::FolderId;
use crate::yaml;
use notify::event::{EventKindMask, ModifyKind};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use std::{mem, thread};
use uuid::Uuid;

/// Calme attendu avant une annonce, et attente la plus longue pendant un changement qui dure.
const QUIET: Duration = Duration::from_millis(200);
const PATIENCE: Duration = Duration::from_secs(2);

/// Sans événement, délai avant de vérifier que le dossier est toujours le même : personne ne dit que celui qui contient la
/// racine a été renommé. C'est aussi celui des relectures quand le système refuse de surveiller.
const PULSE: Duration = Duration::from_secs(5);

/// Ce qui a changé dans le dossier.
#[derive(Debug)]
pub enum Change {
    /// L'arbre est à relire, que le changement vienne de nous ou d'ailleurs.
    Tree,
    /// Contenu changé par un autre programme, ou fichier disparu : le lire le dira. `opencollection.yml` et
    /// `folder.yml` y figurent aussi. Jamais nos propres écritures, sauf celle d'un geste passé sur un changement que
    /// nous n'avions pas encore annoncé.
    Files(Vec<RelPath>),
    /// `iamapi.json` a changé, par nous ou par un autre.
    Identity {
        /// L'UUID, si ce n'est plus celui d'avant : premier de la collection, ou remplacé par un collègue. Il faut alors
        /// rappeler [`Vault::attach`](crate::vault::Vault::attach).
        new_id: Option<Uuid>,
    },
    /// Le système ne peut pas surveiller tous les dossiers. Les changements arrivent encore, avec retard.
    Slowed(Error),
    /// Dossier disparu ou illisible : plus rien ne sera annoncé.
    Stopped(Error),
}

/// Surveillance en cours. L'abandonner arrête tout, sauf l'appel en train de partir à cet instant. Il n'est pas attendu :
/// c'est peut-être lui qui abandonne la surveillance.
pub struct Watcher {
    signals: Sender<Signal>,
    is_dropped: Arc<AtomicBool>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.is_dropped.store(true, Ordering::SeqCst);
        // Refusé, le fil s'est déjà arrêté.
        let _ = self.signals.send(Signal::Stop);
    }
}

pub(super) enum Signal {
    /// Emplacements touchés. La racine : des événements ont été perdus, ou elle a bougé.
    Moved(Vec<PathBuf>),
    Stop,
}

impl Collection {
    /// Appelle `on_change`, depuis un autre fil, à chaque changement du dossier. Une seule surveillance à la fois : une
    /// seconde prendrait nos propres écritures pour celles d'un autre.
    pub fn watch(&self, on_change: impl Fn(Change) + Send + 'static) -> Result<Watcher> {
        let (signals, inbox) = mpsc::channel();
        let eye = Eye::new(self, signals.clone())?;
        let is_dropped = Arc::new(AtomicBool::new(false));
        let is_over = Arc::clone(&is_dropped);
        let tell = move |change| {
            if !is_over.load(Ordering::SeqCst) {
                on_change(change);
            }
        };
        let watching = thread::Builder::new().name("iamapi-watch".to_owned());
        watching
            .spawn(move || eye.run(&inbox, tell))
            .map_err(|error| slow().caused_by(error))?;
        Ok(Watcher {
            signals,
            is_dropped,
        })
    }
}

/// `None` : le système refuse d'en ouvrir une de plus.
fn start(root: &Root, signals: Sender<Signal>) -> Option<RecommendedWatcher> {
    // Sans les lectures : les nôtres suffiraient à nous réveiller sans fin.
    let kinds = EventKindMask::CREATE
        | EventKindMask::REMOVE
        | EventKindMask::MODIFY_NAME
        | EventKindMask::MODIFY_DATA;
    let config = Config::default()
        .with_event_kinds(kinds)
        .with_follow_symlinks(false);
    let root = root.path().to_owned();
    let on_event = move |event: notify::Result<Event>| {
        let places = match event {
            Ok(event) if !event.need_rescan() => places(&root, event),
            _ => vec![root.clone()],
        };
        if !places.is_empty() {
            let _ = signals.send(Signal::Moved(places));
        }
    };
    RecommendedWatcher::new(on_event, config).ok()
}

/// Emplacements d'un événement qui peuvent compter.
fn places(root: &Path, event: Event) -> Vec<PathBuf> {
    // D'un autre fichier, seul le nom compte : un journal qui grossit ne doit rien coûter.
    let is_content =
        matches!(event.kind, EventKind::Modify(kind) if !matches!(kind, ModifyKind::Name(_)));
    let counts = |place: &PathBuf| {
        let inside = place.strip_prefix(root).unwrap_or(place);
        let is_left_out = inside.iter().any(|name| {
            let name = name.to_string_lossy();
            name.starts_with('.') || SKIPPED.contains(&&*name)
        });
        let is_read = place
            .extension()
            .is_some_and(|end| end.eq_ignore_ascii_case("yml"))
            || place.file_name() == Some(OsStr::new(identity::FILE));
        !is_left_out && (is_read || !is_content)
    };
    event.paths.into_iter().filter(counts).collect()
}

/// Taille et date d'un fichier.
type Stamp = (u64, Option<SystemTime>);

/// Par emplacement réel.
pub(super) type Stamps = HashMap<PathBuf, Stamp>;

fn stamp(file: &Path) -> Option<Stamp> {
    let metadata = fs::symlink_metadata(file).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

/// Relevé du dossier.
#[derive(Default)]
pub(super) struct Seen {
    folders: HashSet<RelPath>,
    /// Emplacement réel de chaque fichier de l'arbre. Un lien donne plusieurs chemins au même.
    files: HashMap<RelPath, PathBuf>,
    /// Confié à [`Writes`] entre deux annonces.
    stamps: Stamps,
    identity: Option<Vec<u8>>,
    id: Option<Uuid>,
    /// Un dossier n'est surveillé que depuis ce relevé : ce qui y a changé entre-temps demande un second regard.
    pub is_early: bool,
    /// Le système refuse de tout surveiller.
    is_slow: bool,
}

pub(super) struct Eye {
    root: Root,
    writes: Arc<Mutex<Writes>>,
    /// Dossier surveillé sous le nom de la racine.
    folder: Option<FolderId>,
    /// `None` : le système a refusé une veille. Le dossier est relu toutes les [`PULSE`], pour toute la session.
    watcher: Option<RecommendedWatcher>,
    /// Dossiers réels où une veille est posée.
    watched: HashSet<PathBuf>,
    pub seen: Seen,
    /// Nous avons écrit pendant le dernier relevé.
    is_missed: bool,
}

impl Eye {
    /// Prend le premier relevé.
    pub fn new(collection: &Collection, signals: Sender<Signal>) -> Result<Self> {
        let mut eye = Self {
            root: collection.root.clone(),
            writes: Arc::clone(&collection.writes),
            folder: None,
            watcher: start(&collection.root, signals),
            watched: HashSet::new(),
            seen: Seen::default(),
            is_missed: false,
        };
        // Avant les veilles : remplacé entre les deux, le dossier ne sera plus le même au premier contrôle.
        eye.has_new_root();
        let mut writes = collection.lock();
        eye.seen = eye.look()?;
        writes.announced(mem::take(&mut eye.seen.stamps));
        Ok(eye)
    }

    fn run(mut self, inbox: &Receiver<Signal>, on_change: impl Fn(Change)) {
        if self.seen.is_slow {
            on_change(Change::Slowed(slow()));
        }
        let mut touched = HashSet::new();
        loop {
            let is_due = self.seen.is_early || !touched.is_empty();
            match inbox.recv_timeout(if is_due { QUIET } else { PULSE }) {
                Ok(Signal::Moved(places)) => {
                    touched.extend(places);
                    if gather(inbox, &mut touched).is_none() {
                        return;
                    }
                }
                Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.has_new_root() {
                touched.insert(self.root.path().to_owned());
            }
            if touched.is_empty() && !self.seen.is_early && !self.seen.is_slow {
                continue;
            }
            match self.changes(&touched) {
                Ok(Some(changes)) => {
                    touched.clear();
                    changes.into_iter().for_each(&on_change);
                }
                Ok(None) => {}
                Err(error) => return on_change(Change::Stopped(error)),
            }
        }
    }

    /// Un autre dossier, ou un lien, a-t-il pris le nom de la racine ? Les veilles sont restées sur l'ancien.
    ///
    /// Un lien n'est pas suivi, même pour le savoir : il peut mener à un partage réseau.
    fn has_new_root(&mut self) -> bool {
        let root = self.root.path();
        if !self.root.still_holds(root) {
            return true;
        }
        match FolderId::of(root) {
            Ok(now) if self.folder.as_ref() == Some(&now) => false,
            Ok(now) => {
                self.folder = Some(now);
                // C'était celle de l'autre dossier : la trouver aussi dans celui-ci serait une nouvelle.
                self.seen.id = None;
                true
            }
            // Un partage qui ne répond pas à cet instant n'a pas disparu.
            Err(error) => matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
        }
    }

    /// Ce qui a changé depuis le dernier relevé. `None` : nous avons écrit pendant celui-ci, il en faut un autre. Jamais deux
    /// fois de suite.
    pub fn changes(&mut self, touched: &HashSet<PathBuf>) -> Result<Option<Vec<Change>>> {
        let writes = Arc::clone(&self.writes);
        let lock = || writes.lock().unwrap_or_else(PoisonError::into_inner);
        let held = lock();
        let turn = held.turn;
        let held = self.is_missed.then_some(held);
        self.forget(touched);
        let mut now = self.look()?;
        // Pas pendant un geste : la moitié en serait prise pour l'œuvre d'un autre.
        let mut writes = held.unwrap_or_else(lock);
        self.is_missed = writes.turn != turn;
        if self.is_missed {
            return Ok(None);
        }
        let stamps = mem::take(&mut now.stamps);
        let before = mem::replace(&mut self.seen, now);
        let now = &self.seen;
        let mut changes = Vec::new();
        if before.identity != now.identity {
            let new_id = now.id.filter(|id| before.id != Some(*id));
            changes.push(Change::Identity { new_id });
        }
        let is_changed = |(path, place): &(&RelPath, &PathBuf)| {
            let is_moved = before.files.get(*path) != Some(*place);
            touched.contains(*place) || is_moved || writes.stamps.get(*place) != stamps.get(*place)
        };
        let changed: Vec<_> = now.files.iter().filter(is_changed).collect();
        let gone = before
            .files
            .iter()
            .filter(|(path, _)| !now.files.contains_key(*path));
        let gone: Vec<_> = gone.collect();
        if !changed.is_empty() || !gone.is_empty() || before.folders != now.folders {
            changes.push(Change::Tree);
        }
        let files = writes.of_others(changed, gone, &stamps);
        writes.announced(stamps);
        if !files.is_empty() {
            changes.push(Change::Files(files));
        }
        if now.is_slow && !before.is_slow {
            changes.push(Change::Slowed(slow()));
        }
        Ok(Some(changes))
    }

    /// Dossier effacé puis recréé, renommé, ou dont la veille est morte avec une erreur : il en faudra une neuve, et tout
    /// ce qu'il contient aussi. Des événements perdus sont une erreur de la racine.
    fn forget(&mut self, touched: &HashSet<PathBuf>) {
        let is_lost = |place: &PathBuf| place.ancestors().any(|above| touched.contains(above));
        for place in self.watched.extract_if(is_lost) {
            if let Some(watcher) = &mut self.watcher {
                let _ = watcher.unwatch(&place);
            }
        }
    }

    /// Relève le dossier, puis pose les veilles qui manquent.
    pub fn look(&mut self) -> Result<Seen> {
        let ignored = tree::ignored(&tree::manifest(&self.root)?.0);
        let listing = listing::scan(&self.root, &ignored, &LIMITS)?;
        let (is_early, is_slow) = self.follow(&listing);
        let manifest = RelPath::default().child(MANIFEST);
        let own = locate(&self.root, &manifest).ok();
        let own = own.and_then(|place| Some((manifest, stamp(&place)?, place)));
        let files = listing.files.into_iter().map(|file| {
            let stamp = (file.size, file.modified);
            // Celui qu'on ne lit pas n'a pas d'emplacement : son chemin, relatif, n'en est celui de personne.
            let nowhere = || PathBuf::from(file.path.as_str());
            let place = file.place.unwrap_or_else(|_| nowhere());
            (file.path, stamp, place)
        });
        let (files, stamps) = files
            .chain(own)
            .map(|(path, stamp, place)| ((path, place.clone()), (place, stamp)))
            .unzip();
        let identity = identity::read(&self.root).ok();
        Ok(Seen {
            folders: listing.folders.into_iter().map(|(path, _)| path).collect(),
            files,
            stamps,
            id: identity
                .as_ref()
                .map(|identity| identity.id)
                .or(self.seen.id),
            identity: identity.map(|identity| identity.text),
            is_early,
            is_slow,
        })
    }

    /// Surveille les dossiers de l'arbre, et eux seuls. Rend [`Seen::is_early`] et [`Seen::is_slow`].
    fn follow(&mut self, listing: &Listing) -> (bool, bool) {
        let Some(watcher) = &mut self.watcher else {
            return (false, true);
        };
        let root = self.root.path();
        let (mode, places) = if cfg!(windows) {
            (RecursiveMode::Recursive, HashSet::from([root.to_owned()]))
        } else {
            let places = listing.places.values().cloned().collect();
            (RecursiveMode::NonRecursive, places)
        };
        // Avant les autres : un dossier renommé garde la même veille sous son nouveau nom.
        for place in self.watched.difference(&places) {
            let _ = watcher.unwatch(place);
        }
        let is_early = !places.is_subset(&self.watched);
        for place in places.difference(&self.watched) {
            // Un dossier disparu à l'instant sera signalé par celui qui le contient, un dossier illisible l'est dans
            // l'arbre.
            let watched = watcher.watch(place, mode);
            if watched.is_err_and(|error| matches!(error.kind, notify::ErrorKind::MaxFilesWatch)) {
                // La limite vaut pour tous les programmes de l'utilisateur : plus aucun ne pourrait surveiller quoi que ce
                // soit. Et la relecture suffit : tout est rendu.
                self.watcher = None;
                self.watched.clear();
                return (false, true);
            }
        }
        self.watched = places;
        (is_early, false)
    }
}

/// Réunit ce qui arrive jusqu'au retour au calme. `None` : la surveillance est abandonnée.
fn gather(inbox: &Receiver<Signal>, touched: &mut HashSet<PathBuf>) -> Option<()> {
    let end = Instant::now() + PATIENCE;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Some(());
        }
        match inbox.recv_timeout(QUIET.min(left)) {
            Ok(Signal::Moved(places)) => touched.extend(places),
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => return Some(()),
        }
    }
}

fn slow() -> Error {
    let seconds = PULSE.as_secs().to_string();
    Error::new(Code::StoreWatchLimit, [("seconds", seconds)])
}

impl Writes {
    /// Une annonce vient d'être préparée : la suivante part de ce relevé.
    fn announced(&mut self, stamps: Stamps) {
        self.stamps = stamps;
        self.moved.clear();
        self.originals
            .values_mut()
            .for_each(|known| known.is_news = false);
    }

    /// Fichiers changés ou disparus par l'œuvre d'un autre programme.
    fn of_others(
        &mut self,
        changed: Vec<(&RelPath, &PathBuf)>,
        gone: Vec<(&RelPath, &PathBuf)>,
        stamps: &Stamps,
    ) -> Vec<RelPath> {
        let mut files = Vec::new();
        for (path, place) in changed {
            if !self.is_ours(place, stamps.get(place)) {
                files.push(path.clone());
            }
        }
        for (path, place) in gone {
            if !self.moved_away(place) {
                // Remis tel quel par un autre, il devra être annoncé.
                self.originals.remove(place);
                files.push(path.clone());
            }
        }
        files.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        files
    }

    /// Ce fichier est-il tel que nous l'avons laissé ? Sinon un autre programme l'a changé, et ce que nous en savions ne
    /// vaut plus rien.
    fn is_ours(&mut self, file: &Path, now: Option<&Stamp>) -> bool {
        let Some(known) = self.originals.get(file) else {
            // Déplacé par nous, il a gardé sa taille et sa date.
            return self.origin(file).is_none_or(|origin| {
                origin != file && now.is_some() && self.stamps.get(&origin) == now
            });
        };
        let bytes = disk::bytes(file, yaml::MAX_BYTES as u64);
        if !bytes.is_ok_and(|bytes| Hash::of(bytes) == known.written) {
            self.originals.remove(file);
            return false;
        }
        !known.is_news
    }

    /// Un geste va écrire par-dessus ce contenu, d'empreinte `hash`. Vient-il d'un autre programme, sans avoir été annoncé ?
    pub fn is_news(&self, file: &Path, hash: Hash) -> bool {
        match self.originals.get(file) {
            Some(known) => known.is_news || known.written != hash,
            None => {
                let origin = self.origin(file);
                origin.is_some_and(|origin| self.stamps.get(&origin) != stamp(file).as_ref())
            }
        }
    }

    pub fn set_news(&mut self, file: &Path, is_news: bool) {
        if let Some(known) = self.originals.get_mut(file) {
            known.is_news = is_news;
        }
    }

    /// Où était ce fichier à la dernière annonce, avant nos déplacements. `None` : nous l'avons copié.
    fn origin(&self, file: &Path) -> Option<PathBuf> {
        let mut origin = file.to_owned();
        for (old, new) in self.moved.iter().rev() {
            let Some(new) = new.as_ref().filter(|new| origin.starts_with(new)) else {
                continue;
            };
            origin = undo::follow(&origin, new, old.as_ref()?)?;
        }
        Some(origin)
    }

    /// Avons-nous déplacé ou retiré ce fichier, ou un dossier qui le contient, depuis la dernière annonce ?
    ///
    /// shortcut: ce qu'un autre programme retire d'un dossier que nous venons de déplacer n'est pas annoncé.
    /// L'enregistrement suivant le verra : [`Saved::Conflict`](super::Saved::Conflict).
    fn moved_away(&self, file: &Path) -> bool {
        let mut left = self.moved.iter().filter_map(|(old, _)| old.as_ref());
        left.any(|old| file.starts_with(old))
    }
}
