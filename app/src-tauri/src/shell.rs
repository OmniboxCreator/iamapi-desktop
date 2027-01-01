//! État de l'application : ce que les commandes lisent et changent. Rien ici ne connaît Tauri, tout s'essaie sans
//! fenêtre. Les commandes sont dans ce fichier, [`crate::collections`], [`crate::gestures`], [`crate::documents`] et
//! [`crate::secrets`].
//!
//! **Verrous** : une collection ([`Space::lock`]), puis une liste d'ici, jamais deux collections à la fois. Aucune n'est
//! tenue en lisant tout son dossier, ni pendant un geste sur l'arbre, ni en appelant le coffre, qui peut attendre
//! l'utilisateur : une frappe n'attend ainsi que l'enregistrement en cours. Ce qui cherche un fichier par son chemin tient aussi
//! [`Space::moving`], pris avant tous les autres. Le coffre, lui, peut être tenu en prenant une liste d'ici.

use crate::api::*;
use crate::collections::Space;
use crate::data::{DataDir, journal};
use crate::db::{Change, CollectionRow, Db, DocumentRow, Saved, Unusable};
use crate::flights::Flights;
use crate::host::Host;
use crate::imports::{Imports, LANDINGS, Landing};
use crate::kept::Responses;
use crate::routes::{ROUTES, Route};
use crate::safe::Safe;
use crate::series::Past;
use crate::values::Key;
use iamapi_core::files;
use iamapi_core::i18n::{self, Lang};
use iamapi_core::net::Client;
use iamapi_core::vault::{KeyStore, Redactor};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::thread;
use std::time::{Duration, Instant};

const SETTINGS: &str = "reglages.json";

/// Attente avant de refaire une écriture que SQLite a refusée.
const RETRY: Duration = Duration::from_secs(1);

const ZOOM: std::ops::RangeInclusive<u16> = 80..=200;

pub type Events = Box<dyn Fn(AppEvent) + Send + Sync>;
pub type Keys = Box<dyn Fn() -> Box<dyn KeyStore> + Send + Sync>;

/// Dossier de données ouvert et lu, avant toute fenêtre.
pub struct Ground {
    pub data: DataDir,
    pub settings: Settings,
    db: Db,
    saved: Saved,
    failures: Vec<Failure>,
}

fn valid_globals(settings: &Settings) -> bool {
    settings.global_variables.is_empty()
        || iamapi_core::run::parse_globals(&settings.global_variables).is_some()
}

impl Ground {
    pub fn open(data: DataDir) -> Result<Self, Unusable> {
        let mut failures: Vec<_> = data.shared.iter().cloned().collect();
        // Un brouillon a jusqu'à 128 niveaux : trop pour la pile du fil principal de Windows (docs/05, « Fils et pile »).
        let opened = thread::scope(|scope| scope.spawn(|| Db::open(data.path())).join());
        let (db, mut saved) = opened.unwrap_or_else(|panic| resume_unwind(panic))?;
        failures.extend(saved.failure.take());
        let settings = match fs::read(data.join(SETTINGS)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Settings::default(),
            read => {
                let settings = read
                    .ok()
                    .and_then(|text| serde_json::from_slice(&text).ok())
                    .filter(valid_globals);
                settings.unwrap_or_else(|| {
                    failures.push(Failure::ui("ui.settings_unreadable"));
                    Settings::default()
                })
            }
        };
        Ok(Self {
            data,
            settings,
            db,
            saved,
            failures,
        })
    }

    /// Ce que la fenêtre a gardé : sa place, sa taille.
    pub fn note<T: serde::de::DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.db.note(name).ok().flatten()
    }
}

/// Réponse de la webview à une fermeture, et laquelle.
#[derive(Clone, Copy, Default)]
struct Confided {
    rank: u32,
    is_done: bool,
}

/// Fichiers que nomment ces réglages. L'adresse d'un script n'en est pas un.
fn paths(settings: &Settings) -> Vec<String> {
    let authority = settings.certificate_authority.iter().map(|one| &one.path);
    let certificates = settings.client_certificates.iter();
    let certificates = certificates.flat_map(|one| [&one.certificate_path, &one.key_path]);
    let script = settings.proxy.script.trim();
    let is_address = ["http://", "https://"].iter().any(|scheme| {
        script
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    let script = (!is_address).then(|| script.to_owned());
    let paths = authority.chain(certificates).cloned().chain(script);
    paths.filter(|path| !path.is_empty()).collect()
}

/// Même place, et même façon de s'y connecter : en clair ou non.
fn is_same_proxy(one: &ProxySettings, other: &ProxySettings) -> bool {
    let place = |proxy: &ProxySettings| {
        (
            proxy.protocol.clone(),
            proxy.host.trim().to_lowercase(),
            proxy.port,
        )
    };
    place(one) == place(other)
}

pub struct Shell {
    pub(crate) data: DataDir,
    pub(crate) db: Db,
    pub(crate) host: Box<dyn Host>,
    pub(crate) keys: Keys,
    pub(crate) safe: Mutex<Safe>,
    /// Clé des empreintes de valeurs masquées.
    pub(crate) print_key: Key,
    settings: Mutex<Settings>,
    failures: Vec<Failure>,
    events: Mutex<Option<Events>>,
    /// La webview a confié ses dernières frappes.
    has_confided: (Mutex<Confided>, Condvar),
    /// Fichiers choisis pour un réglage depuis le démarrage, par le dialogue du système ou en réponse à une question.
    picked: Mutex<HashSet<String>>,
    /// Un fil refait ce que SQLite a refusé.
    is_retrying: AtomicBool,
    pub(crate) me: Weak<Self>,
    /// Collections ouvertes, dans l'ordre de l'arbre.
    pub(crate) spaces: Mutex<Vec<Arc<Space>>>,
    /// Requêtes ouvertes hors de toute collection.
    pub(crate) loose: Arc<Space>,
    /// Collections fermées, dont les choix sont gardés.
    pub(crate) closed: Mutex<Vec<CollectionRow>>,
    /// Secrets que des gestes ont laissés derrière eux, dans l'ordre.
    pub(crate) routes: Mutex<Vec<Route>>,
    /// Un import se lance, s'annule ou se finit à la fois. Pris avant tout autre.
    pub(crate) importing: Mutex<()>,
    pub(crate) imports: Mutex<Imports>,
    /// Imports commencés, dont les secrets ou les fichiers ne sont pas tous à leur place.
    pub(crate) landings: Mutex<Vec<Landing>>,
    /// Un document se range à la fois : rangé deux fois, il aurait deux fichiers.
    pub(crate) saving_as: Mutex<()>,
    /// Où est chaque document.
    pub(crate) places: Mutex<HashMap<DocId, Arc<Space>>>,
    /// Valeurs de chaque document que la fermeture ferait perdre : ni au coffre, ni dans un fichier. À part des collections :
    /// les compter n'attend pas celle qu'un disque retient.
    pub(crate) only_here: Mutex<HashMap<DocId, usize>>,
    pub(crate) flights: Flights,
    /// Dernier serveur dont le certificat a été refusé, par document : « Envoyer sans vérifier » ne vaut que pour lui.
    pub(crate) distrusted: Mutex<HashMap<DocId, (String, u16)>>,
    pub(crate) client: Mutex<Option<Arc<Client>>>,
    pub(crate) held: Responses,
    /// Données choisies et dernière série de chaque document.
    pub(crate) series: Mutex<HashMap<DocId, Past>>,
}

impl Shell {
    pub fn new(ground: Ground, host: Box<dyn Host>, keys: Keys) -> Arc<Self> {
        let Ground {
            data,
            settings,
            db,
            saved,
            mut failures,
        } = ground;
        let print_key = print_key(&db, &mut failures);
        let (routes, landings) = (db.note(ROUTES), db.note(LANDINGS));
        if routes.is_err() || landings.is_err() {
            failures.push(Failure::ui("ui.storage_partial"));
        }
        let (spaces, loose, closed) = spaces(saved);
        let mut places = HashMap::new();
        for space in spaces.iter().chain([&loose]) {
            let ids = space.lock().waiting.keys().cloned().collect::<Vec<_>>();
            places.extend(ids.into_iter().map(|id| (id, Arc::clone(space))));
        }
        Arc::new_cyclic(|me| Self {
            held: Responses::open(&data),
            data,
            db,
            host,
            keys,
            safe: Mutex::new(Safe::Opening),
            print_key,
            settings: Mutex::new(settings),
            failures,
            events: Mutex::new(None),
            has_confided: Default::default(),
            picked: Mutex::default(),
            is_retrying: AtomicBool::new(false),
            me: Weak::clone(me),
            spaces: Mutex::new(spaces),
            loose,
            closed: Mutex::new(closed),
            routes: Mutex::new(routes.ok().flatten().unwrap_or_default()),
            importing: Mutex::default(),
            imports: Mutex::default(),
            landings: Mutex::new(landings.ok().flatten().unwrap_or_default()),
            saving_as: Mutex::default(),
            places: Mutex::new(places),
            only_here: Mutex::default(),
            flights: Flights::default(),
            distrusted: Mutex::default(),
            client: Mutex::default(),
            series: Mutex::default(),
        })
    }

    // ---- Application

    /// Rend vite : aucun fichier de collection n'est lu, le coffre n'est pas ouvert.
    pub fn start(&self, events: Events) -> Result<Startup, Failure> {
        *hold(&self.events) = Some(events);
        let mut failures = self.failures.clone();
        let session = self.db.note("session").unwrap_or_else(|_| {
            failures.push(Failure::ui("ui.storage"));
            None
        });
        let session = self.matched(session.unwrap_or_default());
        let spaces = hold(&self.spaces).clone();
        let startup = Startup {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            language: language(),
            settings: hold(&self.settings).clone(),
            session,
            collections: spaces
                .iter()
                .map(|space| space.describe(&space.lock()))
                .collect(),
            failures,
        };
        Ok(startup)
    }

    /// Accorde les onglets et les documents : un arrêt brutal a pu tomber entre les deux écritures.
    fn matched(&self, mut session: Session) -> Session {
        let places = hold(&self.places).clone();
        session.tabs.retain(|tab| places.contains_key(&tab.doc));
        let shown: HashSet<_> = session.tabs.iter().map(|tab| tab.doc.clone()).collect();
        // Un onglet temporaire se remplace d'un clic : pas celui d'un brouillon, dont la session n'a pas encore su l'existence.
        for tab in session.tabs.iter_mut().filter(|tab| tab.temporary) {
            let waiting = places.get(&tab.doc).map(|space| space.lock());
            let row = waiting
                .as_ref()
                .and_then(|inside| inside.waiting.get(&tab.doc));
            tab.temporary = row.is_some_and(|row| row.draft.is_none());
        }
        for (id, space) in places {
            if shown.contains(&id) {
                continue;
            }
            let row = space.lock().waiting.get(&id).cloned();
            match row.filter(|row| row.draft.is_some()) {
                Some(row) => session.tabs.push(tab(&row, &space)),
                None => self.forget(&id),
            }
        }
        for tab in session.tabs.iter().filter(|tab| !shown.contains(&tab.doc)) {
            self.log(&format!("onglet rouvert pour un brouillon : {}", tab.doc.0));
        }
        session
    }

    /// La première image est à l'écran. Les collections et le coffre arrivent alors, par événements : avant, ils
    /// pourraient doubler la réponse de `start`, qui les remplacerait.
    pub fn app_ready(self: &Arc<Self>) -> Result<(), Failure> {
        self.host.painted();
        for space in hold(&self.spaces).clone() {
            let shell = Arc::clone(self);
            thread::spawn(move || shell.load(&space));
        }
        let shell = Arc::clone(self);
        thread::spawn(move || {
            // Une écriture coupée du coffre en laisse une copie, avec ce qui a été oublié depuis.
            files::sweep(&[shell.data.path().to_owned()], false);
            shell.finish_imports();
            // Un échec est déjà annoncé par l'état du coffre.
            let _ = shell.vault(|_| Ok(()));
            shell.settle_or_tell();
        });
        let shell = Arc::clone(self);
        thread::spawn(move || {
            // Prêt pour le premier envoi. Un refus se dira alors.
            let _ = shell.client();
            shell.sweep_leftovers();
            if let Some(shared) = shell.data.check() {
                shell.fail(shared);
            }
        });
        Ok(())
    }

    /// Répond à [`Shell::close`]. Venue trop tard, cette réponse ne ferme rien : l'utilisateur a pu préférer rester. `rank` dit à quelle
    /// fermeture : celle d'une fermeture abandonnée ne vaut pas pour la suivante, que des frappes ont pu précéder.
    pub fn app_quit(&self, rank: u32) -> Result<(), Failure> {
        let mut confided = hold(&self.has_confided.0);
        if confided.rank == rank {
            confided.is_done = true;
        }
        drop(confided);
        self.has_confided.1.notify_all();
        Ok(())
    }

    pub fn session_save(&self, session: Session) -> Result<(), Failure> {
        let saved = self.db.set_note("session", &session);
        saved.map_err(|error| self.not_kept(&error))
    }

    /// Le mot de passe du proxy va au coffre d'abord : s'il est refusé, rien n'est changé.
    pub fn settings_save(
        &self,
        mut settings: Settings,
        proxy_password: Option<String>,
    ) -> Result<Settings, Failure> {
        if !valid_globals(&settings) {
            return Err(Failure::ui("ui.settings.globals_invalid"));
        }
        settings.zoom = settings.zoom.clamp(*ZOOM.start(), *ZOOM.end());
        let before = self.settings();
        self.agree_paths(&before, &settings)?;
        // D'abord : un fichier fautif, ou une phrase de passe fausse, et rien n'est changé.
        self.certificates_save(&mut settings)?;
        settings.proxy.has_password = match proxy_password {
            Some(password) => self.set_proxy_password(password)?,
            // Il a été tapé pour ce proxy-là : un autre ne l'obtient pas sans qu'on le retape.
            None if before.proxy.has_password && !is_same_proxy(&before.proxy, &settings.proxy) => {
                self.set_proxy_password(String::new())?
            }
            None => before.proxy.has_password,
        };
        let refused = || Failure::ui("ui.settings_write");
        let file = self.data.join(SETTINGS);
        // Illisible au démarrage : laissé intact jusqu'ici, puis mis de côté.
        let is_damaged = |text: Vec<u8>| {
            !serde_json::from_slice::<Settings>(&text)
                .is_ok_and(|settings| valid_globals(&settings))
        };
        if fs::read(&file).is_ok_and(is_damaged) {
            fs::rename(&file, self.data.join("reglages.illisible.json")).map_err(|_| refused())?;
        }
        let text = serde_json::to_vec_pretty(&settings).map_err(|_| refused())?;
        files::write_private(&file, &text).map_err(|_| refused())?;
        *hold(&self.settings) = settings.clone();
        self.host.dress(&settings);
        Ok(settings)
    }

    /// Fichier d'un script qui choisira le proxy. Il est à l'utilisateur, pas à une collection : aucun accord n'est à garder.
    pub fn proxy_script_pick(&self) -> Result<Option<String>, Failure> {
        let title = self.say("ui.settings.proxy_script_pick");
        Ok(self.pick_setting(&title))
    }

    /// Fichier que l'utilisateur vient de choisir pour un réglage : [`Shell::agree_paths`] ne le redemandera pas.
    pub(crate) fn pick_setting(&self, title: &str) -> Option<String> {
        let picked = self.host.pick_files(title, false).into_iter().next()?;
        let picked = picked.to_string_lossy().into_owned();
        hold(&self.picked).insert(picked.clone());
        Some(picked)
    }

    /// Un chemin que la fenêtre écrit sans passer par le dialogue du système se confirme, avant d'y toucher : ouvrir un partage réseau
    /// donne déjà la session Windows à qui le tient, et une clé choisie ainsi servirait ailleurs.
    fn agree_paths(&self, before: &Settings, after: &Settings) -> Result<(), Failure> {
        let known = HashSet::<String>::from_iter(paths(before));
        for path in paths(after) {
            if known.contains(&path) || hold(&self.picked).contains(&path) {
                continue;
            }
            if !self.confirm_for("", "ui.settings.path_question", &[("path", &path)]) {
                return Err(Failure::ui("ui.settings.path_refused").with("path", path));
            }
            hold(&self.picked).insert(path);
        }
        Ok(())
    }

    pub(crate) fn settings(&self) -> Settings {
        hold(&self.settings).clone()
    }

    /// Lit le magasin de certificats du système la première fois seulement, puis quand les certificats des réglages changent.
    pub(crate) fn client(&self) -> Result<Arc<Client>, Failure> {
        let mut client = hold(&self.client);
        if let Some(client) = &*client {
            return Ok(Arc::clone(client));
        }
        let new = self.new_client(&self.settings(), &HashMap::new())?;
        Ok(Arc::clone(client.insert(Arc::new(new))))
    }

    // La fenêtre choisit uniquement la plateforme, jamais une adresse arbitraire.
    pub fn support_open(&self, github: bool) -> Result<(), Failure> {
        self.host.browse(if github {
            "https://github.com/sponsors/OmniboxCreator"
        } else {
            "https://ko-fi.com/iamapi"
        });
        Ok(())
    }

    pub fn clipboard_write(&self, text: String, sensitive: bool) -> Result<(), Failure> {
        let sensitive = sensitive || self.holds_secret(&text);
        match self.host.copy(&text, sensitive) {
            true => Ok(()),
            false => Err(Failure::ui("ui.clipboard")),
        }
    }

    /// À montrer : aucune commande ne l'accepte.
    pub fn data_folder(&self) -> Result<String, Failure> {
        Ok(self.data.path().display().to_string())
    }

    /// Un message d'erreur JavaScript peut citer ce qui l'a causée : les secrets connus y sont masqués.
    pub fn error_log(&self, message: String) -> Result<(), Failure> {
        let (secrets, _) = self.known_secrets();
        self.log(&Redactor::new(&secrets).redact(&message));
        Ok(())
    }

    /// Faux : fermer ferait perdre des valeurs, et l'utilisateur préfère rester.
    pub fn may_close(&self) -> bool {
        let lost = hold(&self.only_here).values().sum::<usize>();
        lost == 0 || self.may_lose("ui.quit_memory")
    }

    /// Annonce la fermeture : la webview confie ses dernières frappes, puis appelle `app_quit`. Faux : elle n'a pas fini à
    /// temps, ou garde un secret que le coffre n'a pas pris. Une frappe attend l'enregistrement en cours, donc le disque de sa
    /// collection.
    pub fn close(&self, patience: Duration) -> bool {
        let (has_confided, said) = &self.has_confided;
        let rank = {
            let mut confided = hold(has_confided);
            *confided = Confided {
                rank: confided.rank.wrapping_add(1),
                is_done: false,
            };
            confided.rank
        };
        if hold(&self.events).is_none() {
            // La page n'est pas encore chargée.
            return true;
        }
        self.emit(AppEvent::Closing { rank });
        let waited = said.wait_timeout_while(hold(has_confided), patience, |said| !said.is_done);
        waited.unwrap_or_else(PoisonError::into_inner).0.is_done
    }

    /// Dernier contrôle, avec ce que [`Shell::close`] a rendu. Faux : des modifications ne sont pas gardées, et
    /// l'utilisateur préfère rester.
    pub fn may_quit(&self, has_confided: bool) -> bool {
        let is_kept = self.db.catch_up() && has_confided;
        // Comptées maintenant : une valeur que le coffre a refusée est peut-être arrivée avec les dernières frappes.
        let is_accepted = self.may_close() && (is_kept || self.may_lose("ui.quit_unkept"));
        if is_accepted {
            self.stop_all();
            self.db.scrub();
            self.drop_all();
        }
        is_accepted
    }

    fn may_lose(&self, question: &str) -> bool {
        let [question, yes, no] =
            [question, "ui.quit_anyway", "ui.action.cancel"].map(|key| self.say(key));
        self.host.confirm(&question, &yes, &no)
    }

    pub fn set_note(&self, name: &str, value: &impl serde::Serialize) {
        self.keep([Change::note(name, value)]);
    }

    /// Garde ces lignes, toutes ou aucune. Un refus de SQLite se dit, sans perdre ce qui est en mémoire ni arrêter le geste.
    pub(crate) fn keep(&self, changes: impl IntoIterator<Item = rusqlite::Result<Change>>) {
        if let Err(error) = self.db.keep(changes) {
            self.not_kept(&error);
        }
    }

    // ---- Annonces et journal

    pub(crate) fn emit(&self, event: AppEvent) {
        if let Some(events) = &*hold(&self.events) {
            events(event);
        }
    }

    /// Échec d'une tâche de fond : il se voit, et l'application continue (D-LIN-04).
    pub(crate) fn fail(&self, failure: Failure) {
        self.log(&format!("{} {:?}", failure.code, failure.params));
        self.emit(AppEvent::BackgroundFailure { failure });
    }

    /// Écriture refusée par SQLite : elle se dit, puis se refait d'elle-même. Le journal en garde le code, pas le message.
    pub(crate) fn not_kept(&self, error: &rusqlite::Error) -> Failure {
        let failure = Failure::ui("ui.draft_storage");
        self.log(&format!("sqlite {:?}", error.sqlite_error_code()));
        self.emit(AppEvent::BackgroundFailure {
            failure: failure.clone(),
        });
        if !self.is_retrying.swap(true, Ordering::SeqCst) {
            let me = Weak::clone(&self.me);
            thread::spawn(move || retry(&me));
        }
        failure
    }

    pub fn log(&self, message: &str) {
        journal(self.data.path(), message);
    }

    /// Texte pour un dialogue du système, le seul endroit où Rust parle à l'utilisateur.
    pub(crate) fn say(&self, key: &str) -> String {
        self.say_with(key, &BTreeMap::new())
    }

    pub(crate) fn say_with(&self, key: &str, params: &BTreeMap<&'static str, String>) -> String {
        i18n::text(self.lang(), key, params).unwrap_or_else(|| key.to_owned())
    }

    /// Le texte d'un échec, tel que la webview l'écrirait.
    pub(crate) fn text_of(&self, failure: &Failure) -> String {
        let text = i18n::text(self.lang(), &failure.code, &failure.params);
        text.unwrap_or_else(|| failure.code.clone())
    }

    pub(crate) fn lang(&self) -> Lang {
        lang(hold(&self.settings).language)
    }
}

fn retry(shell: &Weak<Shell>) {
    loop {
        thread::sleep(RETRY);
        let Some(shell) = shell.upgrade() else { return };
        if shell.db.catch_up() {
            shell.is_retrying.store(false, Ordering::SeqCst);
            // Un refus venu à l'instant comptait encore sur ce fil.
            if shell.db.catch_up() || shell.is_retrying.swap(true, Ordering::SeqCst) {
                // Des secrets attendaient peut-être que leur trajet soit noté.
                shell.settle_or_tell();
                return;
            }
        }
    }
}

/// Collections ouvertes, requêtes qui n'en ont pas, et collections fermées. Chacune reprend ses documents.
fn spaces(saved: Saved) -> (Vec<Arc<Space>>, Arc<Space>, Vec<CollectionRow>) {
    let rows = saved.collections.into_iter();
    let (open, closed): (Vec<_>, Vec<_>) = rows.partition(|row| row.rank.is_some());
    let mut documents: HashMap<_, Vec<_>> = HashMap::new();
    for document in saved.documents {
        let root = document.root.clone();
        documents.entry(root).or_default().push(document);
    }
    let mut inside = |root| documents.remove(&root).unwrap_or_default();
    let loose = Space::loose(inside(None));
    let open = open.into_iter().map(|row| {
        let documents = inside(Some(row.root.clone()));
        Space::new(row, documents)
    });
    (open.collect(), loose, closed)
}

/// Clé des empreintes, créée au premier démarrage. Si elle ne peut pas être gardée, les valeurs masquées des brouillons
/// seront à ressaisir au prochain.
fn print_key(db: &Db, failures: &mut Vec<Failure>) -> Key {
    const NAME: &str = "empreintes";
    if let Ok(Some(key)) = db.note(NAME) {
        return key;
    }
    let halves = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
    let key: Key = std::array::from_fn(|i| halves[i / 16].as_bytes()[i % 16]);
    if db.set_note(NAME, &key).is_err() {
        failures.push(Failure::ui("ui.draft_storage"));
    }
    key
}

fn tab(row: &DocumentRow, space: &Space) -> Tab {
    let method = match row.draft.as_ref().map(|draft| &draft.content) {
        Some(Content::Value { value }) => value["http"]["method"].as_str().unwrap_or_default(),
        _ => "",
    };
    Tab {
        doc: row.id.clone(),
        collection: space.id.clone(),
        path: row.path.clone().map(RelPath),
        name: row.name.clone(),
        method: method.to_owned(),
        temporary: false,
    }
}

/// Un fil qui a paniqué ne doit pas bloquer les autres.
pub(crate) fn hold<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Pour ce qui ne doit attendre ni un partage réseau perdu, ni un trousseau : copier un texte, fermer l'application.
pub(crate) fn hold_soon<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    const PATIENCE: Duration = Duration::from_millis(500);
    let deadline = Instant::now() + PATIENCE;
    loop {
        match mutex.try_lock() {
            Ok(held) => return Some(held),
            Err(TryLockError::Poisoned(broken)) => return Some(broken.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() > deadline => return None,
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

pub fn lang(choice: LanguageChoice) -> Lang {
    match choice {
        LanguageChoice::System => Lang::system(),
        LanguageChoice::Fr => Lang::Fr,
        LanguageChoice::En => Lang::En,
    }
}

fn language() -> Language {
    match Lang::system() {
        Lang::Fr => Language::Fr,
        Lang::En => Language::En,
    }
}
