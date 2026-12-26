//! Commandes des documents : ouvrir, garder le brouillon, enregistrer (docs/06, section 6). Les règles sont dans
//! [`crate::document`] ; ici, le disque, SQLite et les annonces.

use crate::api::*;
use crate::collections::{Inside, MANIFEST, Space, missing, still};
use crate::db::{Change, DocumentRow};
use crate::document::{Disk, Document, Wanted};
use crate::fields::on_field;
use crate::reading::{Cited, Part, server_of};
use crate::routes::{Place, Route};
use crate::secrets::scope;
use crate::shell::{Shell, hold};
use iamapi_core::error::{Code, Error};
use iamapi_core::store::{self, Hash, Saved};
use iamapi_core::yaml;
use std::mem;
use std::sync::{Arc, MutexGuard};

impl Shell {
    // ---- Trouver un document

    /// Collection d'un document, ouverte. Fermé entre-temps, il est inconnu.
    pub(crate) fn place(&self, id: &DocId) -> Result<Arc<Space>, Failure> {
        let found = hold(&self.places).get(id).cloned();
        found.ok_or_else(|| Failure::ui("ui.doc_gone"))
    }

    /// Le document, repris de SQLite si c'est la première fois de la session. Son brouillon se montre même si son fichier ne
    /// peut pas être lu : une erreur dit donc qu'il n'y en a pas, et que le fermer ne perd rien.
    pub(crate) fn opened<'a>(
        &self,
        inside: &'a mut Inside,
        id: &DocId,
    ) -> Result<&'a mut Document, Failure> {
        let store = inside.store().cloned();
        let meet = |doc: &mut Document| match &store {
            _ if doc.path.is_none() => {
                doc.seen(None);
                Ok(())
            }
            Ok(store) => meet(store, doc),
            Err(failure) => Err(failure.clone()),
        };
        if let Some(row) = inside.waiting.get(id) {
            let path = row.path.as_deref().map(store::RelPath::new).transpose()?;
            let mut doc = Document::new(id.clone(), row.kind, path, row.name.clone());
            doc.as_text = row.as_text;
            doc.unchecked.clone_from(&row.unchecked);
            doc.resume(row.revision, row.draft.clone(), &self.print_key);
            match meet(&mut doc) {
                Err(failure) if row.draft.is_none() => return Err(failure),
                _ => {}
            }
            inside.waiting.remove(id);
            inside.docs.insert(id.clone(), doc);
        } else if let Some(doc) = inside.docs.get_mut(id).filter(|doc| !doc.is_read()) {
            let _ = meet(doc);
        }
        let gone = || Failure::ui("ui.doc_gone");
        inside.docs.get_mut(id).ok_or_else(gone)
    }

    /// Donne leur fichier aux brouillons montrés sans lui.
    pub(crate) fn meet_all(&self, space: &Space, inside: &mut Inside) {
        let waiting = inside.docs.values().filter(|doc| !doc.is_read());
        for id in waiting.map(|doc| doc.id.clone()).collect::<Vec<_>>() {
            if let Ok(doc) = self.opened(inside, &id)
                && doc.is_read()
            {
                self.tell(space, doc);
            }
        }
    }

    /// Document déjà ouvert sur ce chemin.
    pub(crate) fn opened_at(&self, inside: &mut Inside, path: &str) -> Option<DocId> {
        let open = inside.docs.values().find(|doc| is_at(doc, path));
        let open = open.map(|doc| doc.id.clone());
        let kept = || {
            let mut rows = inside.waiting.values();
            rows.find(|row| row.path.as_deref() == Some(path))
                .map(|row| row.id.clone())
        };
        let id = open.or_else(kept)?;
        self.opened(inside, &id).is_ok().then_some(id)
    }

    /// Pour montrer et taper : ni une collection injoignable, ni sa relecture ne l'empêchent.
    fn with_doc<T>(
        &self,
        id: &DocId,
        work: impl FnOnce(&Space, &mut Document) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let space = self.place(id)?;
        let mut inside = space.lock();
        // Jamais relu depuis le démarrage : un geste en cours change peut-être son chemin.
        let _unmoved;
        if !inside.docs.contains_key(id) {
            drop(inside);
            _unmoved = still(&space.moving);
            inside = self.loaded(&space);
        }
        let done = work(&space, self.opened(&mut inside, id)?);
        if self.follow_drafts(&space, &mut inside) {
            drop(inside);
            self.settle_or_tell();
        }
        done
    }

    /// Note ce que des brouillons finis sans enregistrement laissent à faire au coffre. Vrai : il y en a.
    pub(crate) fn follow_drafts(&self, space: &Space, inside: &mut Inside) -> bool {
        let docs = inside.docs.values_mut().filter_map(|doc| {
            let moves = doc.take_left();
            let scope = scope(doc.kind, doc.path.as_ref(), &doc.id);
            (!moves.is_empty()).then_some((scope, moves))
        });
        let left: Vec<_> = docs.collect();
        if left.is_empty() {
            return false;
        }
        // `None` : sans identité, la collection n'a aucun secret.
        let Some(home) = self.home(space, inside) else {
            return false;
        };
        let routes = left.into_iter().flat_map(|(scope, moves)| {
            let home = home.clone();
            Route::followed(&Place { home, scope }, moves)
        });
        self.note_routes(routes.collect(), Vec::new());
        true
    }

    /// Pour ce qui a besoin du fichier : l'erreur dit pourquoi il ne peut pas être lu.
    pub(crate) fn with_file<'a>(
        &self,
        space: &'a Space,
        id: &DocId,
    ) -> Result<MutexGuard<'a, Inside>, Failure> {
        let mut inside = self.ready(space)?;
        let store = inside.store().cloned();
        let doc = self.opened(&mut inside, id)?;
        if !doc.is_read() {
            meet(&*store?, doc)?;
        }
        Ok(inside)
    }

    /// Change un document, garde le résultat, et rend ce que la webview doit montrer.
    fn change(
        &self,
        id: &DocId,
        change: impl FnOnce(&mut Document) -> Result<(), Failure>,
    ) -> Result<Doc, Failure> {
        let space = self.place(id)?;
        let mut inside = self.with_file(&space, id)?;
        let doc = self.opened(&mut inside, id)?;
        change(doc)?;
        self.keep_document(&space, doc);
        let doc = doc.doc(space.id.clone());
        let is_moving = self.follow_drafts(&space, &mut inside);
        drop(inside);
        if is_moving {
            self.settle_or_tell();
        }
        self.tell_parents(&space, doc.kind);
        Ok(doc)
    }

    // ---- Garder

    pub(crate) fn keep_document(&self, space: &Space, doc: &Document) {
        self.keep([self.line_of(space, doc)]);
    }

    /// Ce que SQLite garde de ce document. Ce qui n'ira pas dans la base se compte ici.
    pub(crate) fn line_of(&self, space: &Space, doc: &Document) -> rusqlite::Result<Change> {
        hold(&self.only_here).insert(doc.id.clone(), doc.only_in_memory().len());
        Change::document(&row(space, doc))
    }

    /// Garde ce document tel qu'il est maintenant, et l'annonce.
    pub(crate) fn tell(&self, space: &Space, doc: &mut Document) {
        self.keep_document(space, doc);
        let doc = doc.doc(space.id.clone());
        self.emit(AppEvent::DocChanged { doc });
    }

    pub(crate) fn drop_document(&self, inside: &mut Inside, id: &DocId) {
        self.drop_with(inside, id, Vec::new());
    }

    /// Oublie ce document, et note ces trajets, d'un seul tenant.
    fn drop_with(&self, inside: &mut Inside, id: &DocId, routes: Vec<Route>) {
        self.stop_sends(id);
        hold(&self.distrusted).remove(id);
        // Il en savait plus que la dernière lecture de son fichier.
        inside.parents.clear();
        let is_unsaved = has_no_file(inside, id);
        inside.docs.remove(id);
        inside.waiting.remove(id);
        hold(&self.places).remove(id);
        hold(&self.only_here).remove(id);
        self.drop_views(id);
        if is_unsaved {
            // Les autres se rouvrent depuis « Derniers envois ». Après l'arrêt de ses envois : le dernier pouvait finir d'arriver.
            self.drop_kept(id);
        }
        self.note_routes(routes, vec![Ok(Change::no_document(id))]);
    }

    /// Document qu'aucun onglet ni brouillon ne réclame plus. Jamais enregistré, ses secrets partent avec lui : plus rien ne les
    /// citerait.
    pub(crate) fn forget(&self, id: &DocId) {
        let Ok(space) = self.place(id) else { return };
        let mut inside = space.lock();
        if !has_no_file(&inside, id) {
            if let Some(doc) = inside.docs.get_mut(id) {
                doc.revert();
            }
            self.follow_drafts(&space, &mut inside);
            return self.drop_document(&mut inside, id);
        }
        let route = self.home(&space, &inside).map(|home| {
            let scope = scope(DocKind::Request, None, id);
            Route::new(Place { home, scope }, None)
        });
        self.drop_with(&mut inside, id, Vec::from_iter(route));
    }

    /// Un dossier, l'environnement ou la collection ont changé : leurs requêtes en héritent.
    fn tell_parents(&self, space: &Space, kind: DocKind) {
        if let Some(collection) = space.id.clone().filter(|_| kind != DocKind::Request) {
            self.emit(AppEvent::VariablesChanged { collection });
        }
    }

    // ---- Commandes

    pub fn doc_open(&self, collection: CollectionId, path: RelPath) -> Result<Doc, Failure> {
        // « Derniers envois » cite encore une collection fermée.
        let space = self.space(&collection).map_err(|_| missing(&path.0))?;
        // Cherché avant d'attendre le geste en cours, qui change peut-être ce chemin.
        let mut inside = self.ready(&space)?;
        let known = self.opened_at(&mut inside, &path.0);
        let is_shown = known.is_some() || find(&inside, &path.0).is_some();
        drop(inside);
        if !is_shown {
            // Peut-être arrivé depuis la dernière lecture de l'arbre.
            self.reread(&space);
        }
        let _unmoved = still(&space.moving);
        let mut inside = self.ready(&space)?;
        let store = Arc::clone(inside.store()?);
        let known = known.filter(|id| inside.docs.contains_key(id));
        if let Some(id) = known.or_else(|| self.opened_at(&mut inside, &path.0)) {
            let doc = self.opened(&mut inside, &id)?;
            reread(&store, doc)?;
            self.keep_document(&space, doc);
            return Ok(doc.doc(space.id.clone()));
        }
        // Seulement ce que `store` range dans l'arbre : ni fichier caché, ni voisin qui n'est pas de la collection.
        let (kind, name) = find(&inside, &path.0).ok_or_else(|| missing(&path.0))?;
        let id = DocId(uuid::Uuid::new_v4().to_string());
        let mut doc = Document::new(id.clone(), kind, Some(store::RelPath::new(&path.0)?), name);
        let unchecked = inside.choices.unchecked.iter();
        let unchecked = unchecked.filter(|(own, _)| *own == path.0);
        doc.unchecked = unchecked.map(|(_, server)| server.clone()).collect();
        doc.resume(1, None, &self.print_key);
        meet(&store, &mut doc)?;
        Ok(self.add(&space, &mut inside, doc))
    }

    fn add(&self, space: &Arc<Space>, inside: &mut Inside, mut doc: Document) -> Doc {
        self.keep_document(space, &doc);
        hold(&self.places).insert(doc.id.clone(), Arc::clone(space));
        let shown = doc.doc(space.id.clone());
        inside.docs.insert(doc.id.clone(), doc);
        shown
    }

    pub fn doc_new(&self, collection: Option<CollectionId>) -> Result<Doc, Failure> {
        let space = match collection {
            Some(collection) => self.space(&collection)?,
            None => Arc::clone(&self.loose),
        };
        let id = DocId(uuid::Uuid::new_v4().to_string());
        let mut doc = Document::new(id, DocKind::Request, None, self.say("ui.untitled"));
        doc.restore(1, None, None, &self.print_key);
        let mut inside = space.lock();
        Ok(self.add(&space, &mut inside, doc))
    }

    pub fn doc_read(&self, id: DocId) -> Result<Doc, Failure> {
        self.with_doc(&id, |space, doc| Ok(doc.doc(space.id.clone())))
    }

    pub fn doc_draft(
        &self,
        id: DocId,
        revision: u32,
        base: Option<String>,
        content: Content,
    ) -> Result<Draft, Failure> {
        self.with_doc(&id, |space, doc| {
            if doc.receive(revision, base.as_deref(), content) {
                self.keep_document(space, doc);
                self.tell_parents(space, doc.kind);
            }
            Ok(Draft {
                state: doc.tell_state(),
                issues: doc.issues(),
            })
        })
    }

    pub fn doc_save(
        self: &Arc<Self>,
        id: DocId,
        revision: u32,
        rewrite: bool,
    ) -> Result<Doc, Failure> {
        let space = self.place(&id)?;
        let unmoved = still(&space.moving);
        let mut inside = self.with_file(&space, &id)?;
        let store = inside.store().cloned();
        let doc = self.opened(&mut inside, &id)?;
        if doc.revision() != revision {
            return Err(Failure::ui("ui.doc_stale"));
        }
        let store = store.map_err(|_| Failure::internal("document sans collection"))?;
        let hash = reread(&store, doc)?;
        if let (DocState::Deleted, Some(path)) = (doc.state(), doc.path.clone())
            && doc.told() != DocState::Deleted
        {
            // Renommé par un `git pull`, peut-être : le recréer attend une confirmation, et la webview ne savait pas la demander.
            self.tell(&space, doc);
            return Err(missing(path.as_str()));
        }
        let moves = doc.to_follow();
        let saved = match doc.state() {
            DocState::Draft | DocState::Deleted => save(&store, doc, hash, rewrite),
            DocState::Saved | DocState::Conflict => Ok(()),
        };
        let is_written = saved.is_ok() && doc.state() == DocState::Saved;
        let scope = scope(doc.kind, doc.path.as_ref(), &id);
        // Même refusé : le fichier relu a pu changer, ou n'être plus là.
        let line = self.line_of(&space, doc);
        // Tuée entre l'écriture du fichier et cette note, le brouillon redit ce fichier au démarrage : la valeur suit alors.
        let home = is_written.then(|| self.home(&space, &inside)).flatten();
        let routes = home.map(|home| Route::followed(&Place { home, scope }, moves));
        self.note_routes(routes.unwrap_or_default(), vec![line]);
        self.follow_drafts(&space, &mut inside);
        saved?;
        let shown = self.opened(&mut inside, &id)?.doc(space.id.clone());
        drop(inside);
        drop(unmoved);
        self.settle_or_tell();
        self.tell_parents(&space, shown.kind);
        // Le nom ou la méthode ont pu changer dans l'arbre. Le relire peut prendre du temps : l'enregistrement est fini.
        self.reread_later(space);
        Ok(shown)
    }

    pub fn doc_compare(&self, id: DocId, reveal: bool) -> Result<Comparison, Failure> {
        let space = self.place(&id)?;
        let mut inside = self.with_file(&space, &id)?;
        let (mine, disk) = self.opened(&mut inside, &id)?.compare(reveal);
        Ok(Comparison { mine, disk })
    }

    pub fn doc_keep(&self, id: DocId) -> Result<Doc, Failure> {
        self.change(&id, |doc| {
            doc.keep();
            Ok(())
        })
    }

    pub fn doc_revert(&self, id: DocId) -> Result<Doc, Failure> {
        let space = self.place(&id)?;
        let _unmoved = still(&space.moving);
        let mut inside = self.with_file(&space, &id)?;
        let store = inside.store().cloned();
        let doc = self.opened(&mut inside, &id)?;
        if let (Ok(store), Some(_)) = (store, &doc.path) {
            reread(&store, doc)?;
        }
        // Rien à relire : ce qui est à l'écran est tout ce qui reste.
        if doc.state() == DocState::Deleted {
            self.tell(&space, doc);
            let path = doc.path.as_ref().map(store::RelPath::as_str);
            return Err(missing(path.unwrap_or_default()));
        }
        doc.revert();
        self.keep_document(&space, doc);
        let shown = doc.doc(space.id.clone());
        let is_moving = self.follow_drafts(&space, &mut inside);
        drop(inside);
        if is_moving {
            self.settle_or_tell();
        }
        self.tell_parents(&space, shown.kind);
        Ok(shown)
    }

    pub fn doc_as_text(&self, id: DocId) -> Result<Doc, Failure> {
        self.change(&id, Document::show_as_text)
    }

    pub fn doc_as_form(&self, id: DocId) -> Result<Doc, Failure> {
        self.change(&id, Document::show_as_form)
    }

    /// Un choix de ce poste : il survit à l'onglet, et n'entre jamais dans le fichier. Il ne vaut que pour le serveur que l'écran
    /// montrait : sans adresse complète, il n'y a rien à choisir.
    pub fn doc_verify_tls(&self, id: DocId, revision: u32, verify: bool) -> Result<(), Failure> {
        let space = self.place(&id)?;
        let shown = self.outgoing(&space, &id, &Cited::at(revision), Part::Whole)?;
        let server = server_of(&shown.prepared.resolved.url).ok_or_else(|| {
            let refused = shown.prepared.check().err();
            let refused = refused.unwrap_or_else(|| Error::new(Code::RequestUrlHost, []));
            on_field(refused.into(), shown.subject.kind, &shown.subject.value)
        })?;
        let mut inside = self.with_file(&space, &id)?;
        let doc = self.opened(&mut inside, &id)?;
        doc.unchecked.retain(|own| *own != server);
        if !verify {
            doc.unchecked.push(server);
        }
        self.keep_document(&space, doc);
        if let Some(path) = doc.path.as_ref().map(ToString::to_string) {
            let servers = doc.unchecked.clone();
            let unchecked = &mut inside.choices.unchecked;
            unchecked.retain(|(own, _)| *own != path);
            unchecked.extend(servers.into_iter().map(|server| (path.clone(), server)));
            self.keep_collection(&space, &inside);
        }
        Ok(())
    }

    /// Déjà fermé, par la corbeille par exemple, il n'y a rien à faire.
    pub fn doc_close(&self, id: DocId) -> Result<(), Failure> {
        let Ok(space) = self.place(&id) else {
            return Ok(());
        };
        let kind = {
            let inside = space.lock();
            let doc = inside.docs.get(&id).map(|doc| doc.kind);
            doc.or(inside.waiting.get(&id).map(|row| row.kind))
        };
        // La collection n'est plus tenue ensuite : le coffre peut attendre l'utilisateur.
        self.forget(&id);
        self.settle_or_tell();
        // Son brouillon abandonné, les requêtes héritent de nouveau de son fichier.
        self.tell_parents(&space, kind.unwrap_or(DocKind::Request));
        Ok(())
    }

    // ---- Relire

    /// Prend ce que [`read_documents`] a lu, et l'annonce. Vrai si un parent de requêtes a changé. `None` : un geste a changé des
    /// chemins depuis, cette lecture est à refaire.
    pub(crate) fn adopt(&self, space: &Space, turn: u64, read: Vec<Reading>) -> Option<bool> {
        let mut inside = space.lock();
        if inside.turn != turn {
            return None;
        }
        let mut is_parent_new = false;
        for (id, version, disk) in read {
            let path = inside.docs.get(&id).and_then(|doc| doc.path.as_ref());
            let name = path.and_then(|path| find(&inside, path.as_str()));
            // Fermé pendant la lecture.
            let Some(doc) = inside.docs.get_mut(&id) else {
                continue;
            };
            let name = name.map_or_else(|| doc.name.clone(), |(_, name)| name);
            let is_renamed = mem::replace(&mut doc.name, name) != doc.name;
            // Relu ou enregistré pendant la lecture, il en sait plus qu'elle.
            let disk = disk.filter(|_| doc.version() == version);
            let is_new = disk.is_some_and(|(_, disk)| doc.seen(disk));
            if !is_new && !is_renamed {
                continue;
            }
            is_parent_new |= is_new && doc.kind != DocKind::Request;
            self.tell(space, doc);
        }
        let is_moving = self.follow_drafts(space, &mut inside);
        drop(inside);
        if is_moving {
            self.settle_or_tell();
        }
        Some(is_parent_new)
    }
}

/// Un document, la version connue quand sa lecture a commencé, et ce qu'elle a trouvé.
pub(crate) type Reading = (DocId, u64, Option<(Option<Hash>, Option<Disk>)>);

/// Relit les documents ouverts, sans tenir la collection. `None` : le dossier entier vient de disparaître, renommé ou
/// débranché ; ses fichiers n'ont pas été supprimés.
pub(crate) fn read_documents(space: &Space, store: &store::Collection) -> Option<Vec<Reading>> {
    let opened = space
        .lock()
        .docs
        .values()
        .filter_map(file_version)
        .collect::<Vec<_>>();
    // Illisible un instant : la version connue reste à l'écran.
    let read = opened
        .into_iter()
        .map(|(id, version, file)| (id, version, read_file(store, &file).ok()));
    let read: Vec<_> = read.collect();
    let is_missing = |(_, _, disk): &Reading| matches!(disk, Some((None, None)));
    (!read.iter().any(is_missing) || check_there(store).is_ok()).then_some(read)
}

/// Ce que SQLite garde d'un document.
pub(crate) fn row(space: &Space, doc: &Document) -> DocumentRow {
    DocumentRow {
        id: doc.id.clone(),
        root: space.root.clone(),
        path: doc.path.as_ref().map(ToString::to_string),
        kind: doc.kind,
        name: doc.name.clone(),
        as_text: doc.as_text,
        unchecked: doc.unchecked.clone(),
        revision: doc.revision(),
        draft: doc.saved_draft(),
    }
}

/// De quoi relire ce document plus tard, et savoir s'il l'a été entre-temps.
fn file_version(doc: &Document) -> Option<(DocId, u64, store::RelPath)> {
    let file = file_of(doc.kind, doc.path.as_ref()?).ok()?;
    Some((doc.id.clone(), doc.version(), file))
}

/// Lit le fichier d'un document. Absent, c'est une erreur, sauf pour un dossier, qui peut s'en passer.
pub(crate) fn meet(store: &store::Collection, doc: &mut Document) -> Result<(), Failure> {
    let (_, disk) = read(store, doc)?;
    let is_missing = disk.is_none() && doc.kind != DocKind::Folder;
    doc.seen(disk);
    match &doc.path {
        Some(path) if is_missing => Err(missing(path.as_str())),
        _ => Ok(()),
    }
}

/// Jamais enregistré, ou dont un autre élément a pris la place.
fn has_no_file(inside: &Inside, id: &DocId) -> bool {
    match (inside.docs.get(id), inside.waiting.get(id)) {
        (Some(doc), _) => doc.path.is_none(),
        (_, Some(row)) => row.path.is_none(),
        _ => false,
    }
}

fn is_at(doc: &Document, path: &str) -> bool {
    doc.path.as_ref().is_some_and(|own| own.as_str() == path)
}

/// Nature et nom d'un élément de l'arbre. Chemin vide : la collection.
pub(crate) fn find(inside: &Inside, path: &str) -> Option<(DocKind, String)> {
    if path.is_empty() {
        return Some((DocKind::Collection, inside.collection_name().to_owned()));
    }
    let mut environments = inside.environments.iter();
    if let Some(found) = environments.find(|other| other.path.0 == path) {
        return Some((DocKind::Environment, found.name.clone()));
    }
    let node = inside.tree.iter().find(|node| node.path.0 == path)?;
    let kind = match node.kind {
        NodeKind::Folder => DocKind::Folder,
        _ => DocKind::Request,
    };
    Some((kind, node.name.clone()))
}

/// Fichier d'un document : un dossier et la collection portent leurs réglages dans un fichier à part.
pub fn file_of(kind: DocKind, path: &store::RelPath) -> Result<store::RelPath, Failure> {
    Ok(match kind {
        DocKind::Collection => store::RelPath::new(MANIFEST)?,
        DocKind::Folder => path.join("folder.yml")?,
        DocKind::Request | DocKind::Environment => path.clone(),
    })
}

/// Contenu du fichier, et de quoi l'enregistrer sans écraser personne. `None` : il n'existe pas.
pub fn read_file(
    store: &store::Collection,
    file: &store::RelPath,
) -> Result<(Option<Hash>, Option<Disk>), Failure> {
    match store.read_text(file) {
        Ok((text, hash)) => Ok((Some(hash), Some(Disk::read(text, hash)))),
        Err(error) if error.code == Code::StoreMissing => Ok((None, None)),
        Err(error) if error.code == Code::StoreEncoding => {
            Ok((None, Some(Disk::undecodable(error.into()))))
        }
        Err(error) => Err(error.into()),
    }
}

fn read(
    store: &store::Collection,
    doc: &Document,
) -> Result<(Option<Hash>, Option<Disk>), Failure> {
    let Some(path) = &doc.path else {
        return Ok((None, None));
    };
    let read = read_file(store, &file_of(doc.kind, path)?)?;
    if read.1.is_none() {
        check_there(store)?;
    }
    Ok(read)
}

/// Sans son `opencollection.yml`, le dossier est peut-être le point de montage d'un disque débranché : rien n'y a été supprimé,
/// et ce qu'on y écrirait disparaîtrait à son retour.
pub(crate) fn check_there(store: &store::Collection) -> Result<(), Failure> {
    match read_file(store, &store::RelPath::new(MANIFEST)?)? {
        (_, None) => Err(Failure::ui(Code::StoreNotCollection.as_str())),
        _ => Ok(()),
    }
}

pub(crate) fn reread(
    store: &store::Collection,
    doc: &mut Document,
) -> Result<Option<Hash>, Failure> {
    let (hash, disk) = read(store, doc)?;
    doc.seen(disk);
    Ok(hash)
}

/// Sans son dossier, un document se range ailleurs.
fn homeless(error: Error) -> Failure {
    match error.code {
        Code::StoreParentMissing => Failure::ui("ui.parent_missing"),
        _ => error.into(),
    }
}

/// Écrit le brouillon. Le fichier a pu changer entre la relecture et l'écriture : c'est alors un conflit.
fn save(
    store: &store::Collection,
    doc: &mut Document,
    hash: Option<Hash>,
    rewrite: bool,
) -> Result<(), Failure> {
    let Some(wanted) = doc.wanted()? else {
        return Ok(());
    };
    let path = doc
        .path
        .clone()
        .ok_or_else(|| Failure::internal("document jamais enregistré"))?;
    let file = file_of(doc.kind, &path)?;
    let is_conflict = |saved: &Saved<_>| matches!(saved, Saved::Conflict { .. });
    let is_refused = match wanted {
        // Premier `folder.yml`, ou fichier disparu : il renaît avec son ancien texte, commentaires compris.
        _ if hash.is_none() => {
            let created = store.save_text(&file, None, &doc.text()?);
            is_conflict(&created.map_err(homeless)?)
        }
        Wanted::Text(text) => is_conflict(&store.save_text(&file, hash, &text)?),
        Wanted::Value(value) => match store.save(&file, hash, &value) {
            Err(error) if rewrite && error.code == Code::YamlNotReproduced => {
                is_conflict(&store.save_text(&file, hash, &yaml::emit(&value)?)?)
            }
            saved => matches!(saved?, Saved::Conflict { .. }),
        },
    };
    let (_, now) = read_file(store, &file)?;
    match now {
        Some(now) if !is_refused => doc.written(now),
        now => drop(doc.seen(now)),
    }
    Ok(())
}
