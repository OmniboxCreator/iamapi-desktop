//! Scripts d'un envoi explicite. Les mutations de la requête restent dans cette exécution ; celles des variables durent aussi
//! longtemps que la [`Session`] que tient l'appelant.
//!
//! Comme dans Bruno et Postman, un script lit les secrets et parle au réseau. Ce qui protège le poste est plus loin : chaque serveur
//! doit être accepté (D-SEC-07), celui d'un envoi du script ([`Consent`]) comme celui de la requête, dès lors que des scripts qui ont
//! reçu un secret y ont écrit quelque chose ([`Context::deliveries`]).

use super::*;
use crate::i18n::Lang;
use crate::model::{self, Details, ScriptType, Setting};
use crate::script::{self, Content, Job, Outcome, Scope, Script, Variable};
use crate::series::Row;
use crate::store::Hash;
use crate::vars::{Place, VarValue};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

mod called;
mod cookies;
mod incoming;
mod keep;
mod network;
mod outgoing;
mod plan;
mod session;

pub(crate) use called::file_of;
use called::{Calls, Learned, hold};
pub use called::{Errand, Played, Runs};
use keep::Kept;
pub use keep::Rewrite;
pub(super) use network::describes_body;
pub use network::{Agreed, Call, Consent, Outside, Reached};
use network::{Link, Network};
use outgoing::{Authored, modify};
pub use session::Session;

/// Chaque variable secrète que voient les scripts, et ce que son fichier en dit.
type Places = BTreeMap<(Scope, String), Declaration>;

struct Declaration {
    /// Portée de sa valeur au coffre.
    at: String,
    kind: Option<ValueType>,
    origin: Origin,
}

pub(super) struct Inputs {
    path: Option<RelPath>,
    environment: Option<Document>,
    pub(super) variables: Vec<Variable>,
    places: Places,
    /// Écrites par des scripts lors d'envois précédents.
    scripted: BTreeSet<(Scope, String)>,
    row: Row,
}

impl Inputs {
    pub fn new(target: &Target) -> Self {
        Self {
            path: target.path.cloned(),
            environment: target.environment.map(|path| Document {
                name: stem(path).to_owned(),
                path: path.clone(),
            }),
            variables: Vec::new(),
            places: Places::new(),
            scripted: BTreeSet::new(),
            row: Row::new(),
        }
    }

    /// Valeur d'un secret que le coffre, fermé pendant la lecture, vient de donner.
    pub fn fill(&mut self, rank: usize, secret: &Secret, kind: Option<ValueType>) {
        if let Some(one) = self.variables.get_mut(rank)
            && matches!(one.value, Content::Missing)
        {
            one.value = Content::Secret(secret.clone(), kind);
        }
    }

    pub fn runtime(&mut self, name: &str, value: &VarValue, kind: Option<ValueType>) {
        let value = match value {
            VarValue::Template(text) => Content::Template(text.text(), kind),
            VarValue::Literal(one) => Content::Literal(one.clone()),
            VarValue::Secret(secret, kind) => Content::Secret(secret.clone(), *kind),
            VarValue::MissingSecret => Content::Missing,
        };
        write(&mut self.variables, Scope::Runtime, name, Some(value));
    }

    /// `values` : les mêmes variables, telles que la requête les lira. Le texte d'un fichier garde ses `{{…}}` : c'est lui qu'un
    /// script peut relire. `at` : portée de ses secrets au coffre.
    pub fn declare(
        &mut self,
        origin: &Origin,
        at: &str,
        variables: &[model::Variable],
        values: &[Var],
    ) {
        let scope = match origin {
            Origin::Collection => Scope::Collection,
            Origin::Folder(_) => Scope::Folder,
            Origin::Request => Scope::Request,
            Origin::Environment(_) => Scope::Environment,
            Origin::Global => Scope::Global,
            Origin::Runtime => Scope::Runtime,
        };
        for (var, read) in model::active(variables).zip(values) {
            let value = match (&var.content, &read.value) {
                (_, VarValue::Secret(secret, kind)) => Content::Secret(secret.clone(), *kind),
                (model::VariableContent::Value(value), _) => value.selected().map_or_else(
                    || Content::Template(String::new(), None),
                    |value| Content::Template(value.data.to_string(), value.kind),
                ),
                _ => Content::Missing,
            };
            let place = (scope, var.name.to_string());
            match &var.content {
                model::VariableContent::Secret(kind) => {
                    let declaration = Declaration {
                        at: at.to_owned(),
                        kind: *kind,
                        origin: origin.clone(),
                    };
                    self.places.insert(place, declaration);
                }
                // Le dernier déclaré gagne, ici aussi.
                model::VariableContent::Value(_) => drop(self.places.remove(&place)),
            }
            self.variables.push(Variable {
                scope,
                name: var.name.to_string(),
                value,
            });
        }
    }
}

/// Un moteur par phase de l’envoi. Chaque script reçoit un contexte JavaScript neuf.
pub struct Hooks {
    before: Vec<Script>,
    after: Vec<Stage>,
    pub(super) job: Job,
    /// Ce que les scripts de cet envoi ont écrit. `None` : supprimé.
    written: BTreeMap<(Scope, String), Option<Written>>,
    /// Secrets qu'un script a pu lire : ce qu'il écrit et qui en contient un est masqué aussi.
    known: Vec<Secret>,
    modules: HashMap<RelPath, Hash>,
    places: Places,
    /// Secrets que des scripts ont rangés au coffre, ou en ont effacés, pendant cet envoi.
    kept: BTreeSet<(Scope, String)>,
    /// Avec celles des envois précédents.
    scripted: BTreeSet<(Scope, String)>,
    /// Un script de cette session a reçu un secret, ou une requête qui en porte.
    saw_secret: bool,
    file: RelPath,
    folder: Option<Document>,
    environment: Option<Document>,
    link: Link,
    /// Ils ont trop écrit pour que [`Outside::session`] le garde.
    is_full: bool,
    /// Ligne de données d'une série, sans les colonnes qu'ils ont retirées.
    row: Row,
}

/// Valeur d'une variable écrite par un script.
#[derive(Clone, PartialEq)]
struct Written {
    value: Value,
    is_secret: bool,
}

impl Written {
    fn new(value: Value, known: &[Secret]) -> Self {
        Self {
            is_secret: script::sensitive(&value, &|text| repeats(text, known)),
            value,
        }
    }
}

enum Stage {
    User(Script),
    Rows(Script, Vec<Value>, Vec<(Scope, String)>),
}

impl Stage {
    fn origin(&self) -> script::Origin {
        match self {
            Self::User(script) | Self::Rows(script, ..) => script.origin,
        }
    }
}

fn restricted() -> Error {
    Error::new(Code::ScriptRestricted, [])
}

/// Remplace la variable de cette portée, ou la retire.
fn write(variables: &mut Vec<Variable>, scope: Scope, name: &str, value: Option<Content>) {
    variables.retain(|one| one.scope != scope || one.name != name);
    variables.extend(value.map(|value| Variable {
        scope,
        name: name.to_owned(),
        value,
    }));
}

fn secrets_in(variables: &[Variable]) -> impl Iterator<Item = &Secret> {
    variables.iter().filter_map(|one| match &one.value {
        Content::Secret(secret, _) => Some(secret),
        _ => None,
    })
}

// Masquer trois lettres rendrait illisible tout ce qui s'affiche.
const SHORT: usize = 8;

/// Ce texte est l'un de ces secrets, ou en contient un assez long pour ne pas y être par hasard.
fn repeats(text: &str, known: &[Secret]) -> bool {
    let mut known = known.iter().map(Secret::expose);
    known.any(|one| !one.is_empty() && (text == one || one.len() >= SHORT && text.contains(one)))
}

/// Valeur écrite par un script : littérale, et masquée partout si elle est secrète, ou si ce nom le dit de lui-même (`accessToken`).
fn content(is_secret: bool, name: &str, value: &Value) -> Content {
    let is_telling = match value {
        Value::String(text) => text.len() >= SHORT && crate::convert::is_telling(name),
        _ => false,
    };
    if !is_secret && !is_telling && !script::sensitive(value, &|_| false) {
        return Content::Literal(value.clone());
    }
    let (text, kind) = match value {
        Value::String(text) => (text.clone(), None),
        Value::Null => ("null".to_owned(), Some(ValueType::Null)),
        Value::Bool(_) => (value.to_string(), Some(ValueType::Boolean)),
        Value::Number(_) => (value.to_string(), Some(ValueType::Number)),
        _ => (value.to_string(), Some(ValueType::Object)),
    };
    Content::Secret(Secret::new(text), kind)
}

/// Valeur d'une colonne de données. Le nom est de l'utilisateur, pas d'un script : s'il le dit, même une valeur courte est masquée.
fn column(is_secret: bool, name: &str, value: &Value) -> Content {
    let is_word = match value {
        Value::String(text) => !text.is_empty(),
        // Un code ou un mot de passe de chiffres, dans un fichier JSON.
        Value::Number(_) => true,
        _ => false,
    };
    let is_secret = is_secret || is_word && crate::convert::is_telling(name);
    content(is_secret, name, value)
}

impl Context {
    /// Scripts locaux, sans autoriser la lecture de coffres externes.
    pub fn load_local_scripts(source: &dyn Source, target: &Target) -> Result<Self> {
        load::load(source, target, false, true)
    }

    /// Comme load_with_external, en conservant les variables de chaque portée pour les scripts.
    pub fn load_scripted(source: &dyn Source, target: &Target) -> Result<Self> {
        load::load(source, target, true, true)
    }

    /// Pourquoi le coffre n'a pas donné les secrets que des scripts pourraient lire. À régler avant [`Context::hooks`] : ils liraient
    /// sinon `undefined`, sans que rien ne le dise.
    pub fn withheld_from_scripts(&self) -> Option<&Error> {
        let has_scripts = self.ignored.contains(&Ignored::Scripts);
        self.vault.as_ref().filter(|_| has_scripts)
    }

    /// Secrets externes que nomme un script, à lire avec [`Context::fetch`] avant [`Context::hooks`]. Les autres ne contactent personne.
    pub fn wanted_by_scripts(&self) -> Vec<Wanted> {
        let is_named = |name: &str| self.scripts().any(|script| script.code.contains(name));
        let externals = self.externals.iter().filter(|(name, _)| is_named(name));
        externals.map(|(_, (_, wanted))| wanted.clone()).collect()
    }

    /// Clés du `.env` que nomme un script, `process.env.CLE` ou `bru.getProcessEnv('CLE')`, et que ce fichier contient. Un nom calculé
    /// n'y est pas.
    pub fn dotenv_of_scripts(&self, store: &crate::store::Collection) -> Result<Vec<String>> {
        let named = self.scripts().flat_map(|one| dotenv::named(&one.code));
        let named: BTreeSet<_> = named.collect();
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let known = dotenv::keys(store)?;
        let found = named.into_iter().filter(|name| known.contains(name));
        Ok(found.collect())
    }

    /// Un script nomme `bru.runRequest`, ou un module qu'il charge depuis `modules`, la racine de la collection : la requête appelée a
    /// peut-être des secrets que celle-ci n'a pas. À ouvrir avant de jouer : demander une phrase de passe ensuite ferait refaire ce que les
    /// scripts ont déjà fait. Bloquant.
    pub fn calls_requests(&self, modules: Option<&std::path::Path>) -> bool {
        let codes = self.scripts().map(|one| &*one.code);
        script::mention(codes, modules, "runRequest")
    }

    fn scripts(&self) -> impl Iterator<Item = &model::Script> {
        let folders = self.folders.iter();
        let folders = folders.map(|(_, folder)| &folder.request.scripts);
        let levels = std::iter::once(&self.collection.request.scripts).chain(folders);
        let all = levels.chain([&self.request.runtime.scripts]);
        all.flat_map(|one| model::active(one))
    }

    /// Extrait une fois les scripts et vérifications à exécuter pour cette requête.
    pub fn hooks(&mut self, lang: Lang) -> Result<Option<Hooks>> {
        self.hooks_with_mode(lang, script::ExecutionMode::Cli)
    }

    /// Indique aux scripts comment la requête est lancée.
    pub fn hooks_with_mode(
        &mut self,
        lang: Lang,
        mode: script::ExecutionMode,
    ) -> Result<Option<Hooks>> {
        if let Some(error) = &self.defect {
            return Err(error.clone());
        }
        let played = [Ignored::Scripts, Ignored::Assertions, Ignored::Actions];
        if !played.iter().any(|one| self.ignored.contains(one)) {
            return Ok(None);
        }
        let inputs = self.inputs.take().ok_or_else(restricted)?;
        let file = match inputs.path {
            Some(path) => path,
            None => RelPath::new("request.yml")?,
        };
        let (before, after) = self.stages(&file)?;
        let variables = self.given(inputs.variables);
        let is_from_here = |one: &Variable| {
            let is_kept = matches!(one.value, Content::Secret(..));
            let at = (one.scope, one.name.clone());
            is_kept && one.scope != Scope::Runtime && !inputs.scripted.contains(&at)
        };
        self.scopes.scripts_saw_secret |=
            variables.iter().any(is_from_here) || !self.scopes.dotenv.is_empty();
        let hidden = self.also_hidden(&variables);
        let known = self.readable(&variables);
        let environment = inputs.environment;
        let job = self.initial_job(&file, lang, mode, variables, environment.as_ref())?;
        self.ignored.retain(|one| !played.contains(one));
        Ok(Some(Hooks {
            job: Job {
                secrets: hidden,
                ..job
            },
            written: BTreeMap::new(),
            known,
            modules: HashMap::new(),
            places: self.places(inputs.places),
            kept: BTreeSet::new(),
            scripted: inputs.scripted,
            saw_secret: self.scopes.scripts_saw_secret,
            before,
            after,
            file,
            folder: self.folders.last().map(|(folder, _)| folder.clone()),
            environment,
            link: self.link(),
            is_full: false,
            row: inputs.row,
        }))
    }

    fn link(&self) -> Link {
        Link {
            collection: OpenCollection {
                config: self.collection.config.clone(),
                ..OpenCollection::default()
            },
            scopes: self.scopes.clone(),
        }
    }

    /// Sans ceux qu'un secret externe de même nom cache : il se lit ailleurs, et ne s'écrit pas.
    fn places(&self, mut places: Places) -> Places {
        let is_hidden = |scope: Scope, name: &str| {
            scope >= Scope::Environment && self.externals.contains_key(name)
        };
        places.retain(|(scope, name), _| !is_hidden(*scope, name));
        places
    }

    /// Avec les secrets externes déjà lus et les clés autorisées du `.env`.
    fn given(&self, mut variables: Vec<Variable>) -> Vec<Variable> {
        for name in self.externals.keys() {
            let read = self.scopes.read_external(name);
            let value = read.map(|(secret, kind)| Content::Secret(secret.clone(), kind));
            variables.push(Variable {
                scope: Scope::Environment,
                name: name.clone(),
                value: value.unwrap_or(Content::Missing),
            });
        }
        for (name, value) in &self.scopes.dotenv {
            if let VarValue::Secret(secret, kind) = value {
                variables.push(Variable {
                    scope: Scope::Runtime,
                    name: name.clone(),
                    value: Content::Secret(secret.clone(), *kind),
                });
            }
        }
        variables
    }

    /// Secrets que des scripts pourront lire, et ceux que la requête qui appelle celle-ci leur a passés.
    fn readable(&self, variables: &[Variable]) -> Vec<Secret> {
        let known = secrets_in(variables).chain(&self.touched.known);
        known.cloned().collect()
    }

    /// Valeurs écrites en clair à un niveau, sous un nom qu'un autre déclare secret.
    fn also_hidden(&self, variables: &[Variable]) -> Vec<Secret> {
        let hidden = variables.iter().filter_map(|one| match &one.value {
            Content::Template(text, _) if !text.is_empty() && !text.contains("{{") => {
                let declared = self.declaration(&one.name);
                declared.is_secret.then(|| Secret::new(text.as_str()))
            }
            _ => None,
        });
        hidden.collect()
    }

    fn initial_job(
        &self,
        file: &RelPath,
        lang: Lang,
        mode: script::ExecutionMode,
        variables: Vec<Variable>,
        environment: Option<&Document>,
    ) -> Result<Job> {
        Ok(Job {
            request: self.script_request(file, mode)?,
            collection: self
                .collection
                .info
                .name
                .as_deref()
                .unwrap_or_default()
                .into(),
            environment: environment.map(|one| one.name.clone()),
            variables,
            root: None,
            response: None,
            secrets: Vec::new(),
            timeout: script::DEFAULT_TIMEOUT,
            lang,
            script: Script {
                origin: script::Origin::Request,
                file: file.clone(),
                code: String::new(),
            },
        })
    }

    /// Donne à la requête les variables que des scripts ont changées. `scripted` : celles dont la valeur vient d'eux.
    fn sync(
        &mut self,
        (variables, places): (&[Variable], &Places),
        scripted: &BTreeSet<(Scope, String)>,
        environment: Option<&Document>,
        changed: &BTreeSet<String>,
    ) {
        // Une suppression peut révéler une variable de même nom d'une portée plus faible.
        for name in changed {
            self.scopes.forget(name);
        }
        for one in variables.iter().filter(|one| changed.contains(&one.name)) {
            let key = (one.scope, one.name.clone());
            let is_scripted = scripted.contains(&key);
            // Un secret garde sa provenance exacte, un environnement parent par exemple : ses serveurs acceptés en dépendent.
            let declared = places.get(&key).filter(|_| !is_scripted);
            let origin = declared.map(|one| one.origin.clone());
            let origin = origin.unwrap_or_else(|| match one.scope {
                Scope::Runtime => Origin::Runtime,
                Scope::Request => Origin::Request,
                Scope::Collection => Origin::Collection,
                Scope::Global => Origin::Global,
                Scope::Folder => {
                    let folder = self.folders.last().map(|(folder, _)| folder.clone());
                    Origin::Folder(folder.unwrap_or_else(empty_document))
                }
                Scope::Environment => {
                    Origin::Environment(environment.cloned().unwrap_or_else(empty_document))
                }
            });
            let value = match &one.value {
                Content::Literal(value) => VarValue::Literal(value.clone()),
                Content::Template(text, kind) => VarValue::Template(vars::typed(*kind, text)),
                Content::Secret(secret, kind) => VarValue::Secret(secret.clone(), *kind),
                Content::Missing => VarValue::MissingSecret,
            };
            let name = one.name.clone();
            let var = Var { name, value };
            if is_scripted {
                self.scopes.add_scripted(origin, var);
            } else {
                self.scopes.add(origin, vec![var]);
            }
        }
    }
}

impl Hooks {
    /// `None` : le script a écrit trop de secrets pour que ce qui suit les masque.
    fn protect(&mut self, secrets: Option<Vec<Secret>>) -> Result<()> {
        let too_many = || {
            let kib = ("kib", (script::MAX_SECRETS >> 10).to_string());
            Error::new(Code::ScriptSecrets, [kib])
        };
        let secrets = request::distinct(secrets.ok_or_else(too_many)?);
        if secrets.iter().map(|one| one.expose().len()).sum::<usize>() > script::MAX_BODY {
            return Err(too_many());
        }
        self.job.secrets = secrets;
        Ok(())
    }

    fn network<'a, C>(&'a self, outside: &'a Outside<'a, C>) -> Network<'a, C> {
        Network {
            outside,
            hooks: self,
            calls: Calls::default(),
        }
    }

    /// Modules de la collection chargés jusqu'ici, tels qu'ils ont joué.
    pub fn modules(&self) -> &HashMap<RelPath, Hash> {
        &self.modules
    }

    fn loaded(&mut self, modules: &[(RelPath, String)]) {
        let modules = modules.iter();
        let modules = modules.map(|(path, text)| (path.clone(), Hash::of(text)));
        self.modules.extend(modules);
    }

    /// Permission explicite de la session, limitée au dossier de la collection.
    pub fn allow_modules(&mut self, root: &std::path::Path) {
        self.job.root = Some(root.to_owned());
    }

    /// Arrêt avant tout contact avec le serveur de la requête si un script ou un test échoue.
    pub async fn before<C: Consent>(
        &mut self,
        context: &mut Context,
        mut runner: script::Runner,
        outside: &Outside<'_, C>,
        mut report: impl FnMut(&Outcome),
    ) -> Result<bool> {
        let scripts = std::mem::take(&mut self.before);
        let mut authored = Authored::new(&self.job, &scripts);
        if let Some(turn) = outside.turn {
            self.job.request.iteration = Some((turn.iteration, turn.iterations));
        }
        self.publish(outside);
        for script in scripts {
            self.job.script = script;
            self.hide_headers(context)?;
            self.give_data(outside);
            let network = self.network(outside);
            let outcome = runner.run(&self.job, &network).await?;
            let learned = network.calls.into_learned();
            self.heed(&outcome, outside);
            let mut changed = self.learn(learned, outside);
            context.touched.known.clone_from(&self.known);
            context.scopes.scripts_saw_secret |= self.saw_secret;
            report(&outcome);
            let has_failed = outcome.has_failed();
            let texts = outcome.modules.iter().map(|(_, text)| text);
            texts.for_each(|text| authored.add(text));
            self.loaded(&outcome.modules);
            let is_protected = self.protect(outcome.protected);
            if has_failed && is_protected.is_err() {
                return Ok(false);
            }
            is_protected?;
            // Gardé même s'il a échoué ensuite : le jeton qu'il vient d'obtenir reste bon.
            changed.extend(self.write(outcome.variables));
            self.publish(outside);
            if has_failed {
                return Ok(false);
            }
            if outcome.request.skip_request {
                return Err(Error::new(Code::ScriptSkipped, []));
            }
            modify(context, &mut self.job.request, outcome.request, &authored)?;
            let environment = self.environment.as_ref();
            let variables = (&*self.job.variables, &self.places);
            context.sync(variables, &self.scripted, environment, &changed);
            self.link.scopes = context.scopes.clone();
        }
        Ok(true)
    }

    /// Identifiants des en-têtes tels qu'ils partiraient : le script peut les écrire dans son journal.
    fn hide_headers(&mut self, context: &Context) -> Result<()> {
        let headers = &self.job.request.headers;
        let written = headers.iter().map(|(name, value)| (&**name, &**value));
        let mut found = request::credentials(written);
        let mut spent = vars::Spent::default();
        for (name, value) in headers.iter().filter(|(_, value)| value.contains("{{")) {
            let rendered = context.scopes.render_within(value, &mut spent)?;
            let header = std::iter::once((&**name, &*rendered.text));
            found.extend(request::credentials(header));
        }
        found.append(&mut self.job.secrets);
        self.job.secrets = request::distinct(found);
        Ok(())
    }

    /// Ce que les scripts ont écrit dépasse la place d'une session : la requête d'après ne le lira pas.
    pub fn is_full(&self) -> bool {
        self.is_full
    }

    /// Ce que les requêtes appelées ont changé et montré, et les cookies vus. Rend les noms changés.
    fn learn<C>(&mut self, learned: Learned, outside: &Outside<'_, C>) -> BTreeSet<String> {
        self.known.extend(learned.secrets);
        self.known = request::distinct(std::mem::take(&mut self.known));
        self.saw_secret |= hold(outside.session).saw_secret;
        let mut changed = self.write(learned.changes);
        changed.extend(self.reread(learned.kept));
        changed
    }

    /// Le coffre vient de changer : sa valeur sert tout de suite, comme si l'envoi commençait. Elle n'est pas à la session, qui cacherait
    /// ensuite celle que l'utilisateur saisirait.
    fn reread(&mut self, kept: Vec<Kept>) -> Vec<String> {
        let mut changed = Vec::new();
        for Kept { place, value } in kept {
            let kind = self.places.get(&place).and_then(|one| one.kind);
            let content = value.map_or(Content::Missing, |value| Content::Secret(value, kind));
            write(&mut self.job.variables, place.0, &place.1, Some(content));
            self.scripted.remove(&place);
            self.written.remove(&place);
            changed.push(place.1.clone());
            self.kept.insert(place);
        }
        changed
    }

    /// Pour les requêtes que le script suivant appellera.
    fn publish<C>(&mut self, outside: &Outside<'_, C>) {
        let mut session = hold(outside.session);
        self.is_full |= !self.keep(&mut session);
        session.known.clone_from(&self.known);
    }

    /// Ce que le script suivant lira de `bru.runner.iterationData`.
    fn give_data<C>(&mut self, outside: &Outside<'_, C>) {
        let session = hold(outside.session);
        let given = outside.turn.map(|turn| &turn.row);
        let data = session.data.as_ref().or(given);
        self.job.request.iteration_data = data.and_then(|data| serde_json::to_string(data).ok());
    }

    /// Ce qu'un script décide pour la suite de la série, et de l'itération. À lire dès qu'il a fini, avant tout ce qui pourrait arrêter
    /// l'envoi.
    fn heed<C>(&mut self, outcome: &Outcome, outside: &Outside<'_, C>) {
        outside.runs.decide(outcome);
        let data = outcome.request.iteration_data.as_deref();
        if let Some(Ok(Value::Object(data))) = data.map(crate::json::read) {
            self.row.retain(|name, _| data.contains_key(name));
            hold(outside.session).data = Some(data);
        }
    }

    /// Rend les noms changés.
    fn write(&mut self, changes: Vec<script::Change>) -> BTreeSet<String> {
        let mut changed = BTreeSet::new();
        for change in changes {
            let script::Change {
                scope,
                name,
                value,
                secret,
            } = change;
            let value = value.map(|value| Written::new(value, &self.known));
            let shown = value.as_ref();
            let shown = shown.map(|one| content(secret || one.is_secret, &name, &one.value));
            // Supprimée par un script, une variable découvre la colonne du même nom.
            let is_bare = value.is_none() && scope == Scope::Runtime;
            let column = self.row.get(&name).filter(|_| is_bare);
            match column {
                Some(_) => self.scripted.remove(&(scope, name.clone())),
                None => self.scripted.insert((scope, name.clone())),
            };
            let shown = shown.or(column.map(|value| content(secret, &name, value)));
            write(&mut self.job.variables, scope, &name, shown);
            self.written.insert((scope, name.clone()), value);
            changed.insert(name);
        }
        changed
    }
}

fn empty_document() -> Document {
    Document {
        name: String::new(),
        path: RelPath::default(),
    }
}
