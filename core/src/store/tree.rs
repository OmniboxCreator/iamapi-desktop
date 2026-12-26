//! Arborescence : tous les fichiers de la collection, dans l'ordre de Bruno.
//!
//! **Rien n'est ignoré en silence** (D-DATA-02) : un fichier illisible, un lien qui sort du dossier ou un nom
//! interdit y figure avec son erreur. Seuls manquent les fichiers cachés, `node_modules`, `target`, même par un
//! lien, la liste `extensions.bruno.ignore`, ce qui n'est pas en `.yml` (Bruno 4.4.0 ne montre pas non plus
//! `.yaml`), et le contenu écrit dans `items` d'un fichier de collection ou de dossier.
//!
//! Comme dans Bruno, un dossier figure sous chaque lien qui y mène.

use super::listing::{self, Found, LIMITS, Limits, Listing};
use super::path::{Root, locate};
use super::{ENVIRONMENTS, MANIFEST, RelPath, SETTINGS, disk, order};
use crate::error::{Code, Error, Result};
use crate::model::{Folder, OpenCollection, Parsed, Request, Text};
use crate::yaml;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;

/// Fils de lecture. 5 000 requêtes dans 100 dossiers, en version optimisée : 1,3 s sous Windows avec un seul fil,
/// 0,36 s avec quatre ; 0,47 s puis 0,12 s sous Linux. Par un partage réseau de Windows, 10 s avec quatre.
const READERS: usize = 4;

/// Fichiers d'un même dossier lus entre deux contrôles des liens de son chemin, et leurs octets. Avec un contrôle
/// par fichier, les 10 s ci-dessus en devenaient 41. Un lot est lu par un seul fil : plus grand, il ferait
/// attendre les autres.
const BATCH_FILES: usize = 64;
const BATCH_BYTES: u64 = 1 << 20;

/// Caractères gardés d'un nom : un fichier peut en contenir 16 Mio.
const MAX_SHOWN: usize = 255;

#[derive(Debug)]
pub struct Tree {
    pub name: String,
    /// Défaut de `opencollection.yml`.
    pub error: Option<Error>,
    pub items: Vec<Node>,
    pub environments: Vec<Node>,
}

#[derive(Debug)]
pub struct Node {
    pub path: RelPath,
    /// Nom à afficher : celui écrit dans le fichier, abrégé au-delà de 255 caractères, sinon celui du fichier
    /// ou du dossier. Comme dans Bruno, un environnement porte toujours le nom de son fichier.
    pub name: String,
    pub kind: Kind,
    /// `info.seq`, s'il compte pour Bruno : il ignore le zéro d'une requête, sauf entre guillemets.
    pub seq: Option<f64>,
    /// Pourquoi ce fichier, ce dossier ou son `folder.yml` n'a pas pu être lu.
    pub error: Option<Error>,
}

pub enum Kind {
    Folder(Vec<Node>),
    /// Vides si le fichier est illisible.
    Request {
        /// Voir [`Request::kind`].
        protocol: String,
        /// Voir [`Request::method`].
        method: String,
        /// Adresse écrite dans le fichier, abrégée comme le nom. **Non masquée** : elle peut porter une clé.
        address: String,
    },
    Environment,
}

/// Sans l'adresse.
impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder(items) => f.debug_tuple("Folder").field(items).finish(),
            Self::Request {
                protocol, method, ..
            } => write!(f, "Request({protocol} {method})"),
            Self::Environment => f.write_str("Environment"),
        }
    }
}

pub(super) fn read(root: &Root) -> Result<Tree> {
    let (collection, error) = manifest(root)?;
    let listing = listing::scan(root, &ignored(&collection), &LIMITS)?;
    let nodes = describe_all(root, listing.files, &LIMITS);
    let (items, environments) = assemble(listing.folders, nodes);
    let folder_name = || {
        root.path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    };
    let name = shown(collection.info.name.as_ref());
    Ok(Tree {
        name: name.unwrap_or_else(|| folder_name().into_owned()),
        error,
        items,
        environments,
    })
}

/// Un seul dossier de l'arbre, tel que [`read`] le montre. Le contenu de ses sous-dossiers manque. Un élément qui est un
/// lien, ou un dossier dont le `folder.yml` en est un, porte l'erreur `store.link` : y écrire changerait un autre élément.
pub(super) struct Level {
    /// Emplacement réel.
    pub dir: PathBuf,
    pub items: Vec<Node>,
    /// Ceux de la collection, si ce dossier est sa racine ou `environments`.
    pub environments: Vec<Node>,
    pub ignored: HashSet<String>,
}

pub(super) fn level(root: &Root, path: &RelPath) -> Result<Level> {
    let ignored = ignored(&manifest(root)?.0);
    let mut listing = listing::level(root, &ignored, &LIMITS, path)?;
    let dir = listing.places.remove(path);
    let dir = dir.ok_or_else(|| path.refused(Code::StoreParentMissing))?;
    let linked = linked(&listing, path, &dir);
    let nodes = describe_all(root, listing.files, &LIMITS);
    let (mut items, environments) = assemble(listing.folders, nodes);
    for node in &mut items {
        if node.error.is_none() && linked.contains(&node.path) {
            node.error = Some(node.path.refused(Code::StoreLink));
        }
    }
    Ok(Level {
        dir,
        items,
        environments,
        ignored,
    })
}

/// Éléments du dossier `top`, situé à l'emplacement réel `dir`, qu'un lien fait venir d'ailleurs, eux ou leur
/// `folder.yml`.
fn linked(listing: &Listing, top: &RelPath, dir: &Path) -> HashSet<RelPath> {
    let is_elsewhere = |path: &RelPath, place: &Path| {
        let names = path.as_str().split('/').skip(top.depth());
        place != names.fold(dir.to_owned(), |dir, name| dir.join(name))
    };
    let folders = listing
        .places
        .iter()
        .filter(|(path, _)| path.parent() == *top);
    let files = listing
        .files
        .iter()
        .filter_map(|file| Some((&file.path, file.place.as_ref().ok()?)));
    folders
        .chain(files)
        .filter(|(path, place)| is_elsewhere(path, place))
        .map(|(path, _)| match path.parent() {
            parent if parent == *top => path.clone(),
            parent => parent,
        })
        .collect()
}

/// `opencollection.yml` et son défaut, qui n'empêche pas de montrer le reste.
pub(super) fn manifest(root: &Root) -> Result<(OpenCollection, Option<Error>)> {
    let manifest = RelPath::default().child(MANIFEST);
    if !root.still_holds(root.path()) {
        return Err(manifest.refused(Code::StoreOutside));
    }
    let text = locate(root, &manifest).and_then(|file| disk::text(root, &file, &manifest));
    Ok(match text.and_then(|text| object(yaml::parse(&text)?)) {
        Ok(value) => {
            let error = check_info(&value).err();
            (OpenCollection::from_value(&value).value, error)
        }
        Err(error) => (OpenCollection::default(), Some(error)),
    })
}

/// Chemins de `extensions.bruno.ignore`, depuis la racine. Bruno 4.4.0 n'y lit pas non plus de motif à `*`,
/// sauf avec son cache de fichiers, désactivé d'origine.
pub(super) fn ignored(collection: &OpenCollection) -> HashSet<String> {
    let bruno = collection.extensions.get("bruno");
    let paths = bruno.and_then(|bruno| bruno["ignore"].as_array());
    let paths = paths.into_iter().flatten().filter_map(Value::as_str);
    paths
        .map(|path| path.replace('\\', "/").trim_end_matches('/').to_owned())
        .collect()
}

/// Un fichier de la collection décrit un objet. Un autre contenu, même vide, est une erreur.
pub(super) fn object(value: Value) -> Result<Value> {
    if !value.is_object() {
        return Err(Error::new(Code::ModelRoot, []));
    }
    Ok(value)
}

/// `info` est un objet, ou manque. Tout autre contenu serait effacé par le nom ou le `seq` qu'un geste y écrit.
pub(super) fn check_info(value: &Value) -> Result<()> {
    match value["info"] {
        Value::Null | Value::Object(_) => Ok(()),
        _ => Err(Error::new(
            Code::ModelObject,
            [("path", "/info".to_owned())],
        )),
    }
}

/// Lit les fichiers sur [`READERS`] fils, et les rend dans le même ordre.
pub(super) fn describe_all(root: &Root, files: Vec<Found>, limits: &Limits) -> Vec<Node> {
    let pending = Mutex::new(batches(files).into_iter());
    let next = || {
        let mut pending = pending.lock().unwrap_or_else(PoisonError::into_inner);
        pending.next()
    };
    let values = AtomicUsize::new(0);
    let read = |path: &RelPath, file: &Path| {
        // Chaque fil finit le fichier commencé : la limite est dépassée de quatre fichiers au plus.
        if values.load(Ordering::Relaxed) > limits.values {
            return Err(limits.too_much(path));
        }
        let text = disk::text_in_checked_dir(file, path)?;
        object(yaml::parse_counting(&text, &values)?)
    };
    let work = || {
        let batches = std::iter::from_fn(next);
        batches
            .flat_map(|batch| describe_batch(root, batch, read))
            .collect::<Vec<_>>()
    };
    let mut nodes = thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS).map(|_| scope.spawn(work)).collect();
        let join = |reader: thread::ScopedJoinHandle<Vec<_>>| match reader.join() {
            Ok(nodes) => nodes,
            Err(panic) => std::panic::resume_unwind(panic),
        };
        readers.into_iter().flat_map(join).collect::<Vec<_>>()
    });
    nodes.sort_by_key(|(rank, _)| *rank);
    nodes.into_iter().map(|(_, node)| node).collect()
}

/// Fichier et son rang dans la liste.
pub(super) type Ranked<T> = (usize, T);

/// Lots de fichiers d'un même dossier réel : celui d'un lien est ailleurs. Un gros fichier est seul dans le sien.
pub(super) fn batches(files: Vec<Found>) -> Vec<Vec<Ranked<Found>>> {
    let mut files: Vec<_> = files.into_iter().enumerate().collect();
    files.sort_by(|(_, a), (_, b)| a.dir().cmp(&b.dir()));
    let mut batches: Vec<Vec<Ranked<Found>>> = Vec::new();
    let mut bytes = 0;
    for file in files {
        bytes += file.1.size;
        let is_same = |(_, last): &Ranked<Found>| last.dir() == file.1.dir();
        let has_room = |batch: &&mut Vec<_>| batch.len() < BATCH_FILES && bytes <= BATCH_BYTES;
        match batches.last_mut().filter(has_room) {
            Some(batch) if batch.last().is_some_and(is_same) => batch.push(file),
            _ => {
                bytes = file.1.size;
                batches.push(vec![file]);
            }
        }
    }
    batches
}

/// Décrit les fichiers d'un lot, d'un dossier où ne mène aucun lien ([`Root::read_in`]).
pub(super) fn describe_batch(
    root: &Root,
    batch: Vec<Ranked<Found>>,
    read: impl Fn(&RelPath, &Path) -> Result<Value>,
) -> Vec<Ranked<Node>> {
    let dir = batch.first().and_then(|(_, file)| file.dir());
    let dir = dir.map(Path::to_owned);
    let paths = batch.iter().map(|(rank, file)| (*rank, file.path.clone()));
    let paths: Vec<_> = paths.collect();
    let read = || {
        let nodes = batch.into_iter().map(|(rank, Found { path, place, .. })| {
            let value = place.and_then(|file| read(&path, &file));
            (rank, describe(path, value))
        });
        nodes.collect::<Vec<_>>()
    };
    let nodes = match dir {
        Some(dir) => root.read_in(&dir, read),
        None => Some(read()),
    };
    if let Some(nodes) = nodes {
        return nodes;
    }
    let refused = paths.into_iter().map(|(rank, path)| {
        let outside = Err(path.refused(Code::StoreOutside));
        (rank, describe(path, outside))
    });
    refused.collect()
}

/// Élément décrit par un fichier. Pour un `folder.yml`, c'est le dossier, encore vide.
pub(super) fn describe(path: RelPath, value: Result<Value>) -> Node {
    let (value, error) = match value {
        Ok(value) => (value, None),
        Err(error) => (Value::Null, Some(error)),
    };
    let parent = path.parent();
    let seq = &value["info"]["seq"];
    if parent.as_str() == ENVIRONMENTS {
        return Node {
            name: stem(&path),
            path,
            kind: Kind::Environment,
            seq: None,
            error,
        };
    }
    let error = error.or_else(|| check_info(&value).err());
    if path.name() == SETTINGS && !parent.as_str().is_empty() {
        let info = Folder::from_value(&value).value.info;
        return Node {
            name: shown(info.name.as_ref()).unwrap_or_else(|| parent.name().to_owned()),
            path,
            kind: Kind::Folder(Vec::new()),
            seq: seq.as_f64(),
            error,
        };
    }
    let Parsed {
        value: request,
        issues,
    } = Request::from_value(&value);
    // Un `docker-compose.yml`, par exemple. Les autres défauts n'empêchent pas d'ouvrir la requête.
    let untyped = issues.into_iter().find(is_type);
    let untyped = untyped.filter(|_| request.kind().is_empty());
    Node {
        name: shown(request.info.name.as_ref()).unwrap_or_else(|| stem(&path)),
        path,
        kind: Kind::Request {
            protocol: short(request.kind()),
            method: short(request.method()),
            address: short(request.url()),
        },
        seq: seq
            .as_f64()
            .filter(|seq| *seq != 0.0)
            .or_else(|| quoted(seq)),
        error: error.or(untyped),
    }
}

fn is_type(issue: &Error) -> bool {
    issue
        .params
        .get("path")
        .is_some_and(|at| at == "/info/type")
}

/// Nombre entre guillemets : pour une requête, Bruno le lit comme `Number` en JavaScript. Pour un dossier, non.
fn quoted(seq: &Value) -> Option<f64> {
    let text = seq.as_str().filter(|text| !text.is_empty())?;
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return Some(0.0);
    }
    let prefixes = [("0x", 16), ("0o", 8), ("0b", 2)];
    let mut whole = prefixes
        .iter()
        .filter_map(|(prefix, radix)| u64::from_str_radix(text.strip_prefix(prefix)?, *radix).ok());
    let number = whole
        .next()
        .map_or_else(|| text.parse().ok(), |whole| Some(whole as f64))?;
    number.is_finite().then_some(number)
}

/// Nom à afficher, s'il se voit.
fn shown(name: Option<&Text>) -> Option<String> {
    let name = name?;
    (!name.trim().is_empty()).then(|| short(name))
}

fn short(text: &str) -> String {
    match text.char_indices().nth(MAX_SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Nom du fichier sans son extension.
fn stem(path: &RelPath) -> String {
    let name = path.name();
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_owned()
}

/// Range les éléments dans leurs dossiers. Rend ceux du premier dossier, puis les environnements.
fn assemble(folders: Vec<(RelPath, Option<Error>)>, files: Vec<Node>) -> (Vec<Node>, Vec<Node>) {
    let mut settings = HashMap::new();
    let mut environments = Vec::new();
    let mut children: HashMap<RelPath, Vec<Node>> = HashMap::new();
    for file in files {
        let parent = file.path.parent();
        match file.kind {
            Kind::Environment => environments.push(file),
            Kind::Folder(_) => drop(settings.insert(parent, file)),
            Kind::Request { .. } => children.entry(parent).or_default().push(file),
        }
    }
    order::by_name(&mut environments);
    let top = folders.first().map(|(path, _)| path.clone());
    // Les plus profonds d'abord : le contenu d'un dossier est complet quand vient son tour.
    for (path, error) in folders.into_iter().rev() {
        let items = order::sort(children.remove(&path).unwrap_or_default());
        if Some(&path) == top.as_ref() {
            return (items, environments);
        }
        if path.as_str() == ENVIRONMENTS && items.is_empty() && error.is_none() {
            continue;
        }
        let own: Option<Node> = settings.remove(&path);
        let (name, seq, own_error) = own.map_or_else(
            || (path.name().to_owned(), None, None),
            |own| (own.name, own.seq, own.error),
        );
        children.entry(path.parent()).or_default().push(Node {
            name,
            path,
            kind: Kind::Folder(items),
            seq,
            error: error.or(own_error),
        });
    }
    (Vec::new(), environments)
}
