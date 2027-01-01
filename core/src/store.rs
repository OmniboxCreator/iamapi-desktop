//! Une collection sur le disque : l'ouvrir, la lire, enregistrer ses fichiers.
//!
//! - **Une collection reçue par Git est une entrée hostile.** Aucun nom, aucun lien ne fait lire ni écrire
//!   hors de son dossier : voir [`RelPath`]. Le chemin est revérifié à chaque appel.
//! - **Une erreur ne déclenche jamais d'écriture.** Un fichier illisible reste dans [`Tree`] avec son erreur,
//!   et [`Collection::read_text`] en rend le texte brut.
//! - **Rien n'est écrasé.** [`Collection::save`] part de l'empreinte lue : un fichier changé entre-temps est
//!   un [`Saved::Conflict`]. Aucun geste ne prend un nom occupé, et rien n'est supprimé : [`Collection::trash`]
//!   passe par la corbeille.
//! - **Un geste se fait en entier ou pas du tout.** Après une erreur, chemins et contenus sont ceux d'avant.
//!
//! Tout est bloquant et demande 1 Mio de pile. Seuls [`Collection::open`] et [`holds`] sont bornés dans le
//! temps : un partage réseau perdu après l'ouverture bloque les autres appels.

mod bulk;
mod copy;
mod disk;
mod gesture;
mod identity;
mod ignore;
mod listing;
mod name;
mod order;
mod path;
mod place;
mod rank;
mod save;
#[cfg(test)]
mod tests;
mod tree;
mod undo;
mod watch;

pub use bulk::{NewFile, Progress, StagedFolder};
pub(crate) use gesture::check_name;
pub use gesture::{Done, NewItem, NewKind, Rewritten, to_trash};
pub use identity::holds;
pub(crate) use listing::MAX_DEPTH;
pub(crate) use name::Names;
pub use name::file_stem;
pub use path::RelPath;
pub use save::Saved;
pub(crate) use tree::describe;
pub use tree::{Kind, Node, Tree};
pub use watch::{Change, Watcher};

use crate::error::{Code, Error, Result};
use crate::{files, yaml};
use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use identity::Known;
use path::Root;
use save::Originals;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fmt, fs, io};
use undo::Step;
use watch::Stamps;

const MANIFEST: &str = "opencollection.yml";
/// Réglages d'un dossier, dans ce dossier.
const SETTINGS: &str = "folder.yml";
/// À la racine seulement.
const ENVIRONMENTS: &str = "environments";

/// Collection ouverte. À garder le temps de la session : elle retient son identité, et de quoi annuler à
/// l'octet près.
pub struct Collection {
    root: Root,
    /// Dernière identité lue ou écrite pendant la session.
    identity: Mutex<Option<Known>>,
    /// Verrouillé pendant toute écriture : deux fils n'écrivent pas en même temps, et la surveillance n'annonce pas un
    /// geste à moitié fait.
    writes: Arc<Mutex<Writes>>,
}

/// Ce que nous avons écrit pendant la session, par emplacement réel.
#[derive(Default)]
struct Writes {
    originals: Originals,
    /// Fichiers et dossiers que nous avons déplacés depuis la dernière annonce, dans l'ordre : d'où, puis où. Rien au
    /// départ : c'est une copie. Rien à l'arrivée : il est retiré.
    moved: Vec<(Option<PathBuf>, Option<PathBuf>)>,
    /// Relevé de la dernière annonce. Vide sans surveillance.
    stamps: Stamps,
    /// Étapes du geste en cours.
    steps: Vec<Step>,
    /// Compte les écritures : un relevé du dossier pris pendant l'une d'elles n'en verrait que la moitié.
    turn: u64,
}

/// Contenu d'un fichier et empreinte de ses octets, à rendre à [`Collection::save`].
pub struct Snapshot {
    pub value: Value,
    pub hash: Hash,
}

/// Empreinte du contenu exact d'un fichier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hash([u8; 32]);

impl Hash {
    pub(crate) fn of(text: impl AsRef<[u8]>) -> Self {
        Self(Blake2b::<U32>::digest(text).into())
    }
}

impl Snapshot {
    fn of(text: &str) -> Result<Self> {
        Ok(Self {
            value: yaml::parse(text)?,
            hash: Hash::of(text),
        })
    }
}

/// Sans le contenu, qui peut porter un secret.
impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Snapshot");
        shown.field("hash", &self.hash).finish_non_exhaustive()
    }
}

impl Collection {
    /// Ouvre un dossier qui contient `opencollection.yml`, où qu'il soit. N'écrit rien.
    ///
    /// Un `opencollection.yml` mal formé n'empêche pas d'ouvrir : [`Tree::error`] le dit, et
    /// [`Collection::save_text`] permet de le réparer.
    pub fn open(root: &Path) -> Result<Self> {
        path::reach(root, |root| Ok(enter(root))).map_err(not_opened)?
    }

    /// Crée une collection dans `root`, un dossier absent, vide, ou celui d'un projet. `store.exists` s'il en contient
    /// déjà une, même illisible.
    pub fn init(root: &Path, name: &str) -> Result<Self> {
        gesture::check_name(name)?;
        let manifest = RelPath::default().child(MANIFEST);
        // Comme Bruno, sauf son `.gitignore` : le projet a peut-être le sien, que `protect_dotenv` complète.
        let text = yaml::emit(&json!({
            "opencollection": "1.0.0",
            "info": { "name": name },
            "bundled": false,
            "extensions": { "bruno": { "ignore": ["node_modules", ".git"] } },
        }))?;
        let file = root.join(MANIFEST);
        let refused = |error: io::Error| match error.kind() {
            io::ErrorKind::AlreadyExists => Error::new(Code::StoreExists, []).caused_by(error),
            _ => save::refused(&manifest, error),
        };
        // `AlreadyExists` : un fichier a pris la place du dossier.
        fs::create_dir_all(root)
            .map_err(|error| manifest.refused(Code::StoreWrite).caused_by(error))?;
        if fs::symlink_metadata(&file).is_ok() {
            return Err(refused(io::ErrorKind::AlreadyExists.into()));
        }
        files::stage(&file, text.as_bytes())
            .and_then(files::Staged::create)
            .map_err(refused)?;
        let collection = Self::open(root)?;
        // Impossible à créer, elle sera signalée à qui la demandera.
        let _ = collection.ensure_id();
        // Refusé, ce sera refait, et dit, au premier secret.
        let _ = collection.protect_dotenv();
        Ok(collection)
    }

    /// Tient `.env` hors de Git (F-SEC-03) : une ligne dans le `.gitignore` de la collection, sauf si une règle parle déjà de lui.
    pub fn protect_dotenv(&self) -> Result<()> {
        let path = RelPath::default().child(ignore::FILE);
        if !self.root.still_holds(self.root.path()) {
            return Err(path.refused(Code::StoreOutside));
        }
        let done = ignore::protect(self.root.path());
        done.map(drop)
            .map_err(|error| path.refused(Code::StoreWrite).caused_by(error))
    }

    /// Dossiers, requêtes et environnements, dans l'ordre de Bruno.
    pub fn tree(&self) -> Result<Tree> {
        tree::read(&self.root)
    }

    pub fn read(&self, path: &RelPath) -> Result<Snapshot> {
        Snapshot::of(&self.load(path)?.1)
    }

    /// Un script ne peut désigner qu'une requête visible, sans alias vers un autre fichier.
    pub(crate) fn read_script_request(&self, path: &RelPath) -> Result<Value> {
        let parent = path.parent();
        let same = |name: &str| path.name().eq_ignore_ascii_case(name);
        if path.as_str().split('/').any(|part| part.starts_with('.'))
            || path.as_str().eq_ignore_ascii_case(MANIFEST)
            || parent.as_str().eq_ignore_ascii_case(ENVIRONMENTS)
            || (same(SETTINGS) && !parent.as_str().is_empty())
        {
            return Err(Error::new(Code::ScriptRestricted, []));
        }
        let file = path::locate(&self.root, path)?;
        if file != self.root.path().join(path.as_str()) {
            return Err(Error::new(Code::ScriptRestricted, []));
        }
        let text = disk::text(&self.root, &file, path)?;
        Ok(Snapshot::of(&text)?.value)
    }

    /// Lecture explicite à la racine uniquement, sans suivre un lien, même interne.
    pub(crate) fn dotenv(&self) -> Result<String> {
        let path = RelPath::new(".env")?;
        disk::text(&self.root, &self.root.path().join(".env"), &path)
    }

    /// Texte brut, même s'il n'est pas du YAML valide.
    pub fn read_text(&self, path: &RelPath) -> Result<(String, Hash)> {
        let text = self.load(path)?.1;
        let hash = Hash::of(&text);
        Ok((text, hash))
    }

    /// Emplacement réel d'un fichier, et son texte.
    fn load(&self, path: &RelPath) -> Result<(PathBuf, String)> {
        let file = path::locate(&self.root, path)?;
        let text = disk::text(&self.root, &file, path)?;
        Ok((disk::exact(file), text))
    }
}

/// Ouvre la collection, une fois son fichier principal trouvé et lisible.
fn enter(root: Root) -> Result<Collection> {
    let file = path::locate(&root, &RelPath::default().child(MANIFEST))?;
    disk::open(&file, u64::MAX).map_err(not_opened)?;
    // Absente ou illisible, elle sera signalée à qui la demandera.
    let identity = Known::read(&root).ok();
    Ok(Collection {
        root,
        identity: Mutex::new(identity),
        writes: Arc::default(),
    })
}

fn not_opened(error: io::Error) -> Error {
    let code = match error.kind() {
        io::ErrorKind::TimedOut => Code::StoreUnreachable,
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Code::StoreNotCollection,
        _ => return disk::read_error(error, &RelPath::default().child(MANIFEST)),
    };
    Error::new(code, []).caused_by(error)
}
