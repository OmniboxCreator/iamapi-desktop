//! Quel secret va à quel serveur (D-SEC-07). L'adresse est choisie par la collection, qu'un `git pull` change ; le secret vient de ce
//! poste. L'appelant n'envoie qu'avec l'accord de l'utilisateur pour ce couple.

use super::Header;
use super::auth::Applied;
use super::login::realm;
use super::{LoginMethod, ManualProxy, Proxy, ProxyMethod};
use crate::model::{OAuth2, OAuth2Flow};
use crate::net::{server_of, servers_of};
use crate::vars::{Origin, Place};
use crate::vault::Secret;
use std::collections::BTreeMap;
use url::Url;

/// Un secret, et un serveur qui le recevrait, ou recevrait ce qui en est tiré : jeton, signature, preuve d'un mot de passe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub name: String,
    pub origin: Origin,
    /// Écrite par un script qui a reçu un secret. L'accord est alors celui des scripts, pas celui de ce nom.
    pub by_script: bool,
    /// Le jeton OAuth 2.0 lui-même. Il n'a pas de nom, et son accord est à lui.
    pub is_token: bool,
    /// Voir [`crate::net::server_of`], ou `kerberos://ROYAUME` : le contrôleur que nomme le compte. Il peut être tiré d'un secret.
    pub server: String,
    /// Le corps en porte un, ou un en-tête : une redirection peut l'emmener ailleurs.
    pub is_in_body: bool,
    pub is_in_headers: bool,
}

const HEADERS: [Place; 2] = [Place::Auth, Place::Headers];

/// Secrets employés, par nom et par partie de la requête, d'où ils viennent, et si un script les a écrits. `None` : le proxy.
pub(super) type Sent = BTreeMap<(String, Option<Place>), Source>;
type Source = (Origin, bool);

/// Le proxy lui-même n'y est pas : il a son propre accord. Ni une adresse incomplète ou illisible, que l'envoi refuse. `others` :
/// voir [`others`]. `has_token` : un jeton OAuth 2.0 s'y ajoutera.
pub(super) fn of(
    (sent, has_token): (&Sent, bool),
    (url, headers): (&str, &[Header]),
    others: &[String],
    proxy: &Proxy,
) -> Vec<Recipient> {
    let own = servers_of(url, headers);
    let by_proxy = match proxy {
        Proxy::Manual(ManualProxy {
            method: ProxyMethod::Login(method),
            credentials,
            ..
        }) => controller(*method, credentials.as_ref()),
        _ => None,
    };
    let mut found: BTreeMap<(&str, String), (&Source, Vec<Place>)> = BTreeMap::new();
    for ((name, place), origin) in sent {
        let (own, more) = match place {
            None => (&[][..], by_proxy.as_slice()),
            Some(Place::Auth) => (&*own, others),
            Some(_) => (&*own, &[][..]),
        };
        for server in own.iter().chain(more) {
            let known = found.entry((name, server.clone()));
            known.or_insert((origin, Vec::new())).1.extend(place);
        }
    }
    let found = found.into_iter();
    let recipients = found.map(
        |((name, server), ((origin, by_script), places))| Recipient {
            name: name.to_owned(),
            origin: origin.clone(),
            by_script: *by_script,
            is_token: false,
            server,
            is_in_body: places.contains(&Place::Body),
            is_in_headers: places.iter().any(|place| HEADERS.contains(place)),
        },
    );
    let token = has_token.then(|| of_token(own.clone()));
    recipients.chain(token.into_iter().flatten()).collect()
}

/// Le jeton lui-même, souvent obtenu sans rien demander : une adresse changée par un `git pull` l'aurait reçu en silence. Même quand un
/// secret figure dans l'authentification : la collection choisit lequel, et où, et ce n'est pas toujours lui qui donne le jeton.
fn of_token(servers: Vec<String>) -> impl Iterator<Item = Recipient> {
    let servers = servers.into_iter();
    servers.map(|server| Recipient {
        name: String::new(),
        origin: Origin::Runtime,
        by_script: false,
        is_token: true,
        server,
        is_in_body: false,
        is_in_headers: true,
    })
}

/// Rien encore d'accepté pour ces parties, ou `None` si elles ne portent aucun secret. Même un secret que l'appelant a donné compte : la
/// redirection qui l'emmènerait, elle, n'est choisie par personne ici.
pub(super) fn servers(sent: &Sent, places: &[Place]) -> Option<Vec<String>> {
    let mut used = sent.keys().filter_map(|(_, place)| *place);
    used.any(|place| places.contains(&place)).then(Vec::new)
}

/// La même chose pour les en-têtes. Posé plus tard, un jeton ne suit pas non plus une redirection vers un serveur que personne n'a accepté.
pub(super) fn of_headers((sent, has_token): (&Sent, bool)) -> Option<Vec<String>> {
    servers(sent, &HEADERS).or_else(|| has_token.then(Vec::new))
}

/// Serveurs que cette authentification contacte en plus de celui de la requête.
pub(super) fn others(applied: &Applied) -> Vec<String> {
    let grant = applied.grant.iter();
    let grant = grant.flat_map(|(flow, config)| asked(*flow, config));
    let login = applied.login.as_ref();
    let login = login.and_then(|login| controller(login.method, login.account.as_ref()));
    grant.chain(login).collect()
}

/// Serveurs qu'une demande de jeton contacte, ou fait ouvrir au navigateur. Lus comme `oauth` les lit.
fn asked(flow: OAuth2Flow, config: &OAuth2) -> impl Iterator<Item = String> {
    let browser = &config.authorization_url;
    let token = [&config.access_token_url, &config.refresh_token_url];
    let (browser, token) = match flow {
        // Le serveur peut quand même avoir rendu de quoi renouveler ce jeton.
        OAuth2Flow::Implicit => {
            let renews = config.settings.auto_refresh_token == Some(true);
            (Some(browser), renews.then_some(token))
        }
        OAuth2Flow::AuthorizationCode => (Some(browser), Some(token)),
        OAuth2Flow::ClientCredentials | OAuth2Flow::Password => (None, Some(token)),
    };
    let addresses = browser.into_iter().chain(token.into_iter().flatten());
    addresses.filter_map(|address| server_of(Url::parse(address.as_deref()?).ok()?.as_str()))
}

/// Kerberos prouve le mot de passe au contrôleur du royaume que nomme le compte, avant toute requête.
fn controller(method: LoginMethod, account: Option<&(String, Secret)>) -> Option<String> {
    let (user, _) = account.filter(|_| method == LoginMethod::Negotiate)?;
    realm(user).map(|realm| format!("kerberos://{}", realm.to_uppercase()))
}
