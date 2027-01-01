//! Lecture de tout ce dont une requête dépend.

use super::{Context, DRAFT, Declared, Ignored, ScopeKind, Source, Target, scope, stem};
use crate::error::{Code, Error, Result};
use crate::external::{self, Wanted};
use crate::model::{
    self, Action, Auth, ClientCertificate, Environment, ExternalSecrets, Folder, OpenCollection,
    Parsed, Request, Script, SecretProvider, ValueType, Variable, VariableContent,
};
use crate::store::RelPath;
use crate::vars::{self, Document, Origin, Scopes};
use crate::vault::Secret;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

const COLLECTION: &str = "opencollection.yml";
const FOLDER: &str = "folder.yml";

/// Champs dont dépend ce qui part, dans les quatre sortes de fichiers. Un défaut ailleurs (script, exemple,
/// documentation) ne bloque pas l'envoi. L'authentification et le corps n'y sont pas : `request` refuse ceux
/// qu'il devrait employer sans avoir pu les lire, et laisse passer les autres.
const SENT: [&str; 15] = [
    "/http/method",
    "/http/url",
    "/http/headers",
    "/http/params",
    "/runtime/variables",
    "/runtime/auth",
    "/settings",
    "/request/headers",
    "/request/variables",
    "/request/settings/http",
    "/config/proxy",
    "/config/clientCertificates",
    "/clientCertificates",
    "/extends",
    "/variables",
];

/// Champs lus sans s'en servir : illisibles, ils ne bloquent rien, mais se signalent comme les autres.
const IGNORED: [(&str, Ignored); 6] = [
    ("/runtime/scripts", Ignored::Scripts),
    ("/request/scripts", Ignored::Scripts),
    ("/runtime/actions", Ignored::Actions),
    ("/request/actions", Ignored::Actions),
    ("/runtime/assertions", Ignored::Assertions),
    (EXTERNALS, Ignored::ExternalSecrets),
];

const EXTERNALS: &str = "/externalSecrets/variables";
/// Emplacement d'un secret externe, en octets. Au-delà, il n'en est pas un.
pub(super) const MAX_LOCATION: usize = 4096;

/// Clés que ces champs contiennent, et qui n'y changent rien.
const TOLD: [&str; 3] = ["description", "title", "keepAliveInterval"];

pub(super) fn load(
    source: &dyn Source,
    target: &Target,
    reads_external: bool,
    scripted: bool,
) -> Result<Context> {
    let mut loader = Loader {
        pending_secrets: Vec::new(),
        inputs: super::hooks::Inputs::new(target),
        scripted,
        source,
        scopes: Scopes::default(),
        ignored: BTreeSet::new(),
        declared: HashMap::new(),
        externals: HashMap::new(),
        has_unserved_external: false,
        certificates: Vec::new(),
        defect: None,
        vault: RefCell::new(None),
    };
    let mut collection = loader.collection()?;
    // Les parents avant les enfants : à rang égal, le dernier ajouté gagne.
    if let Some(environment) = target.environment {
        loader.environments(environment)?;
    }
    // Avant les dossiers et la requête : comme chez Bruno, leurs variables n'y servent pas.
    let mut externals = loader.externals.values();
    let is_placed = externals.any(|(_, wanted)| wanted.location.contains("{{"));
    let placing = (reads_external && is_placed).then(|| loader.scopes.clone());
    // Du plus proche au plus éloigné : à précision égale, le premier sert.
    let shared = &mut collection.config.client_certificates;
    shared.splice(0..0, loader.certificates.drain(..).rev());
    let folders = loader.folders(target.path)?;
    let request = loader.request(target);
    Ok(Context {
        pending_secrets: loader.pending_secrets,
        inputs: Some(loader.inputs),
        touched: super::Touched::default(),
        collection,
        folders,
        request,
        own_scope: own_scope(target),
        scopes: loader.scopes,
        ignored: loader.ignored,
        declared: loader.declared,
        externals: loader.externals,
        reads_external,
        has_unserved_external: loader.has_unserved_external,
        placing,
        read: Vec::new(),
        row: BTreeSet::new(),
        defect: loader.defect,
        vault: loader.vault.into_inner(),
    })
}

/// Portée des secrets de la requête elle-même.
fn own_scope(target: &Target) -> String {
    let own = |path| scope(ScopeKind::Request, path);
    target.path.map_or_else(|| DRAFT.to_owned(), own)
}

struct Loader<'s> {
    pending_secrets: Vec<super::PendingSecret>,
    inputs: super::hooks::Inputs,
    /// Des scripts vont jouer : rien de ce qui les écrit ne doit être illisible.
    scripted: bool,
    source: &'s dyn Source,
    scopes: Scopes,
    ignored: BTreeSet<Ignored>,
    declared: HashMap<String, Declared>,
    externals: HashMap<String, (Origin, Wanted)>,
    has_unserved_external: bool,
    /// Certificats client des environnements, à lire à l'envers : le plus proche est lu en dernier.
    certificates: Vec<ClientCertificate>,
    defect: Option<Error>,
    vault: RefCell<Option<Error>>,
}

impl Loader<'_> {
    fn collection(&mut self) -> Result<OpenCollection> {
        let path = RelPath::new(COLLECTION)?;
        let Some(file) = self.read(&path)? else {
            return Ok(OpenCollection::default());
        };
        let collection = self.keep(&path, &file, OpenCollection::from_value(&file));
        let request = &collection.request;
        self.note(&request.scripts, &request.actions);
        let scope = scope(ScopeKind::Collection, &path);
        self.declare(Origin::Collection, &scope, &request.variables);
        Ok(collection)
    }

    /// Dossiers qui contiennent la requête, du plus éloigné au plus proche.
    fn folders(&mut self, request: Option<&RelPath>) -> Result<Vec<(Document, Folder)>> {
        let mut paths = Vec::new();
        let mut path = request.map(RelPath::parent).unwrap_or_default();
        while !path.as_str().is_empty() {
            let parent = path.parent();
            paths.push(path);
            path = parent;
        }
        let paths = paths.into_iter().rev();
        paths.map(|path| self.folder(path)).collect()
    }

    fn folder(&mut self, path: RelPath) -> Result<(Document, Folder)> {
        let file = path.join(FOLDER)?;
        let folder = match self.read(&file)? {
            Some(value) => {
                let mut folder = self.keep(&file, &value, Folder::from_value(&value));
                // Un `folder.yml` sans clé `auth` arrête l'héritage, un dossier sans fichier non. Rien d'autre ne
                // les distinguerait si aucun champ n'y est reconnu.
                folder.request.auth.get_or_insert(Auth::None);
                folder
            }
            None => Folder::default(),
        };
        let written = folder.info.name.as_deref().map(str::trim);
        let name = written.filter(|name| !name.is_empty());
        let name = short(name.unwrap_or(path.name()));
        let document = Document { name, path };
        let request = &folder.request;
        self.note(&request.scripts, &request.actions);
        let scope = scope(ScopeKind::Folder, &document.path);
        let origin = Origin::Folder(document.clone());
        self.declare(origin, &scope, &request.variables);
        Ok((document, folder))
    }

    fn request(&mut self, target: &Target) -> Request {
        let Parsed { value, issues } = Request::from_value(target.request);
        // Tel quel : c'est un défaut du document affiché, que l'interface montre sur son champ.
        let defect = self.defect(target.request, issues);
        self.defect = self.defect.take().or(defect);
        let runtime = &value.runtime;
        self.note(&runtime.scripts, &runtime.actions);
        if model::active(&runtime.assertions).next().is_some() {
            self.ignored.insert(Ignored::Assertions);
        }
        self.declare(Origin::Request, &own_scope(target), &runtime.variables);
        value
    }

    /// Ajoute l'environnement choisi et ceux qu'il étend, chacun une fois.
    ///
    /// Le format n'en prévoit qu'un. Bruno 4.4.0 garde une liste mais n'en suit aucun ; ici, chacun est suivi, et
    /// le dernier de la liste l'emporte. Bruno ignore aussi un parent absent et une boucle : ici, ce sont des
    /// erreurs, car une variable viendrait d'ailleurs sans que rien ne le dise. Autre écart voulu : dans Bruno, un
    /// secret d'un parent l'emporte sur une valeur ordinaire de l'enfant ; ici, le plus proche l'emporte toujours.
    fn environments(&mut self, chosen: &RelPath) -> Result<()> {
        let absent = |path| Error::new(Code::RunEnvironment, [("name", stem(path).to_owned())]);
        let first = self.environment(chosen)?.ok_or_else(|| absent(chosen))?;
        // Vrai tant que ses parents ne sont pas tous lus : le retrouver alors est une boucle.
        let mut is_open = HashMap::from([(chosen.clone(), true)]);
        // Sans récursion : rien ne borne la longueur d'une chaîne.
        let mut open = vec![(chosen.clone(), first, 0)];
        while let Some((path, environment, next)) = open.last_mut() {
            let Some(name) = environment.extends.get(*next) else {
                is_open.insert(path.clone(), false);
                if let Some((path, environment, _)) = open.pop() {
                    self.environment_read(path, &environment);
                }
                continue;
            };
            *next += 1;
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let missing = || parent_missing(path, name);
            let parent = sibling(path, name).ok_or_else(missing)?;
            match is_open.get(&parent) {
                Some(true) => return Err(cycle(&open, &parent)),
                Some(false) => {}
                None => {
                    let environment = self.environment(&parent)?.ok_or_else(missing)?;
                    is_open.insert(parent.clone(), true);
                    open.push((parent, environment, 0));
                }
            }
        }
        Ok(())
    }

    fn environment(&mut self, path: &RelPath) -> Result<Option<Environment>> {
        let file = self.read(path)?;
        Ok(file.map(|file| self.keep(path, &file, Environment::from_value(&file))))
    }

    fn environment_read(&mut self, path: RelPath, environment: &Environment) {
        let own = environment.client_certificates.iter().rev();
        self.certificates.extend(own.cloned());
        let scope = scope(ScopeKind::Environment, &path);
        let name = stem(&path).to_owned();
        let origin = Origin::Environment(Document { name, path });
        self.declare(origin.clone(), &scope, &environment.variables);
        // Après ses autres variables : à nom égal, le secret externe l'emporte, comme chez Bruno.
        for external in environment.external_secrets.iter() {
            self.externals(&origin, external);
        }
    }

    /// Un secret externe est une variable sans valeur, que [`Context::fetch`] remplit si la requête l'emploie.
    fn externals(&mut self, origin: &Origin, external: &ExternalSecrets) {
        let Origin::Environment(environment) = origin else {
            return;
        };
        let is_served = external::served(external.provider).is_some();
        for secret in model::active(&external.variables) {
            let location = match external.provider {
                Some(SecretProvider::OnePassword) => &secret.secret_reference,
                _ => &secret.path,
            };
            let location = location.as_deref().unwrap_or_default();
            let name = secret.name.to_string();
            let wanted = Wanted {
                name: name.clone(),
                environment: environment.name.clone(),
                provider: external.provider,
                // Vide, il sera refusé.
                location: match location.len() > MAX_LOCATION {
                    true => String::new(),
                    false => location.to_owned(),
                },
            };
            self.scopes.add_external(origin.clone(), &name);
            let declared = self.declared.entry(name.clone()).or_default();
            declared.is_secret = true;
            declared.kind = Some(ValueType::Object);
            self.externals.insert(name, (origin.clone(), wanted));
            self.ignored.insert(Ignored::ExternalSecrets);
            self.has_unserved_external |= !is_served;
        }
    }

    fn read(&self, path: &RelPath) -> Result<Option<Value>> {
        let file = self.source.document(path);
        file.map_err(|error| in_file(path, error))
    }

    /// Contenu d'un parent. Ses défauts citent son fichier, que l'utilisateur n'a pas sous les yeux.
    fn keep<T>(&mut self, path: &RelPath, file: &Value, parsed: Parsed<T>) -> T {
        let defect = self.defect(file, parsed.issues);
        let defect = defect.map(|issue| match issue.params.get("path") {
            Some(field) => {
                let params = [("path", path.to_string()), ("field", field.clone())];
                Error::new(Code::RunField, params).caused_by(issue)
            }
            None => in_file(path, issue),
        });
        self.defect = self.defect.take().or(defect);
        parsed.value
    }

    /// Premier défaut qui change ce qui part. Relève aussi ce qui n'est pas fait, et n'a pas pu être lu.
    fn defect(&mut self, file: &Value, issues: Vec<Error>) -> Option<Error> {
        for issue in &issues {
            let unread = IGNORED
                .iter()
                .filter(|(field, _)| concerns(file, issue, field));
            self.ignored.extend(unread.map(|(_, ignored)| *ignored));
            self.has_unserved_external |= concerns(file, issue, EXTERNALS);
        }
        issues.into_iter().find(|issue| {
            is_sent(file, issue)
                || (self.scripted
                    && [
                        "/runtime/scripts",
                        "/request/scripts",
                        "/runtime/assertions",
                        "/runtime/actions",
                        "/request/actions",
                    ]
                    .iter()
                    .any(|field| concerns(file, issue, field)))
        })
    }

    /// Relève ce que cette version ne fait pas encore.
    fn note(&mut self, scripts: &[Script], actions: &[Action]) {
        let found = [
            (
                Ignored::Scripts,
                model::active(scripts).any(|script| !script.code.trim().is_empty()),
            ),
            (Ignored::Actions, model::active(actions).next().is_some()),
        ];
        let found = found.into_iter().filter(|(_, is_found)| *is_found);
        self.ignored.extend(found.map(|(ignored, _)| ignored));
    }

    /// À appeler du niveau le plus éloigné au plus proche.
    fn declare(&mut self, origin: Origin, scope: &str, variables: &[Variable]) {
        for variable in model::active(variables) {
            let (is_secret, kind) = match &variable.content {
                VariableContent::Secret(kind) => (true, *kind),
                VariableContent::Value(value) => {
                    (false, value.selected().and_then(|value| value.kind))
                }
            };
            let declared = self.declared.entry(variable.name.to_string());
            let declared = declared.or_default();
            declared.is_secret |= is_secret;
            declared.kind = kind;
        }
        let vars = vars::from_model(variables, |name| self.secret(scope, name));
        let first = self.inputs.variables.len();
        self.inputs.declare(&origin, scope, variables, &vars);
        if self.vault.borrow().is_some() {
            for (rank, variable) in model::active(variables).enumerate() {
                if let VariableContent::Secret(kind) = variable.content {
                    self.pending_secrets.push(super::PendingSecret {
                        input: first + rank,
                        scope: scope.to_owned(),
                        name: variable.name.to_string(),
                        origin: origin.clone(),
                        kind,
                    });
                }
            }
        }
        self.scopes.add(origin, vars);
    }

    /// Après un refus du coffre, il n'est plus interrogé : la même question se poserait à chaque secret.
    fn secret(&self, scope: &str, name: &str) -> Option<Secret> {
        let mut refused = self.vault.borrow_mut();
        if refused.is_some() {
            return None;
        }
        match self.source.secret(scope, name) {
            Ok(secret) => secret,
            Err(error) => {
                *refused = Some(error);
                None
            }
        }
    }
}

/// Ce défaut change-t-il ce qui part ?
///
/// Une valeur en clair à côté de `secret: true` n'est pas lue : la variable est alors sans valeur, ce que l'envoi
/// signale déjà.
fn is_sent(file: &Value, issue: &Error) -> bool {
    let is_used = SENT.iter().any(|field| concerns(file, issue, field));
    is_used && issue.code != Code::ModelSecretValue
}

/// Ce défaut porte-t-il sur ce champ, sur ce qu'il contient, ou sur un bloc qui le contient ? Perdu en entier, ce bloc
/// emporte le champ. Sans position, c'est le fichier entier.
fn concerns(file: &Value, issue: &Error, field: &str) -> bool {
    let Some(path) = issue.params.get("path") else {
        return true;
    };
    let is_told = path.split('/').any(|key| TOLD.contains(&key));
    let is_inside = match below(field, path) {
        Some(rest) => !is_disabled(file, field, rest),
        None => below(path, field).is_some(),
    };
    is_inside && !is_told
}

/// Suite de `path` sous `block`, qui est lui-même ou le contient.
fn below<'p>(block: &str, path: &'p str) -> Option<&'p str> {
    let rest = path.strip_prefix(block)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// `rest`, `/3/value` par exemple, est-il un champ d'une ligne désactivée de cette liste ? Un paramètre de chemin
/// désactivé compte quand même : il empêche les suivants du même nom de servir.
fn is_disabled(file: &Value, list: &str, rest: &str) -> bool {
    let row = rest.strip_prefix('/').and_then(|rest| rest.split_once('/'));
    let rank = row.and_then(|(rank, _)| rank.parse::<usize>().ok());
    let row = rank.and_then(|rank| file.pointer(list)?.get(rank));
    list != "/http/params" && row.is_some_and(|row| row["disabled"] == true)
}

/// Nomme le fichier fautif, si l'erreur ne le fait pas déjà.
fn in_file(path: &RelPath, error: Error) -> Error {
    if error.params.contains_key("path") {
        return error;
    }
    let file = ("path", path.to_string());
    let position = |name| error.params.get(name).cloned();
    let named = match (position("line"), position("column")) {
        (Some(line), Some(column)) => {
            let params = [file, ("line", line), ("column", column)];
            Error::new(Code::RunDocumentLine, params)
        }
        _ => Error::new(Code::RunDocument, [file]),
    };
    named.caused_by(error)
}

/// Fichier d'un environnement voisin. `None` si ce nom ne peut pas être celui d'un fichier.
fn sibling(path: &RelPath, name: &str) -> Option<RelPath> {
    let file = path.parent().join(&format!("{name}.yml")).ok();
    file.filter(|_| !name.contains('/'))
}

fn parent_missing(child: &RelPath, name: &str) -> Error {
    let params = [("name", short(name)), ("child", stem(child).to_owned())];
    Error::new(Code::RunEnvironmentParent, params)
}

/// Un nom écrit dans un fichier peut faire 16 Mio, et chaque variable garde celui de son document. Aucun nom de
/// fichier n'est plus long que cela.
fn short(name: &str) -> String {
    name.chars().take(255).collect()
}

fn cycle(open: &[(RelPath, Environment, usize)], again: &RelPath) -> Error {
    let paths = open.iter().map(|(path, ..)| path);
    let members = paths.skip_while(|path| *path != again).chain([again]);
    let names: Vec<_> = members.map(stem).collect();
    Error::new(Code::RunEnvironmentCycle, [("names", names.join(" → "))])
}
