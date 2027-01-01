//! Import d'un fichier Postman (docs/06, section 3) : le choisir, montrer ce qui sera créé, l'écrire, l'annuler ([`undo`]).
//! `convert` lit et prépare, `store` écrit d'un coup ; ici, la destination, les secrets, et ce qui reste d'un arrêt.
//!
//! **Entier ou défait.** Ses fichiers prennent leur place d'un seul nom ; ses secrets, eux, sont dans un autre fichier. Il se fait
//! donc en quatre temps : noter l'import dans SQLite ([`Landing`]), poser ses secrets au coffre sous une portée à part, ce qui
//! prouve aussi qu'il les accepte, écrire les fichiers, puis noter d'un seul tenant la fin de l'import et le trajet de ses secrets
//! ([`crate::routes`]). Coupé, le démarrage suivant regarde si les fichiers sont là : ils le sont tous, ou aucun.
//!
//! **Le reste de la collection n'attend que le nom** : écrire des milliers de fichiers dans un dossier caché ne retient ni une
//! ouverture, ni un enregistrement, ni un geste.

use crate::api::*;
use crate::collections::{MANIFEST, Space};
use crate::data;
use crate::db::Change;
use crate::documents::check_there;
use crate::gestures::{Begun, Step, Subject};
use crate::routes::{Home, Place, Route};
use crate::shell::{Shell, hold};
use iamapi_core::convert::{self, Import};
use iamapi_core::error::Code;
use iamapi_core::files;
use iamapi_core::store::{
    self, Done, Hash, NewFile, Progress, RelPath as StorePath, Rewritten, StagedFolder,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

mod undo;

/// Nom de cette liste dans SQLite.
pub const LANDINGS: &str = "imports";

/// Entre deux annonces de l'avancement. Un import plus court n'en fait aucune.
const STEP: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 200 });

/// Portées d'un secret dans une collection, sans leur chemin.
const SCOPES: [&str; 4] = ["collection", "environment", "folder", "request"];

/// Le plan montré, l'import qui s'écrit, et le dernier fini, qui peut encore s'annuler.
#[derive(Default)]
pub struct Imports {
    planned: Option<Arc<Planned>>,
    writing: Option<(ImportId, Arc<Progress>)>,
    done: Option<Arrived>,
}

/// Collection de destination, et dossier. `None` : une nouvelle collection.
type Target = Option<(Arc<Space>, StorePath)>;

struct Planned {
    id: ImportId,
    import: Arc<Import>,
    into: Target,
    plan: convert::Plan,
}

/// Import terminé.
#[derive(Clone)]
struct Arrived {
    id: ImportId,
    collection: CollectionId,
    /// Il a créé cette collection.
    is_new: bool,
    /// Numéros de son dossier, puis de celui qui le contient ([`data::identity`]). `None` : il ne l'a pas créée, ou ce disque n'en donne
    /// pas.
    place: Option<(String, String)>,
    /// Sinon, ce que le coffre garde à la place de ses éléments n'est pas de lui.
    has_secrets: bool,
    /// Ses fichiers, tels qu'il les a laissés. Nos gestes sur l'arbre les tiennent à jour.
    made: HashMap<String, Hash>,
}

/// Import commencé. Rien n'y dit ce qu'il contient : ses secrets ont leur portée au coffre, et ses fichiers se voient.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Landing {
    id: String,
    /// La collection, ou celle qu'il crée.
    root: PathBuf,
    /// Élément qu'il ajoute à une collection qui existait.
    top: Option<String>,
    has_secrets: bool,
    /// Numéro du dossier qu'il ajoute ou crée ([`data::identity`]), noté juste avant qu'il ne prenne son nom : renommé entre un arrêt
    /// et le démarrage suivant, il se reconnaît encore. `None` : pas encore écrit, ou un environnement.
    #[serde(default)]
    mark: Option<String>,
}

impl Landing {
    /// Portée où ses secrets attendent, chez l'application.
    fn scope(&self) -> String {
        format!("import/{}", self.id)
    }

    /// Le même, là où sont ses fichiers maintenant. Premier `None` : la destination ne répond pas, un disque débranché par exemple.
    /// Second : ils ne sont nulle part.
    fn found(&self) -> Option<Option<Self>> {
        let place = match &self.top {
            Some(top) => {
                store::Collection::open(&self.root).ok()?;
                self.root.join(top)
            }
            None => self.root.clone(),
        };
        let parent = place.parent()?;
        if self.top.is_none() {
            if !parent.is_dir() {
                return None;
            }
            // Coupé en nommant la collection, il y laisse son dossier caché, là où aucun autre balayage ne passe.
            files::sweep(&[parent.to_owned()], false);
        }
        let mut entries = fs::read_dir(parent).into_iter().flatten().flatten();
        let own = self.mark.as_ref().and_then(|mark| {
            entries.find(|entry| {
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                is_folder && data::identity(&entry.path()).as_ref() == Some(mark)
            })
        });
        let is_there = match self.top {
            Some(_) => place.exists(),
            None => place.join(MANIFEST).exists(),
        };
        let place = own.map(|entry| entry.path()).or(is_there.then_some(place));
        Some(place.map(|place| self.at(place)))
    }

    fn at(&self, place: PathBuf) -> Self {
        let mut now = self.clone();
        match &mut now.top {
            Some(top) => {
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                let start = top.rfind('/').map_or(0, |at| at + 1);
                top.replace_range(start.., &name);
            }
            None => now.root = place,
        }
        now
    }
}

impl Shell {
    // ---- Le plan

    /// Passe par le rapport et le choix de dossier habituels. Aucun envoi.
    pub fn example_plan(&self) -> Result<ImportPlan, Failure> {
        let import = Arc::new(Import::read(include_bytes!("example.json"))?);
        let name = import.name().to_owned();
        self.planned(import, None, &name)
    }

    pub fn import_pick(
        &self,
        collection: Option<CollectionId>,
        parent: RelPath,
    ) -> Result<Option<ImportPlan>, Failure> {
        let into = self.target(collection, &parent)?;
        let Some(file) = self.host.pick_file(&self.say("ui.import.file")) else {
            return Ok(None);
        };
        let import = Arc::new(Import::open(&file)?);
        let name = import.name().to_owned();
        self.planned(import, into, &name).map(Some)
    }

    pub fn import_place(
        &self,
        plan: ImportId,
        collection: Option<CollectionId>,
        parent: RelPath,
        name: String,
    ) -> Result<ImportPlan, Failure> {
        let import = Arc::clone(&self.known_plan(&plan)?.import);
        let into = self.target(collection, &parent)?;
        self.planned(import, into, &name)
    }

    fn target(
        &self,
        collection: Option<CollectionId>,
        parent: &RelPath,
    ) -> Result<Target, Failure> {
        let space = collection.map(|id| self.space(&id)).transpose()?;
        let parent = StorePath::new(&parent.0)?;
        Ok(space.map(|space| (space, parent)))
    }

    /// Prépare l'import et le retient à la place du précédent. Refusé, le précédent reste valable.
    fn planned(
        &self,
        import: Arc<Import>,
        into: Target,
        name: &str,
    ) -> Result<ImportPlan, Failure> {
        let store = match &into {
            Some((space, parent)) => Some((self.ready(space)?.store()?.clone(), parent)),
            None => None,
        };
        let taken = into.as_ref().map(|(space, at)| self.claimed(space, at));
        let plan = import.plan_beside(
            name,
            store.as_ref().map(|(store, parent)| (&**store, *parent)),
            &taken.unwrap_or_default(),
        )?;
        let id = ImportId(uuid::Uuid::new_v4().to_string());
        let shown = ImportPlan {
            id: id.clone(),
            kind: plan.kind.into(),
            name: plan.name.clone(),
            requests: u32::try_from(plan.requests).unwrap_or(u32::MAX),
            secrets: plan.secrets.iter().map(|(place, _)| place.into()).collect(),
            lines: plan.lines.iter().map(ImportLine::from).collect(),
        };
        hold(&self.imports).planned = Some(Arc::new(Planned {
            id,
            import,
            into,
            plan,
        }));
        Ok(shown)
    }

    /// Noms sous lesquels le coffre garde les secrets d'un élément de ce dossier, absent peut-être : sur une autre branche, ou à la
    /// corbeille. Un import qui prendrait sa place remplacerait ses secrets, et les effacerait en s'annulant. Vide : le coffre n'est
    /// pas ouvert.
    fn claimed(&self, space: &Space, folder: &StorePath) -> Vec<String> {
        let own = |scope: &str| {
            let (kind, path) = scope.split_once('/')?;
            match (kind, folder.as_str()) {
                ("environment", _) => Some(format!("{path}.yml")),
                ("folder" | "request", folder) => {
                    let inside = match folder {
                        "" => path,
                        folder => path.strip_prefix(folder)?.strip_prefix('/')?,
                    };
                    inside.split('/').next().map(str::to_owned)
                }
                _ => None,
            }
        };
        let names = self.names_in(space).unwrap_or_default().into_iter();
        names.filter_map(|(scope, _)| own(&scope)).collect()
    }

    fn known_plan(&self, id: &ImportId) -> Result<Arc<Planned>, Failure> {
        let planned = hold(&self.imports).planned.clone();
        planned.filter(|plan| plan.id == *id).ok_or_else(gone)
    }

    // ---- L'écrire

    /// `None` : l'utilisateur n'a pas choisi où créer la collection. Rien n'est écrit, et le plan reste valable, comme après tout
    /// refus.
    pub fn import_apply(self: &Arc<Self>, plan: ImportId) -> Result<Option<ImportResult>, Failure> {
        let _alone = hold(&self.importing);
        let planned = self.known_plan(&plan)?;
        if let Some((space, _)) = &planned.into {
            self.still_open(space)?;
        }
        let has_secrets = !planned.plan.secrets.is_empty();
        if has_secrets {
            // Avant de demander où : refusé ensuite, le choix serait à refaire.
            self.may_keep(&planned.into)?;
        }
        let Some((root, top)) = self.landing_place(&planned)? else {
            return Ok(None);
        };
        let mut landing = Landing {
            id: plan.0.clone(),
            root,
            top: top.as_ref().map(ToString::to_string),
            has_secrets,
            mark: None,
        };
        self.note_landing(&landing)?;
        let progress = Arc::new(Progress::default());
        hold(&self.imports).writing = Some((plan.clone(), Arc::clone(&progress)));
        let written = self.telling(&planned, &progress, || {
            self.set_apart(&landing, &planned.plan)?;
            self.write(&planned, &mut landing, top, &progress)
        });
        hold(&self.imports).writing = None;
        let (collection, made) = written.inspect_err(|_| {
            self.land(&landing, None);
            if let Some((space, _)) = &planned.into {
                // Un dossier renommé pendant l'écriture a emporté ce qui s'y préparait.
                self.tidy(space);
            }
        })?;
        let is_new = planned.into.is_none();
        let around = landing.root.parent().filter(|_| is_new);
        let place = landing.mark.zip(around.and_then(data::identity));
        let mut imports = hold(&self.imports);
        imports.planned = None;
        imports.done = Some(Arrived {
            id: plan,
            collection: collection.clone(),
            is_new,
            place,
            has_secrets,
            made,
        });
        Ok(Some(ImportResult {
            collection,
            lines: planned.plan.lines.iter().map(ImportLine::from).collect(),
        }))
    }

    /// Dit où en est l'écriture tant que `work` dure.
    fn telling<T>(&self, planned: &Planned, progress: &Progress, work: impl FnOnce() -> T) -> T {
        let (working, ended) = mpsc::channel::<()>();
        thread::scope(|scope| {
            scope.spawn(move || {
                while ended.recv_timeout(STEP) == Err(RecvTimeoutError::Timeout) {
                    self.emit(AppEvent::ImportProgress {
                        plan: planned.id.clone(),
                        written: progress.written.load(Relaxed),
                        total: planned.plan.files.len(),
                    });
                }
            });
            let done = work();
            drop(working);
            done
        })
    }

    /// Ce que le coffre refuserait se dit avant le premier fichier.
    fn may_keep(&self, into: &Target) -> Result<(), Failure> {
        let is_copied =
            |space: &Space| matches!(space.lock().state, CollectionState::Copied { .. });
        if into.as_ref().is_some_and(|(space, _)| is_copied(space)) {
            return Err(Failure::ui(Code::SecretsCopy.as_str()));
        }
        self.settle_first()?;
        self.try_vault()
    }

    /// Plus aucun secret en route.
    fn settle_first(&self) -> Result<(), Failure> {
        // Son texte dirait d'enregistrer : il ne s'agit pas de cela, rien n'a lieu.
        let is_owing = |failure: &Failure| failure.code == "ui.draft_storage";
        self.settle().map_err(|failure| match is_owing(&failure) {
            true => Failure::ui("ui.gesture_refused"),
            false => failure,
        })
    }

    /// Dossier de la collection, et élément que l'import y ajoute s'il ne la crée pas.
    fn landing_place(
        &self,
        planned: &Planned,
    ) -> Result<Option<(PathBuf, Option<StorePath>)>, Failure> {
        if let Some((space, _)) = &planned.into {
            let first = planned.plan.files.first().map(|file| &file.path);
            let first = first.ok_or_else(|| Failure::internal("import vide"))?;
            // Le `folder.yml` du dossier qu'il crée, ou un environnement.
            let top = match planned.plan.kind {
                convert::ImportKind::PostmanCollection => first.parent(),
                convert::ImportKind::PostmanEnvironment => first.clone(),
            };
            return Ok(Some((space.root.clone().unwrap_or_default(), Some(top))));
        }
        let Some(parent) = self.host.pick_folder(&self.say("ui.collection.create")) else {
            return Ok(None);
        };
        let root = parent.join(store::file_stem(&planned.plan.name));
        self.check_folder(&root)?;
        // Avant la note : au démarrage suivant, ce dossier passerait pour celui de l'import.
        match fs::symlink_metadata(&root) {
            Ok(_) => Err(Failure::ui(Code::StoreExists.as_str())),
            Err(_) => Ok(Some((root, None))),
        }
    }

    fn write(
        self: &Arc<Self>,
        planned: &Planned,
        landing: &mut Landing,
        top: Option<StorePath>,
        progress: &Progress,
    ) -> Result<(CollectionId, HashMap<String, Hash>), Failure> {
        let files = &planned.plan.files;
        let (id, created) = match (&planned.into, top) {
            (Some(into), Some(top)) => self.write_into(files, landing, into, &top, progress)?,
            _ => self.write_new(files, landing, progress)?,
        };
        let made = created.into_iter();
        let made = made.map(|file| (file.path.to_string(), file.after));
        Ok((id, made.collect()))
    }

    fn write_new(
        self: &Arc<Self>,
        files: &[NewFile],
        landing: &mut Landing,
        progress: &Progress,
    ) -> Result<(CollectionId, Vec<Rewritten>), Failure> {
        let staged = store::Collection::stage_new(&landing.root, files, progress)?;
        self.note_mark(landing, &staged)?;
        still_wanted(progress)?;
        let (store, created) = store::Collection::init_staged(&landing.root, staged)?;
        // Ouverte d'abord : coupé après la note, plus rien ne dirait à l'utilisateur où elle est.
        let opened = self.open_folder(landing.root.clone());
        self.landed(landing, home_of(landing, &store));
        Ok((opened?.id, created))
    }

    /// Rend les fichiers de l'import, sans les voisins renumérotés.
    fn write_into(
        self: &Arc<Self>,
        files: &[NewFile],
        landing: &mut Landing,
        (space, parent): &(Arc<Space>, StorePath),
        top: &StorePath,
        progress: &Progress,
    ) -> Result<(CollectionId, Vec<Rewritten>), Failure> {
        let store = Arc::clone(self.ready(space)?.store()?);
        check_there(&store)?;
        // Une question sur cette collection se pose avant. Sans identité, elle n'en a pas ; la lui donner attend que l'import ait eu
        // lieu, sinon un refus laisserait `iamapi.json` dans son dépôt.
        if landing.has_secrets && store.id()?.is_some() {
            self.owner_to_read(space)?;
        }
        // Le coffre était fermé quand le plan a choisi ce nom.
        let mut claimed = self.claimed(space, parent).into_iter();
        if claimed.any(|name| name == top.name()) {
            return Err(Failure::ui("ui.import.name_kept").with("name", top.name()));
        }
        let staged = store.stage(files, progress)?;
        if let Some(staged) = &staged {
            self.note_mark(landing, staged)?;
        }
        still_wanted(progress)?;
        let mut created = Vec::new();
        self.gesture(space, Subject::New(None), |store| {
            let all = store.create_staged(files, staged)?;
            // Un voisin renuméroté peut recevoir là son premier `folder.yml`.
            let is_ours = |file: &Rewritten| {
                let own = file.path.as_str().strip_prefix(top.as_str());
                own.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            let (own, rewritten) = all.into_iter().partition(is_ours);
            created = own;
            let path = top.clone();
            Ok(Done { path, rewritten })
        })?;
        if landing.has_secrets {
            let owner = self.owner_to_read(space);
            let done = owner.and_then(|owner| self.before_a_secret(space, &owner));
            if let Err(failure) = done {
                self.fail(failure);
            }
        }
        let home = self.home(space, &space.lock());
        self.landed(landing, home);
        let id = space.id.clone().ok_or_else(gone)?;
        Ok((id, created))
    }

    // ---- Ses secrets, et sa note

    fn set_apart(&self, landing: &Landing, plan: &convert::Plan) -> Result<(), Failure> {
        if !landing.has_secrets {
            return Ok(());
        }
        let owner = self.own_owner()?;
        let apart = landing.scope();
        let secrets = plan.secrets.iter().map(|(place, secret)| {
            let scope = format!("{apart}/{}", place.scope);
            ((scope, place.name.clone()), secret.clone())
        });
        self.vault(|vault| vault.set_all(&owner, secrets))
    }

    /// Note cet import, ou ce qu'on en sait de plus. Refusé, il n'a pas lieu.
    fn note_landing(&self, landing: &Landing) -> Result<(), Failure> {
        let mut landings = hold(&self.landings);
        let before = landings.clone();
        landings.retain(|other| other.id != landing.id);
        landings.push(landing.clone());
        if let Err(error) = self.db.keep([Change::note(LANDINGS, &*landings)]) {
            self.not_kept(&error);
            *landings = before;
            // Retenue, elle se garderait plus tard, sans son import : celle-ci la remplace.
            let _ = self.db.keep([Change::note(LANDINGS, &*landings)]);
            return Err(Failure::ui("ui.gesture_refused"));
        }
        Ok(())
    }

    fn note_mark(&self, landing: &mut Landing, staged: &StagedFolder) -> Result<(), Failure> {
        landing.mark = data::identity(&staged.path());
        self.note_landing(landing)
    }

    /// Ses fichiers sont là. Si la collection n'a pas pu recevoir d'identité, ses secrets n'ont pas encore d'arrivée : ils restent à
    /// part, et le démarrage suivant finit.
    fn landed(&self, landing: &Landing, home: Option<Home>) {
        if home.is_some() || !landing.has_secrets {
            self.land(landing, home.map(|home| (home, landing.top.clone())));
        }
    }

    /// L'import est fini, et ses secrets vont chez `arrival`, avec l'élément qui les cite et le nom qu'il porte maintenant. `None` :
    /// rien n'a été créé, ils s'oublient.
    fn land(&self, landing: &Landing, arrival: Option<(Home, Option<String>)>) {
        let apart = |scope: String| Place {
            home: self.own_home(),
            scope,
        };
        let routes = match arrival {
            _ if !landing.has_secrets => Vec::new(),
            None => vec![Route::new(apart(landing.scope()), None)],
            Some((home, top)) => {
                let is_renamed = top != landing.top;
                let within = |scope: &str, top: &Option<String>| match top {
                    Some(top) if is_renamed => format!("{scope}/{top}"),
                    _ => scope.to_owned(),
                };
                let route = |scope: &str| {
                    let from = within(scope, &landing.top);
                    let from = apart(format!("{}/{from}", landing.scope()));
                    let (home, scope) = (home.clone(), within(scope, &top));
                    Route::new(from, Some(Place { home, scope }))
                };
                SCOPES.map(route).into()
            }
        };
        let mut landings = hold(&self.landings);
        landings.retain(|other| other.id != landing.id);
        self.note_routes(routes, vec![Change::note(LANDINGS, &*landings)]);
        drop(landings);
        self.settle_or_tell();
    }

    /// Au démarrage : les imports que l'arrêt de l'application a coupés. Une destination qui ne répond pas attend le suivant.
    pub(crate) fn finish_imports(self: &Arc<Self>) {
        let _alone = hold(&self.importing);
        let landings = hold(&self.landings).clone();
        for landing in landings {
            let Some(found) = landing.found() else {
                continue;
            };
            let arrival = found.map(|now| {
                let store = store::Collection::open(&now.root).ok();
                (store.and_then(|store| home_of(&now, &store)), now)
            });
            let arrival = match arrival {
                None => None,
                // Sans identité, ses secrets n'ont pas encore d'arrivée.
                Some((None, _)) => continue,
                Some((Some(home), now)) => {
                    if now.top.is_none()
                        && let Err(failure) = self.open_folder(now.root)
                    {
                        self.fail(failure);
                    }
                    Some((home, now.top))
                }
            };
            self.land(&landing, arrival);
            self.log("import coupé, fini au démarrage");
        }
    }

    /// Un import qui peut encore s'annuler suit nos gestes. Déplacé, ou renuméroté parce qu'un voisin arrive, un fichier n'en est
    /// pas modifié ; renommé, si. Jeté, il n'est plus à chercher.
    pub(crate) fn import_follows(&self, space: &Space, begun: Option<&Begun>, done: &Done) {
        let mut imports = hold(&self.imports);
        let Some(arrived) = &mut imports.done else {
            return;
        };
        if space.id.as_ref() != Some(&arrived.collection) {
            return;
        }
        if let Some(begun) = begun.filter(|begun| matches!(begun.step, Step::Trash(_))) {
            let made = &mut arrived.made;
            made.retain(|path, _| crate::routes::rerouted(path, &begun.from, "").is_none());
        }
        if let Some(begun) = begun.filter(|begun| begun.changes_place()) {
            let made = std::mem::take(&mut arrived.made).into_iter();
            let made = made.map(|(path, hash)| {
                let new = crate::routes::rerouted(&path, &begun.from, done.path.as_str());
                (new.unwrap_or(path), hash)
            });
            arrived.made = made.collect();
        }
        for file in &done.rewritten {
            let is_renamed = begun.is_some_and(|begun| begun.renames(&done.path, &file.path));
            if let Some(known) = arrived.made.get_mut(file.path.as_str())
                && Some(*known) == file.before
                && !is_renamed
            {
                *known = file.after;
            }
        }
    }
}

/// Annulé juste après le dernier fichier : il n'a pas encore son nom.
fn still_wanted(progress: &Progress) -> Result<(), Failure> {
    match progress.stop.load(Relaxed) {
        true => Err(Failure::ui("ui.cancelled")),
        false => Ok(()),
    }
}

fn gone() -> Failure {
    Failure::ui(Code::ImportGone.as_str())
}

fn home_of(landing: &Landing, store: &store::Collection) -> Option<Home> {
    let root = landing.root.clone();
    let uuid = store.ensure_id().ok()?;
    Some(Home { root, uuid })
}

impl From<convert::ImportKind> for ImportKind {
    fn from(kind: convert::ImportKind) -> Self {
        match kind {
            convert::ImportKind::PostmanCollection => Self::PostmanCollection,
            convert::ImportKind::PostmanEnvironment => Self::PostmanEnvironment,
        }
    }
}

impl From<&convert::SecretPlace> for SecretPlace {
    fn from(place: &convert::SecretPlace) -> Self {
        Self {
            name: place.name.clone(),
            scope: place.scope.clone(),
        }
    }
}

impl From<&convert::ImportLine> for ImportLine {
    fn from(line: &convert::ImportLine) -> Self {
        Self {
            source: line.source.clone(),
            request: line.request,
            status: match line.status {
                convert::ImportStatus::Converted => ImportStatus::Converted,
                convert::ImportStatus::Degraded => ImportStatus::Degraded,
                convert::ImportStatus::Ignored => ImportStatus::Ignored,
            },
            target: line.target.clone().map(RelPath),
            renamed: line.renamed,
            reasons: line.reasons.iter().map(Failure::from).collect(),
        }
    }
}
