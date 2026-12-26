//! Un document ouvert : son fichier, son brouillon, et ce que la webview en a reçu (docs/06, sections 4 et 6).
//!
//! Aucun accès au disque ici : l'appelant lit, écrit, et dit ce qu'il a trouvé. Chaque règle se teste donc seule.
//!
//! - **Version.** Chaque contenu rendu porte un numéro ([`Doc::base`]). Il dit de quel fichier part la frappe qui le
//!   cite, et ce que valent les repères `{{$masked:…}}` qu'il contient.
//! - **Valeurs en clair.** Le brouillon les garde toutes en mémoire. [`Document::saved_draft`] remplace celles du fichier
//!   par leur empreinte, et oublie celles qui viennent d'être tapées : retrouvé au démarrage, il reprend les premières
//!   dans le fichier, et donne les secondes à ressaisir. Tant que ce fichier ne peut pas être lu, l'empreinte tient la
//!   place de la valeur ([`crate::values`]) : rien n'est encore perdu.
//! - **Fichier disparu.** Son contenu reste à l'écran. Ce n'est un brouillon que si quelqu'un y touche.

use crate::api::{Content, Doc, DocId, DocKind, DocState, Failure, Side};
use crate::db::{SavedDraft, Server};
use crate::secrets::lines;
use crate::values::*;
use iamapi_core::model::{Environment, Folder, OpenCollection, Request};
use iamapi_core::sensitive::{in_clear, mask, unmask};
use iamapi_core::store::RelPath;
use iamapi_core::{error, yaml};
use renames::Rows;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::mem;
use std::path::PathBuf;
use std::sync::Arc;

/// Versions retenues. Une frappe cite la dernière que la webview a acceptée ; elle en refuse pendant qu'on tape.
/// Oubliée, sa version compte comme un conflit : rien n'est écrasé.
const MAX_ISSUED: usize = 32;

mod disk;
mod following;
mod renames;
mod unsaved;

pub use disk::Disk;
pub use renames::Moves;

pub struct Document {
    pub id: DocId,
    pub kind: DocKind,
    /// `None` tant qu'il n'a jamais été enregistré.
    pub path: Option<RelPath>,
    pub name: String,
    /// Serveurs dont le certificat n'est pas contrôlé pour cette requête, sur ce poste.
    pub unchecked: Vec<Server>,
    pub as_text: bool,
    /// Fichiers que l'utilisateur lui permet de joindre. Seulement hors de toute collection, et en mémoire : une collection
    /// garde les siens avec ses choix.
    pub allowed_files: Vec<PathBuf>,
    /// Certificats et clés de signature qu'il peut employer, aux mêmes conditions.
    pub allowed_certificates: Vec<PathBuf>,
    /// Adresses acceptées pour la session ouverte, pour un document sans collection.
    pub allowed_sessions: Vec<String>,
    pub allowed_profiles: Vec<(String, String)>,
    revision: u32,
    key: Key,
    /// Faux : son fichier n'a pas encore pu être lu, sa collection étant injoignable.
    is_read: bool,
    disk: Option<Disk>,
    /// Dernier contenu d'un fichier disparu.
    gone: Option<Disk>,
    /// Valeurs en clair de la dernière version lisible du fichier.
    known: Vec<Value>,
    /// Avance à chaque lecture et à chaque écriture du fichier : une lecture commencée avant est dépassée.
    version: u64,
    draft: Option<Draft>,
    /// Variables de ce brouillon, et le nom que le coffre leur connaît.
    rows: Rows,
    /// Ce qu'un brouillon fini sans enregistrement laisse à faire au coffre.
    left: Moves,
    issued: Vec<Issued>,
    next: u64,
    /// Dernier état donné à la webview : une commande a pu en découvrir un autre sans le lui dire.
    told: DocState,
}

struct Draft {
    /// Empreinte du fichier dont il part. `None` : il n'y en avait pas.
    file: Option<String>,
    body: Body,
}

#[derive(Clone, PartialEq)]
enum Body {
    /// Valeurs en clair comprises, sauf celles que `lost` désigne.
    Value(Arc<Value>),
    Text(String),
}

/// Contenu rendu à la webview.
struct Issued {
    /// Numéro cité par la webview. `None` : ce contenu ne venait d'aucun fichier, même s'il en a un depuis.
    base: Option<u64>,
    file: Option<String>,
    /// Ce que désignent ses repères.
    source: Arc<Value>,
    /// Ce que nos gestes ont changé dans ce fichier depuis qu'il a été rendu, dans l'ordre.
    changes: Vec<Change>,
}

/// Contenu d'un fichier avant et après un geste.
type Change = (Arc<Value>, Arc<Value>);

impl Document {
    pub fn new(id: DocId, kind: DocKind, path: Option<RelPath>, name: String) -> Self {
        Self {
            id,
            kind,
            path,
            name,
            unchecked: Vec::new(),
            as_text: false,
            allowed_files: Vec::new(),
            allowed_certificates: Vec::new(),
            allowed_sessions: Vec::new(),
            allowed_profiles: Vec::new(),
            revision: 0,
            key: Key::default(),
            is_read: false,
            disk: None,
            gone: None,
            known: Vec::new(),
            version: 0,
            draft: None,
            rows: Rows::default(),
            left: Moves::default(),
            issued: Vec::new(),
            next: 1,
            told: DocState::Saved,
        }
    }

    /// Reprend un document gardé. `disk` : son fichier, tel qu'il est maintenant.
    pub fn restore(
        &mut self,
        revision: u32,
        draft: Option<SavedDraft>,
        disk: Option<Disk>,
        key: &Key,
    ) {
        self.resume(revision, draft, key);
        self.seen(disk);
    }

    /// Reprend un document gardé, sans son fichier. Il se montre et se modifie déjà ; [`Document::seen`] dira le reste.
    pub fn resume(&mut self, revision: u32, draft: Option<SavedDraft>, key: &Key) {
        (self.revision, self.key, self.is_read) = (revision, *key, false);
        let Some(SavedDraft {
            base,
            content,
            marks,
            is_untouched,
            known_as,
        }) = draft
        else {
            return;
        };
        let held = |pointer: &str| Some(place_of(marks.get(pointer)?));
        let body = match content {
            Content::Text { text } => Body::Text(text),
            Content::Value { value } => Body::Value(unmask(&value, held).0.into()),
            Content::Unreadable { .. } => return,
        };
        match body {
            Body::Value(whole) if is_untouched => {
                self.gone = Some(Disk {
                    print: base.unwrap_or_default(),
                    hash: None,
                    text: None,
                    value: Ok(whole),
                });
            }
            body => {
                if let Some(whole) = body.value() {
                    self.rows = Rows::resumed(lines(self.kind, &whole), known_as);
                }
                self.draft = Some(Draft { file: base, body });
            }
        }
    }

    pub fn is_read(&self) -> bool {
        self.is_read
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Le fichier, ou ce qu'il en reste.
    fn file(&self) -> Option<&Disk> {
        self.disk.as_ref().or(self.gone.as_ref())
    }

    // ---- Ce que voit la webview

    pub fn doc(&mut self, collection: Option<crate::api::CollectionId>) -> Doc {
        let content = self.content();
        Doc {
            id: self.id.clone(),
            collection,
            path: self
                .path
                .as_ref()
                .map(|path| crate::api::RelPath(path.to_string())),
            kind: self.kind,
            name: self.name.clone(),
            content,
            revision: self.revision,
            base: self.issue(),
            state: self.tell_state(),
            issues: self.issues(),
        }
    }

    /// L'état, que la webview va recevoir.
    pub fn tell_state(&mut self) -> DocState {
        self.told = self.state();
        self.told
    }

    pub fn told(&self) -> DocState {
        self.told
    }

    pub fn state(&self) -> DocState {
        let Some(draft) = &self.draft else {
            return match self.gone {
                Some(_) => DocState::Deleted,
                None => DocState::Saved,
            };
        };
        let now = self.disk.as_ref().map(|disk| &disk.print);
        match (&draft.file, now) {
            _ if !self.is_read => DocState::Draft,
            (from, now) if from.as_ref() == now => DocState::Draft,
            (Some(_), None) => DocState::Deleted,
            _ => DocState::Conflict,
        }
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Brouillon, sinon fichier. Un secret n'y est jamais montré.
    fn content(&self) -> Content {
        match self.body() {
            Ok(Body::Text(text)) => Content::Text { text },
            Ok(Body::Value(whole)) => Content::Value {
                value: mask(&whole),
            },
            Err(failure) => Content::Unreadable { failure },
        }
    }

    fn body(&self) -> Result<Body, Failure> {
        if let Some(draft) = &self.draft {
            return Ok(draft.body.clone());
        }
        match self.file() {
            Some(Disk {
                text: Some(text), ..
            }) if self.as_text => Ok(Body::Text(text.clone())),
            Some(disk) => disk.value.clone().map(Body::Value),
            None if self.as_text => self.text().map(Body::Text),
            None => Ok(Body::Value(blank(self.kind, &self.name).into())),
        }
    }

    /// Objet du contenu courant, valeurs en clair comprises : ce qui partirait, ou s'enregistrerait. Un repère y tient la
    /// place d'une valeur à ressaisir, ou pas encore retrouvée. `None` : illisible.
    pub fn value(&self) -> Option<Arc<Value>> {
        self.read().ok()
    }

    /// Le même, ou pourquoi il est illisible.
    pub fn read(&self) -> Result<Arc<Value>, Failure> {
        match self.body()? {
            Body::Value(whole) => Ok(without_held(&whole)),
            Body::Text(text) => Ok(object(yaml::parse(&text)?)?.into()),
        }
    }

    /// Valeur en clair que désigne un repère `$masked:<pointeur>` à l'écran. Il vise le contenu rendu, pas le brouillon, où sa
    /// ligne a pu changer de rang.
    pub fn marked(&self, pointer: &str) -> Option<Value> {
        let mut issued = self.issued.iter().rev();
        let found = issued.find_map(|issued| issued.source.pointer(pointer));
        found.filter(|value| held(value).is_none()).cloned()
    }

    /// Numéro du contenu qui vient d'être rendu. `None` : il ne part d'aucun fichier.
    fn issue(&mut self) -> Option<String> {
        let file = match &self.draft {
            Some(draft) => draft.file.clone(),
            None => self.file().map(|file| file.print.clone()),
        };
        let source = match self.body() {
            Ok(Body::Value(whole)) => whole,
            _ => Arc::default(),
        };
        let is_last = |last: &Issued| {
            let is_same = last.file == file && last.source == source;
            is_same && last.changes.is_empty() && last.base.is_some() == file.is_some()
        };
        if !self.issued.last().is_some_and(is_last) {
            if self.issued.len() == MAX_ISSUED {
                self.issued.remove(0);
            }
            let base = file.is_some().then_some(self.next);
            self.next += 1;
            self.issued.push(Issued {
                base,
                file,
                source,
                changes: Vec::new(),
            });
        }
        self.issued.last()?.base.map(|base| base.to_string())
    }

    /// Ce que le cœur ne sait pas lire, et les valeurs à ressaisir.
    pub fn issues(&self) -> Vec<Failure> {
        let value = match self.body() {
            Ok(Body::Value(whole)) => whole,
            Ok(Body::Text(text)) => {
                match yaml::parse(&text).map_err(Failure::from).and_then(object) {
                    Ok(value) => value.into(),
                    Err(failure) => return vec![failure],
                }
            }
            // Le contenu la porte déjà.
            Err(_) => return Vec::new(),
        };
        let issues = match self.kind {
            DocKind::Request => Request::from_value(&value).issues,
            DocKind::Folder => Folder::from_value(&value).issues,
            DocKind::Collection => OpenCollection::from_value(&value).issues,
            DocKind::Environment => Environment::from_value(&value).issues,
        };
        let lost = self.lost().into_iter().map(lost);
        lost.chain(issues.into_iter().map(Failure::from)).collect()
    }

    // ---- Brouillon

    /// Contenu tapé. Une révision déjà dépassée est ignorée : deux commandes peuvent se doubler. Faux : rien n'a changé.
    pub fn receive(&mut self, revision: u32, base: Option<&str>, content: Content) -> bool {
        if revision <= self.revision {
            return false;
        }
        let cited = |issued: &&Issued| issued.base.map(|base| base.to_string()).as_deref() == base;
        let cited = self.issued.iter().rev().find(cited);
        let (file, source, changes) = match cited {
            Some(issued) => (
                issued.file.clone(),
                Arc::clone(&issued.source),
                issued.changes.clone(),
            ),
            // Version oubliée : ni la bonne, ni l'absence de fichier.
            None => (base.map(|_| String::new()), Arc::default(), Vec::new()),
        };
        let mut body = match content {
            Content::Text { text } => Body::Text(text),
            Content::Value { value } if value.is_object() => {
                let original = |pointer: &str| source.pointer(pointer).cloned();
                Body::Value(unmask(&value, original).0.into())
            }
            Content::Value { .. } | Content::Unreadable { .. } => return false,
        };
        for (before, after) in &changes {
            body.carry(before, after);
        }
        self.follow_rows(&body);
        self.revision = revision;
        self.as_text = matches!(body, Body::Text(_));
        self.draft = Some(Draft { file, body });
        self.settle();
        true
    }

    /// Un brouillon identique au fichier n'en est plus un, quelle que soit la version dont il part : un collègue a fait la
    /// même modification, ou nous avons été arrêtés juste après l'avoir écrite.
    fn settle(&mut self) {
        let Some(draft) = &self.draft else { return };
        let is_same = match (&draft.body, self.file()) {
            (Body::Text(text), Some(file)) => file.text.as_ref() == Some(text),
            (Body::Text(text), None) if draft.file.is_none() => {
                yaml::emit(&blank(self.kind, &self.name)).is_ok_and(|blank| blank == *text)
            }
            (Body::Value(whole), Some(file)) => {
                let file = file.value.as_deref();
                file.is_ok_and(|file| yaml::same(&self.named(whole, file), file))
            }
            (Body::Value(whole), None) if draft.file.is_none() => {
                without_empty_lists(whole, &blank(self.kind, &self.name))
                    == blank(self.kind, &self.name)
            }
            _ => false,
        };
        if is_same {
            self.leave_draft();
        }
    }

    /// Ce qui se tape à partir de la version `from` part désormais du fichier actuel, dont elle a le contenu.
    fn rebase(&mut self, from: Option<&String>) {
        let now = self.file().map(|file| file.print.clone());
        let issued = self.issued.iter_mut();
        for issued in issued.filter(|issued| issued.file.as_ref() == from) {
            issued.file.clone_from(&now);
        }
    }

    /// Le fichier, tel qu'il vient d'être relu. Faux : il n'a pas changé.
    pub fn seen(&mut self, now: Option<Disk>) -> bool {
        self.version += 1;
        let print = |disk: &Option<Disk>| disk.as_ref().map(|disk| disk.print.clone());
        if self.is_read && print(&now) == print(&self.disk) {
            return false;
        }
        self.is_read = true;
        self.gone = match now {
            Some(_) => None,
            None => self.disk.take().or(self.gone.take()),
        };
        self.disk = now;
        self.follow_name();
        self.find_values();
        self.settle();
        true
    }

    /// Un fichier lisible dit ce que sont devenues les valeurs que ce brouillon masque : retrouvées, ou à ressaisir. Un
    /// collègue a pu en changer une ; remettre l'ancienne annulerait son geste en silence.
    fn find_values(&mut self) {
        let Some(disk) = self.disk.as_ref().and_then(|disk| disk.value().ok()) else {
            return;
        };
        let was = mem::replace(&mut self.known, clear(disk).cloned().collect());
        let Some(Draft {
            body: Body::Value(whole),
            ..
        }) = &mut self.draft
        else {
            return;
        };
        let (known, key) = (&self.known, &self.key);
        let (mut found, mut lost) = (Vec::new(), Vec::new());
        for pointer in in_clear(whole) {
            let Some(value) = whole.pointer(&pointer) else {
                continue;
            };
            match held(value) {
                Some(print) => match known.iter().find(|value| mac(key, value) == print) {
                    Some(value) => found.push((pointer, value.clone())),
                    None => lost.push(pointer),
                },
                None if was.contains(value) && !known.contains(value) => lost.push(pointer),
                None => {}
            }
        }
        if !lost.is_empty() {
            *whole = marked(whole, &lost).into();
        }
        for (pointer, value) in found {
            if let Some(field) = Arc::make_mut(whole).pointer_mut(&pointer) {
                *field = value;
            }
        }
    }

    /// Le brouillon part désormais de la version du disque.
    pub fn keep(&mut self) {
        let now = self.disk.as_ref().map(|disk| disk.print.clone());
        if let Some(draft) = &mut self.draft {
            draft.file = now;
        }
        self.settle();
    }

    pub fn show_as_text(&mut self) -> Result<(), Failure> {
        if let Some(pointer) = self.lost().into_iter().next() {
            return Err(lost(pointer));
        }
        let text = self.text()?;
        match (&mut self.draft, &mut self.gone) {
            (Some(draft), _) => draft.body = Body::Text(text),
            (None, Some(gone)) => gone.text = Some(text),
            _ => {}
        }
        self.as_text = true;
        self.settle();
        Ok(())
    }

    /// Rejette, avec la ligne et la colonne, tant que le texte ne se lit pas.
    pub fn show_as_form(&mut self) -> Result<(), Failure> {
        match &mut self.draft {
            Some(Draft { body, .. }) => {
                if let Body::Text(text) = body {
                    *body = Body::Value(object(yaml::parse(text)?)?.into());
                }
            }
            None => drop(
                self.file()
                    .map(Disk::value)
                    .transpose()
                    .map_err(Clone::clone)?,
            ),
        }
        self.as_text = false;
        self.settle();
        Ok(())
    }

    /// Texte complet qu'un enregistrement écrirait.
    pub fn text(&self) -> Result<String, Failure> {
        let file = self.file();
        match self.draft.as_ref().map(|draft| &draft.body) {
            Some(Body::Text(text)) => Ok(text.clone()),
            Some(Body::Value(whole)) => {
                let whole = without_held(whole);
                let file = file.and_then(|file| Some((file.text.as_deref()?, file.value().ok()?)));
                let patched = file
                    .and_then(|(text, value)| yaml::patch(text, &self.named(&whole, value)).ok());
                let fresh =
                    || yaml::emit(&without_empty_lists(&whole, &blank(self.kind, &self.name)));
                Ok(patched.map_or_else(fresh, Ok)?)
            }
            None => match file {
                None => Ok(yaml::emit(&blank(self.kind, &self.name))?),
                Some(Disk {
                    text: Some(text), ..
                }) => Ok(text.clone()),
                Some(file) => Ok(yaml::emit(file.value().map_err(Clone::clone)?)?),
            },
        }
    }

    pub fn compare(&self, reveal: bool) -> (Side, Side) {
        let mine = self.text().unwrap_or_default();
        let disk = match &self.disk {
            None => Side::Gone,
            Some(Disk {
                text: Some(text), ..
            }) => side(text, reveal),
            Some(Disk { value, .. }) => match value {
                Err(failure) => Side::Unreadable {
                    failure: failure.clone(),
                },
                Ok(_) => Side::Gone,
            },
        };
        (side(&mine, reveal), disk)
    }

    // ---- Enregistrer

    /// Ce qu'il faut écrire. `None` : rien n'a changé.
    pub fn wanted(&self) -> Result<Option<Wanted>, Failure> {
        let whole = match (self.draft.as_ref().map(|draft| &draft.body), &self.gone) {
            (Some(Body::Text(text)), _)
            | (
                None,
                Some(Disk {
                    text: Some(text), ..
                }),
            ) => return Ok(Some(Wanted::Text(text.clone()))),
            (Some(Body::Value(whole)), _)
            | (
                None,
                Some(Disk {
                    value: Ok(whole), ..
                }),
            ) => whole,
            _ => return Ok(None),
        };
        if let Some(pointer) = self.lost().into_iter().next() {
            return Err(lost(pointer));
        }
        if let Some(pointer) = self.typed_in_clear().into_iter().next() {
            return Err(Failure::ui("ui.secret_in_clear").on(pointer));
        }
        let disk = self.disk.as_ref().and_then(|disk| disk.value().ok());
        let whole = disk.map_or_else(|| (**whole).clone(), |disk| self.named(whole, disk));
        Ok(Some(Wanted::Value(whole)))
    }

    /// Le brouillon est écrit. Ce que la webview tape pendant ce temps part toujours du bon fichier.
    pub fn written(&mut self, now: Disk) {
        self.version += 1;
        self.known = now
            .value()
            .map(|value| clear(value).cloned().collect())
            .unwrap_or_default();
        let before = self.file().map(|file| file.print.clone());
        (self.disk, self.gone, self.draft) = (Some(now), None, None);
        self.rows = Rows::default();
        self.rebase(before.as_ref());
    }

    /// Champs sensibles en clair que le fichier ne porte pas déjà.
    pub fn typed_in_clear(&self) -> Vec<String> {
        self.clear_beside(&self.known)
    }

    /// Champs que la fermeture ferait perdre : ils ne sont ni au coffre, ni dans le fichier s'il en reste un.
    pub fn only_in_memory(&self) -> Vec<String> {
        match self.gone {
            Some(_) => self.clear_beside(&[]),
            None => self.clear_beside(&self.known),
        }
    }

    fn clear_beside(&self, written: &[Value]) -> Vec<String> {
        let whole = match (self.draft.as_ref().map(|draft| &draft.body), &self.gone) {
            (Some(Body::Value(whole)), _)
            | (
                None,
                Some(Disk {
                    value: Ok(whole), ..
                }),
            ) => whole,
            // Illisible et disparu, il n'est gardé nulle part : tout son texte.
            (None, Some(_)) => return vec![String::new()],
            _ => return Vec::new(),
        };
        let is_typed = |pointer: &String| {
            let value = whole.pointer(pointer);
            value.is_some_and(|value| held(value).is_none() && !written.contains(value))
        };
        in_clear(whole).into_iter().filter(is_typed).collect()
    }

    /// Valeurs en clair, du fichier et du brouillon.
    pub fn clear_values(&self) -> Vec<Value> {
        let draft = self.value().unwrap_or_default();
        self.known.iter().chain(clear(&draft)).cloned().collect()
    }

    /// Champs dont la valeur masquée n'existe plus nulle part. Celle d'un fichier pas encore lu n'est qu'attendue.
    fn lost(&self) -> Vec<String> {
        let whole = match (self.draft.as_ref().map(|draft| &draft.body), &self.gone) {
            (Some(Body::Value(whole)), _)
            | (
                None,
                Some(Disk {
                    text: None,
                    value: Ok(whole),
                    ..
                }),
            ) => whole,
            _ => return Vec::new(),
        };
        let whole = match self.is_read {
            true => without_held(whole),
            false => Arc::clone(whole),
        };
        unmask(&whole, |_| None).1
    }

    /// Pour SQLite : sans aucune valeur en clair d'un champ sensible.
    pub fn saved_draft(&self) -> Option<SavedDraft> {
        let (base, body) = match (&self.draft, &self.gone) {
            (Some(draft), _) => (draft.file.clone(), draft.body.clone()),
            // Illisible, son texte n'a pas été montré : il pourrait porter un secret, et n'est pas gardé.
            (None, Some(gone)) => (
                Some(gone.print.clone()),
                Body::Value(gone.value.clone().ok()?),
            ),
            (None, None) => return None,
        };
        let (content, marks) = match body {
            Body::Text(text) => (Content::Text { text }, BTreeMap::new()),
            Body::Value(whole) => {
                // Celles du fichier seulement : une valeur tapée n'y laisse pas même une empreinte, qui se devinerait.
                let print = |value: &Value| match held(value) {
                    Some(print) => Some(print.to_owned()),
                    None => (self.known.contains(value)).then(|| mac(&self.key, value)),
                };
                let marks = in_clear(&whole).into_iter();
                let marks = marks.filter_map(|at| Some((print(whole.pointer(&at)?)?, at)));
                let marks = marks.map(|(print, at)| (at, print)).collect();
                (
                    Content::Value {
                        value: mask(&whole),
                    },
                    marks,
                )
            }
        };
        Some(SavedDraft {
            base,
            content,
            marks,
            is_untouched: self.draft.is_none(),
            known_as: self
                .draft
                .as_ref()
                .map(|_| self.rows.names())
                .unwrap_or_default(),
        })
    }

    /// Nom et ordre viennent toujours du fichier : un vieux brouillon n'annule pas un renommage.
    fn named(&self, whole: &Value, disk: &Value) -> Value {
        let mut named = without_empty_lists(whole, disk);
        let is_environment = self.kind == DocKind::Environment;
        let (from, keys) = match is_environment {
            true => (Some(disk), &["name"][..]),
            false => (disk.get("info"), &["name", "seq"][..]),
        };
        let Some(from) = from.and_then(Value::as_object) else {
            return named;
        };
        let mut to = named.as_object_mut();
        if !is_environment {
            let info = to.map(|file| file.entry("info").or_insert_with(|| json!({})));
            to = info.and_then(Value::as_object_mut);
        }
        // `info` d'un autre type : le modèle le signale, rien à y reprendre.
        let Some(to) = to else {
            return without_empty_lists(whole, disk);
        };
        for key in keys {
            match from.get(*key) {
                Some(value) => drop(to.insert((*key).to_owned(), value.clone())),
                None => drop(to.shift_remove(*key)),
            }
        }
        named
    }
}

pub enum Wanted {
    Value(Value),
    Text(String),
}

/// Contenu d'un document sans fichier, tant que personne n'y a touché. Aussi celui d'un élément neuf.
pub fn blank(kind: DocKind, name: &str) -> Value {
    match kind {
        DocKind::Folder => {
            json!({ "info": { "name": name, "type": "folder" }, "request": { "auth": "inherit" } })
        }
        DocKind::Environment => json!({ "name": name, "variables": [] }),
        _ => {
            json!({ "info": { "type": "http" }, "http": { "method": "GET", "url": "", "auth": "inherit" } })
        }
    }
}

/// Une liste vide que le fichier n'avait pas ne dit rien de plus que son absence. La webview en ajoute en relisant les
/// paramètres de l'adresse : l'écrire changerait une ligne de plus.
fn without_empty_lists(whole: &Value, before: &Value) -> Value {
    const LISTS: [&str; 4] = ["params", "headers", "metadata", "variables"];
    let Some(fields) = whole.as_object() else {
        return whole.clone();
    };
    let is_empty = |value: &Value| value.as_array().is_some_and(Vec::is_empty);
    let kept = fields
        .iter()
        .filter_map(|(key, value)| match before.get(key) {
            Some(before) => Some((key.clone(), without_empty_lists(value, before))),
            None if LISTS.contains(&key.as_str()) && is_empty(value) => None,
            None => Some((key.clone(), value.clone())),
        });
    kept.collect::<serde_json::Map<_, _>>().into()
}

/// Un fichier de collection décrit un objet. Un autre contenu, même vide, est une erreur.
fn object(value: Value) -> Result<Value, Failure> {
    match value.is_object() {
        true => Ok(value),
        false => Err(error::Error::new(error::Code::ModelRoot, []).into()),
    }
}

fn lost(pointer: String) -> Failure {
    Failure::ui("ui.secret_lost").on(pointer)
}

/// Un texte illisible ne peut pas être masqué : il n'est rendu que sur demande.
fn side(text: &str, reveal: bool) -> Side {
    if reveal {
        return Side::Text {
            text: text.to_owned(),
        };
    }
    let masked = yaml::parse(text).and_then(|value| {
        let masked = mask(&value);
        yaml::patch(text, &masked).or_else(|_| yaml::emit(&masked))
    });
    match masked {
        Ok(text) => Side::Text { text },
        Err(error) => Side::Unreadable {
            failure: error.into(),
        },
    }
}
