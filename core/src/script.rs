//! Scripts JavaScript, dans un processus à part (D-SCR-01).
//!
//! - **Un seul endroit évalue du JavaScript** (D-SAFE-02) : `child::engine`, dans l'enfant. Scripts, tests et assertions
//!   passent tous par [`Runner::run`]. Le script qui choisit le proxy (PAC) a son propre enfant et sa propre entrée, `chooser` et
//!   `child::pac` : il ne voit rien de ce que voient les autres.
//! - **L'enfant n'a aucun pouvoir.** C'est ce même exécutable, relancé par [`Runner`] et reconnu par [`serve_if_child`]. Il n'ouvre ni
//!   fichier ni connexion : il demande au parent, qui lit les modules de la collection et confie les envois à [`Host`]. Il borne
//!   lui-même sa mémoire avant de lire son premier message.
//! - **Le parent a le dernier mot.** Le délai et l'annulation abandonnent le futur de [`Runner::run`] : les envois en cours s'arrêtent,
//!   l'enfant est tué sans être attendu, et le script suivant en reçoit un neuf. Tout ce que dit l'enfant est contrôlé.
//! - **Un script, un moteur neuf** (D-SCR-03). Rien ne passe d'un script au suivant, sauf ce que rapporte [`Outcome`] et que
//!   l'appelant redonne.
//! - **Accès aux secrets.** L’appelant décide des valeurs remises au moteur et des envois acceptés par [`Host`].
//!   Voir [`crate::run::Hooks`] pour ceux d'un envoi.

mod child;
mod chooser;
mod modules;
mod named;
mod page;
mod parent;
mod place;
mod relay;
mod report;
#[cfg(test)]
mod tests;
mod wire;

pub use child::serve_if_child;
pub(crate) use chooser::{Chooser, Visit};
pub(crate) use modules::mention;
pub use page::Page;
pub use parent::Runner;
pub(crate) use relay::too_large;

use crate::error::{Error, Result};
use crate::i18n::Lang;
use crate::json;
use crate::store::RelPath;
use crate::vault::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

/// Notre choix : Bruno 4.4.0 n'a pas de limite, il attend le script sans fin.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// Corps le plus grand remis à un script, en octets.
pub const MAX_BODY: usize = 16 << 20;
/// Journal : octets et lignes. Autant, à part, pour les tests et leurs noms : un journal plein n'en fait perdre aucun.
pub const MAX_JOURNAL: usize = 1 << 20;
pub const MAX_LINES: usize = 10_000;
/// Octets des valeurs secrètes écrites par un script. Préparer leur masquage a un coût, voir `MAX_COOKIES` de `net` : au-delà, plus rien de
/// ce qu'il dit n'est montré.
pub(crate) const MAX_SECRETS: usize = 64 << 10;
/// Envois et minuteries en attente, réunis.
pub const MAX_PENDING: usize = 256;
/// Nom, message ou pile d'une erreur, en octets. Au-delà, « … » seul : coupé, un secret ne se reconnaîtrait plus.
const MAX_MESSAGE: usize = 64 << 10;
/// Caractères d'un nom cité par une erreur. Au-delà, « … » seul, de même.
const MAX_NAME: usize = 200;

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

pub(crate) fn cited(name: &str) -> String {
    let is_short = name.chars().nth(MAX_NAME).is_none();
    if is_short { name } else { "…" }.to_owned()
}

/// Un script et tout ce qu'il voit. Pas de `Debug`, ici ni dans les types qui suivent : ils portent des secrets.
pub struct Job {
    pub script: Script,
    /// Dossier de la collection, seul endroit où `require` cherche.
    pub root: Option<PathBuf>,
    pub collection: String,
    pub environment: Option<String>,
    /// Dans l'ordre où [`crate::vars::Scopes::add`] les recevrait : à portée égale, la dernière gagne.
    pub variables: Vec<Variable>,
    pub request: Request,
    /// `None` avant l'envoi : `res` n'existe pas.
    pub response: Option<Response>,
    /// Autres valeurs à masquer dans [`Outcome`], en plus des variables secrètes.
    pub secrets: Vec<Secret>,
    /// Durée totale, attentes comprises.
    pub timeout: Duration,
    /// Langue des erreurs que le script peut lire.
    pub lang: Lang,
}

/// Un script tel que l'utilisateur l'a écrit.
#[derive(Clone)]
pub struct Script {
    pub origin: Origin,
    /// Fichier qui le contient. Ses lignes se comptent à partir du début du script, pas de ce fichier.
    pub file: RelPath,
    pub code: String,
}

/// Niveau d'où vient un script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Collection,
    Folder,
    Request,
}

pub struct Variable {
    pub scope: Scope,
    pub name: String,
    pub value: Content,
}

/// Noms secrets de ces variables. Une partie d'un secret, `cred.password`, l'est aussi.
pub(crate) struct SecretNames<'v>(HashSet<&'v str>);

pub(crate) fn secret_names(variables: &[Variable]) -> SecretNames<'_> {
    let secret = |one: &&Variable| matches!(one.value, Content::Secret(..) | Content::Missing);
    let names = variables.iter().filter(secret).map(|one| &*one.name);
    SecretNames(names.collect())
}

impl SecretNames<'_> {
    pub fn has(&self, name: &str) -> bool {
        let mut roots = name.match_indices('.').take_while(|(at, _)| *at <= 255);
        self.0.contains(name) || roots.any(|(at, _)| self.0.contains(&name[..at]))
    }
}

/// De la plus forte à la plus faible, comme [`crate::vars::Origin`]. Les dossiers n'en font qu'une, comme dans Bruno.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Scope {
    Runtime,
    Request,
    Folder,
    Environment,
    Collection,
    Global,
}

/// Voir [`crate::vars::VarValue`].
pub enum Content {
    /// Texte d'un fichier : ses `{{…}}` sont substitués quand le script le lit.
    Template(String, Option<crate::model::ValueType>),
    /// Écrite par un script ou venue d'un serveur.
    Literal(Value),
    Secret(Secret, Option<crate::model::ValueType>),
    /// Secret déclaré, sans valeur sur ce poste. Le script lit `undefined`.
    Missing,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExecutionMode {
    #[default]
    Cli,
    Standalone,
}

/// Requête avant l'envoi, telle qu'écrite, `{{…}}` compris, ou telle qu'envoyée pour un script d'après.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub name: String,
    pub tags: Vec<String>,
    pub auth_mode: Option<String>,
    pub execution_mode: ExecutionMode,
    pub raw_response: bool,
    pub assertion_results: Vec<Value>,
    /// Rang de l'itération, à partir de 0, et leur nombre. `None` : un envoi seul.
    pub iteration: Option<(usize, usize)>,
    /// Objet JSON : la ligne de données, telle que les scripts d'avant l'ont laissée.
    pub iteration_data: Option<String>,
    pub method: String,
    pub url: String,
    /// `Content-Type` compris, même s'il ne vient que du mode du corps : comme chez Bruno, c'est lui qui fait lire ce corps comme du JSON.
    pub headers: Vec<(String, String)>,
    /// Paramètres du chemin, `:id`.
    pub path_params: Vec<(String, String)>,
    /// Un texte, ou la liste des champs d'un formulaire. `null` : aucun.
    pub body: Value,
    /// En millisecondes.
    pub timeout: Option<u64>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Response {
    pub status: u16,
    pub reason: String,
    pub url: String,
    /// Sous les noms qu'a écrits le serveur.
    pub headers: Vec<(String, String)>,
    /// Au-delà de [`MAX_BODY`], d'après sa longueur ou `body_size`, le script lève une erreur en le lisant : inutile alors de le donner.
    pub body: String,
    /// Voir [`Incoming::bytes`].
    pub bytes: Option<String>,
    pub body_size: u64,
    /// Ligne de statut et en-têtes.
    pub head_size: u64,
    /// En millisecondes.
    pub duration: u64,
}

/// Envoi demandé par `bru.sendRequest`. Ses textes sont littéraux : un `{{nom}}` y reste tel quel. Voir [`Outgoing::resolve`].
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outgoing {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    /// `body` est en base64 : des octets, pas un texte.
    #[serde(default)]
    pub is_base64: bool,
    /// En millisecondes.
    pub timeout: Option<u64>,
}

/// Réponse à un [`Outgoing`]. Voir [`Incoming::send`].
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Incoming {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    /// Octets reçus, en base64, quand `body`, relu en UTF-8, ne les rend pas : une image, un texte en ISO-8859-1.
    pub bytes: Option<String>,
    /// Adresse où une redirection a mené. Toujours là pour une requête appelée par `bru.runRequest`.
    pub moved_to: Option<String>,
}

/// Ce qu'un script demande au bocal de la collection. Une adresse désigne les cookies qu'un envoi vers elle porterait.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub enum CookieCall {
    List { url: String },
    Save { url: String, cookies: Vec<Cookie> },
    Remove { url: String, name: String },
    Empty { url: String },
    Clear {},
}

/// Cookie lu ou écrit par un script, sous les noms de Bruno.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Cookie {
    pub key: String,
    pub value: String,
    /// Sans point devant. `None` en écriture : l'hôte de l'adresse, et lui seul.
    pub domain: Option<String>,
    pub path: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub host_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
    /// En millisecondes depuis 1970. `None` : jusqu'à la fermeture de l'application.
    pub expires: Option<i64>,
}

/// Ce qu'un script obtient de l'extérieur. Abandonner le futur doit arrêter l'envoi, comme pour [`crate::net::Client::send`].
///
/// `request` vient d'un script, donc parfois d'un inconnu : c'est ici que se décide à quels hôtes il peut parler (D-SEC-07).
pub trait Host: Sync {
    fn send(&self, request: Outgoing) -> impl Future<Output = Result<Incoming>> + Send;

    /// Le chemin vient de l’enfant. Seul un hôte autorisé à lire et envoyer une requête peut le résoudre. `written` : ce que le script a
    /// écrit jusqu'ici.
    fn run_request(
        &self,
        _path: String,
        _written: Vec<Change>,
    ) -> impl Future<Output = Ran> + Send {
        let refused = Err(Error::new(crate::error::Code::ScriptRestricted, []));
        std::future::ready(Ran::from(refused))
    }

    /// Le script attend la réponse sans rendre la main. Peut poser une question.
    fn cookies(&self, _call: CookieCall) -> impl Future<Output = Ran> + Send {
        let refused = Err(Error::new(crate::error::Code::ScriptRestricted, []));
        std::future::ready(Ran::from(refused))
    }

    /// Range cette valeur au coffre, à la place du secret que voit [`Job::variables`] sous ce nom, ou l'efface. Le script attend.
    fn keep(&self, _name: String, _value: Option<Secret>) -> impl Future<Output = Ran> + Send {
        let refused = Err(Error::new(crate::error::Code::ScriptRestricted, []));
        std::future::ready(Ran::from(refused))
    }

    /// Temps passé à attendre l'utilisateur, question en cours comprise. Il ne compte pas dans [`Job::timeout`].
    fn waited(&self) -> Duration {
        Duration::ZERO
    }
}

/// Réponse à ce qu'un script demande.
pub enum Answered {
    Response(Incoming),
    /// Un script de la requête appelée a demandé qu'elle ne parte pas.
    Skipped,
    /// Ceux qu'il lit, ou vient d'écrire.
    Cookies(Vec<Cookie>),
    /// Le secret est au coffre, ou n'y est plus.
    Kept,
}

/// Ce que rapporte un envoi, une requête jouée par `bru.runRequest`, ou le bocal. Pas de `Debug`.
pub struct Ran {
    pub answer: Result<Answered>,
    /// Ce que ses scripts ont changé parmi les variables que voit le script appelant.
    pub changes: Vec<Change>,
    /// Ce que la réponse et ces variables peuvent répéter.
    pub secrets: Vec<Secret>,
}

impl From<Result<Incoming>> for Ran {
    fn from(answer: Result<Incoming>) -> Self {
        Self {
            answer: answer.map(Answered::Response),
            changes: Vec::new(),
            secrets: Vec::new(),
        }
    }
}

/// Ce que laisse un script, même arrêté en route. Tout ce qui s'affiche est déjà masqué ; `variables`, `request` et `body` ne le sont pas.
#[derive(Default)]
pub struct Outcome {
    /// Ce qui a arrêté le script. Ses changements d'avant restent, sauf si l'enfant a été tué.
    pub failure: Option<Failure>,
    /// Promesses rejetées que personne n'attendait : un `await` oublié. Le script a continué.
    pub rejections: Vec<Failure>,
    /// Dans l'ordre des appels à `test`.
    pub tests: Vec<Test>,
    pub journal: Vec<Line>,
    /// À dire à l'utilisateur : journal coupé, langue sans effet.
    pub notices: Vec<Error>,
    pub variables: Vec<Change>,
    /// À masquer aussi dans les scripts suivants, même si le cookie ou l'en-tête a été retiré.
    pub(crate) protected: Option<Vec<Secret>>,
    pub request: Changes,
    /// Corps que `res.setBody` met à la place de celui reçu.
    pub body: Option<Value>,
    /// Page à montrer, au lieu de celle d'un script d'avant.
    pub page: Option<Page>,
    /// Modules de la collection qu'il a chargés : leur place, et leur texte.
    pub(crate) modules: Vec<(RelPath, String)>,
}

impl Outcome {
    /// Arrêt, promesse rejetée que personne n'attendait, ou test en échec.
    pub fn has_failed(&self) -> bool {
        let has_failed_test = self.tests.iter().any(|test| test.failure.is_some());
        self.failure.is_some() || !self.rejections.is_empty() || has_failed_test
    }

    /// Ce que le script demande est refusé après coup.
    pub(crate) fn refused(origin: Origin, error: Error) -> Self {
        let failure = Failure {
            origin,
            error,
            message: String::new(),
            trace: Vec::new(),
            excerpt: Vec::new(),
        };
        Self {
            failure: Some(failure),
            ..Self::default()
        }
    }
}

pub struct Failure {
    pub origin: Origin,
    /// `script.exception`, ou la limite atteinte.
    pub error: Error,
    /// Nom et message de l'exception ; vide pour une limite.
    pub message: String,
    /// Du plus profond au plus haut, sans ce qui n'est pas à l'utilisateur. Après un `await`, QuickJS ne sait plus qui appelait.
    pub trace: Vec<Frame>,
    /// Lignes autour de la première position, avec leur numéro.
    pub excerpt: Vec<(u32, String)>,
}

/// À partir de 1. `file` : le script lui-même, ou un module de la collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub file: RelPath,
    pub line: u32,
    pub column: u32,
}

pub struct Test {
    pub name: String,
    pub failure: Option<Failure>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub level: Level,
    pub text: String,
}

/// Fonction de `console` ou tableau produit par `bru.visualize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Log,
    Info,
    Debug,
    Warn,
    Error,
    Table,
}

/// Variable écrite ou supprimée (`None`). Sa valeur est littérale.
#[derive(Clone)]
pub struct Change {
    pub scope: Scope,
    pub name: String,
    pub value: Option<Value>,
    /// Un niveau déclare ce nom secret : à ranger au coffre, jamais dans un fichier.
    pub secret: bool,
}

pub(crate) fn sensitive(value: &Value, hidden: &impl Fn(&str) -> bool) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|v| sensitive(v, hidden)),
        Value::Object(entries) => entries.iter().any(|(key, value)| {
            crate::convert::is_telling(key) || hidden(key) || sensitive(value, hidden)
        }),
        Value::String(text) => text.contains("PRIVATE KEY-----") || hidden(text),
        Value::Number(n) => hidden(&n.to_string()),
        _ => false,
    }
}

/// Seulement ce que le script a changé : le reste garde ses `{{…}}`. Sa forme sérialisée est celle des messages de l'enfant.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Changes {
    pub method: Option<String>,
    pub url: Option<String>,
    /// `None` : retiré, même s'il ne devait être ajouté qu'à l'envoi.
    pub headers: Vec<(String, Option<String>)>,
    /// `Some(null)` : plus de corps.
    #[serde(
        serialize_with = "wire::as_text",
        deserialize_with = "wire::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub body: Option<Value>,
    /// Au lieu de `body` : des octets, en base64.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<String>,
    /// En millisecondes ; zéro : sans limite.
    pub timeout: Option<u64>,
    pub max_redirects: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub raw_response: bool,
    /// En entier, si le script l'a changée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iteration_data: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_request: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stop_execution: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_request: Option<crate::series::Next>,
}
