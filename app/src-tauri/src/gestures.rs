//! Gestes sur l'arbre : créer, renommer, dupliquer, déplacer, jeter, et ranger un document qui n'a pas de fichier (docs/06,
//! section 3). `store` change le disque ; ici, tout ce qui cite l'élément le suit : documents ouverts, brouillons, choix de
//! ce poste, secrets ([`crate::routes`]).
//!
//! - **Une frappe ne l'attend pas.** Un geste peut récrire des centaines de voisins : la collection n'est tenue qu'avant et
//!   après. Ce qui cherche un fichier par son chemin l'attend, lui ([`Space::moving`]) : enregistrer recréerait l'ancien.
//! - **Tué en route, il se finit au démarrage** ([`begun`]). Ce qu'il entraîne se garde d'un seul tenant ([`Trail`]).

use crate::api::*;
use crate::collections::{Found, Inside, MANIFEST, Space, still};
use crate::db::{Change, Choices};
use crate::document::{Disk, Document, blank};
use crate::documents::{check_there, file_of, find, read_file, reread};
use crate::routes::{Place, Route, rerouted, routes};
use crate::secrets::{scope, scope_of};
use crate::shell::{Shell, hold};
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::files::plain;
use iamapi_core::store::{self, Done, NewKind, RelPath as StorePath, Rewritten};
use iamapi_core::yaml;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock, RwLockWriteGuard};
use std::{fs, mem, ptr};

mod begun;

pub use begun::{Begun, Step};

/// Ce sur quoi porte un geste.
pub enum Subject {
    /// Un élément de l'arbre, à ce chemin, qui va dans ce dossier.
    Item(StorePath, StorePath, Step),
    /// Un élément neuf, où ce document sera rangé.
    New(Option<DocId>),
    Several(Thrown),
}

/// Des éléments à jeter ensemble.
pub struct Thrown {
    pub paths: Vec<StorePath>,
    /// Ceux que quelqu'un a déjà supprimés, avec leur nature : il n'y a plus qu'à oublier ce qui les citait.
    pub gone: Vec<(DocKind, String)>,
    /// Avec leurs secrets.
    pub forgets: bool,
}

/// Ce qu'un geste entraîne : les documents qui ne sont plus les mêmes, et les secrets à faire suivre. Changé en mémoire d'abord,
/// puis gardé d'un coup par [`Shell::end_gesture`].
#[derive(Default)]
struct Trail {
    docs: BTreeSet<DocId>,
    routes: Vec<Route>,
}

/// Chemins des éléments de ce dossier.
fn inside_of(inside: &Inside, parent: &str) -> Vec<String> {
    let parent_of = |path: &str| path.rsplit_once('/').map_or("", |(parent, _)| parent) == parent;
    let items = inside.tree.iter().map(|node| &node.path);
    let environments = inside.environments.iter().map(|found| &found.path);
    let paths = items.chain(environments).filter(|path| parent_of(&path.0));
    paths.map(|path| path.0.clone()).collect()
}

impl Shell {
    // ---- Le geste, et ce qui le suit

    /// Joue `work`, puis fait suivre ce qui citait l'élément. Un refus ne change rien. Rend le chemin de l'élément.
    pub(crate) fn gesture(
        &self,
        space: &Space,
        subject: Subject,
        work: impl FnOnce(&store::Collection) -> CoreResult<Done>,
    ) -> Result<StorePath, Failure> {
        let alone = alone(&space.moving);
        self.still_open(space)?;
        let saved_here = match &subject {
            Subject::New(id) => id.clone(),
            Subject::Item(..) | Subject::Several(..) => None,
        };
        let store = self.begin(space, subject)?;
        let done = work(&store);
        let found = done.as_ref().ok().and_then(|_| Found::read(&store).ok());
        let mut inside = space.lock();
        let done = match done {
            Ok(done) => done,
            Err(error) => {
                self.end_gesture(space, &mut inside, Trail::default());
                return Err(error.into());
            }
        };
        let mut news = found.map_or((true, true), |found| inside.adopt(found));
        let begun = inside.choices.begun.clone();
        let mut trail = match &begun {
            Some(begun) => self.follow_item(space, &mut inside, begun, &done.path),
            None => self.make_room(space, &mut inside, &done.path, saved_here.as_ref()),
        };
        news.1 |= (begun.as_ref()).is_some_and(|begun| begun.kind == DocKind::Environment);
        self.import_follows(space, begun.as_ref(), &done);
        let rewritten = rebase(&store, &mut inside, &done.rewritten);
        trail.docs.extend(rewritten);
        trail.docs.extend(renamed(&mut inside));
        self.end_gesture(space, &mut inside, trail);
        self.announce_tree(space, &inside, news);
        drop(inside);
        drop(alone);
        self.settle_or_tell();
        if let Some(collection) = space.id.clone().filter(|_| begun.is_some()) {
            self.emit(AppEvent::VariablesChanged { collection });
        }
        Ok(done.path)
    }

    /// Fermée avant que ce geste n'ait son tour, une collection n'est plus montrée : ce qu'il y changerait ne se verrait pas.
    pub(crate) fn still_open(&self, space: &Space) -> Result<(), Failure> {
        let open = space.id.as_ref().map(|id| self.space(id)).transpose()?;
        match open {
            // Rouverte depuis, c'en est une autre.
            Some(open) if !ptr::eq(&*open, space) => Err(Failure::internal("collection fermée")),
            _ => Ok(()),
        }
    }

    /// Note le geste, et lit les fichiers dont un brouillon dépend : après, plus rien ne dirait de quoi il part.
    ///
    /// Sans sa note, un geste sur un élément n'a pas lieu : coupé, personne ne le finirait. Un élément neuf, si : il ne change rien
    /// de place, et son fichier est peut-être le seul abri d'un document que SQLite refuse.
    fn begin(&self, space: &Space, subject: Subject) -> Result<Arc<store::Collection>, Failure> {
        let mut inside = self.ready(space)?;
        let store = Arc::clone(inside.store()?);
        check_there(&store)?;
        self.finish_first(space, &mut inside)?;
        inside.turn += 1;
        let drafts = inside.waiting.values().filter(|row| row.draft.is_some());
        for id in drafts.map(|row| row.id.clone()).collect::<Vec<_>>() {
            // Illisible, il se dira en l'ouvrant.
            let _ = self.opened(&mut inside, &id);
        }
        if let Some(root) = &space.root {
            if let Subject::Several(Thrown {
                paths,
                gone,
                forgets,
            }) = &subject
            {
                let kind = |path: &StorePath| find(&inside, path.as_str()).map(|(kind, _)| kind);
                let thrown = paths
                    .iter()
                    .filter_map(|path| Some((kind(path)?, path.to_string())));
                inside.choices.thrown = thrown.chain(gone.iter().cloned()).collect();
                inside.choices.spares_secrets = !forgets;
            }
            inside.choices.begun = Begun::new(&inside, root, subject)?;
            inside.choices.in_gesture = true;
            if let Err(error) = self.db.keep(space.line(&inside)) {
                self.not_kept(&error);
                let is_throwing = !mem::take(&mut inside.choices.thrown).is_empty();
                if inside.choices.begun.take().is_some() || is_throwing {
                    inside.choices.in_gesture = false;
                    // Retenue, elle se garderait plus tard, sans son geste : celle-ci la remplace.
                    let _ = self.db.keep(space.line(&inside));
                    return Err(Failure::ui("ui.gesture_refused"));
                }
            }
        }
        Ok(store)
    }

    /// Tout ce qui citait l'élément à son ancienne place.
    fn follow_item(
        &self,
        space: &Space,
        inside: &mut Inside,
        begun: &Begun,
        to: &StorePath,
    ) -> Trail {
        if let Step::Copy = begun.step {
            return self.make_room(space, inside, to, None);
        }
        let from = begun.from.as_str();
        let is_trashed = matches!(begun.step, Step::Trash(_));
        if from == to.as_str() && !is_trashed {
            return Trail::default();
        }
        let mut trail = Trail::default();
        if is_trashed {
            for (id, _, _) in documents_at(inside, from) {
                self.drop_document(inside, &id);
            }
            distrust_again(space, inside, from);
        } else {
            trail = self.make_room(space, inside, to, None);
            for (id, _, path) in documents_at(inside, from) {
                let path = rerouted(&path, from, to.as_str());
                let path = path.and_then(|path| StorePath::new(&path).ok());
                if let (Some(doc), Some(path)) = (inside.docs.get_mut(&id), &path) {
                    doc.moved(path.clone());
                } else if let Some(row) = inside.waiting.get_mut(&id) {
                    row.path = path.map(|path| path.to_string());
                }
                trail.docs.insert(id);
            }
            follow_choices(space, inside, from, to.as_str());
        }
        if let Some(home) = self.home(space, inside) {
            trail.routes.extend(begun.routes(&home, to));
        }
        trail
    }

    /// Jette ces éléments d'un seul geste. Un refus arrête là : ce qui était déjà parti emporte
    /// ce qui le citait.
    pub(crate) fn throw(
        &self,
        space: &Space,
        alone: RwLockWriteGuard<'_, ()>,
        thrown: Thrown,
    ) -> Result<(), Failure> {
        let names = self.names_in(space);
        let paths = thrown.paths.clone();
        let store = self.begin(space, Subject::Several(thrown))?;
        let thrown = store.trash_all(&paths, |place| self.host.trash(place));
        let found = Found::read(&store).ok();
        let mut inside = space.lock();
        let news = found.map_or((true, true), |found| inside.adopt(found));
        let mut trail = self.follow_thrown(space, &mut inside);
        // Chaque trajet est une écriture : aucun pour ce qui n'a pas de secret, si le coffre a pu le dire.
        if let Some(names) = names {
            trail.routes.retain(|route| {
                let mut scopes = names.iter().map(|(scope, _)| scope);
                scopes.any(|scope| rerouted(scope, &route.from.scope, "").is_some())
            });
        }
        self.end_gesture(space, &mut inside, trail);
        self.announce_tree(space, &inside, news);
        drop(inside);
        drop(alone);
        self.settle_or_tell();
        if let Some(collection) = space.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
        Ok(thrown?)
    }

    /// Ce qui citait des éléments jetés ensemble, du moins ceux qui sont partis.
    fn follow_thrown(&self, space: &Space, inside: &mut Inside) -> Trail {
        let mut trail = Trail::default();
        let spares_secrets = mem::take(&mut inside.choices.spares_secrets);
        let home = self.home(space, inside).filter(|_| !spares_secrets);
        for (kind, path) in mem::take(&mut inside.choices.thrown) {
            if find(inside, &path).is_some() {
                continue;
            }
            for (id, _, _) in documents_at(inside, &path) {
                self.drop_document(inside, &id);
            }
            distrust_again(space, inside, &path);
            if let (Some(home), Ok(from)) = (&home, StorePath::new(&path)) {
                trail.routes.extend(routes(home, kind, &from, None));
            }
        }
        trail
    }

    /// Un élément vient d'arriver en `to`. Un document encore ouvert à ce chemin est un autre, dont le fichier avait disparu : il
    /// devient un document sans fichier, avec son brouillon et ses secrets, et ne suivra pas le nouveau venu. Jamais relu et sans
    /// brouillon, il n'en reste rien : il est oublié. `saved_here` : document que cet élément va porter.
    fn make_room(
        &self,
        space: &Space,
        inside: &mut Inside,
        to: &StorePath,
        saved_here: Option<&DocId>,
    ) -> Trail {
        if to.as_str().is_empty() {
            return Trail::default();
        }
        distrust_again(space, inside, to.as_str());
        let mut others = documents_at(inside, to.as_str());
        // Dans un dossier qui arrive, ce que lui n'a pas n'a pas perdu sa place.
        others.retain(|(id, _, path)| Some(id) != saved_here && find(inside, path).is_some());
        let home = self.home(space, inside);
        let mut left = Trail::default();
        for (id, kind, path) in others {
            if let Some(doc) = inside.docs.get_mut(&id) {
                doc.left_out();
            } else if let Some(row) = inside.waiting.get_mut(&id)
                && row.draft.is_some()
            {
                row.path = None;
            } else {
                self.drop_document(inside, &id);
                continue;
            }
            // Ceux d'un dossier valent aussi pour ce qu'il contenait : ils restent à ce chemin.
            let old = StorePath::new(&path)
                .ok()
                .filter(|_| kind != DocKind::Folder);
            if let (Some(home), Some(old)) = (&home, old) {
                let place = |scope| Place {
                    home: home.clone(),
                    scope,
                };
                let to = place(scope(kind, None, &id));
                left.routes
                    .push(Route::new(place(scope_of(kind, &old)), Some(to)));
            }
            left.docs.insert(id);
        }
        left
    }

    /// Le geste est fini : sa note s'efface, et tout ce qu'il a entraîné se garde avec elle, d'un seul tenant. Coupé avant, il se
    /// refait en entier ; à moitié gardé, il prendrait un document déjà arrivé pour celui d'un autre élément. Puis chaque onglet
    /// apprend ce que son document est devenu.
    fn end_gesture(&self, space: &Space, inside: &mut Inside, trail: Trail) {
        inside.choices.begun = None;
        inside.choices.in_gesture = false;
        self.keep_trail(space, inside, trail);
    }

    fn keep_trail(&self, space: &Space, inside: &mut Inside, trail: Trail) {
        inside.parents.clear();
        let mut lines: Vec<_> = space.line(inside).into_iter().collect();
        for id in &trail.docs {
            // Son fichier peut manquer : ce qui en est gardé suit quand même.
            let _ = self.opened(inside, id);
            let open = inside.docs.get(id).map(|doc| self.line_of(space, doc));
            let kept = || inside.waiting.get(id).map(Change::document);
            lines.extend(open.or_else(kept));
        }
        self.note_routes(trail.routes, lines);
        for id in &trail.docs {
            if let Some(doc) = inside.docs.get_mut(id) {
                let doc = doc.doc(space.id.clone());
                self.emit(AppEvent::DocChanged { doc });
            }
        }
    }

    fn announce_tree(&self, space: &Space, inside: &Inside, (tree, collection): (bool, bool)) {
        let Some(id) = &space.id else { return };
        if tree {
            let collection = id.clone();
            self.emit(AppEvent::TreeChanged { collection });
        }
        if collection {
            let collection = space.describe(inside);
            self.emit(AppEvent::CollectionChanged { collection });
        }
    }

    // ---- Commandes

    /// Le dossier choisi reçoit celui de la collection, qui porte son nom.
    pub fn collection_create(
        self: &Arc<Self>,
        name: String,
    ) -> Result<Option<Collection>, Failure> {
        let title = self.say("ui.collection.create");
        let Some(parent) = self.host.pick_folder(&title) else {
            return Ok(None);
        };
        let root = parent.join(store::file_stem(&name));
        self.check_folder(&root)?;
        store::Collection::init(&root, &name)?;
        self.open_folder(root).map(Some)
    }

    pub fn item_create(
        &self,
        collection: CollectionId,
        parent: RelPath,
        after: Option<RelPath>,
        kind: NewItem,
        name: String,
    ) -> Result<RelPath, Failure> {
        let space = self.space(&collection)?;
        let doc_kind = match kind {
            NewItem::Request => DocKind::Request,
            NewItem::Folder => DocKind::Folder,
            NewItem::Environment => DocKind::Environment,
        };
        let (parent, after) = match kind {
            NewItem::Environment => Default::default(),
            _ => (own(&parent)?, after.as_ref().map(own).transpose()?),
        };
        let item = new_item(doc_kind, &name, blank(doc_kind, &name));
        self.gesture(&space, Subject::New(None), |store| {
            store.create(&parent, after.as_ref(), &item?)
        })
        .map(shown)
    }

    pub fn item_rename(
        &self,
        collection: CollectionId,
        path: RelPath,
        name: String,
    ) -> Result<RelPath, Failure> {
        let space = self.space(&collection)?;
        let path = own(&path)?;
        let subject = Subject::Item(path.clone(), path.parent(), Step::Rename(name.clone()));
        self.gesture(&space, subject, |store| store.rename(&path, &name))
            .map(shown)
    }

    /// Aucun secret n'est copié : la copie d'un environnement vise souvent un autre serveur.
    pub fn item_duplicate(
        &self,
        collection: CollectionId,
        path: RelPath,
    ) -> Result<RelPath, Failure> {
        let space = self.space(&collection)?;
        let path = own(&path)?;
        let subject = Subject::Item(path.clone(), path.parent(), Step::Copy);
        self.gesture(&space, subject, |store| store.duplicate(&path))
            .map(shown)
    }

    pub fn item_move(
        &self,
        collection: CollectionId,
        path: RelPath,
        parent: RelPath,
        after: Option<RelPath>,
    ) -> Result<RelPath, Failure> {
        let space = self.space(&collection)?;
        let (path, parent) = (own(&path)?, own(&parent)?);
        let after = after.as_ref().map(own).transpose()?;
        let step = Step::Move(after.as_ref().map(ToString::to_string));
        let subject = Subject::Item(path.clone(), parent.clone(), step);
        self.gesture(&space, subject, |store| {
            store.relocate(&path, &parent, after.as_ref())
        })
        .map(shown)
    }

    /// S'il ne peut pas aller à la corbeille, rien ne disparaît : ni lui, ni ses brouillons, ni ses secrets.
    pub fn item_trash(
        &self,
        collection: CollectionId,
        path: RelPath,
        forget_secrets: bool,
    ) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let path = own(&path)?;
        let subject = Subject::Item(path.clone(), path.parent(), Step::Trash(forget_secrets));
        let trashed = self.gesture(&space, subject, |store| {
            store.trash_with(&path, |place| self.host.trash(place))?;
            Ok(Done {
                path: path.clone(),
                rewritten: Vec::new(),
            })
        });
        trashed.map(drop)
    }

    /// Premier enregistrement, ou document dont le fichier a disparu. Le fichier naît avant que le document ne change de
    /// place : coupé entre les deux, il en reste deux, et rien n'est perdu.
    pub fn doc_save_as(
        &self,
        id: DocId,
        revision: u32,
        collection: CollectionId,
        parent: RelPath,
        name: String,
    ) -> Result<Doc, Failure> {
        // Un double clic : le second trouve le document rangé.
        let _alone = hold(&self.saving_as);
        let (from, to) = (self.place(&id)?, self.space(&collection)?);
        let parent = own(&parent)?;
        let (kind, text) = self.to_save_as(&from, &id, revision)?;
        let value = Disk::of(text.clone())
            .value()
            .map_err(Clone::clone)?
            .clone();
        let item = new_item(kind, &name, value.clone());
        let mut written = None;
        let path = self.gesture(&to, Subject::New(Some(id.clone())), |store| {
            let done = store.create(&parent, None, &item?)?;
            // Refusé, le fichier est là quand même, sans ses commentaires.
            let _ = keep_layout(store, kind, &done.path, &text);
            // Tout de suite : plus tard, un autre programme a pu y écrire.
            let file = file_of(kind, &done.path);
            written = file.and_then(|file| read_file(store, &file)).ok();
            Ok(done)
        })?;
        let disk = written.and_then(|(_, disk)| disk).ok_or_else(stale)?;
        self.hand_over(&id, revision, (&from, &to), (path, value, disk))
    }

    /// Nature et texte d'un document qui n'a pas, ou plus, de fichier. Mêmes refus que pour enregistrer, et aucune valeur en
    /// clair : le fichier neuf ne la portait pas déjà, et ce peut être celui d'un autre dépôt.
    fn to_save_as(
        &self,
        from: &Space,
        id: &DocId,
        revision: u32,
    ) -> Result<(DocKind, String), Failure> {
        let _unmoved = still(&from.moving);
        let mut inside = self.with_file(from, id)?;
        let store = inside.store().cloned();
        let doc = self.opened(&mut inside, id)?;
        if doc.revision() != revision {
            return Err(stale());
        }
        if let (Ok(store), Some(_)) = (store, &doc.path) {
            reread(&store, doc)?;
        }
        if doc.path.is_some() && doc.state() != DocState::Deleted {
            return Err(Failure::internal("ce document a déjà son fichier"));
        }
        doc.wanted()?;
        let text = doc.text()?;
        // En texte, l'utilisateur voit ce qu'il range.
        let mut clear = doc.only_in_memory().into_iter();
        if let Some(pointer) = clear.next().filter(|_| !doc.as_text) {
            return Err(Failure::ui("ui.secret_in_clear").on(pointer));
        }
        Ok((doc.kind, text))
    }

    /// Le document passe à son nouveau fichier, avec ses secrets. `was` : ce qu'il contenait, `disk` : ce que le fichier porte.
    fn hand_over(
        &self,
        id: &DocId,
        revision: u32,
        (from, to): (&Arc<Space>, &Arc<Space>),
        (path, was, disk): (StorePath, Value, Disk),
    ) -> Result<Doc, Failure> {
        let (mut doc, old) = {
            let mut inside = from.lock();
            // `None` : la collection d'où il vient n'a pas d'identité, donc aucun secret.
            let home = self.home(from, &inside);
            self.opened(&mut inside, id)?;
            let doc = inside.docs.remove(id).ok_or_else(stale)?;
            let scope = scope(doc.kind, doc.path.as_ref(), id);
            if let Some(old) = &doc.path {
                // Il emporte son choix : un `git pull` peut encore mettre une autre requête à ce chemin.
                let unchecked = &mut inside.choices.unchecked;
                unchecked.retain(|(own, _)| own != old.as_str());
                self.keep_collection(from, &inside);
            }
            (doc, home.map(|home| Place { home, scope }))
        };
        let mut inside = to.lock();
        let has_files = take_choices(&mut inside, &mut doc, &path);
        let moves = doc.to_follow();
        let routes = old.zip(self.home(to, &inside)).map(|(old, home)| {
            let scope = scope_of(doc.kind, &path);
            let place = Place { home, scope };
            let mut routes = self.crossing(id, old, place.clone());
            routes.extend(Route::followed(&place, moves));
            routes
        });
        let name = find(&inside, path.as_str()).map(|(_, name)| name);
        let name = name.unwrap_or_else(|| doc.name.clone());
        doc.stored((path, name), was, disk, revision);
        let lines = [self.line_of(to, &doc)].into_iter().chain(to.line(&inside));
        self.note_routes(routes.unwrap_or_default(), lines.collect());
        let shown = doc.doc(to.id.clone());
        inside.docs.insert(id.clone(), doc);
        let described = has_files.then(|| to.describe(&inside));
        drop(inside);
        if let Some(collection) = described {
            self.emit(AppEvent::CollectionChanged { collection });
        }
        hold(&self.places).insert(id.clone(), Arc::clone(to));
        // Ce fichier est peut-être le premier que la collection reçoit de nous : elle n'avait pas encore d'identité.
        let is_new = {
            let inside = to.lock();
            inside.owner.is_none() && inside.state == CollectionState::Ready
        };
        match is_new && self.if_open(|_| ()).is_some() {
            true => self.attach(to),
            false => self.settle_or_tell(),
        }
        if let Some(collection) = to.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
        Ok(shown)
    }
}

/// Tant que ceci est tenu, personne ne cherche un fichier par son chemin.
pub(crate) fn alone(moving: &RwLock<()>) -> RwLockWriteGuard<'_, ()> {
    moving.write().unwrap_or_else(PoisonError::into_inner)
}

fn stale() -> Failure {
    Failure::ui("ui.doc_stale")
}

/// Documents gardés de cet élément, ou de ce qu'il contient : identifiant, nature et chemin.
fn documents_at(inside: &Inside, path: &str) -> Vec<(DocId, DocKind, String)> {
    let open = inside.docs.values().map(|doc| {
        let path = doc.path.as_ref().map(ToString::to_string);
        (doc.id.clone(), doc.kind, path)
    });
    let kept = inside.waiting.values();
    let kept = kept.map(|row| (row.id.clone(), row.kind, row.path.clone()));
    let docs = open.chain(kept);
    let docs = docs.filter_map(|(id, kind, own)| Some((id, kind, own?)));
    docs.filter(|(_, _, own)| rerouted(own, path, "").is_some())
        .collect()
}

/// L'élément de ce chemin est parti, ou un autre y arrive : ne pas contrôler un certificat, ou joindre un fichier caché qui s'y
/// trouvait, était un choix fait pour lui seul.
fn distrust_again(space: &Space, inside: &mut Inside, path: &str) {
    let choices = &mut inside.choices;
    choices
        .unchecked
        .retain(|(own, _)| rerouted(own, path, "").is_none());
    if let Some(root) = &space.root {
        let place = plain(&real(root)).join(path);
        for files in [
            &mut choices.allowed_files,
            &mut choices.allowed_certificates,
        ] {
            files.retain(|file| !plain(file).starts_with(&place));
        }
    }
}

/// Fichiers permis qui étaient sous `from`, maintenant sous `to`. Rien n'est suivi plus bas que `to` : un lien mis depuis à la place
/// d'un de ces fichiers donnerait l'accord à un autre.
pub fn follow_files(files: &mut [PathBuf], from: &Path, to: &Path) {
    let to = real(to);
    for file in files {
        let moved = plain(file)
            .strip_prefix(plain(from))
            .map(|rest| to.join(rest));
        if let Ok(moved) = moved {
            *file = moved;
        }
    }
}

/// Fichiers et certificats permis suivent leur dossier.
pub fn follow_allowed(choices: &mut Choices, from: &Path, to: &Path) {
    follow_files(&mut choices.allowed_files, from, to);
    follow_files(&mut choices.allowed_certificates, from, to);
}

/// Liens suivis, comme les fichiers permis.
pub fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Un document arrive en `path` avec les choix faits pour lui. Vrai : la collection permet des fichiers de plus.
fn take_choices(inside: &mut Inside, doc: &mut Document, path: &StorePath) -> bool {
    let choices = &mut inside.choices;
    let unchecked = doc.unchecked.iter();
    let unchecked = unchecked.map(|server| (path.to_string(), server.clone()));
    choices.unchecked.extend(unchecked);
    // Accordés quand il n'avait pas de collection.
    let mut files = mem::take(&mut doc.allowed_files);
    files.retain(|file| !choices.allowed_files.contains(file));
    let mut certificates = mem::take(&mut doc.allowed_certificates);
    certificates.retain(|file| !choices.allowed_certificates.contains(file));
    let has_files = !files.is_empty() || !certificates.is_empty();
    choices.allowed_files.append(&mut files);
    choices.allowed_certificates.append(&mut certificates);
    has_files
}

/// Choix de ce poste qui citent l'élément, ou ce qu'il contient.
fn follow_choices(space: &Space, inside: &mut Inside, from: &str, to: &str) {
    let choices = &mut inside.choices;
    if let Some(root) = &space.root {
        let root = plain(&real(root)).into_owned();
        follow_allowed(choices, &root.join(from), &root.join(to));
    }
    let cited = choices.environment.iter_mut().chain(&mut choices.protected);
    let unchecked = choices.unchecked.iter_mut().map(|(path, _)| path);
    for path in cited.chain(unchecked) {
        if let Some(moved) = rerouted(path, from, to) {
            *path = moved;
        }
    }
    inside.protect();
}

/// Avance les brouillons des fichiers que le geste a récrits, voisins renumérotés compris. Rend leurs documents.
fn rebase(
    store: &store::Collection,
    inside: &mut Inside,
    rewritten: &[Rewritten],
) -> BTreeSet<DocId> {
    let mut touched = BTreeSet::new();
    for Rewritten {
        path,
        before,
        after,
    } in rewritten
    {
        let docs = inside.docs.values_mut().filter(|doc| {
            let file = doc
                .path
                .as_ref()
                .and_then(|own| file_of(doc.kind, own).ok());
            file.as_ref() == Some(path)
        });
        for doc in docs {
            // Illisible à cet instant, la relecture suivante le dira.
            if let Ok((_, Some(now))) = read_file(store, path) {
                doc.advance(*before, *after, now);
                touched.insert(doc.id.clone());
            }
        }
    }
    touched
}

/// Donne à chaque document le nom que l'arbre montre maintenant. Rend ceux qui en ont changé.
fn renamed(inside: &mut Inside) -> BTreeSet<DocId> {
    let docs = inside.docs.values().map(|doc| {
        let path = doc.path.as_ref().map(ToString::to_string);
        (doc.id.clone(), path, doc.name.clone())
    });
    let rows = inside.waiting.values();
    let rows = rows.map(|row| (row.id.clone(), row.path.clone(), row.name.clone()));
    let news = docs.chain(rows).filter_map(|(id, path, name)| {
        let (_, now) = find(inside, &path?)?;
        (now != name).then_some((id, now))
    });
    let news: Vec<_> = news.collect();
    for (id, name) in &news {
        if let Some(doc) = inside.docs.get_mut(id) {
            doc.name.clone_from(name);
        } else if let Some(row) = inside.waiting.get_mut(id) {
            row.name.clone_from(name);
        }
    }
    news.into_iter().map(|(id, _)| id).collect()
}

/// `store` écrit un fichier neuf. Celui qu'il remplace avait ses commentaires et sa mise en page : ils reviennent.
fn keep_layout(
    store: &store::Collection,
    kind: DocKind,
    path: &StorePath,
    text: &str,
) -> CoreResult<()> {
    let file = match kind {
        DocKind::Folder => path.join("folder.yml")?,
        _ => path.clone(),
    };
    let (written, hash) = store.read_text(&file)?;
    let value = yaml::parse(&written)?;
    match yaml::patch(text, &value) {
        Ok(patched) if patched != written => store.save_text(&file, Some(hash), &patched).map(drop),
        _ => Ok(()),
    }
}

/// `Err` : la collection elle-même, qui a toujours son fichier ou n'est plus là.
fn new_item(kind: DocKind, name: &str, value: Value) -> CoreResult<store::NewItem> {
    let kind = match kind {
        DocKind::Request => NewKind::Request,
        DocKind::Folder => NewKind::Folder,
        DocKind::Environment => NewKind::Environment,
        DocKind::Collection => {
            let params = [("path", MANIFEST.to_owned())];
            return Err(Error::new(Code::StorePlace, params));
        }
    };
    let name = name.to_owned();
    Ok(store::NewItem { kind, name, value })
}

/// Chemin reçu de la webview.
fn own(path: &RelPath) -> CoreResult<StorePath> {
    StorePath::new(&path.0)
}

fn shown(path: StorePath) -> RelPath {
    RelPath(path.to_string())
}
