//! Une application complète sur un dossier temporaire, avec ce que l'utilisateur aurait répondu.

use crate::api::*;
use crate::data::DataDir;
use crate::host::Host;
use crate::shell::{Ground, Keys, Shell};
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::vault::{Key, KeyStore, Owner};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Large : aucun essai ne mesure une durée, celle-ci dit seulement qu'un événement ne viendra plus.
const PATIENCE: Duration = Duration::from_secs(30);

/// Bureau factice.
#[derive(Default)]
pub struct Desk {
    pub folders: Mutex<VecDeque<PathBuf>>,
    /// Où enregistrer, et les noms proposés.
    pub saves: Mutex<VecDeque<PathBuf>>,
    pub names: Mutex<Vec<String>>,
    pub previews: Mutex<Vec<ResponseId>>,
    /// Fois où la page des scripts est repassée devant.
    pub raised: Mutex<usize>,
    /// Fichiers que l'utilisateur choisira au prochain dialogue.
    pub files: Mutex<Vec<PathBuf>>,
    /// Adresses ouvertes dans le navigateur du système. Personne n'y répond de soi-même.
    pub opened: Mutex<Vec<String>>,
    pub copied: Mutex<Vec<(String, bool)>>,
    pub questions: Mutex<Vec<String>>,
    pub accepts: Mutex<bool>,
    /// Ce qui change pendant que l'utilisateur lit la prochaine question, ou choisit où enregistrer.
    pub meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub dressed: Mutex<Vec<Settings>>,
    /// Corbeille d'essai, dans le dossier temporaire. `None` : ce disque n'en a pas.
    pub bin: Mutex<Option<PathBuf>>,
}

impl Desk {
    /// Un dialogue est ouvert.
    fn wait(&self) {
        // Rendu avant de jouer : ce changement peut en préparer un autre pour la question suivante.
        let change = self.meanwhile.lock().unwrap().take();
        if let Some(change) = change {
            change();
        }
    }
}

impl Host for Arc<Desk> {
    fn pick_folder(&self, _: &str) -> Option<PathBuf> {
        self.folders.lock().unwrap().pop_front()
    }
    fn pick_file(&self, title: &str) -> Option<PathBuf> {
        self.pick_files(title, false).pop()
    }
    fn save_as(&self, _: &str, name: &str) -> Option<PathBuf> {
        self.names.lock().unwrap().push(name.to_owned());
        self.wait();
        self.saves.lock().unwrap().pop_front()
    }
    fn preview(&self, response: &ResponseId, _: &str, _: bool) -> bool {
        self.previews.lock().unwrap().push(response.clone());
        true
    }
    fn raise_page(&self) {
        *self.raised.lock().unwrap() += 1;
    }
    fn pick_files(&self, _: &str, many: bool) -> Vec<PathBuf> {
        let files = std::mem::take(&mut *self.files.lock().unwrap());
        assert!(many || files.len() <= 1);
        files
    }
    fn browse(&self, address: &str) {
        self.opened.lock().unwrap().push(address.to_owned());
    }
    fn confirm(&self, question: &str, _: &str, _: &str) -> bool {
        self.questions.lock().unwrap().push(question.to_owned());
        self.wait();
        *self.accepts.lock().unwrap()
    }
    fn trash(&self, place: &Path) -> io::Result<()> {
        let bin = self.bin.lock().unwrap().clone();
        let bin = bin.ok_or(ErrorKind::Unsupported)?;
        fs::create_dir_all(&bin)?;
        let name = place.file_name().unwrap().to_owned();
        // Comme la vraie : deux éléments de même nom n'y font qu'un numéro de plus.
        let names = (1..).map(|n| match n {
            1 => bin.join(&name),
            _ => bin.join(format!("{} ({n})", name.display())),
        });
        let free = names.into_iter().find(|name| !name.exists()).unwrap();
        fs::rename(place, free)
    }
    fn copy(&self, text: &str, sensitive: bool) -> bool {
        self.copied
            .lock()
            .unwrap()
            .push((text.to_owned(), sensitive));
        true
    }
    fn dress(&self, settings: &Settings) {
        self.dressed.lock().unwrap().push(settings.clone());
    }
    fn painted(&self) {}
}

/// Trousseau en mémoire, gardé d'un démarrage à l'autre. `None` : ce poste n'en a pas. Vrai : il est en panne.
#[derive(Clone)]
pub struct Ring(
    Option<Arc<Mutex<Vec<Key>>>>,
    Arc<Mutex<()>>,
    Arc<Mutex<bool>>,
);

impl Ring {
    pub fn new() -> Self {
        Self(Some(Arc::default()), Arc::default(), Arc::default())
    }
    /// La même clé dans tous les processus d'un essai.
    pub fn shared() -> Self {
        let key = Key::from_slice(&[7; Key::LEN]).unwrap();
        let keys = Arc::new(Mutex::new(vec![key]));
        Self(Some(keys), Arc::default(), Arc::default())
    }
    pub fn absent() -> Self {
        Self(None, Arc::default(), Arc::default())
    }
    /// Le trousseau du système demande son mot de passe : tant que ce verrou est tenu, il ne répond à personne.
    pub fn question(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.1)
    }
    pub fn fails(&self, is_broken: bool) {
        *self.2.lock().unwrap() = is_broken;
    }
}

impl KeyStore for Ring {
    fn load(&self) -> CoreResult<Vec<Key>> {
        drop(self.1.lock());
        if *self.2.lock().unwrap() {
            return Err(Error::new(Code::SecretsKeyring, []));
        }
        let keys = self
            .0
            .as_ref()
            .ok_or_else(|| Error::new(Code::SecretsNoKey, []))?;
        Ok(keys.lock().unwrap().clone())
    }
    fn store(&self, key: &Key) -> CoreResult<()> {
        let keys = self
            .0
            .as_ref()
            .ok_or_else(|| Error::new(Code::SecretsNoKey, []))?;
        keys.lock().unwrap().push(key.clone());
        Ok(())
    }
}

/// Dossier d'un essai, effacé à la fin s'il est à lui.
pub struct Home(
    pub PathBuf,
    #[expect(dead_code, reason = "son effacement")] Option<TempDir>,
);

impl Home {
    pub fn new() -> Arc<Self> {
        let dir = tempfile::tempdir().unwrap();
        Arc::new(Self(dir.path().to_owned(), Some(dir)))
    }
    pub fn at(path: PathBuf) -> Arc<Self> {
        Arc::new(Self(path, None))
    }
}

/// L'enfant des scripts : `iamapi`, qui commence comme l'application. L'exécutable d'essai, lui, ne passe pas par `main`. `scripts/verifier`
/// et `app/scripts/tests-windows` le construisent.
pub fn child() -> PathBuf {
    let given = std::env::var_os("IAMAPI_TEST_CHILD").map(PathBuf::from);
    let beside = || {
        let own = std::env::current_exe().unwrap();
        let built = own.ancestors().nth(2).unwrap();
        built.join(format!("iamapi{}", std::env::consts::EXE_SUFFIX))
    };
    let program = given.unwrap_or_else(beside);
    let build = "construire d'abord la commande (cargo build -p iamapi-cli) ou nommer l'exécutable dans IAMAPI_TEST_CHILD";
    assert!(program.is_file(), "{} : {build}", program.display());
    program
}

type Heard = Arc<(Mutex<Vec<AppEvent>>, Condvar)>;

pub struct Bench {
    pub dir: Arc<Home>,
    pub desk: Arc<Desk>,
    pub ring: Ring,
    pub shell: Arc<Shell>,
    pub startup: Startup,
    heard: Heard,
}

impl Bench {
    pub fn new() -> Self {
        Self::with(Ring::new())
    }

    pub fn with(ring: Ring) -> Self {
        Self::on(Home::new(), ring)
    }

    pub fn on(dir: Arc<Home>, ring: Ring) -> Self {
        let ground =
            Ground::open(released(&dir.0)).unwrap_or_else(|_| panic!("données inutilisables"));
        let desk = Arc::new(Desk::default());
        *desk.bin.lock().unwrap() = Some(dir.0.join("corbeille"));
        let keys: Keys = {
            let ring = ring.clone();
            Box::new(move || Box::new(ring.clone()))
        };
        let shell = Shell::new(ground, Box::new(Arc::clone(&desk)), keys);
        let heard = Heard::default();
        let events = Arc::clone(&heard);
        let startup = shell.start(Box::new(move |event| {
            events.0.lock().unwrap().push(event);
            events.1.notify_all();
        }));
        shell.app_ready().unwrap();
        Self {
            dir,
            desk,
            ring,
            shell,
            startup: startup.unwrap(),
            heard,
        }
    }

    /// Fermée puis rouverte, sur les mêmes données.
    pub fn restarted(self) -> Self {
        self.restarted_after(|| {})
    }

    /// Même chose, avec ce qui se passe pendant que l'application est fermée.
    pub fn restarted_after(self, meanwhile: impl FnOnce()) -> Self {
        let Self {
            dir, ring, shell, ..
        } = self;
        drop(shell);
        drop(released(&dir.0));
        meanwhile();
        Self::on(dir, ring)
    }

    /// La base, telle qu'un autre processus la verrait.
    pub fn sqlite(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.data().join("iamapi.sqlite")).unwrap()
    }

    /// Tuée à l'instant : ce que la base refusait encore n'y sera jamais, et le démarrage suivant la trouve ainsi.
    pub fn killed(self) -> Self {
        let base = self.sqlite();
        self.restarted_after(|| accept(&base))
    }

    /// Attend que ce soit vrai : pour ce qu'aucun événement n'annonce.
    #[track_caller]
    pub fn until(&self, mut is_done: impl FnMut() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_done() {
            assert!(Instant::now() < deadline, "jamais arrivé");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.0.join(name)
    }

    pub fn data(&self) -> PathBuf {
        data_of(&self.dir.0)
    }

    /// Copie une collection de `fixtures/`, l'ouvre par le dialogue et rend sa description.
    pub fn open_fixture(&self, name: &str) -> Collection {
        let to = self.path(name);
        copy(&fixture(name), &to);
        self.open(&to)
    }

    pub fn open(&self, folder: &Path) -> Collection {
        self.desk
            .folders
            .lock()
            .unwrap()
            .push_back(folder.to_owned());
        self.shell.collection_open().unwrap().unwrap()
    }

    /// Premier événement que `pick` reconnaît, passé ou à venir. Il est retiré : le suivant sera un autre.
    pub fn wait<T>(&self, mut pick: impl FnMut(&AppEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        let mut heard = self.heard.0.lock().unwrap();
        loop {
            let found = heard
                .iter()
                .enumerate()
                .find_map(|(at, event)| Some((at, pick(event)?)));
            if let Some((at, found)) = found {
                heard.remove(at);
                return found;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "événement jamais venu, reçus : {heard:#?}");
            heard = self.heard.1.wait_timeout(heard, left).unwrap().0;
        }
    }

    pub fn wait_collection(&self, is_it: impl Fn(&Collection) -> bool) -> Collection {
        self.wait(|event| match event {
            AppEvent::CollectionChanged { collection } if is_it(collection) => {
                Some(collection.clone())
            }
            _ => None,
        })
    }

    pub fn wait_doc(&self, id: &DocId) -> Doc {
        self.wait(|event| match event {
            AppEvent::DocChanged { doc } if doc.id == *id => Some(doc.clone()),
            _ => None,
        })
    }

    pub fn forget_events(&self) {
        self.heard.0.lock().unwrap().clear();
    }

    pub fn events(&self) -> Vec<AppEvent> {
        self.heard.0.lock().unwrap().clone()
    }

    // ---- Gestes de la webview

    pub fn doc(&self, collection: &Collection, path: &str) -> Doc {
        self.shell
            .doc_open(collection.id.clone(), RelPath(path.to_owned()))
            .unwrap()
    }

    /// Tape : change le contenu reçu, et le confie à la révision suivante.
    pub fn edit(&self, doc: &Doc, change: impl FnOnce(&mut Value)) -> (u32, Draft) {
        let Content::Value { mut value } = doc.content.clone() else {
            panic!("{:?}", doc.content);
        };
        change(&mut value);
        self.confide(doc, Content::Value { value })
    }

    pub fn confide(&self, doc: &Doc, content: Content) -> (u32, Draft) {
        let revision = doc.revision + 1;
        let draft = self
            .shell
            .doc_draft(doc.id.clone(), revision, doc.base.clone(), content);
        (revision, draft.unwrap())
    }

    /// Une valeur au coffre, déclarée dans la collection.
    pub fn save_secret(&self, doc: &Doc, name: &str, value: &str) -> Result<(), Failure> {
        let to = VariableTarget(Some(RelPath(String::new())));
        let (name, value) = (name.to_owned(), value.to_owned());
        self.shell
            .variable_save(doc.id.clone(), to, name, value, true, None)
    }

    pub fn save(&self, doc: &Doc, revision: u32) -> Result<Doc, Failure> {
        self.shell.doc_save(doc.id.clone(), revision, false)
    }

    /// Une valeur au coffre, pour ce document lui-même.
    pub fn save_own_secret(&self, doc: &Doc, name: &str, value: &str) {
        let (name, value) = (name.to_owned(), value.to_owned());
        let to = VariableTarget(None);
        let saved = self
            .shell
            .variable_save(doc.id.clone(), to, name, value, true, None);
        saved.unwrap();
    }

    /// À qui sont ses secrets. Au démarrage, ou à l'ouverture du coffre, un autre fil le demande encore.
    pub fn owner(&self, collection: &Collection) -> Owner {
        let space = self.shell.space(&collection.id).unwrap();
        self.until(|| space.lock().owner.is_some());
        let owner = space.lock().owner.clone();
        owner.unwrap()
    }

    /// Valeur au coffre, par sa portée.
    pub fn secret(&self, collection: &Collection, scope: &str, name: &str) -> Option<String> {
        let owner = self.owner(collection);
        let found = self.shell.vault(|vault| vault.get(&owner, scope, name));
        found.unwrap().map(|secret| secret.expose().to_owned())
    }

    /// Chemins de l'arbre, dans son ordre.
    pub fn tree(&self, collection: &Collection) -> Vec<String> {
        let tree = self.shell.collection_tree(collection.id.clone()).unwrap();
        tree.into_iter().map(|node| node.path.0).collect()
    }

    /// Aucun secret n'a plus de chemin à faire.
    pub fn is_settled(&self) -> bool {
        self.shell.routes.lock().unwrap().is_empty()
    }

    /// Portée et nom de chaque secret de cette collection.
    pub fn kept(&self, collection: &Collection) -> Vec<(String, String)> {
        let owner = self.owner(collection);
        self.shell.vault(|vault| vault.names(&owner)).unwrap()
    }

    /// Fichiers qui contiennent ce texte, sous le dossier temporaire.
    pub fn holding(&self, text: &str) -> Vec<PathBuf> {
        let mut found = files(&self.dir.0);
        found.retain(|file| {
            let content = fs::read(file).unwrap_or_default();
            content
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        });
        found
    }
}

pub const TABLES: [&str; 3] = ["note", "collection", "document"];

fn each_write(tables: &[&str], sql: impl Fn(&str, &str) -> String) -> String {
    let writes = tables
        .iter()
        .flat_map(|table| ["INSERT", "UPDATE", "DELETE"].map(|event| sql(table, event)));
    writes.collect()
}

/// Un autre programme tient la base, ou le disque est plein : ce qui s'écrit dans ces tables est refusé, puis passe de nouveau.
pub fn refuse(base: &rusqlite::Connection, tables: &[&str]) {
    let refuse = each_write(tables, |table, event| {
        format!(
            "CREATE TRIGGER refus_{table}_{event} BEFORE {event} ON {table} \
             BEGIN SELECT RAISE(ABORT, 'plein'); END;"
        )
    });
    base.execute_batch(&refuse).unwrap();
}

pub fn accept(base: &rusqlite::Connection) {
    let accept = each_write(&TABLES, |table, event| {
        format!("DROP TRIGGER IF EXISTS refus_{table}_{event};")
    });
    base.execute_batch(&accept).unwrap();
}

/// Le dossier de données, une fois que plus personne ne le tient : les fils de la session précédente finissent d'abord.
fn released(dir: &Path) -> DataDir {
    let deadline = Instant::now() + PATIENCE;
    loop {
        match DataDir::open(&data_of(dir)) {
            Ok(data) => return data,
            Err(refused) => assert!(Instant::now() < deadline, "{refused:?}"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn data_of(dir: &Path) -> PathBuf {
    dir.join("données")
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/collections")
        .join(name)
}

/// Sous Windows, une surveillance retient les dossiers qui contiennent le sien, et ne les lâche qu'un instant après sa fin.
pub fn rename(from: &Path, to: &Path) {
    let deadline = Instant::now() + PATIENCE;
    while let Err(refused) = fs::rename(from, to) {
        assert!(Instant::now() < deadline, "{refused}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Un second chemin vers ce dossier : un lien, ou sous Windows une jonction, que tout compte peut créer.
pub fn alias(folder: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder, link).unwrap();
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        let made = command.args(["/C", "mklink", "/J"]).arg(link).arg(folder);
        let made = made.output().unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

/// De même : un dossier surveillé à l'instant peut refuser de partir.
pub fn remove(dir: &Path) {
    let deadline = Instant::now() + PATIENCE;
    while let Err(refused) = fs::remove_dir_all(dir) {
        assert!(Instant::now() < deadline, "{refused}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn copy(from: &Path, to: &Path) {
    for file in files(from) {
        let target = to.join(file.strip_prefix(from).unwrap());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(&file, &target).unwrap();
    }
}

pub fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(path) = pending.pop() {
        match fs::read_dir(&path) {
            Ok(entries) => pending.extend(entries.map(|entry| entry.unwrap().path())),
            Err(_) => found.push(path),
        }
    }
    found.sort();
    found
}

#[test]
fn support_opens_only_the_selected_public_page() {
    let bench = Bench::new();
    assert!(bench.desk.opened.lock().unwrap().is_empty());
    bench.shell.support_open(false).unwrap();
    bench.shell.support_open(true).unwrap();
    assert_eq!(
        *bench.desk.opened.lock().unwrap(),
        [
            "https://ko-fi.com/iamapi",
            "https://github.com/sponsors/OmniboxCreator"
        ]
    );
}
