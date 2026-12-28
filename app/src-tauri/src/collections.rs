//! Collections ouvertes : les lire, dire ce qui a changé, retenir les choix faits sur ce poste.
//!
//! Ce qui le change est dans [`crate::gestures`], ce qui le surveille dans [`crate::watching`].
//!
//! Lire un dossier peut durer : 10 s pour 5 000 requêtes sur un partage de Windows. Personne ne tient la collection
//! pendant ce temps, sinon les frappes attendraient sans être gardées.

use crate::address;
use crate::api::*;
use crate::db::{Change, Choices, CollectionRow, DocumentRow};
use crate::document::Document;
use crate::documents::read_documents;
use crate::identity::uuid_of;
use crate::reading::Parent;
use crate::shell::{Shell, hold, hold_soon};
use iamapi_core::cookies::Jar;
use iamapi_core::error::Code;
use iamapi_core::files;
use iamapi_core::model::{self, OpenCollection, VariableContent};
use iamapi_core::oauth::Token as Granted;
use iamapi_core::store::{self, Kind, Node, Watcher};
use iamapi_core::vault::{Copied, Owner};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, Weak};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, mem, thread};

pub const MANIFEST: &str = "opencollection.yml";

/// Une collection ouverte, ou l'espace des requêtes qui n'en ont pas (`id` et `root` absents).
pub struct Space {
    pub id: Option<CollectionId>,
    pub root: Option<PathBuf>,
    inside: Mutex<Inside>,
    /// Pris en écriture le temps d'un geste sur l'arbre ; en lecture par ce qui cherche un fichier par son chemin, qu'un geste
    /// changerait en route. Se prend avant `reading` et `inside`, et jamais en attendant l'utilisateur : le geste attendrait
    /// aussi, puis tout le reste derrière lui.
    pub moving: RwLock<()>,
    /// Une lecture du dossier à la fois. Se prend sans tenir `inside`.
    reading: Mutex<()>,
    /// Une relecture attend déjà : une seconde ne trouverait rien de plus.
    is_rereading: AtomicBool,
    /// Une identité changée se demande au coffre une fois à la fois : la seconde retirerait la question de la première.
    pub identifying: Mutex<()>,
    /// L'abandonner l'arrête. `None` : dossier injoignable, collection fermée.
    pub watcher: Mutex<Option<Watcher>>,
    /// Cookies de ses requêtes, en mémoire seulement : ils partent avec elle.
    pub jar: Jar,
    /// Jetons OAuth 2.0, de même.
    pub tokens: Mutex<HashMap<TokenKey, Granted>>,
    pub runtime: Mutex<ScriptSession>,
    pub me: Weak<Self>,
}

/// Environnement, puis empreinte de la configuration résolue : en changer ne ressort jamais le jeton du précédent (D-AUTH-01).
pub type TokenKey = (Option<RelPath>, [u8; 32]);

#[derive(Default)]
pub struct ScriptSession {
    pub key: (String, Option<RelPath>),
    pub values: HashMap<String, serde_json::Value>,
}

pub struct Inside {
    /// `None` : pas encore lue, ou injoignable.
    pub store: Option<Arc<store::Collection>>,
    pub state: CollectionState,
    pub owner: Option<Owner>,
    pub copied: Option<Copied>,
    /// Propriétaire d'avant, si la question de reprendre ses secrets est posée ([`crate::renewed`]).
    pub former: Option<Owner>,
    name: String,
    rank: Option<i64>,
    pub choices: Choices,
    pub tree: Vec<TreeNode>,
    pub environments: Vec<Environment>,
    pub docs: BTreeMap<DocId, Document>,
    /// Documents gardés d'une session à l'autre, dont le fichier n'a pas encore été relu.
    pub waiting: BTreeMap<DocId, DocumentRow>,
    /// Fichiers dont héritent les requêtes et qu'aucun onglet ne montre, tels qu'ils ont été lus. Relus après tout ce qui a pu
    /// les changer.
    pub parents: BTreeMap<String, Parent>,
    /// Compte les gestes : une lecture commencée avant l'un d'eux ne vaut plus rien.
    pub turn: u64,
}

impl Space {
    pub fn new(row: CollectionRow, documents: Vec<DocumentRow>) -> Arc<Self> {
        let place = (Some(row.id.clone()), Some(row.root.clone()));
        Self::at(place, row, documents)
    }

    pub fn loose(documents: Vec<DocumentRow>) -> Arc<Self> {
        let row = CollectionRow {
            root: PathBuf::new(),
            id: CollectionId(String::new()),
            rank: None,
            choices: Choices::default(),
        };
        Self::at((None, None), row, documents)
    }

    fn at(
        (id, root): (Option<CollectionId>, Option<PathBuf>),
        row: CollectionRow,
        documents: Vec<DocumentRow>,
    ) -> Arc<Self> {
        let name = row.root.file_name().unwrap_or(row.root.as_os_str());
        let waiting = documents.into_iter().map(|row| (row.id.clone(), row));
        let inside = Inside {
            store: None,
            state: CollectionState::Loading,
            owner: None,
            copied: None,
            former: None,
            name: name.to_string_lossy().into_owned(),
            rank: row.rank,
            choices: row.choices,
            tree: Vec::new(),
            environments: Vec::new(),
            docs: BTreeMap::new(),
            waiting: waiting.collect(),
            parents: BTreeMap::new(),
            turn: 0,
        };
        Arc::new_cyclic(|me| Self {
            id,
            root,
            inside: Mutex::new(inside),
            moving: RwLock::default(),
            reading: Mutex::new(()),
            is_rereading: AtomicBool::new(false),
            identifying: Mutex::default(),
            watcher: Mutex::default(),
            jar: Jar::default(),
            tokens: Mutex::default(),
            runtime: Mutex::default(),
            me: Weak::clone(me),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Inside> {
        hold(&self.inside)
    }

    pub fn lock_soon(&self) -> Option<MutexGuard<'_, Inside>> {
        hold_soon(&self.inside)
    }

    pub fn script_scope(&self, choices: &Choices) -> String {
        let local = self.id.as_ref().map_or("", |id| id.0.as_str());
        let folder = choices.folder.as_deref().unwrap_or_default();
        let uuid = choices.uuid.map(|id| id.to_string()).unwrap_or_default();
        format!("{local}/{folder}/{uuid}")
    }

    pub fn describe(&self, inside: &Inside) -> Collection {
        let written = |files: &[PathBuf]| files.iter().map(|file| files::shown(file)).collect();
        Collection {
            script_scope: self.script_scope(&inside.choices),
            id: self.id.clone().unwrap_or(CollectionId(String::new())),
            name: inside.name.clone(),
            root: self
                .root
                .as_deref()
                .unwrap_or(Path::new(""))
                .display()
                .to_string(),
            allowed_files: written(&inside.choices.allowed_files),
            allowed_certificates: written(&inside.choices.allowed_certificates),
            state: inside.state.clone(),
            environments: inside.environments.clone(),
            environment: active(inside).map(|environment| environment.path.clone()),
        }
    }

    /// Une relecture demandée n'a pas encore commencé.
    #[cfg(test)]
    pub fn is_rereading(&self) -> bool {
        self.is_rereading.load(Ordering::Acquire)
    }

    /// Ce que SQLite garde d'elle. `None` : les requêtes sans collection n'ont pas de choix.
    pub fn line(&self, inside: &Inside) -> Option<rusqlite::Result<Change>> {
        self.row(inside).map(|row| Change::collection(&row))
    }

    pub fn row(&self, inside: &Inside) -> Option<CollectionRow> {
        Some(CollectionRow {
            root: self.root.clone()?,
            id: self.id.clone()?,
            rank: inside.rank,
            choices: inside.choices.clone(),
        })
    }
}

impl Inside {
    pub fn store(&self) -> Result<&Arc<store::Collection>, Failure> {
        let unreachable = || match &self.state {
            CollectionState::Unreachable { failure } => failure.clone(),
            _ => Failure::internal("collection pas encore lue"),
        };
        self.store.as_ref().ok_or_else(unreachable)
    }

    pub fn collection_name(&self) -> &str {
        &self.name
    }

    /// Prend ce qu'une lecture a trouvé. Rend ce qui a changé : l'arbre, puis le nom ou les environnements.
    pub fn adopt(&mut self, found: Found) -> (bool, bool) {
        let tree = mem::replace(&mut self.tree, found.tree);
        let environments = mem::replace(&mut self.environments, found.environments);
        let name = mem::replace(&mut self.name, found.name);
        self.protect();
        let is_new = self.environments != environments || self.name != name;
        (self.tree != tree, is_new)
    }

    /// La protection d'un environnement est un choix de ce poste, pas de son fichier.
    pub fn protect(&mut self) {
        for environment in &mut self.environments {
            environment.protected = self.choices.protected.contains(&environment.path.0);
        }
    }
}

/// Ce qu'une lecture du dossier a trouvé.
pub struct Found {
    name: String,
    tree: Vec<TreeNode>,
    environments: Vec<Environment>,
}

impl Found {
    pub fn read(store: &store::Collection) -> Result<Self, Failure> {
        let found = store.tree()?;
        let mut tree = Vec::new();
        flatten(&found.items, 1, &mut tree);
        let environments = found.environments.iter();
        Ok(Self {
            name: found.name,
            tree,
            environments: environments.map(|node| environment(store, node)).collect(),
        })
    }
}

impl Shell {
    pub(crate) fn space(&self, id: &CollectionId) -> Result<Arc<Space>, Failure> {
        let spaces = hold(&self.spaces);
        let found = spaces.iter().find(|space| space.id.as_ref() == Some(id));
        found
            .cloned()
            .ok_or_else(|| Failure::internal("collection fermée"))
    }

    /// Tient la collection, une fois lue ou dite injoignable.
    pub(crate) fn loaded<'a>(&self, space: &'a Space) -> MutexGuard<'a, Inside> {
        let is_new = |inside: &Inside| matches!(inside.state, CollectionState::Loading);
        let inside = space.lock();
        let Some(root) = space.root.as_ref().filter(|_| is_new(&inside)) else {
            return inside;
        };
        drop(inside);
        let _alone = hold(&space.reading);
        if !is_new(&space.lock()) {
            return space.lock();
        }
        let read = self.first_read(space, root);
        let mut inside = space.lock();
        match read {
            Ok((store, found, chosen)) => {
                inside.store = Some(store);
                inside.state = CollectionState::Ready;
                inside.adopt(found);
                let choice = &mut inside.choices.environment;
                *choice = choice.take().or(chosen);
                // Avant que personne ne cherche l'élément à sa place d'avant.
                self.finish_gesture(space, &mut inside);
            }
            Err(failure) => {
                *hold(&space.watcher) = None;
                inside.state = CollectionState::Unreachable { failure };
            }
        }
        inside
    }

    /// Le dossier, et l'environnement que l'équipe a choisi dans Bruno. Surveillé avant d'être lu : un changement fait pendant
    /// cette lecture n'échappe pas.
    fn first_read(
        &self,
        space: &Space,
        root: &Path,
    ) -> Result<(Arc<store::Collection>, Found, Option<String>), Failure> {
        let store = Arc::new(store::Collection::open(root)?);
        let watched = self.watch(space, &store);
        let found = Found::read(&store)?;
        if let Err(error) = watched {
            self.fail(error.into());
        }
        let chosen = first_choice(&store, &found.environments);
        Ok((store, found, chosen))
    }

    /// Comme [`Shell::loaded`], pour ce qui a besoin du dossier.
    pub(crate) fn ready<'a>(&self, space: &'a Space) -> Result<MutexGuard<'a, Inside>, Failure> {
        let inside = self.loaded(space);
        if space.root.is_some() {
            inside.store()?;
        }
        Ok(inside)
    }

    /// Premier chargement, sur un fil à part.
    pub(crate) fn load(self: &Arc<Self>, space: &Arc<Space>) {
        let collection = {
            let mut inside = self.loaded(space);
            // Des brouillons ont pu se montrer sans leur fichier, tant que le dossier était injoignable.
            self.meet_all(space, &mut inside);
            space.describe(&inside)
        };
        self.emit(AppEvent::CollectionChanged { collection });
        if space.lock().store.is_some() {
            self.recognize(space);
            self.attach(space);
            self.tidy(space);
        }
    }

    pub fn collection_open(self: &Arc<Self>) -> Result<Option<Collection>, Failure> {
        let Some(root) = self.host.pick_folder(&self.say("ui.collection.open")) else {
            return Ok(None);
        };
        self.open_folder(root).map(Some)
    }

    /// Il se garde comme un texte : perdu au redémarrage, il emporterait ses brouillons.
    pub(crate) fn check_folder(&self, root: &Path) -> Result<(), Failure> {
        match root.to_str() {
            Some(_) => Ok(()),
            None => Err(Failure::ui("ui.folder_name").with("path", root.display().to_string())),
        }
    }

    /// Un dossier refusé n'est pas retenu : rien ne s'ajoute à la liste.
    pub(crate) fn open_folder(self: &Arc<Self>, root: PathBuf) -> Result<Collection, Failure> {
        self.check_folder(&root)?;
        if let Some(space) = self.already_open(&root) {
            self.collection_retry(space.id.clone().unwrap_or(CollectionId(String::new())))?;
            return Ok(space.describe(&space.lock()));
        }
        let known = {
            let mut closed = hold(&self.closed);
            let at = closed.iter().position(|row| row.root == root);
            at.map(|at| closed.remove(at))
        };
        let new = || CollectionRow {
            root: root.clone(),
            id: CollectionId(uuid::Uuid::new_v4().to_string()),
            rank: None,
            choices: Choices::default(),
        };
        let mut row = known.unwrap_or_else(new);
        // L'heure d'ouverture range les collections sans demander leur rang aux autres, dont une ne répond peut-être plus.
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        row.rank = Some(now.unwrap_or_default().as_millis() as i64);
        let space = Space::new(row.clone(), Vec::new());
        let opened = self.ready(&space).map(|inside| {
            self.keep_collection(&space, &inside);
            space.describe(&inside)
        });
        let collection = opened.inspect_err(|_| {
            row.rank = None;
            hold(&self.closed).push(row);
        })?;
        hold(&self.spaces).push(Arc::clone(&space));
        self.emit(AppEvent::CollectionChanged { collection });
        // Avant de rendre la main : une requête ouverte entre-temps le serait deux fois.
        self.recognize(&space);
        let collection = space.describe(&space.lock());
        // Le coffre peut attendre l'utilisateur : la collection, elle, est prête.
        let shell = Arc::clone(self);
        thread::spawn(move || {
            shell.attach(&space);
            shell.tidy(&space);
        });
        Ok(collection)
    }

    fn already_open(&self, root: &Path) -> Option<Arc<Space>> {
        let spaces = hold(&self.spaces).clone();
        let exact = spaces
            .iter()
            .find(|space| space.root.as_deref() == Some(root));
        exact.cloned().or_else(|| {
            // Le même dossier sous un autre nom : lien, casse, lecteur réseau.
            let real = fs::canonicalize(root).ok()?;
            let is_same = |space: &Arc<Space>| {
                let is_read = space
                    .lock_soon()
                    .is_some_and(|inside| inside.store.is_some());
                let other = space.root.as_deref().filter(|_| is_read);
                other
                    .and_then(|other| fs::canonicalize(other).ok())
                    .as_ref()
                    == Some(&real)
            };
            spaces.into_iter().find(is_same)
        })
    }

    pub fn collection_retry(self: &Arc<Self>, collection: CollectionId) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let is_unreachable = {
            let mut inside = space.lock();
            let is_unreachable = matches!(inside.state, CollectionState::Unreachable { .. });
            if is_unreachable {
                inside.state = CollectionState::Loading;
            }
            is_unreachable
        };
        if is_unreachable {
            self.load(&space);
        } else if hold(&space.watcher).is_none() {
            self.watch_again(&space);
        }
        Ok(())
    }

    /// Ne touche à aucun fichier. Ses choix restent pour la prochaine ouverture.
    pub fn collection_close(&self, collection: CollectionId) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let _still = still(&space.moving);
        let mut inside = space.lock();
        let is_kept = inside.waiting.values().any(|row| row.draft.is_some());
        if is_kept
            || inside
                .docs
                .values()
                .any(|doc| doc.state() != DocState::Saved)
        {
            return Err(Failure::ui("ui.collection_has_drafts"));
        }
        let ids: Vec<_> = inside
            .docs
            .keys()
            .chain(inside.waiting.keys())
            .cloned()
            .collect();
        for id in ids {
            self.drop_document(&mut inside, &id);
        }
        inside.rank = None;
        self.keep_collection(&space, &inside);
        hold(&self.closed).extend(space.row(&inside));
        drop(inside);
        // Un envoi qui finit de s'arrêter la tient encore.
        space.jar.clear();
        hold(&space.tokens).clear();
        *hold(&space.watcher) = None;
        hold(&self.spaces).retain(|other| !Arc::ptr_eq(other, &space));
        Ok(())
    }

    pub fn collection_tree(&self, collection: CollectionId) -> Result<Vec<TreeNode>, Failure> {
        let space = self.space(&collection)?;
        let tree = self.ready(&space)?.tree.clone();
        Ok(tree)
    }

    pub fn environment_select(
        &self,
        collection: CollectionId,
        environment: Option<RelPath>,
    ) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let mut inside = self.ready(&space)?;
        if let Some(chosen) = &environment {
            known_environment(&inside, chosen)?;
        }
        inside.choices.environment = Some(environment.map(|path| path.0).unwrap_or_default());
        self.keep_collection(&space, &inside);
        drop(inside);
        self.emit(AppEvent::VariablesChanged { collection });
        Ok(())
    }

    pub fn environment_protect(
        &self,
        collection: CollectionId,
        environment: RelPath,
        protected: bool,
    ) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let mut inside = self.ready(&space)?;
        let at = known_environment(&inside, &environment)?;
        inside.environments[at].protected = protected;
        let protected_ones = &mut inside.choices.protected;
        protected_ones.retain(|path| *path != environment.0);
        if protected {
            protected_ones.push(environment.0);
        }
        self.keep_collection(&space, &inside);
        let collection = space.describe(&inside);
        drop(inside);
        self.emit(AppEvent::CollectionChanged { collection });
        Ok(())
    }

    pub(crate) fn keep_collection(&self, space: &Space, inside: &Inside) {
        self.keep(space.line(inside));
    }

    // ---- Changements venus d'ailleurs

    /// Relit toutes les collections en arrière-plan, et annonce ce qui a changé. Au retour de la fenêtre au premier plan : sur
    /// un partage réseau, la surveillance ne voit pas ce que font les autres postes.
    pub fn reread_all(self: &Arc<Self>) {
        for space in hold(&self.spaces).clone() {
            self.reread_later(space);
        }
    }

    pub(crate) fn reread_later(self: &Arc<Self>, space: Arc<Space>) {
        if space.root.is_none() || space.is_rereading.swap(true, Ordering::AcqRel) {
            return;
        }
        let shell = Arc::clone(self);
        thread::spawn(move || shell.reread(&space));
    }

    /// Relit le dossier et ses documents ouverts, sans tenir la collection, puis annonce ce qui a changé.
    pub(crate) fn reread(&self, space: &Space) {
        while !self.is_reread(space) {}
    }

    /// Faux : un geste a changé l'arbre pendant la lecture, elle est à refaire.
    fn is_reread(&self, space: &Space) -> bool {
        let Some(id) = &space.id else { return true };
        let still = still(&space.moving);
        let _alone = hold(&space.reading);
        space.is_rereading.store(false, Ordering::Release);
        let (store, turn) = {
            let inside = space.lock();
            (inside.store.clone(), inside.turn)
        };
        drop(still);
        // Injoignable un instant : ce qui est à l'écran reste, et l'enregistrement dira ce qui manque.
        let Some((store, Ok(found))) = store.map(|store| (Arc::clone(&store), Found::read(&store)))
        else {
            return true;
        };
        let (is_tree_new, is_collection_new) = {
            let mut inside = space.lock();
            if inside.turn != turn {
                return false;
            }
            inside.adopt(found)
        };
        // Sur un partage réseau, personne d'autre ne le dirait.
        if let Some(id) = uuid_of(&store) {
            self.identity_seen(space, id);
        }
        if is_tree_new {
            self.emit(AppEvent::TreeChanged {
                collection: id.clone(),
            });
        }
        let read = read_documents(space, &store);
        let Some(is_document_new) = read.map_or(Some(false), |read| self.adopt(space, turn, read))
        else {
            return false;
        };
        if is_collection_new {
            let collection = space.describe(&space.lock());
            self.emit(AppEvent::CollectionChanged { collection });
        }
        // Toujours demandé : c'est ce qui oublie ceux qui ont changé.
        let are_parents_new = !self.changed_parents(space).is_empty();
        if is_document_new || is_collection_new || are_parents_new {
            self.emit(AppEvent::VariablesChanged {
                collection: id.clone(),
            });
        }
        true
    }
}

/// Environnement actif. Absent de cette branche Git, il ne sert pas : le choix est gardé pour son retour.
pub fn active(inside: &Inside) -> Option<&Environment> {
    let chosen = inside.choices.environment.as_deref()?;
    let mut environments = inside.environments.iter();
    environments.find(|environment| environment.path.0 == chosen)
}

/// Tant que ceci est tenu, aucun geste ne change un chemin.
pub(crate) fn still(moving: &RwLock<()>) -> RwLockReadGuard<'_, ()> {
    moving.read().unwrap_or_else(PoisonError::into_inner)
}

fn known_environment(inside: &Inside, path: &RelPath) -> Result<usize, Failure> {
    let found = inside
        .environments
        .iter()
        .position(|environment| environment.path == *path);
    found.ok_or_else(|| missing(&path.0))
}

pub fn missing(path: &str) -> Failure {
    Failure::ui(Code::StoreMissing.as_str()).with("path", path)
}

/// À la première ouverture, l'environnement que l'équipe a choisi dans Bruno.
fn first_choice(store: &store::Collection, environments: &[Environment]) -> Option<String> {
    let manifest = store::RelPath::new(MANIFEST).and_then(|path| store.read(&path));
    let collection = OpenCollection::from_value(&manifest.ok()?.value).value;
    let bruno = collection.extensions.get("bruno")?;
    let name = bruno["presets"]["defaultEnvironment"].as_str()?;
    let mut named = environments.iter();
    let chosen = named.find(|environment| environment.name == name)?;
    Some(chosen.path.0.clone())
}

fn flatten(nodes: &[Node], depth: u16, into: &mut Vec<TreeNode>) {
    for node in nodes {
        let (kind, method, address) = match &node.kind {
            Kind::Folder(_) => (NodeKind::Folder, "", ""),
            Kind::Environment => (NodeKind::Unknown, "", ""),
            Kind::Request {
                protocol,
                method,
                address,
            } => (kind(protocol), method.as_str(), address.as_str()),
        };
        into.push(TreeNode {
            path: RelPath(node.path.to_string()),
            depth,
            name: node.name.clone(),
            kind,
            method: method.to_owned(),
            address: address::shown(address),
            failure: node.error.as_ref().map(Failure::from),
        });
        if let Kind::Folder(items) = &node.kind {
            flatten(items, depth.saturating_add(1), into);
        }
    }
}

fn kind(protocol: &str) -> NodeKind {
    match protocol {
        "http" => NodeKind::Http,
        "graphql" => NodeKind::Graphql,
        "grpc" => NodeKind::Grpc,
        "websocket" => NodeKind::Websocket,
        "script" => NodeKind::Script,
        "app" => NodeKind::App,
        _ => NodeKind::Unknown,
    }
}

fn environment(store: &store::Collection, node: &Node) -> Environment {
    let mut environment = Environment {
        protected: false,
        path: RelPath(node.path.to_string()),
        name: node.name.clone(),
        color: None,
        address: None,
        failure: node.error.as_ref().map(Failure::from),
    };
    if environment.failure.is_some() {
        return environment;
    }
    match store.read(&node.path) {
        Err(error) => environment.failure = Some(error.into()),
        Ok(snapshot) => {
            let file = model::Environment::from_value(&snapshot.value).value;
            environment.color = file
                .color
                .as_deref()
                .filter(|color| is_color(color))
                .map(str::to_owned);
            environment.address = ["host", "baseUrl"]
                .iter()
                .find_map(|name| server(&file, name))
                .map(|server| address::shown(&server));
        }
    }
    environment
}

/// Posée dans une couleur CSS : rien d'autre que `#RRGGBB`.
fn is_color(text: &str) -> bool {
    let digits = text.strip_prefix('#');
    digits.is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn server(file: &model::Environment, name: &str) -> Option<String> {
    let mut active = model::active(&file.variables);
    let variable = active.find(|variable| &*variable.name == name)?;
    match &variable.content {
        VariableContent::Secret(_) => None,
        VariableContent::Value(value) => {
            let text = value.selected()?.data.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
    }
}
