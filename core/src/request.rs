//! Requête résolue : ce qui partira exactement sur le réseau. L'envoi, l'aperçu et les extraits de
//! code partent tous de [`Resolved`].

mod auth;
mod body;
mod certificates;
mod files;
mod headers;
mod login;
mod mime;
pub(crate) mod oauth2;
mod proxy;
mod recipients;
mod resolved;
pub(crate) mod signing;
#[cfg(test)]
mod tests;
pub(crate) mod url;
mod values;

pub use crate::signatures::profile_wanted;
pub(crate) use login::NEGOTIATE;
pub use login::{Login, LoginMethod, ProxyMethod};
pub use oauth2::Grant;
pub use recipients::Recipient;
pub use resolved::*;
pub use signing::{AllowedProfile, AwsFiles, Signing};
pub(crate) use url::host_forms;

use crate::error::{Code, Error, Result};
use crate::model::{self, Details, Folder, OpenCollection, Request, Setting, Text};
use crate::vars::{Document, Scopes};
use crate::vault::Secret;
pub(crate) use auth::effective as effective_auth;
pub(crate) use body::raw_type;
pub use headers::header_text;
pub(crate) use headers::is_credential;
pub(crate) use proxy::account_secrets;
use std::path::PathBuf;
use std::time::Duration;
use values::Values;
pub(crate) use values::{distinct, names};

/// Même masquage avant et après résolution des en-têtes d'un script.
pub(crate) fn credentials<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<Secret> {
    let scopes = Scopes::default();
    let mut values = Values::new(&scopes);
    for (name, value) in entries {
        if headers::is_credential(name.trim()) || name.contains("{{") {
            headers::hide_credential(name.trim(), value, &mut values);
        }
    }
    distinct(values.secrets)
}

/// Une requête et tout ce dont elle hérite.
pub struct Chain<'a> {
    pub collection: &'a OpenCollection,
    /// Du plus éloigné au plus proche. `Folder::default()` : dossier sans `folder.yml`.
    pub folders: &'a [(Document, Folder)],
    pub request: &'a Request,
}

/// Réglages de l'application, employés quand la collection n'en dit rien.
///
/// Pas de `Debug` : le proxy porte un mot de passe.
#[derive(Clone)]
pub struct Defaults {
    /// Dossier de la collection : les fichiers joints en viennent.
    pub root: PathBuf,
    /// Fichiers que l'utilisateur a autorisés un à un : hors de la collection, ou cachés dedans (`.env`,
    /// `.git/config`). Autoriser leur dossier laisserait un `git pull` y faire joindre un autre. Ce sont des chemins
    /// réels, liens suivis au moment de l'accord : ils ne sont pas résolus de nouveau.
    pub allowed_files: Vec<PathBuf>,
    /// De même, pour servir de certificat client seulement. Les deux listes sont distinctes : une clé autorisée ici ne doit
    /// pas pouvoir partir dans le corps d'une requête que la collection ajouterait ensuite.
    pub allowed_certificates: Vec<PathBuf>,
    /// Voir [`Settings::allowed_sessions`].
    pub allowed_sessions: Vec<String>,
    /// `None` : sans limite.
    pub timeout: Option<Duration>,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub verify_tls: bool,
    pub proxy: Proxy,
}

/// Fonction pure, à une exception près : elle relève la taille et l'emplacement réel des fichiers
/// joints et des certificats. Rien n'est lu ni envoyé.
///
/// Une variable sans valeur n'est pas une erreur : elle figure dans [`Resolved::missing`]. Ce que
/// cette version ne sait pas envoyer en est une : rien ne part en silence sans son corps ou sans son
/// authentification.
///
/// Une adresse laissée vide n'est pas une erreur non plus : l'aperçu montre le reste. [`Resolved::url`] est
/// alors vide, et `net` comme `run` refusent l'envoi.
pub fn resolve(chain: &Chain, scopes: &Scopes, defaults: &Defaults) -> Result<Resolved> {
    let http = http(chain.request)?;
    let mut values = Values::new(scopes);
    let method = method(http)?;
    let levels = levels(chain);
    let is_encoded = nearest(&levels, |settings| settings.encode_url).unwrap_or(true);

    let mut address = url::Address::resolve(http, is_encoded, values.at(Place::Address))?;
    values.at(Place::Auth);
    let applied = auth::apply(chain, http, defaults, &mut address, &mut values)?;
    let others = recipients::others(&applied);
    let mut written = headers::written(chain, http, applied.header, values.at(Place::Headers))?;
    let mut signing = applied.signing;
    signing::announce(&mut signing, &address.host, &mut written)?;
    let (body, content_type) = body::resolve(http, &written, defaults, values.at(Place::Body))?;
    let automatic = headers::Automatic {
        method: &method,
        host: address.host.clone(),
        body: &body,
        content_type,
        omitted: omitted(&levels),
    };
    let mut headers = headers::complete(written, automatic);
    signing::frame(&signing, &body, &mut headers)?;
    let proxy = proxy::resolve(chain, defaults, &mut values)?;
    let url = address.into_url();
    let sent = (&values.sent, applied.grant.is_some());
    let recipients = recipients::of(sent, (&url, &headers), &others, &proxy);
    let header_servers = recipients::of_headers(sent);
    let certificates = certificates::resolve(chain, &url, defaults, &mut values)?;
    let settings = settings(&levels, defaults);
    let new_grant = |grant| Grant::new(grant, &settings, &proxy, &certificates);
    Ok(Resolved {
        method,
        url,
        headers,
        body,
        auth: applied.auth,
        grant: applied.grant.map(new_grant),
        signing,
        login: applied.login,
        proxy,
        certificates,
        settings,
        recipients,
        body_servers: recipients::servers(&values.sent, &[Place::Body]),
        header_servers,
        has_secret: values.sent.keys().any(|(_, place)| place.is_some()),
        missing: values.missing,
        secrets: distinct(values.secrets),
        uses: values.uses,
    })
}

fn http(request: &Request) -> Result<&model::Http> {
    match &request.details {
        Details::Http(http) => Ok(http),
        _ => {
            let kind = short_name(Some(request.kind()));
            Err(Error::new(Code::RequestKind, [("kind", kind)]))
        }
    }
}

/// Méthode libre, en majuscules comme Bruno l'envoie. Absente ou vide : GET.
fn method(http: &model::Http) -> Result<String> {
    let method = match http.method.as_deref().unwrap_or_default() {
        "" => "GET".to_owned(),
        written => written.to_ascii_uppercase(),
    };
    if !headers::is_token(&method) {
        return Err(Error::new(Code::RequestMethod, []));
    }
    Ok(method)
}

/// Réglages, du niveau le plus proche au plus éloigné. Bruno ne lit que ceux de la requête ; le
/// format en prévoit aussi pour les dossiers et la collection (D-NET-03 : « héritable »).
fn levels<'a>(chain: &Chain<'a>) -> Vec<&'a model::Settings> {
    let folders = chain
        .folders
        .iter()
        .rev()
        .map(|(_, folder)| &folder.request);
    let inherited = folders.chain([&chain.collection.request]);
    let inherited = inherited.filter_map(|defaults| defaults.settings.http.as_ref());
    [&chain.request.settings]
        .into_iter()
        .chain(inherited)
        .collect()
}

/// En-têtes automatiques à ne pas envoyer, de tous les niveaux.
fn omitted<'a>(levels: &[&'a model::Settings]) -> Vec<&'a str> {
    let names = levels.iter().flat_map(|settings| &settings.omit_headers);
    names.map(|name| name.trim()).collect()
}

fn nearest<T>(
    levels: &[&model::Settings],
    field: impl Fn(&model::Settings) -> Option<Setting<T>>,
) -> Option<T> {
    levels.iter().find_map(|settings| match field(settings) {
        Some(Setting::Value(value)) => Some(value),
        Some(Setting::Inherit) | None => None,
    })
}

fn settings(levels: &[&model::Settings], defaults: &Defaults) -> Settings {
    let timeout = nearest(levels, |settings| settings.timeout);
    let follow = nearest(levels, |settings| settings.follow_redirects);
    let max = nearest(levels, |settings| settings.max_redirects);
    let forward_auth = nearest(levels, |settings| settings.forward_authorization_header);
    Settings {
        timeout: match timeout {
            Some(0) => None,
            Some(ms) => Some(Duration::from_millis(ms.into())),
            None => defaults.timeout,
        },
        // Comme dans Bruno, 0 veut dire « ne pas suivre », et non « échouer à la première ».
        redirects: follow
            .unwrap_or(defaults.follow_redirects)
            .then_some(max.unwrap_or(defaults.max_redirects))
            .filter(|&max| max > 0),
        // Écart voulu : Bruno prend `true` quand la clé manque, et envoie alors l'authentification
        // à l'hôte vers lequel le serveur redirige (D-SEC-07).
        forward_auth: forward_auth.unwrap_or(false),
        verify_tls: defaults.verify_tls,
        insecure: None,
        allowed_sessions: defaults.allowed_sessions.clone(),
    }
}

/// Type lu dans un fichier, pour un message d'erreur. Ce qui n'a pas la forme d'un nom de type peut
/// être n'importe quoi, un secret compris : il n'est pas cité.
fn short_name(kind: Option<&str>) -> String {
    const MAX: usize = 32;
    let is_name = |kind: &&str| {
        let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        (1..=MAX).contains(&kind.len()) && kind.bytes().all(allowed)
    };
    kind.filter(is_name).unwrap_or("?").to_owned()
}

fn text(field: &Option<Text>) -> &str {
    field.as_deref().unwrap_or_default()
}
