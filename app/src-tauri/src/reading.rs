//! Ce dont une requête dépend, tel que l'application le connaît (docs/05, « run ») : documents ouverts, brouillons compris,
//! puis fichiers, puis coffre.
//!
//! - **Rien n'est lu deux fois pendant une frappe.** Les parents qu'aucun onglet ne montre sont gardés ([`Inside::parents`])
//!   jusqu'à ce que la surveillance, un geste ou un enregistrement les change. Un envoi, lui, les relit : sur un partage réseau,
//!   personne n'annonce ce que fait un autre poste. S'il dépend de l'un d'eux qui a changé, il ne part pas : l'écran montrait
//!   autre chose.
//! - **L'aperçu n'attend personne.** Coffre fermé, copie sans réponse : ses secrets comptent comme sans valeur. Un geste demande
//!   d'abord ce qui manque au coffre, hors de tout verrou, puis relit.

use crate::api::{
    self, AppEvent, DocId, DocKind, Failure, ProxyAuth, ProxyMode, ProxyProtocol, RelPath,
};
use crate::collections::{Inside, MANIFEST, Space, active, missing, still};
use crate::document::Document;
use crate::documents::{find, meet};

use crate::db::{Choices, Server};
use crate::fields::on_field;
use crate::identity::uuid_of;
use crate::routes::known_names;
use crate::secrets;
use crate::shell::Shell;
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::request::{AllowedProfile, Defaults, LoginMethod, ManualProxy, Proxy};
use iamapi_core::request::{ProxyKind, ProxyMethod, Resolved, Signing};
use iamapi_core::run::{self, Context, Prepared, Session, Source, Target};
use iamapi_core::store::RelPath as StorePath;
use iamapi_core::vault::{Owner, Secret};
use iamapi_core::yaml;
use serde_json::{Value, json};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// Un parent, ou pourquoi il ne se lit pas. `None` : ce fichier n'existe pas.
pub type Parent = CoreResult<Option<Arc<Value>>>;

/// Ce que la webview montrait en appelant. `None` : la commande ne le cite pas.
#[derive(Clone, Default)]
pub struct Cited {
    pub revision: Option<u32>,
    pub environment: Option<Option<RelPath>>,
    pub answers: Vec<(String, String)>,
    /// Aucun document ouvert n'est en cause, mais une requête qu'un script appelle.
    pub called: Option<Called>,
}

/// Requête qu'un script appelle (`bru.runRequest`), avec ou sans onglet.
#[derive(Clone)]
pub struct Called {
    pub path: StorePath,
    /// Celui de l'envoi en cours, même si l'écran en montre un autre depuis.
    pub environment: Option<api::Environment>,
    /// Ce que les scripts ont écrit jusqu'ici.
    pub session: Session,
}

impl Cited {
    /// L'environnement n'est pas cité.
    pub fn at(revision: u32) -> Self {
        Self {
            revision: Some(revision),
            environment: None,
            answers: Vec::new(),
            called: None,
        }
    }
}

/// Ce qu'une commande veut savoir d'un document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Tout ce qui partirait.
    Whole,
    /// Conserver les portées pour un envoi explicitement autorisé.
    Scripted,
    /// Son authentification seule : ni son adresse, ni son corps n'empêchent de demander un jeton.
    Auth,
    /// Ce dont il hérite : illisible lui-même, il n'empêche pas de le montrer.
    Parents,
}

/// Le cœur ne signe avec un profil du poste que pour les serveurs acceptés.
fn sign_as_agreed(request: &mut Resolved, agreed: &[(String, String)]) {
    if let Some(Signing::AwsV4 { allowed, .. }) = &mut request.signing {
        let agreed = agreed.iter().cloned();
        *allowed = agreed
            .map(|(name, host)| AllowedProfile { name, host })
            .collect();
    }
}

/// Le document en cause et les choix de ce poste, figés.
pub struct Subject {
    pub kind: DocKind,
    pub path: Option<StorePath>,
    pub value: Arc<Value>,
    pub environment: Option<api::Environment>,
    unchecked: Vec<Server>,
    allowed_files: Vec<PathBuf>,
    allowed_certificates: Vec<PathBuf>,
    pub allowed_proxies: Vec<String>,
    /// Origines acceptées pour la session ouverte sur ce poste.
    allowed_sessions: Vec<String>,
    /// Profils AWS du poste, et le serveur pour lequel chacun peut signer.
    allowed_profiles: Vec<(String, String)>,
}

/// Le document, et la requête qu'il donne. Dossier ou collection : celle qui serait posée là, et qui hérite de tout.
pub struct Outgoing {
    pub subject: Subject,
    pub context: Context,
    pub prepared: Prepared,
    pub defaults: Defaults,
    /// Le proxy est écrit par la collection, donc peut-être par quelqu'un d'autre.
    pub is_collection_proxy: bool,
}

fn prepare(context: &Context, subject: &Subject, defaults: &Defaults) -> Result<Prepared, Failure> {
    let mut prepared = context
        .prepare(defaults)
        .map_err(|error| on_field(Failure::from(error), subject.kind, &subject.value))?;
    sign_as_agreed(&mut prepared.resolved, &subject.allowed_profiles);
    Ok(prepared)
}

impl Subject {
    /// Serveur de cette adresse, si son certificat n'est pas contrôlé pour ce document, sur ce poste.
    pub fn unchecked(&self, address: &str) -> Option<Server> {
        server_of(address).filter(|server| self.unchecked.contains(server))
    }

    /// Les accords que garde sa collection, en plus des siens.
    fn accept(&mut self, choices: &Choices) {
        self.allowed_files
            .extend(choices.allowed_files.iter().cloned());
        self.allowed_certificates
            .extend(choices.allowed_certificates.iter().cloned());
        self.allowed_proxies.clone_from(&choices.allowed_proxies);
        self.allowed_sessions
            .extend(choices.allowed_sessions.iter().cloned());
        self.allowed_profiles
            .extend(choices.allowed_profiles.iter().cloned());
    }

    pub fn unchecked_servers(&self) -> &[Server] {
        &self.unchecked
    }
}

/// `None` : adresse incomplète, ou dont l'hôte attend une variable.
pub fn server_of(address: &str) -> Option<Server> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str().filter(|host| !host.contains("{{"))?;
    Some((host.to_owned(), url.port_or_known_default()?))
}

impl Outgoing {
    pub fn prepare_again(&mut self) -> Result<(), Failure> {
        self.prepared = prepare(&self.context, &self.subject, &self.defaults)?;
        Ok(())
    }

    /// Une adresse vide, que l'envoi refuse aussi, ne concerne ni un jeton, ni un accord.
    pub fn refuse_missing(&self) -> Result<(), Failure> {
        match self.prepared.check() {
            Err(error) if error.code == Code::RequestMissingVariables => Err(error.into()),
            _ => Ok(()),
        }
    }
}

/// Portée et nom d'un secret du coffre.
pub type Place = (String, String);

/// Une lecture du document et de ses parents.
pub struct Reading<'a> {
    shell: &'a Shell,
    space: &'a Space,
    doc: &'a DocId,
    /// Portée et nom. Lus en une fois, au premier secret : le coffre est un seul fichier.
    secrets: OnceCell<HashMap<(String, String), Secret>>,
    /// Par portée, ce que le document ouvert en dit de plus.
    unsaved: RefCell<HashMap<String, Rc<Unsaved>>>,
    /// Pourquoi les secrets n'ont pas pu être lus.
    refusal: RefCell<Option<Failure>>,
}

/// Ce que le brouillon d'un document change à ses secrets, et que le coffre ne saura qu'une fois celui-ci enregistré.
#[derive(Default)]
struct Unsaved {
    /// Valeurs qu'il porte lui-même.
    typed: HashMap<String, Secret>,
    /// Variables renommées : ancien nom, puis nouveau.
    renamed: Vec<(String, String)>,
}

impl Source for Reading<'_> {
    fn document(&self, path: &StorePath) -> CoreResult<Option<Value>> {
        let found = self.shell.parent(self.space, path)?;
        Ok(found.map(Arc::unwrap_or_clone))
    }

    fn secret(&self, scope: &str, name: &str) -> CoreResult<Option<Secret>> {
        let scope = self.scope(scope);
        let unsaved = self.unsaved(&scope);
        // Avant le coffre : fermé, il n'a rien à dire de celles-là.
        if let Some(typed) = unsaved.typed.get(name) {
            return Ok(Some(typed.clone()));
        }
        let kept = self.secrets();
        let place = unsaved.place(&scope, name, |place| kept.contains_key(place));
        Ok(place.and_then(|place| kept.get(&place)).cloned())
    }
}

impl Unsaved {
    /// Où le coffre garde cette variable, parmi les places qu'il a.
    fn place(&self, scope: &str, name: &str, is_kept: impl Fn(&Place) -> bool) -> Option<Place> {
        let mut places =
            known_names(&self.renamed, name).map(|name| (scope.to_owned(), name.to_owned()));
        places.find(is_kept)
    }
}

impl<'a> Reading<'a> {
    pub fn new(shell: &'a Shell, space: &'a Space, doc: &'a DocId) -> Self {
        Self {
            shell,
            space,
            doc,
            secrets: OnceCell::new(),
            unsaved: RefCell::default(),
            refusal: RefCell::default(),
        }
    }

    /// Portée au coffre, `run` ne connaissant pas le document ouvert.
    pub fn scope(&self, scope: &str) -> String {
        match scope {
            run::DRAFT => format!("draft/{}", self.doc.0),
            scope => scope.to_owned(),
        }
    }

    /// Place du coffre de ce secret, même si l'utilisateur vient d'en taper une autre valeur dans un document ouvert. `None` : il n'en a
    /// pas encore.
    pub fn place(
        &self,
        scope: &str,
        name: &str,
        is_kept: impl Fn(&Place) -> bool,
    ) -> Option<Place> {
        let scope = self.scope(scope);
        self.unsaved(&scope).place(&scope, name, is_kept)
    }

    /// Même chose pour y écrire : sans valeur encore, elle aura la sienne sous son nom.
    pub fn aim(&self, (scope, name): Place, is_kept: impl Fn(&Place) -> bool) -> Place {
        let known = self.place(&scope, &name, is_kept);
        known.unwrap_or_else(|| (self.scope(&scope), name))
    }

    /// Aucun document ouvert n'a cette portée : rien.
    fn unsaved(&self, scope: &str) -> Rc<Unsaved> {
        if let Some(known) = self.unsaved.borrow().get(scope) {
            return Rc::clone(known);
        }
        let found = {
            let inside = self.space.lock();
            let mut docs = inside.docs.values();
            let own =
                docs.find(|doc| secrets::scope(doc.kind, doc.path.as_ref(), &doc.id) == scope);
            own.map(|doc| Unsaved {
                typed: doc.typed_secrets(),
                renamed: doc.renames(),
            })
        };
        let found = Rc::new(found.unwrap_or_default());
        let mut unsaved = self.unsaved.borrow_mut();
        Rc::clone(unsaved.entry(scope.to_owned()).or_insert(found))
    }

    fn secrets(&self) -> &HashMap<(String, String), Secret> {
        self.secrets.get_or_init(|| {
            let read = self.read_secrets();
            read.unwrap_or_else(|failure| {
                *self.refusal.borrow_mut() = Some(failure);
                HashMap::new()
            })
        })
    }

    fn read_secrets(&self) -> Result<HashMap<(String, String), Secret>, Failure> {
        let Some(owner) = self.shell.reader(self.space)? else {
            return Ok(HashMap::new());
        };
        let kept = self.shell.vault(|vault| vault.all(&owner))?;
        let kept = kept.into_iter();
        Ok(kept
            .map(|(scope, name, value)| ((scope, name), value))
            .collect())
    }

    /// Un dossier ou une collection n'envoient rien : c'est une requête posée là qui dit ce qu'ils transmettent.
    pub fn context(&self, subject: &Subject, part: Part) -> CoreResult<Context> {
        const GUEST: &str = "requete.yml";
        let guest = json!({ "info": { "type": "http" }, "http": { "auth": "inherit" } });
        let active = subject.environment.as_ref();
        let active = active
            .map(|environment| StorePath::new(&environment.path.0))
            .transpose()?;
        let own = subject.path.clone();
        let (path, environment) = match subject.kind {
            DocKind::Request => (own, active),
            DocKind::Folder | DocKind::Collection => {
                (Some(own.unwrap_or_default().join(GUEST)?), active)
            }
            DocKind::Environment => (None, own),
        };
        let request = match subject.kind {
            DocKind::Request => &*subject.value,
            _ => &guest,
        };
        let target = Target {
            path: path.as_ref(),
            request,
            environment: environment.as_ref(),
        };
        let mut context = if part == Part::Scripted {
            Context::load_local_scripts(self, &target)?
        } else {
            Context::load(self, &target)?
        };
        let globals = self.shell.settings().global_variables;
        if !globals.is_empty()
            && let Some(map) = run::parse_globals(&globals)
        {
            context.add_globals(&map);
        }
        Ok(context)
    }

    pub fn into_refusal(self) -> Option<Failure> {
        self.refusal.into_inner()
    }
}

impl Shell {
    /// Accès aux secrets de cette collection, sans attendre l'utilisateur. `None` : sans identité, elle n'en a aucun.
    /// [`Shell::owner`] lui en donnerait une, donc un fichier dans son dépôt.
    pub(crate) fn reader(&self, space: &Space) -> Result<Option<Owner>, Failure> {
        let is_known = {
            let inside = space.lock();
            let store = inside.store.as_deref();
            inside.owner.is_some() || store.is_none_or(|store| uuid_of(store).is_some())
        };
        if !is_known {
            return Ok(None);
        }
        if self.if_open(|_| ()).is_none() {
            return Err(Failure::ui(Code::SecretsPassphraseRequired.as_str()));
        }
        self.owner_to_read(space).map(Some)
    }

    /// Portée et nom de chaque secret de cette collection. `None` : le coffre ne peut pas le dire maintenant.
    pub(crate) fn names_in(&self, space: &Space) -> Option<Vec<(String, String)>> {
        match self.reader(space).ok()? {
            Some(owner) => self.if_open(|vault| vault.names(&owner).ok())?,
            None => Some(Vec::new()),
        }
    }

    /// Version courante d'un fichier de la collection : celle de son document ouvert, sinon celle du disque. Le nom d'un
    /// environnement se compare à la casse près : ses secrets sont rangés sous le vrai.
    pub(crate) fn parent(&self, space: &Space, file: &StorePath) -> Parent {
        if space.root.is_none() {
            return Ok(None);
        }
        let mut inside = space.lock();
        // Ni la collection, ni un dossier : `run` ne lit plus alors que des environnements.
        let item = match file.as_str() {
            MANIFEST => "",
            path if is_environment(&inside, path) => path,
            path => path.strip_suffix("/folder.yml").unwrap_or(path),
        };
        let open = self.opened_at(&mut inside, item);
        let open = open.and_then(|id| inside.docs.get(&id));
        if let Some(doc) = open {
            if let Some(value) = doc.value() {
                return Ok(Some(value));
            }
            if let Ok(text) = doc.text() {
                yaml::parse(&text)?;
                return Err(Error::new(Code::ModelRoot, []));
            }
        } else if item == file.as_str() && !is_environment(&inside, item) {
            return Ok(None);
        }
        if let Some(known) = inside.parents.get(file.as_str()) {
            return known.clone();
        }
        let store = inside.store.clone();
        let store = store.ok_or_else(|| Error::new(Code::StoreUnreachable, []))?;
        let read = read_parent(&store, file);
        inside
            .parents
            .insert(file.as_str().to_owned(), read.clone());
        read
    }

    /// Document de ce fichier de l'arbre, sans le ranger : ni onglet, ni brouillon, ni ligne au journal.
    pub(crate) fn unlisted(
        &self,
        inside: &Inside,
        id: &DocId,
        path: &str,
    ) -> Result<Document, Failure> {
        let store = inside.store()?;
        // Seulement ce que `store` range dans l'arbre : ni fichier caché, ni voisin qui n'est pas de la collection.
        let (kind, name) = find(inside, path).ok_or_else(|| missing(path))?;
        let mut doc = Document::new(id.clone(), kind, Some(StorePath::new(path)?), name);
        let unchecked = inside.choices.unchecked.iter();
        let unchecked = unchecked.filter(|(own, _)| own == path);
        doc.unchecked = unchecked.map(|(_, server)| server.clone()).collect();
        doc.resume(1, None, &self.print_key);
        meet(store, &mut doc)?;
        Ok(doc)
    }

    fn subject(
        &self,
        space: &Space,
        id: &DocId,
        cited: &Cited,
        part: Part,
    ) -> Result<Subject, Failure> {
        let mut inside = self.ready(space)?;
        let mut unlisted;
        let doc = match &cited.called {
            None => self.opened(&mut inside, id)?,
            // Un onglet la montre peut-être, brouillon compris : c'est elle qui joue.
            Some(called) => match self.opened_at(&mut inside, called.path.as_str()) {
                Some(open) => self.opened(&mut inside, &open)?,
                None => {
                    unlisted = self.unlisted(&inside, id, called.path.as_str())?;
                    &mut unlisted
                }
            },
        };
        if cited.revision.is_some_and(|cited| cited != doc.revision()) {
            return Err(Failure::ui("ui.doc_stale"));
        }
        let value = match (part, doc.kind) {
            (Part::Whole | Part::Scripted, _) => doc.read()?,
            (Part::Auth, DocKind::Request) => auth_of(&*doc.read()?).into(),
            (Part::Auth | Part::Parents, _) => doc.value().unwrap_or_default(),
        };
        let mut subject = Subject {
            kind: doc.kind,
            path: doc.path.clone(),
            value,
            environment: None,
            unchecked: doc.unchecked.clone(),
            allowed_files: doc.allowed_files.clone(),
            allowed_certificates: doc.allowed_certificates.clone(),
            allowed_proxies: Vec::new(),
            allowed_sessions: doc.allowed_sessions.clone(),
            allowed_profiles: doc.allowed_profiles.clone(),
        };
        subject.environment = match &cited.called {
            Some(called) => called.environment.clone(),
            None => active(&inside).cloned(),
        };
        let shown = subject.environment.as_ref().map(|found| &found.path);
        if let Some(cited) = &cited.environment
            && cited.as_ref() != shown
        {
            return Err(Failure::ui("ui.environment_changed"));
        }
        subject.accept(&inside.choices);
        Ok(subject)
    }

    /// Le document et ses variables, sans attendre personne. Rend aussi pourquoi ses secrets n'ont pas pu être lus. À appeler en
    /// tenant [`still`] : les parents se cherchent par leur chemin.
    pub(crate) fn case(
        &self,
        space: &Space,
        id: &DocId,
        cited: &Cited,
        part: Part,
    ) -> Result<(Subject, Context, Option<Failure>), Failure> {
        let subject = self.subject(space, id, cited, part)?;
        let reading = Reading::new(self, space, id);
        let mut context = reading.context(&subject, part)?;
        match &cited.called {
            Some(called) => context.resume(&called.session),
            None => space.resume(&mut context, subject.environment.as_ref()),
        }
        Ok((subject, context, reading.into_refusal()))
    }

    /// La requête telle qu'elle partirait, secrets sans valeur compris.
    pub(crate) fn outgoing(
        &self,
        space: &Space,
        id: &DocId,
        cited: &Cited,
        part: Part,
    ) -> Result<Outgoing, Failure> {
        let proxy = self.own_proxy(false)?;
        self.resolved(space, id, (cited, part), &proxy)
            .map(|(outgoing, _)| outgoing)
    }

    /// Même chose, pour un geste : toute valeur que le coffre peut donner y est, quitte à attendre l'utilisateur. Sinon, l'erreur
    /// du coffre, ou `secrets.copy`. S'il cite ce que l'écran montrait et qu'un parent a changé depuis : `ui.doc_stale`.
    pub(crate) fn outgoing_now(
        &self,
        space: &Space,
        id: &DocId,
        cited: &Cited,
        part: Part,
    ) -> Result<Outgoing, Failure> {
        let proxy = self.own_proxy(true)?;
        let read = || self.resolved(space, id, (cited, part), &proxy);
        let changed = self.changed_parents(space);
        if !changed.is_empty() {
            let seen = read();
            // Oubliés, seuls ceux dont cette requête dépend viennent d'être relus.
            let is_ours = |file: &String| space.lock().parents.contains_key(file);
            let is_stale = cited.revision.is_some() && changed.iter().any(is_ours);
            if let Some(collection) = space.id.clone() {
                self.emit(AppEvent::VariablesChanged { collection });
            }
            seen?;
            if is_stale {
                return Err(Failure::ui("ui.doc_stale"));
            }
        }
        let is_short = |(outgoing, refusal): &(Outgoing, Option<Failure>)| {
            let mut missing = outgoing.prepared.resolved.missing.iter();
            refusal.is_some()
                && ((part == Part::Scripted
                    && outgoing
                        .prepared
                        .ignored
                        .iter()
                        .any(|entry| *entry != run::Ignored::ExternalSecrets))
                    || missing.any(|missing| missing.secret))
        };
        self.insist(space, read, is_short)
    }

    /// Relit une fois, le coffre ouvert, si `is_short` dit qu'il manque un secret que lui seul peut donner.
    pub(crate) fn insist<T>(
        &self,
        space: &Space,
        read: impl Fn() -> Result<(T, Option<Failure>), Failure>,
        is_short: impl Fn(&(T, Option<Failure>)) -> bool,
    ) -> Result<T, Failure> {
        let first = read()?;
        if !is_short(&first) {
            return Ok(first.0);
        }
        // Hors de tout verrou : le trousseau peut attendre l'utilisateur.
        self.owner_to_read(space)?;
        let again = read()?;
        let is_short = is_short(&again);
        match again {
            (_, Some(refusal)) if is_short => {
                self.ask_again(space, &refusal);
                Err(refusal)
            }
            (read, _) => Ok(read),
        }
    }

    fn resolved(
        &self,
        space: &Space,
        id: &DocId,
        (cited, part): (&Cited, Part),
        proxy: &Proxy,
    ) -> Result<(Outgoing, Option<Failure>), Failure> {
        let _unmoved = still(&space.moving);
        let (subject, mut context, refusal) = self.case(space, id, cited, part)?;
        let settings = self.settings();
        let defaults = Defaults {
            root: space.root.clone().unwrap_or_default(),
            allowed_files: subject.allowed_files.clone(),
            allowed_certificates: subject.allowed_certificates.clone(),
            allowed_sessions: subject.allowed_sessions.clone(),
            timeout: (settings.timeout_ms > 0)
                .then(|| Duration::from_millis(settings.timeout_ms.into())),
            follow_redirects: settings.follow_redirects,
            max_redirects: settings.max_redirects,
            verify_tls: settings.verify_tls,
            proxy: proxy.clone(),
        };
        let mut prepared = prepare(&context, &subject, &defaults)?;
        if !cited.answers.is_empty() {
            // La webview ne peut remplacer ni une variable ordinaire ni un secret.
            if !prepared
                .prompts()
                .eq(cited.answers.iter().map(|(name, _)| name.as_str()))
            {
                return Err(Failure::ui("ui.doc_stale"));
            }
            for (name, value) in &cited.answers {
                context.define(name, value);
            }
            prepared = prepare(&context, &subject, &defaults)?;
        }
        let manifest = self.parent(space, &StorePath::new(MANIFEST)?)?;
        let written = manifest.as_deref().map(|file| &file["config"]["proxy"]);
        let outgoing = Outgoing {
            is_collection_proxy: matches!(prepared.resolved.proxy, Proxy::Manual(_))
                && written.is_some_and(|proxy| proxy["inherit"] == false),
            subject,
            context,
            prepared,
            defaults,
        };
        Ok((outgoing, refusal))
    }

    /// Celui des réglages. Son mot de passe est au coffre : `may_wait`, quitte à attendre l'utilisateur ; sinon, l'aperçu nomme
    /// quand même ce proxy.
    fn own_proxy(&self, may_wait: bool) -> Result<Proxy, Failure> {
        let settings = self.settings().proxy;
        match settings.mode {
            ProxyMode::System => return Ok(Proxy::System),
            ProxyMode::Off => return Ok(Proxy::Off),
            ProxyMode::Script => return Ok(Proxy::Script(settings.script.trim().to_owned())),
            ProxyMode::Manual => {}
        }
        let mut password = None;
        if settings.has_password && (may_wait || self.if_open(|_| ()).is_some()) {
            password = match self.proxy_password() {
                Err(failure) if may_wait => return Err(failure),
                found => found.unwrap_or_default(),
            };
        }
        Ok(manual(&settings, password))
    }

    /// Oublie les parents gardés qui ne sont plus les mêmes sur le disque, et rend leurs fichiers. Ne tient pas la collection en
    /// lisant.
    pub(crate) fn changed_parents(&self, space: &Space) -> Vec<String> {
        let (known, store) = {
            let inside = space.lock();
            (inside.parents.clone(), inside.store.clone())
        };
        let Some(store) = store else {
            return Vec::new();
        };
        let is_new = |(file, known): &(String, Parent)| {
            let now = StorePath::new(file).and_then(|file| read_parent(&store, &file));
            match (known, &now) {
                (Ok(known), Ok(now)) => known != now,
                (Err(known), Err(now)) => Failure::from(known) != Failure::from(now),
                _ => true,
            }
        };
        let changed = known.into_iter().filter(is_new).map(|(file, _)| file);
        let changed: Vec<_> = changed.collect();
        let mut inside = space.lock();
        // Retirés plutôt que remplacés : un enregistrement a pu passer entre cette lecture et maintenant.
        for file in &changed {
            inside.parents.remove(file);
        }
        changed
    }
}

fn manual(settings: &api::ProxySettings, password: Option<Secret>) -> Proxy {
    let (kind, port) = match settings.protocol {
        ProxyProtocol::Http => (ProxyKind::Http, 80),
        ProxyProtocol::Https => (ProxyKind::Https, 443),
        ProxyProtocol::Socks4 => (ProxyKind::Socks4, 1080),
        ProxyProtocol::Socks5 => (ProxyKind::Socks5, 1080),
    };
    let password = password.unwrap_or_else(|| Secret::new(""));
    let is_named = !settings.username.is_empty() || !password.expose().is_empty();
    Proxy::Manual(ManualProxy {
        kind,
        host: settings.host.trim().to_owned(),
        port: settings.port.unwrap_or(port),
        credentials: is_named.then(|| (settings.username.clone(), password)),
        method: match settings.method {
            ProxyAuth::Basic => ProxyMethod::Basic,
            ProxyAuth::Digest => ProxyMethod::Login(LoginMethod::Digest),
            ProxyAuth::Ntlm => ProxyMethod::Login(LoginMethod::Ntlm),
            ProxyAuth::Negotiate => ProxyMethod::Login(LoginMethod::Negotiate),
        },
        is_host_secret: false,
        bypass: settings.bypass.clone(),
    })
}

/// Sans `opencollection.yml`, le dossier est peut-être le point de montage d'un disque débranché : la requête partirait sans
/// rien de ce dont elle hérite.
fn read_parent(store: &iamapi_core::store::Collection, file: &StorePath) -> Parent {
    match store.read(file) {
        Ok(found) => Ok(Some(found.value.into())),
        Err(error) if error.code != Code::StoreMissing => Err(error),
        Err(_) if file.as_str() == MANIFEST => Err(Error::new(Code::StoreNotCollection, [])),
        Err(_) => Ok(None),
    }
}

fn is_environment(inside: &Inside, file: &str) -> bool {
    let mut known = inside.environments.iter();
    known.any(|environment| environment.path.0 == file)
}

/// La requête réduite à ce qui décide de son jeton.
fn auth_of(request: &Value) -> Value {
    let mut request = request.clone();
    let http = request.get_mut("http").and_then(Value::as_object_mut);
    if let Some(http) = http {
        http.retain(|key, _| key == "auth");
    }
    request
}
