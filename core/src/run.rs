//! D'un fichier de la collection à la réponse : ce dont une requête dépend, sa résolution, son envoi.
//!
//! - **Tout est lu une fois, puis figé.** [`Context::load`] lit la requête, ses dossiers, la collection,
//!   l'environnement et ses parents, et les secrets déclarés. Changer un fichier ou d'environnement pendant un
//!   envoi n'y touche plus.
//! - **Rien d'illisible ne part en silence.** Un parent que le modèle n'a pas su lire refuse l'envoi en nommant
//!   son fichier ; ce que cette version ne fait pas encore figure dans [`Prepared::ignored`].
//! - **Un coffre fermé ne gêne que les requêtes qui s'en servent.** Son erreur attend dans [`Context`] que l'une
//!   de ses valeurs soit employée.
//!
//! - **Un secret externe est une variable sans valeur** jusqu'à ce que [`Context::fetch`] l'ait lu : résoudre et montrer une
//!   requête ne contacte jamais un coffre d'entreprise.
//!
//! Pour envoyer, dans cet ordre :
//! 0. après [`Context::load_with_external`], si [`Context::wanted`] rend des secrets externes, [`Context::fetch`] les lit,
//!    puis [`Context::prepare`] est à refaire ;
//! 1. [`Context::deliveries`] dit quel secret irait à quel serveur : sans l'accord de l'utilisateur, s'arrêter là ;
//! 2. [`Prepared::authorize`] demande ou reprend le jeton OAuth 2.0 s'il en faut un, le pose, et rend celui à garder ;
//! 3. [`Prepared::redactor`], pris après le jeton et avant le premier événement de l'envoi, connaît tous les secrets ;
//! 4. [`Prepared::send`] envoie. Masquer aussi les cookies et la signature de [`Event::Response`], puis
//!    [`Exchange::cookies`].

mod deliveries;
mod dotenv;
mod external;
mod hooks;
mod load;
pub(crate) use hooks::file_of;
pub use hooks::{
    Agreed, Call, Consent, Errand, Hooks, Outside, Played, Reached, Rewrite, Runs, Session,
};
#[cfg(test)]
pub(crate) mod tests;

pub use deliveries::{Delivery, SCRIPTS, TOKEN};

/// Environnement public de l’espace de travail. Aucune valeur n’est interprétée comme gabarit.
pub fn parse_globals(text: &str) -> Option<serde_json::Map<String, Value>> {
    if text.len() > 1 << 20 {
        return None;
    }
    let Value::Object(map) = crate::json::read(text).ok()? else {
        return None;
    };
    let valid = |name: &String| {
        crate::script::valid_name(name)
            && name != "process.env"
            && !name.starts_with("process.env.")
    };
    map.keys().all(valid).then_some(map)
}

use crate::cookies::Jar;
use crate::error::{Code, Error, Result};
use crate::external::Wanted;
use crate::model::{Folder, OpenCollection, Request, ValueType};
use crate::net::{self, Client, Event, Exchange};
use crate::oauth::{self, Open, Token};
use crate::request::{self, Chain, Defaults, Proxy, Recipient, Resolved};
use crate::store::RelPath;
use crate::vars::{self, Document, Listed, Origin, Scopes, Var, VarValue};
use crate::vault::{Redactor, Secret};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// Portée des secrets d'une requête jamais enregistrée, telle que [`Source::secret`] la reçoit. `run` ne connaît
/// pas le document ouvert : l'application, elle, range ces secrets sous `draft/<DocId>`.
pub const DRAFT: &str = "draft";

/// D'où viennent les documents et les secrets : brouillons et coffre pour l'application, fichiers et coffre pour
/// la commande.
pub trait Source {
    /// Version courante d'un fichier de la collection : `opencollection.yml`, `a/folder.yml`,
    /// `environments/Recette.yml`. `None` : ce fichier n'existe pas, ou la requête n'a pas de collection.
    ///
    /// Le nom d'un environnement se compare à la casse près, même sous Windows : `extends: recette` n'y trouve pas
    /// `Recette.yml`, dont les secrets sont rangés sous l'autre nom.
    fn document(&self, path: &RelPath) -> Result<Option<Value>>;

    /// Valeur d'un secret du coffre. `None` : sans valeur sur ce poste. `scope` : voir [`scope`] et [`DRAFT`].
    fn secret(&self, scope: &str, name: &str) -> Result<Option<Secret>>;
}

pub struct Target<'a> {
    /// Fichier de la requête. `None` : jamais enregistrée. Elle hérite alors de sa collection, si
    /// [`Source::document`] en rend une.
    pub path: Option<&'a RelPath>,
    /// Version courante de la requête.
    pub request: &'a Value,
    /// Fichier de l'environnement actif.
    pub environment: Option<&'a RelPath>,
}

/// Une requête et tout ce dont elle dépend, figés. Pas de `Debug` : il porte des secrets.
pub struct Context {
    pending_secrets: Vec<PendingSecret>,
    inputs: Option<hooks::Inputs>,
    touched: Touched,
    collection: OpenCollection,
    folders: Vec<(Document, Folder)>,
    request: Request,
    /// Portée de ses secrets.
    own_scope: String,
    scopes: Scopes,
    ignored: BTreeSet<Ignored>,
    /// Ce que les fichiers disent de chaque nom.
    declared: HashMap<String, Declared>,
    /// Secrets externes par nom, et l'environnement qui les déclare.
    externals: HashMap<String, (Origin, Wanted)>,
    /// L'appelant sait distinguer les secrets à lire de ceux à saisir.
    reads_external: bool,
    has_unserved_external: bool,
    /// Variables que peut citer l'emplacement d'un secret externe. `None` : aucun n'en cite.
    placing: Option<Scopes>,
    /// Tout ce qu'ont rendu les coffres externes, à masquer même si la requête n'en emploie qu'une partie.
    read: Vec<Secret>,
    /// Colonnes de la ligne de données en cours.
    row: BTreeSet<String>,
    /// Premier défaut de lecture qui changerait ce qui part.
    defect: Option<Error>,
    /// Pourquoi les secrets n'ont pas pu être lus : coffre verrouillé, collection copiée…
    vault: Option<Error>,
}

/// Déclaration d'une variable, tous niveaux réunis.
#[derive(Clone, Copy, Default)]
struct Declared {
    /// Secrète à un niveau au moins, même si un plus proche la redéclare sans le dire.
    is_secret: bool,
    /// Type donné par le niveau le plus proche.
    kind: Option<ValueType>,
}

/// Ce que des scripts ont changé dans la requête elle-même.
#[derive(Default)]
struct Touched {
    places: BTreeSet<vars::Place>,
    /// En minuscules.
    headers: BTreeSet<String>,
    /// Secrets que ces scripts ont pu y mettre.
    known: Vec<Secret>,
    /// Rien n'y est écrit, mais un script a choisi qu'elle parte (voir [`hooks::Session`]), ou comment : son serveur demande un accord.
    is_chosen: bool,
    /// Octets donnés pour corps. La requête porte un texte de même longueur, qu'ils remplacent une fois tout calculé.
    bytes: Option<Vec<u8>>,
}

struct PendingSecret {
    /// Rang parmi les variables que voient les scripts.
    input: usize,
    scope: String,
    name: String,
    origin: Origin,
    kind: Option<ValueType>,
}

impl Context {
    /// Après déverrouillage, garder les documents figés et les effets des scripts déjà joués.
    pub fn retry_vault(&mut self, source: &dyn Source) -> Result<()> {
        for pending in &self.pending_secrets {
            if let Some(secret) = source.secret(&pending.scope, &pending.name)? {
                let value = vars::given(secret.expose(), pending.kind, true);
                self.scopes.restore(&pending.origin, &pending.name, &value);
                if let Some(placing) = &mut self.placing {
                    placing.restore(&pending.origin, &pending.name, &value);
                }
                if let Some(inputs) = &mut self.inputs {
                    inputs.fill(pending.input, &secret, pending.kind);
                }
            }
        }
        self.pending_secrets.clear();
        self.vault = None;
        Ok(())
    }

    /// Sans lecteur de coffres externes, une référence employée refuse la préparation avec `external.unavailable`.
    pub fn load(source: &dyn Source, target: &Target) -> Result<Self> {
        load::load(source, target, false, false)
    }

    /// Variables que la requête peut employer. Pour un autre document, prendre `{}` comme requête et un chemin
    /// dans ce dossier, ou à la racine de la collection.
    pub fn variables(&self) -> Vec<Listed> {
        let mut listed = self.scopes.list();
        if !self.reads_external && !self.externals.is_empty() {
            listed.retain(|one| self.external(&one.name, &one.origin).is_none());
        }
        listed
    }

    /// Valeur que prend `{{nom}}`, accolades comprises. `None` : une variable y manque, ou il ne se résout pas. Elle peut être
    /// secrète : à ne montrer que sur un geste explicite.
    pub fn value(&self, placeholder: &str) -> Option<String> {
        let rendered = self.scopes.render(placeholder).ok()?;
        rendered.missing.is_empty().then_some(rendered.text)
    }

    fn declaration(&self, name: &str) -> Declared {
        self.declared.get(name).copied().unwrap_or_else(|| {
            let keys = vars::keys(name);
            let external = self.scopes.external(name).map(|(external, _)| external);
            let root = external.or(keys.first().map(|root| &**root));
            let whole = root.and_then(|root| self.declared.get(root));
            Declared {
                is_secret: whole.is_some_and(|whole| whole.is_secret),
                kind: None,
            }
        })
    }

    /// Variable d'exécution, plus forte que toutes les autres et littérale. Elle garde le type que les fichiers
    /// déclarent. Un nom déclaré secret le reste, à quelque niveau que ce soit, et `cred.password` l'est si `cred`
    /// l'est : sa valeur est masquée.
    pub fn define(&mut self, name: &str, value: &str) {
        let declared = self.declaration(name);
        let value = vars::given(value, declared.kind, declared.is_secret);
        self.lay(name.to_owned(), value, declared.kind);
    }

    /// Au-dessus de toutes les autres, où qu'un nom se lise : requête, scripts, emplacement d'un secret externe.
    fn lay(&mut self, name: String, value: VarValue, kind: Option<ValueType>) {
        if let Some(inputs) = &mut self.inputs {
            inputs.runtime(&name, &value, kind);
        }
        let var = Var { name, value };
        if let Some(placing) = &mut self.placing {
            placing.add(Origin::Runtime, vec![var.clone()]);
        }
        self.scopes.add(Origin::Runtime, vec![var]);
    }

    /// Valeurs publiques partagées, de priorité inférieure à la collection.
    pub fn add_globals(&mut self, values: &serde_json::Map<String, Value>) {
        use crate::script::{Content, Scope, Variable};
        let mut vars = Vec::with_capacity(values.len());
        for (name, value) in values {
            if let Some(inputs) = &mut self.inputs {
                inputs.variables.push(Variable {
                    scope: Scope::Global,
                    name: name.clone(),
                    value: Content::Literal(value.clone()),
                });
            }
            vars.push(Var {
                name: name.clone(),
                value: vars::VarValue::Literal(value.clone()),
            });
        }
        if let Some(placing) = &mut self.placing {
            placing.add(Origin::Global, vars.clone());
        }
        self.scopes.add(Origin::Global, vars);
    }

    fn chain(&self) -> Chain<'_> {
        Chain {
            collection: &self.collection,
            folders: &self.folders,
            request: &self.request,
        }
    }

    /// Requête telle qu'elle partirait, sans contacter personne. Les variables sans valeur y figurent, et une
    /// adresse vide y reste vide : seul l'envoi les refuse.
    pub fn prepare(&self, defaults: &Defaults) -> Result<Prepared> {
        if let Some(defect) = &self.defect {
            return Err(defect.clone());
        }
        let mut resolved = request::resolve(&self.chain(), &self.scopes, defaults)?;
        // Avant toute demande d'ouverture du coffre local ou de saisie d'une variable.
        if !self.reads_external
            && let Some(one) = resolved.missing.iter().find_map(|one| self.pending(one))
        {
            return Err(Error::new(
                Code::ExternalUnavailable,
                [("name", one.name.clone())],
            ));
        }
        // `net` lit lui-même ce proxy : son compte n'est dans aucun champ.
        if matches!(resolved.proxy, Proxy::System) {
            resolved.secrets.extend(net::system_secrets());
            resolved.secrets = request::distinct(resolved.secrets);
        }
        if let Some(error) = &self.vault
            && resolved.missing.iter().any(|one| self.needs_vault(one))
        {
            return Err(error.clone());
        }
        if !self.read.is_empty() {
            resolved.secrets.extend(self.read.iter().cloned());
            resolved.secrets = request::distinct(resolved.secrets);
        }
        if let Some(bytes) = &self.touched.bytes {
            resolved.body = request::Body::Bytes(bytes.clone());
        }
        if self.scopes.scripts_saw_secret {
            self.touched.mark(&mut resolved);
            resolved.secrets.extend(self.touched.carried(&resolved));
            resolved.secrets = request::distinct(resolved.secrets);
        }
        Ok(Prepared {
            resolved,
            ignored: self.ignored.iter().copied().collect(),
        })
    }
}

impl Touched {
    /// Ceux que la requête porte sans les nommer : un script les y a écrits.
    fn carried(&self, resolved: &Resolved) -> Vec<Secret> {
        let body = match &resolved.body {
            request::Body::Bytes(bytes) if !self.places.is_empty() => {
                String::from_utf8_lossy(bytes)
            }
            _ => "".into(),
        };
        let headers = resolved.headers.iter().map(|header| &*header.value);
        let texts: Vec<&str> = headers.chain([&*resolved.url, &*body]).collect();
        let is_in = |redactor: Redactor| texts.iter().any(|text| redactor.redact(text) != **text);
        if self.places.is_empty() || !is_in(Redactor::new(&self.known)) {
            return Vec::new();
        }
        let known = self.known.iter();
        let found = known.filter(|secret| is_in(Redactor::new([*secret])));
        found.cloned().collect()
    }

    /// Ce qu'un script a mis lui-même dans la requête compte comme ses variables : il a pu y mettre un secret.
    fn mark(&self, resolved: &mut Resolved) {
        let mut is_in_body = self.places.contains(&vars::Place::Body);
        let is_in_headers = self.places.contains(&vars::Place::Headers);
        for header in &mut resolved.headers {
            let is_written = self.headers.contains(&header.name.to_ascii_lowercase());
            let is_type = hooks::describes_body(&header.name, &resolved.body);
            header.sensitive |= is_written && !is_type;
            is_in_body |= is_written && is_type;
        }
        if is_in_body {
            resolved.body_servers.get_or_insert_with(Vec::new);
        }
        if is_in_headers {
            resolved.header_servers.get_or_insert_with(Vec::new);
        }
        if self.places.is_empty() && !self.is_chosen {
            return;
        }
        let mut servers = net::servers_of(&resolved.url, &resolved.headers);
        if self.places.is_empty() {
            // Un serveur tiré d'un secret ne se montre pas, donc ne s'accepterait jamais : celui que l'accord de ce secret couvre suffit.
            let redactor = Redactor::new(&resolved.secrets);
            servers.retain(|server| {
                let is_seen = redactor.redact(server) == **server;
                is_seen || !resolved.recipients.iter().any(|one| one.server == *server)
            });
        }
        let servers = servers.into_iter();
        resolved.recipients.extend(servers.map(|server| Recipient {
            name: String::new(),
            origin: Origin::Runtime,
            by_script: true,
            is_token: false,
            server,
            is_in_body,
            is_in_headers,
        }));
    }
}

/// Requête prête à partir. Pas de `Debug` : elle porte des secrets.
pub struct Prepared {
    pub resolved: Resolved,
    /// Demandé par les fichiers, hérité compris, et pas fait : à signaler avant l'envoi.
    pub ignored: Vec<Ignored>,
}

/// Ce que cette version lit sans s'en servir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ignored {
    Scripts,
    Assertions,
    Actions,
    /// Toujours là si un environnement en déclare. Qui appelle [`Context::fetch`] ne le montre que si
    /// [`Context::has_unserved_external`] est vrai.
    ExternalSecrets,
}

impl Prepared {
    /// Questions sans réponse, dans l’ordre des premières références actives.
    pub fn prompts(&self) -> impl Iterator<Item = &str> {
        self.resolved
            .missing
            .iter()
            .filter(|one| {
                !one.secret && one.name.starts_with('?') && !one.name[1..].trim().is_empty()
            })
            .map(|one| one.name.as_str())
    }

    /// Pose dans la requête le jeton OAuth 2.0 qu'elle attend, et le rend pour qu'il serve encore : `held` s'il est
    /// valable, sinon un nouveau. `None` : elle n'en demande pas. Refuse d'abord ce que [`Prepared::send`] refuserait,
    /// sans contacter personne.
    ///
    /// Un jeton se garde sous la clé de [`oauth::Grant::fingerprint`], à prendre avant : `resolved.grant` se vide ici.
    /// `events` ne reçoit que ce qui concerne le jeton, sans aucune valeur d'en-tête. Abandonner ce futur, ou une
    /// erreur, laisse la requête comme elle était : elle ne partira pas sans jeton.
    pub async fn authorize(
        &mut self,
        client: &Client,
        held: Option<&Token>,
        open: Open<'_>,
        events: &(dyn Fn(Event) + Send + Sync),
    ) -> Result<Option<Token>> {
        self.check()?;
        let Some(grant) = self.resolved.grant.clone() else {
            return Ok(None);
        };
        let token = oauth::obtain(client, &grant, held, open, events).await;
        let token = token.map_err(|error| self.masked(error))?;
        grant.place(&token, &mut self.resolved)?;
        Ok(Some(token))
    }

    /// Masque les secrets de cet envoi, partout où ils ressortiraient : événements, en-têtes et corps reçus.
    pub fn redactor(&self) -> Redactor {
        Redactor::new(&self.resolved.secrets)
    }

    /// Refuse d'abord une variable sans valeur, sans contacter personne. Pour envoyer quand même, à la demande de
    /// l'utilisateur : [`Client::send`] avec [`Prepared::resolved`].
    ///
    /// `jar` : cookies de la collection, lus et complétés à chaque étape. L'erreur est masquée, mais pas d'un cookie que
    /// le serveur aurait mis dans un nom d'hôte. [`Exchange`] et les événements sont bruts : les passer à
    /// [`Prepared::redactor`].
    pub async fn send(
        &self,
        client: &Client,
        jar: Option<&Jar>,
        events: &(dyn Fn(Event) + Send + Sync),
    ) -> Result<Exchange> {
        self.check()?;
        let sent = client.send(&self.resolved, jar, events).await;
        sent.map_err(|error| self.masked(error))
    }

    /// Ce que [`Prepared::authorize`] et [`Prepared::send`] refusent avant tout contact : une variable sans valeur, une adresse vide.
    pub fn check(&self) -> Result<()> {
        let Resolved { missing, url, .. } = &self.resolved;
        if !missing.is_empty() {
            let names = [("names", request::names(missing))];
            return Err(Error::new(Code::RequestMissingVariables, names));
        }
        if url.is_empty() {
            return Err(Error::new(Code::RequestUrlHost, []));
        }
        Ok(())
    }

    /// Un hôte ou un nom de fichier peut venir d'un secret, et `net` ne le sait pas.
    fn masked(&self, mut error: Error) -> Error {
        let redactor = self.redactor();
        for value in error.params.values_mut() {
            *value = redactor.redact(value).into_owned();
        }
        error
    }
}

/// Document auquel un secret appartient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Collection,
    Environment,
    Folder,
    Request,
}

/// Portée d'un secret dans le coffre. `path` : fichier de l'environnement ou de la requête, ou le dossier
/// lui-même ; sans effet pour la collection.
///
/// Une valeur déjà rangée n'est retrouvée que par le même texte : ne pas changer cette forme. Elle ne dépend pas
/// du système, un [`RelPath`] s'écrivant partout avec `/`.
pub fn scope(kind: ScopeKind, path: &RelPath) -> String {
    match kind {
        ScopeKind::Collection => "collection".to_owned(),
        ScopeKind::Environment => format!("environment/{}", stem(path)),
        ScopeKind::Folder => format!("folder/{path}"),
        ScopeKind::Request => format!("request/{path}"),
    }
}

/// Nom du fichier sans son extension : celui d'un environnement, pour Bruno aussi.
fn stem(path: &RelPath) -> &str {
    let name = path.name();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}
