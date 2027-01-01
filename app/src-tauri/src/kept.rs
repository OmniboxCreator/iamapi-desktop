//! Réponses gardées, et les vues qui les montrent (docs/06, section 5).
//!
//! **Combien.** Les 20 derniers envois, et ce que montre l'onglet de chaque document ouvert : sa dernière réponse, et celle que
//! « Derniers envois » y a rouverte. Chacune a au plus deux vues masquées, mise en forme et brute : la webview les retrouve sans
//! les redemander. Une seule vue démasquée dans toute l'application, jusqu'à la demande d'une autre.
//!
//! **Quelle place.** [`MAX_BYTES`] pour les corps et les vues. Au-delà partent les plus anciennes réponses qu'aucun onglet
//! ouvert ne montre, puis, si une nouvelle vue le demande, les plus grosses vues des autres : la webview les redemande en y
//! revenant. Ne partent jamais le corps que montre un onglet ouvert, ni la vue demandée : eux seuls peuvent dépasser la
//! limite. Le reste garde alors deux fois [`SPARE`], pour les onglets fermés et pour les vues, soit 1 Gio de plus au pire.
//!
//! **Verrous.** Celui de la liste n'est jamais tenu pendant qu'une vue se construit, se lit ou s'efface. Chaque vue a le
//! sien, pris par celui qui la construit avant qu'elle soit dans la liste : qui la demande aussi l'attend.
//!
//! **Fichiers.** Un corps part avec sa réponse, une vue avec elle-même, quand le dernier qui s'en sert a fini. Fermer
//! l'application vide le dossier. Tuée, le démarrage suivant efface ce qu'elle a laissé, et rien d'autre : seulement les
//! fichiers ordinaires aux noms tirés par `core`, et si le verrou des données prouve qu'aucune autre fenêtre n'est ouverte.

use crate::api::{DocId, Failure, ResponseId, ViewId};
use crate::data::DataDir;
use crate::page::Page;
use crate::sandbox;
use crate::shell::{Shell, hold};
use iamapi_core::files;
use iamapi_core::net::Exchange;
use iamapi_core::vault::Redactor;
use iamapi_core::view::{BodyKind, ResponseFormat, View, Wanted};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::{fs, mem};

const FOLDER: &str = "reponses";
const MAX_RESPONSES: usize = 20;
/// Attente, pour eux tous, des fichiers tenus à la fermeture par un autre programme ou par un de nos fils qui finit.
const HELD_WAIT: Duration = Duration::from_secs(1);
/// Octets des corps et des vues.
const MAX_BYTES: u64 = 2 << 30;
/// Octets laissés à ce qui peut partir, quand ce qui reste prend déjà tout : sinon chaque retour sur un onglet referait sa
/// vue, même de 100 Ko, sans rendre la place. Réduits dans les essais, qui n'écrivent pas un demi-Gio.
const SPARE: u64 = if cfg!(test) { 128 << 10 } else { 512 << 20 };
/// Longueur des noms que `core::net` et `core::view` tirent au hasard, en lettres et en chiffres.
const NAME_LENGTH: usize = 24;

/// Réponse gardée tant que son onglet peut la montrer.
pub(crate) struct Kept {
    pub doc: DocId,
    pub exchange: Exchange,
    /// Secrets de cet envoi, même si l'environnement a changé depuis.
    pub redactor: Redactor,
    pub kind: BodyKind,
    /// Celle que ses scripts ont préparée.
    pub page: OnceLock<Page>,
}

impl Drop for Kept {
    fn drop(&mut self) {
        // Refusé, il partira à la fermeture ou au prochain démarrage.
        let _ = fs::remove_file(self.body());
    }
}

impl Kept {
    pub fn body(&self) -> &Path {
        &self.exchange.response.body.path
    }
}

/// Ce que l'écran demande d'une réponse.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Form {
    pub format: ResponseFormat,
    pub reveal: bool,
    /// `None` : n'importe quelle largeur convient.
    pub columns: Option<usize>,
}

impl Form {
    /// `other` convient. Une vue garde la largeur du volet où elle est née : l'écran retient son identifiant.
    fn fits(self, other: Self) -> bool {
        self.is_beside(other) && (self.columns.is_none() || other.columns.is_some())
    }

    /// `other` prend la même place parmi les vues d'une réponse.
    fn is_beside(self, other: Self) -> bool {
        (self.format, self.reveal) == (other.format, other.reveal)
    }
}

pub(crate) struct Shown {
    pub id: ViewId,
    pub form: Form,
    /// Plus personne ne l'attend.
    stop: AtomicBool,
    /// Recherche en cours.
    searching: Mutex<Arc<AtomicBool>>,
    /// Octets de son fichier. Vide : pas encore construite.
    size: OnceLock<u64>,
    view: Mutex<Result<View, Failure>>,
}

impl Shown {
    fn new(form: Form) -> Arc<Self> {
        Arc::new(Self {
            id: ViewId(uuid::Uuid::new_v4().to_string()),
            form,
            stop: AtomicBool::new(false),
            searching: Mutex::default(),
            size: OnceLock::new(),
            view: Mutex::new(Err(Failure::ui("ui.cancelled"))),
        })
    }

    /// Attend la fin de sa construction, ou d'une autre lecture.
    pub fn read<T>(
        &self,
        read: impl FnOnce(&mut View) -> iamapi_core::error::Result<T>,
    ) -> Result<T, Failure> {
        match &mut *hold(&self.view) {
            Ok(view) => Ok(read(view)?),
            Err(failure) => Err(failure.clone()),
        }
    }

    /// Une seule recherche à la fois dans une vue : celle-ci arrête la précédente. À lever pour l'arrêter à son tour.
    pub fn new_search(&self) -> Arc<AtomicBool> {
        let mine = Arc::new(AtomicBool::new(false));
        mem::replace(&mut *hold(&self.searching), Arc::clone(&mine)).store(true, Relaxed);
        mine
    }

    fn size(&self) -> u64 {
        self.size.get().copied().unwrap_or_default()
    }

    fn discard(&self) {
        self.stop.store(true, Relaxed);
        hold(&self.searching).store(true, Relaxed);
    }
}

pub(crate) struct Entry {
    id: ResponseId,
    kept: Arc<Kept>,
    /// Document dont l'onglet la montre à la place de sa dernière réponse. Rouvert, il n'est plus `kept.doc`.
    reopened_in: Option<DocId>,
    /// Reçue par la série de ce document : elle ne compte pas parmi les derniers envois, et part avec cette série.
    series: Option<DocId>,
    views: Vec<Arc<Shown>>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.views.iter().for_each(|shown| shown.discard());
    }
}

/// Octets au-delà desquels il faut faire de la place, si `staying` ne peuvent pas partir.
fn limit(staying: u64) -> u64 {
    MAX_BYTES.max(staying + SPARE)
}

/// L'onglet de ce document montre désormais une autre réponse.
fn leave(list: &mut [Entry], doc: &DocId) {
    for entry in list {
        entry.reopened_in.take_if(|own| own == doc);
    }
}

impl Entry {
    fn size(&self) -> u64 {
        self.kept.exchange.response.body.size + self.views_size()
    }

    fn views_size(&self) -> u64 {
        self.views.iter().map(|shown| shown.size()).sum()
    }

    /// Retire ces vues. À libérer hors du verrou : la dernière référence efface un fichier.
    fn take(&mut self, is_over: impl Fn(&Shown) -> bool) -> Vec<Arc<Shown>> {
        let taken: Vec<_> = self.views.extract_if(.., |shown| is_over(shown)).collect();
        taken.iter().for_each(|shown| shown.discard());
        taken
    }
}

#[derive(Default)]
pub(crate) struct Responses {
    /// De la plus ancienne à la plus récente.
    pub list: Mutex<Vec<Entry>>,
    /// Laissés par un arrêt brutal, relevés avant que cette session en écrive.
    leftovers: Mutex<Vec<PathBuf>>,
    /// Un enregistrement en cours : fermer l'attend.
    pub saving: Mutex<()>,
}

impl Responses {
    pub fn open(data: &DataDir) -> Self {
        let folder = data.join(FOLDER);
        // Refusé, le premier envoi le dira : `net.store`.
        let _ = files::create_private_dir(&folder);
        Self {
            // shortcut: sur un disque sans verrou, les restes d'un arrêt brutal ne sont jamais effacés, une autre fenêtre pourrait s'en
            // servir ; à lever si un tel disque se présente, avec un dossier par session.
            leftovers: Mutex::new(match data.is_alone {
                true => ours(&folder),
                false => Vec::new(),
            }),
            ..Self::default()
        }
    }
}

/// Fichiers de ce dossier que `core` y a créés. Un lien n'est jamais suivi, le dossier compris.
fn ours(folder: &Path) -> Vec<PathBuf> {
    if fs::symlink_metadata(folder).is_ok_and(|found| !found.is_dir()) {
        return Vec::new();
    }
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let ours = entries.filter(|entry| {
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        name.len() == NAME_LENGTH
            && name.iter().all(u8::is_ascii_alphanumeric)
            && entry.file_type().is_ok_and(|kind| kind.is_file())
    });
    ours.map(|entry| entry.path()).collect()
}

/// Ce texte, de `max` octets au plus, et s'il a été coupé.
pub(crate) fn cut(mut text: String, max: usize) -> (String, bool) {
    let is_cut = text.len() > max;
    text.truncate(text.floor_char_boundary(max));
    (text, is_cut)
}

fn invalid() -> Failure {
    Failure::ui("ui.view_invalid")
}

impl Shell {
    /// Dossier privé des corps et des vues, pour `net::Client`.
    pub(crate) fn responses(&self) -> PathBuf {
        self.data.join(FOLDER)
    }

    /// Garde cette réponse, puis fait de la place. Faux : `is_over`, personne ne la montrera. Elle s'efface alors, et celles
    /// d'avant restent. `keep` tout court écrit dans SQLite.
    pub(crate) fn keep_response(
        &self,
        id: &ResponseId,
        kept: Kept,
        is_over: impl FnOnce() -> bool,
    ) -> bool {
        let mut list = hold(&self.held.list);
        // Verrou tenu : fermer son document la chercherait sinon entre ce contrôle et son arrivée dans la liste.
        if is_over() {
            return false;
        }
        leave(&mut list, &kept.doc);
        list.push(Entry {
            id: id.clone(),
            kept: Arc::new(kept),
            reopened_in: None,
            series: None,
            views: Vec::new(),
        });
        drop(list);
        self.bound(id);
        true
    }

    /// Même chose pour la série de `doc`, qui compte elle-même la place qu'elle prend.
    pub(crate) fn keep_apart(
        &self,
        id: &ResponseId,
        kept: Kept,
        doc: &DocId,
        is_over: impl FnOnce() -> bool,
    ) -> bool {
        let mut list = hold(&self.held.list);
        let is_kept = !is_over();
        if is_kept {
            list.push(Entry {
                id: id.clone(),
                kept: Arc::new(kept),
                reopened_in: None,
                series: Some(doc.clone()),
                views: Vec::new(),
            });
        }
        is_kept
    }

    pub(crate) fn drop_apart(&self, doc: &DocId) {
        self.drop_entries(|entry| entry.series.as_ref() == Some(doc));
    }

    /// Début du texte de cette réponse, masqué en entier avant d'être coupé, et s'il l'a été. `None` : pas du texte.
    pub(crate) fn start_of(
        &self,
        kept: &Kept,
        max: usize,
    ) -> Result<Option<(String, bool)>, Failure> {
        if matches!(kept.kind, BodyKind::Image | BodyKind::Binary) {
            return Ok(None);
        }
        let raw = Form {
            format: ResponseFormat::Raw,
            reveal: false,
            columns: None,
        };
        let view = self.build(kept, raw, &Shown::new(raw))?;
        let mut start = Vec::new();
        // Un octet de plus dit s'il en reste ; un caractère en prend quatre au plus.
        let read = File::open(view.path())
            .and_then(|file| file.take(max as u64 + 4).read_to_end(&mut start));
        read.map_err(|_| invalid())?;
        Ok(Some(cut(String::from_utf8_lossy(&start).into_owned(), max)))
    }

    /// L'onglet de `doc` la montre. Effacée entre-temps, le volet le dira.
    pub(crate) fn reopen_response(&self, response: &ResponseId, doc: &DocId) {
        let mut list = hold(&self.held.list);
        leave(&mut list, doc);
        if let Some(entry) = list.iter_mut().find(|entry| entry.id == *response) {
            entry.reopened_in = Some(doc.clone());
        }
    }

    pub(crate) fn kept(&self, response: &ResponseId) -> Result<Arc<Kept>, Failure> {
        let list = hold(&self.held.list);
        let entry = list.iter().find(|entry| entry.id == *response);
        entry
            .map(|entry| Arc::clone(&entry.kept))
            .ok_or_else(invalid)
    }

    /// Corps et vues effacés. Une construction en cours s'arrête.
    pub(crate) fn drop_response(&self, response: &ResponseId) {
        self.drop_entries(|entry| entry.id == *response);
    }

    /// Document que rien ne rouvrira : ses réponses ne se verront plus.
    pub(crate) fn drop_kept(&self, doc: &DocId) {
        self.drop_entries(|entry| entry.kept.doc == *doc);
    }

    fn drop_entries(&self, is_over: impl Fn(&Entry) -> bool) {
        let dropped: Vec<_> = {
            let mut list = hold(&self.held.list);
            list.extract_if(.., |entry| is_over(entry)).collect()
        };
        drop(dropped);
    }

    /// Onglet fermé : personne n'attend plus ses vues. « Derniers envois » peut encore rouvrir la réponse, qui reste.
    pub(crate) fn drop_views(&self, doc: &DocId) {
        let dropped = {
            let mut list = hold(&self.held.list);
            let own = list
                .iter_mut()
                .filter(|entry| entry.kept.doc == *doc || entry.reopened_in.as_ref() == Some(doc));
            own.flat_map(|entry| entry.take(|_| true))
                .collect::<Vec<_>>()
        };
        drop(dropped);
    }

    /// Efface les plus anciennes réponses au-delà des limites, sauf `shown` et celles que montre l'onglet d'un document ouvert.
    fn bound(&self, shown: &ResponseId) {
        let open: HashSet<_> = hold(&self.places).keys().cloned().collect();
        let mut list = hold(&self.held.list);
        let mut without_last = open.clone();
        let newest = list.iter().rev();
        let last: HashSet<_> = newest
            .filter(|entry| without_last.remove(&entry.kept.doc))
            .map(|entry| entry.id.clone())
            .collect();
        let is_reopened = |entry: &Entry| {
            let tab = entry.reopened_in.as_ref();
            tab.is_some_and(|doc| open.contains(doc))
        };
        let stays =
            |entry: &Entry| entry.id == *shown || last.contains(&entry.id) || is_reopened(entry);
        let staying = list.iter().filter(|entry| stays(entry)).map(Entry::size);
        let limit = limit(staying.sum());
        let mut size: u64 = list.iter().map(Entry::size).sum();
        let mut later = list.iter().filter(|entry| entry.series.is_none()).count();
        let dropped: Vec<_> = list
            .extract_if(.., |entry| {
                if entry.series.is_some() {
                    return false;
                }
                later -= 1;
                let is_dropped = (later >= MAX_RESPONSES || size > limit) && !stays(entry);
                size -= if is_dropped { entry.size() } else { 0 };
                is_dropped
            })
            .collect();
        drop(list);
        drop(dropped);
    }

    /// Retire les plus grosses vues des autres réponses tant que la place manque.
    fn lighten(&self, shown: &ResponseId) {
        let mut dropped = Vec::new();
        let mut list = hold(&self.held.list);
        let mut size: u64 = list.iter().map(Entry::size).sum();
        let others = list.iter().filter(|entry| entry.id != *shown);
        let limit = limit(size - others.map(Entry::views_size).sum::<u64>());
        while size > limit
            && let Some(entry) = list
                .iter_mut()
                .filter(|entry| entry.id != *shown && entry.views_size() > 0)
                .max_by_key(|entry| entry.views_size())
        {
            size -= entry.views_size();
            // Une vue en construction ne prend encore rien, et quelqu'un l'attend.
            dropped.extend(entry.take(|shown| shown.size() > 0));
        }
        drop(list);
        drop(dropped);
    }

    pub(crate) fn view(&self, view: &ViewId) -> Result<Arc<Shown>, Failure> {
        let list = hold(&self.held.list);
        let mut views = list.iter().flat_map(|entry| &entry.views);
        let shown = views.find(|shown| shown.id == *view);
        shown.map(Arc::clone).ok_or_else(invalid)
    }

    /// Vue de cette forme : la même si elle existe déjà, plis et largeur compris. En demander une arrête la construction d'une
    /// autre forme de cette réponse, et retire toute vue démasquée : le masque remis, la redemander masquée suffit.
    pub(crate) fn shown(&self, response: &ResponseId, form: Form) -> Result<Arc<Shown>, Failure> {
        let mine = Shown::new(form);
        let mut building = hold(&mine.view);
        let (kept, known) = self.put_view(response, form, &mine)?;
        if let Some(known) = known {
            // Encore en construction, elle est attendue ici.
            let failure = known.read(|_| Ok(())).err();
            return self.settled(response, known, failure);
        }
        let failure = match self.build(&kept, form, &mine) {
            Ok(view) => {
                let size = fs::metadata(view.path()).map_or(0, |file| file.len());
                let _ = mine.size.set(size);
                *building = Ok(view);
                None
            }
            Err(failure) => {
                *building = Err(failure.clone());
                Some(failure)
            }
        };
        drop(building);
        self.settled(response, Arc::clone(&mine), failure)
    }

    /// Met `mine` dans la liste, ou rend celle qui convient déjà.
    fn put_view(
        &self,
        response: &ResponseId,
        form: Form,
        mine: &Arc<Shown>,
    ) -> Result<(Arc<Kept>, Option<Arc<Shown>>), Failure> {
        let mut dropped = Vec::new();
        let mut list = hold(&self.held.list);
        if !list.iter().any(|entry| entry.id == *response) {
            return Err(invalid());
        }
        let mut placed = None;
        for entry in list.iter_mut() {
            let is_wanted = entry.id == *response;
            dropped.extend(entry.take(|shown| {
                let is_same = is_wanted && form.fits(shown.form);
                let is_replaced = shown.size.get().is_none() || form.is_beside(shown.form);
                !is_same && (shown.form.reveal || is_wanted && is_replaced)
            }));
            if is_wanted {
                let known = entry.views.iter().find(|shown| form.fits(shown.form));
                let known = known.map(Arc::clone);
                if known.is_none() {
                    entry.views.push(Arc::clone(mine));
                }
                placed = Some((Arc::clone(&entry.kept), known));
            }
        }
        drop(list);
        drop(dropped);
        placed.ok_or_else(invalid)
    }

    fn build(&self, kept: &Kept, form: Form, mine: &Shown) -> Result<View, Failure> {
        let wanted = Wanted {
            body: kept.body(),
            content_type: kept.exchange.response.body.content_type.as_deref(),
            kind: kept.kind,
            format: form.format,
            columns: form.columns.unwrap_or(120),
            redactor: (!form.reveal).then_some(&kept.redactor),
            folder: &self.responses(),
        };
        Ok(View::build(&wanted, &mine.stop)?)
    }

    /// Une vue refusée quitte la liste : la redemander la reconstruit. Retirée pendant sa construction, elle ne sert plus.
    fn settled(
        &self,
        response: &ResponseId,
        shown: Arc<Shown>,
        failure: Option<Failure>,
    ) -> Result<Arc<Shown>, Failure> {
        let is_over = shown.stop.load(Relaxed);
        let failure = failure.or_else(|| is_over.then(|| Failure::ui("ui.cancelled")));
        let Some(failure) = failure else {
            self.bound(response);
            self.lighten(response);
            return Ok(shown);
        };
        for entry in hold(&self.held.list).iter_mut() {
            entry.views.retain(|other| !Arc::ptr_eq(other, &shown));
        }
        Err(failure)
    }

    /// Ce qu'un arrêt brutal a laissé. À part : effacer des Go peut prendre du temps.
    pub(crate) fn sweep_leftovers(&self) {
        if self.data.is_alone {
            let _ = fs::remove_dir_all(self.data.join(sandbox::FOLDER));
        }
        for file in mem::take(&mut *hold(&self.held.leftovers)) {
            let _ = fs::remove_file(file);
        }
    }

    /// L'application se ferme : il n'en reste aucun fichier.
    pub(crate) fn drop_all(&self) {
        let list = mem::take(&mut *hold(&self.held.list));
        let views: Vec<_> = list.iter().flat_map(|entry| entry.views.clone()).collect();
        drop(list);
        for shown in views {
            // Une construction arrêtée finit au bloc suivant, et son fichier part avec elle.
            drop(hold(&shown.view));
        }
        // L'utilisateur attend ce fichier : une copie coupée n'en laisserait rien.
        drop(hold(&self.held.saving));
        if self.data.is_alone {
            let deadline = Instant::now() + HELD_WAIT;
            for file in ours(&self.responses()) {
                let left = deadline.saturating_duration_since(Instant::now());
                let _ = files::while_held(left, || fs::remove_file(&file));
            }
        }
    }
}
