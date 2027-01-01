//! Types échangés avec la webview, les mêmes que dans `app/src/lib/api/types.ts` : un test compare chaque
//! déclaration (docs/06, section 8).

use iamapi_core::convert::Syntax;
use iamapi_core::error::{Code, Error};
use iamapi_core::view;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Type qu'`index.ts` écrit sur place, dans les arguments d'une commande, sans lui donner de nom.
macro_rules! unnamed {
    ($name:ident = $written:literal $(, $inner:ty)*) => {
        #[cfg(test)]
        impl ts_rs::TS for $name {
            type WithoutGenerics = Self;
            type OptionInnerType = Self;
            fn name(_: &ts_rs::Config) -> String {
                $written.to_owned()
            }
            fn inline(config: &ts_rs::Config) -> String {
                Self::name(config)
            }
            fn visit_generics(_visitor: &mut impl ts_rs::TypeVisitor) {
                $(_visitor.visit::<$inner>();)*
            }
        }
    };
}

macro_rules! wire {
    ($($item:item)*) => { $(
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        #[cfg_attr(test, derive(ts_rs::TS))]
        $item
    )* };
}

mod series;
pub use series::*;

wire! {
// ---- Identifiants et erreurs

#[derive(Eq, Hash, PartialOrd, Ord)]
pub struct CollectionId(pub String);

#[derive(Eq, Hash, PartialOrd, Ord)]
pub struct DocId(pub String);

#[derive(Eq, Hash)]
pub struct SendId(pub String);

#[derive(Eq, Hash)]
pub struct ResponseId(pub String);

#[derive(Eq, Hash)]
pub struct ViewId(pub String);

/// Reçu de la webview : à contrôler par [`iamapi_core::store::RelPath`] avant tout usage.
#[derive(Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(pub String);

/// Rejet de toute commande. Aucun paramètre ne porte de secret : voir `core::error`.
pub struct Failure {
    pub code: String,
    pub params: BTreeMap<String, String>,
    pub field: Option<String>,
}

// ---- Démarrage, réglages, session

pub struct Startup {
    pub version: String,
    pub language: Language,
    pub settings: Settings,
    pub session: Session,
    pub collections: Vec<Collection>,
    pub failures: Vec<Failure>,
}

#[derive(Copy)]
pub enum Language { Fr, En }

#[serde(default)]
pub struct Settings {
    pub language: LanguageChoice,
    pub theme: Theme,
    pub zoom: u16,
    pub temporary_tabs: bool,
    pub global_variables: String,
    pub timeout_ms: u32,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub verify_tls: bool,
    pub proxy: ProxySettings,
    /// Autorité ajoutée à celles du système, ou à leur place.
    pub certificate_authority: Option<CertificateAuthority>,
    pub client_certificates: Vec<CertificateSetting>,
}

#[derive(Default)]
pub struct CertificateAuthority {
    pub path: String,
    pub replaces_system: bool,
}

#[derive(Copy, Default)]
pub enum CertificateKind { #[default] Pem, Pkcs12 }

#[derive(Default)]
#[serde(default)]
pub struct CertificateSetting {
    pub id: String,
    /// `hôte`, ou un motif avec `*`, suivi au besoin de `:port`.
    pub domain: String,
    pub kind: CertificateKind,
    /// Le certificat en PEM, ou le fichier PKCS #12.
    pub certificate_path: String,
    /// Clé en PEM. Vide : elle est dans le même fichier.
    pub key_path: String,
    /// Lecture seule : la phrase de passe est au coffre.
    pub has_passphrase: bool,
    /// Saisie, pour `settings_save` seulement, et jamais rendue. `null` : inchangée ; vide : oubliée.
    pub passphrase: Option<String>,
    pub disabled: bool,
}

#[derive(Copy)]
pub enum LanguageChoice { System, Fr, En }

#[derive(Copy)]
pub enum Theme { Dark, Light, System }

#[serde(default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: Option<u16>,
    pub username: String,
    pub has_password: bool,
    pub method: ProxyAuth,
    pub bypass: Vec<String>,
    pub script: String,
}

pub enum ProxyMode { System, Off, Manual, Script }

pub enum ProxyProtocol { Http, Https, Socks4, Socks5 }

/// Sans effet en SOCKS. NTLM et Negotiate sans nom : la session ouverte sur ce poste.
#[derive(Copy, Default)]
pub enum ProxyAuth { #[default] Basic, Digest, Ntlm, Negotiate }

pub struct Session {
    pub tabs: Vec<Tab>,
    pub active: Option<DocId>,
    pub expanded: BTreeMap<CollectionId, Vec<RelPath>>,
    pub tree_width: Option<f64>,
    pub response_position: ResponsePosition,
    pub request_share: [f64; 2],
    pub response_format: ResponseFormat,
}

pub struct Tab {
    pub doc: DocId,
    pub collection: Option<CollectionId>,
    pub path: Option<RelPath>,
    pub name: String,
    pub method: String,
    pub temporary: bool,
}

pub enum ResponsePosition { Right, Bottom }

#[derive(Copy, Eq)]
pub enum ResponseFormat { Pretty, Raw }

// ---- Collections et arbre

/// Ce que l'utilisateur a permis aux scripts d'une collection, jusqu'à la fermeture de l'application.
#[derive(Copy, Eq)]
pub enum ScriptAccess { Off, On, Modules }

/// Un serveur accepté, masqué. `scope` : la portée du secret `name`, ou l'un des accords de [`crate::given`].
pub struct AllowedServer { pub scope: String, pub name: String, pub server: String }

pub struct Collection {
    pub scripts: ScriptAccess,
    pub id: CollectionId,
    pub name: String,
    pub root: String,
    pub allowed_files: Vec<String>,
    /// Certificats et clés de signature d'ailleurs, à afficher. `filesForget` les retire avec `certificate`.
    pub allowed_certificates: Vec<String>,
    pub state: CollectionState,
    pub environments: Vec<Environment>,
    pub environment: Option<RelPath>,
}

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum CollectionState {
    Loading,
    Ready,
    Unreachable { failure: Failure },
    Copied { original: String, verified: bool, candidates: Vec<String> },
    Renewed { secrets: Vec<SecretPlace> },
}

pub struct SecretPlace {
    pub name: String,
    pub scope: String,
}

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum CopyAnswer {
    Share,
    Copy,
    Moved { from: u16 },
}

pub struct Environment {
    pub path: RelPath,
    pub name: String,
    pub color: Option<String>,
    pub address: Option<String>,
    pub protected: bool,
    pub failure: Option<Failure>,
}

pub struct TreeNode {
    pub path: RelPath,
    pub depth: u16,
    pub name: String,
    pub kind: NodeKind,
    pub method: String,
    pub address: String,
    pub failure: Option<Failure>,
}

pub enum NodeKind { Folder, Http, Graphql, Grpc, Websocket, Script, App, Unknown }

#[derive(Copy)]
pub enum NewItem { Request, Folder, Environment }

// ---- Documents et brouillons

pub struct Doc {
    pub id: DocId,
    pub collection: Option<CollectionId>,
    pub path: Option<RelPath>,
    pub kind: DocKind,
    pub name: String,
    pub content: Content,
    pub revision: u32,
    pub base: Option<String>,
    pub state: DocState,
    pub issues: Vec<Failure>,
}

pub struct Draft {
    pub state: DocState,
    pub issues: Vec<Failure>,
}

#[derive(Copy, Eq)]
pub enum DocKind { Request, Folder, Collection, Environment }

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Content {
    Value {
        #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
        value: serde_json::Value,
    },
    Unreadable { failure: Failure },
    Text { text: String },
}

#[derive(Copy, Eq)]
pub enum DocState { Saved, Draft, Conflict, Deleted }

pub struct Comparison {
    pub mine: Side,
    pub disk: Side,
}

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Side {
    Text { text: String },
    Gone,
    Unreadable { failure: Failure },
}

// ---- Variables et coffre

pub struct VariableTarget(pub Option<RelPath>);

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Vault {
    Opening,
    Ready,
    Locked,
    Unavailable { failure: Failure, can_create: bool },
}

pub struct Variable {
    pub name: String,
    pub value: Option<String>,
    pub written: Option<String>,
    pub secret: bool,
    pub missing: bool,
    pub origin: Origin,
    pub shadows: Vec<Origin>,
}

pub struct Origin {
    pub level: Level,
    pub name: String,
    pub path: Option<RelPath>,
}

#[derive(Copy, Eq)]
pub enum Level { Session, Request, Folder, Environment, Collection, Global }

// ---- Aperçu et envoi

pub struct Preview {
    pub method: String,
    pub address: String,
    pub headers: Vec<Header>,
    pub body_size: u64,
    pub body_failure: Option<Failure>,
    pub auth: Option<AppliedAuth>,
    pub proxy: Option<ProxyUse>,
    pub proxy_by_script: bool,
    pub missing: Vec<Missing>,
    pub writes: Vec<Write>,
    pub verify_tls: bool,
    pub ignored: Vec<Ignored>,
}

pub struct Header {
    pub name: String,
    pub value: String,
    pub masked: bool,
    pub origin: Option<Origin>,
}

pub struct AppliedAuth {
    pub kind: String,
    pub origin: Origin,
}

pub struct ProxyUse {
    pub address: String,
    pub from_collection: bool,
    pub allowed: bool,
}

pub struct Missing {
    pub name: String,
    pub secret: bool,
    pub origin: Option<Origin>,
    pub elsewhere: Vec<String>,
    pub used_in: Vec<Place>,
}

pub enum Place { Address, Headers, Auth, Body }

pub enum Ignored { Scripts, Assertions, Actions, ExternalSecrets }

pub struct InheritedSettings {
    pub timeout: InheritedNumber,
    pub follow_redirects: InheritedSwitch,
    pub max_redirects: InheritedNumber,
    pub encode_url: InheritedSwitch,
    pub forward_authorization_header: InheritedSwitch,
    pub omit_headers: Vec<OmittedHeader>,
}

pub struct InheritedNumber { pub value: u32, pub origin: Option<Origin> }

pub struct InheritedSwitch { pub value: bool, pub origin: Option<Origin> }

pub struct OmittedHeader { pub name: String, pub origin: Origin }

pub struct Token {
    pub state: TokenState,
    pub expires_at: Option<i64>,
    pub writes: Vec<Write>,
}

pub enum TokenState { None, Valid, Expired }

/// Ce qu'un environnement protégé fait confirmer.
pub struct Write {
    pub method: String,
    pub address: String,
}

#[derive(Copy)]
pub enum Phase { Authorize, Token, Dns, Connect, Proxy, Tls, Send, Wait, Download }

pub struct Check {
    pub name: String,
    pub failure: Option<String>,
}

/// Fonction de `console`, ou tableau de `bru.visualize`.
#[derive(Copy)]
pub enum ConsoleLevel { Log, Info, Debug, Warn, Error, Table }

pub struct ConsoleLine {
    pub level: ConsoleLevel,
    pub text: String,
}

pub struct Exchange {
    pub checks: Vec<Check>,
    pub journal: Vec<ConsoleLine>,
    /// Ses scripts ont préparé une page : `response_open_page`.
    pub page: bool,
    pub response: ResponseId,
    pub environment: Option<Environment>,
    pub sent_at: i64,
    pub method: String,
    pub address: String,
    pub sent: Vec<Header>,
    pub version: String,
    pub status: u16,
    pub reason: String,
    pub headers: Vec<Header>,
    pub discarded: usize,
    pub timings: Timings,
    pub remote: String,
    pub proxy: Option<String>,
    pub proxy_source: Option<ProxySource>,
    pub script_skipped: Option<Failure>,
    pub proxy_set_aside: bool,
    pub tls: Option<Tls>,
    /// Ce qui a répondu au défi du serveur, et à celui du proxy.
    pub login: Option<LoginUsed>,
    pub proxy_login: Option<LoginUsed>,
    /// Certificat client que le serveur a reçu.
    pub client_certificate: Option<SentCertificate>,
    /// Le serveur a refusé sans avoir demandé le certificat prévu pour lui : il n'est pas parti.
    pub certificate_unasked: Option<Failure>,
    pub redirects: Vec<Redirect>,
    pub wire_size: u64,
    pub size: u64,
    pub content_type: Option<String>,
    pub body: BodyKind,
    pub end_unconfirmed: bool,
}

#[derive(Copy)]
pub enum ProxySource { Chosen, Environment, System, Script, Detected }

pub struct Timings {
    pub dns: Option<u64>,
    pub connect: u64,
    pub proxy: Option<u64>,
    pub tls: Option<u64>,
    pub send: u64,
    pub wait: u64,
    pub download: u64,
    pub total: u64,
}

pub struct Tls {
    pub version: String,
    pub cipher: Option<String>,
    pub ignored: Option<Failure>,
}

/// `address` : celle qui a répondu par ce statut.
pub struct Redirect {
    pub status: u16,
    pub address: String,
    pub removed: Vec<String>,
}

/// `protocol` : `Digest`, `NTLM` ou `Kerberos`. `is_fallback` : NTLM faute de ticket Kerberos.
pub struct LoginUsed {
    pub protocol: String,
    pub is_fallback: bool,
}

pub struct SentCertificate {
    pub subject: String,
    /// SHA-256.
    pub fingerprint: String,
}

pub enum BodyKind { Empty, Json, Xml, Html, Text, Image, Binary }

// ---- Lire une réponse

pub struct ResponseView {
    pub id: ViewId,
    pub format: ResponseFormat,
    pub failure: Option<Failure>,
    pub rows: usize,
    pub whole: bool,
    pub masked: bool,
}

pub struct Row {
    pub text: String,
    pub line: u32,
    pub fold: Option<Fold>,
}

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum Fold {
    Open,
    Closed { lines: u32 },
}

#[derive(Copy)]
pub struct RowPlace {
    pub row: usize,
    pub start: usize,
}

pub struct Match {
    pub index: usize,
    pub total: usize,
    pub capped: bool,
    pub row: usize,
    pub start: usize,
    pub length: usize,
    pub rows: usize,
}

// ---- Cookies

pub struct CookieKey {
    pub domain: String,
    pub path: String,
    pub name: String,
}

pub struct Cookie {
    pub key: CookieKey,
    pub value: Option<String>,
    pub expires_at: Option<i64>,
    pub host_only: bool,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<SameSite>,
}

pub enum SameSite { Strict, Lax, None }

// ---- Imports

#[derive(Eq)]
pub struct ImportId(pub String);

pub struct ImportPlan {
    pub id: ImportId,
    pub kind: ImportKind,
    pub name: String,
    pub requests: u32,
    pub secrets: Vec<SecretPlace>,
    pub lines: Vec<ImportLine>,
}

pub enum ImportKind { PostmanCollection, PostmanEnvironment }

pub struct ImportLine {
    pub source: String,
    pub request: bool,
    pub status: ImportStatus,
    pub target: Option<RelPath>,
    pub renamed: bool,
    pub reasons: Vec<Failure>,
}

pub enum ImportStatus { Converted, Degraded, Ignored }

pub struct ImportResult {
    pub collection: CollectionId,
    pub lines: Vec<ImportLine>,
}

pub struct CurlImport {
    pub doc: Doc,
    pub lines: Vec<ImportLine>,
}

// ---- Événements

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum AppEvent {
    CollectionChanged { collection: Collection },
    TreeChanged { collection: CollectionId },
    DocChanged { doc: Doc },
    VariablesChanged { collection: CollectionId },
    VaultChanged { vault: Vault },
    SendProgress { send: SendId, phase: Phase, at: f64 },
    SendQuestion { send: SendId, request: String, names: Vec<String> },
    SeriesEntry { send: SendId, entry: SeriesEntry },
    ImportProgress { plan: ImportId, written: usize, total: usize },
    BackgroundFailure { failure: Failure },
    Closing { rank: u32 },
}
}

#[derive(Deserialize)]
pub struct BodySyntax(pub Syntax);
unnamed!(BodySyntax = "'json' | 'xml'");

#[derive(Deserialize)]
pub struct Passage {
    pub from: RowPlace,
    pub to: RowPlace,
}
unnamed!(Passage = "{ from: RowPlace; to: RowPlace }", RowPlace);

impl From<ResponseFormat> for view::ResponseFormat {
    fn from(format: ResponseFormat) -> Self {
        match format {
            ResponseFormat::Pretty => Self::Pretty,
            ResponseFormat::Raw => Self::Raw,
        }
    }
}

impl From<view::ResponseFormat> for ResponseFormat {
    fn from(format: view::ResponseFormat) -> Self {
        match format {
            view::ResponseFormat::Pretty => Self::Pretty,
            view::ResponseFormat::Raw => Self::Raw,
        }
    }
}

impl From<view::Row> for Row {
    fn from(row: view::Row) -> Self {
        Self {
            text: row.text,
            line: row.line,
            fold: row.fold.map(|fold| match fold {
                view::Fold::Open => Fold::Open,
                view::Fold::Closed { lines } => Fold::Closed { lines },
            }),
        }
    }
}

impl From<RowPlace> for view::RowPlace {
    fn from(RowPlace { row, start }: RowPlace) -> Self {
        Self { row, start }
    }
}

impl From<view::Match> for Match {
    fn from(found: view::Match) -> Self {
        Self {
            index: found.index,
            total: found.total,
            capped: found.capped,
            row: found.row,
            start: found.start,
            length: found.length,
            rows: found.rows,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: LanguageChoice::System,
            theme: Theme::Dark,
            zoom: 100,
            temporary_tabs: true,
            global_variables: String::new(),
            timeout_ms: 30_000,
            follow_redirects: true,
            max_redirects: 5,
            verify_tls: true,
            proxy: ProxySettings::default(),
            certificate_authority: None,
            client_certificates: Vec::new(),
        }
    }
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mode: ProxyMode::System,
            protocol: ProxyProtocol::Http,
            host: String::new(),
            port: None,
            username: String::new(),
            has_password: false,
            method: ProxyAuth::Basic,
            bypass: Vec::new(),
            script: String::new(),
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            expanded: BTreeMap::new(),
            tree_width: None,
            response_position: ResponsePosition::Right,
            request_share: [50.0, 50.0],
            response_format: ResponseFormat::Pretty,
        }
    }
}

impl Failure {
    /// Code propre à l'application, `ui.…`. Un test vérifie que chacun a ses textes.
    pub fn ui(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            params: BTreeMap::new(),
            field: None,
        }
    }

    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.params.insert(name.to_owned(), value.into());
        self
    }

    pub fn on(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    /// `message` : écrit par nous, jamais par une bibliothèque.
    pub fn internal(message: &str) -> Self {
        Self::ui("ui.internal").with("message", message)
    }
}

/// Seul endroit où une erreur du cœur devient un rejet. [`crate::fields`] y ajoute le champ que seul le document dit.
impl From<&Error> for Failure {
    fn from(error: &Error) -> Self {
        let params = error.params.iter();
        let code = match error.code {
            // Interrompue parce que plus personne ne l'attend.
            Code::ViewCancelled | Code::StoreCancelled => "ui.cancelled",
            code => code.as_str(),
        };
        let mut failure = Self {
            code: code.to_owned(),
            params: params
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
            field: error.field.clone(),
        };
        if failure.code.starts_with("model.") {
            failure.field = failure.params.get("path").cloned();
        }
        failure
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::from(&error)
    }
}
