//! Authentification qui s'applique, et ce qu'elle ajoute à la requête.

use super::oauth2::AUTHORIZATION;
use super::url::Address;
use super::values::Values;
use super::{
    AppliedAuth, Chain, Defaults, Header, HeaderOrigin, Login, Signing, headers, login, oauth2,
    short_name, signing, text,
};
use crate::error::{Code, Error, Result};
use crate::model::{ApiKey, Auth, Credentials, Folder, Http, OAuth2, OAuth2Flow, Placement};
use crate::vars::Origin;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use url::form_urlencoded;

pub(super) enum Credential {
    Header(Header),
    Query {
        name: String,
        value: String,
    },
    /// Jeton encore à demander, et l'en-tête qui l'attend.
    Grant(OAuth2Flow, Box<OAuth2>, Option<Header>),
    /// Signature à calculer à l'envoi.
    Signing(Signing),
    /// Défi du serveur, auquel répondre à l'envoi.
    Login(Login),
}

/// Authentification appliquée : ce qu'elle ajoute déjà, et ce que l'envoi devra encore faire, demander un jeton, signer ou répondre
/// à un défi.
#[derive(Default)]
pub(super) struct Applied {
    pub auth: Option<AppliedAuth>,
    pub header: Option<Header>,
    pub grant: Option<(OAuth2Flow, Box<OAuth2>)>,
    pub signing: Option<Signing>,
    pub login: Option<Login>,
}

/// Une clé placée dans l'URL va dans `address`.
pub(super) fn apply(
    chain: &Chain,
    http: &Http,
    defaults: &Defaults,
    address: &mut Address,
    values: &mut Values,
) -> Result<Applied> {
    let Some((auth, credential)) = resolve(chain, http, defaults, values)? else {
        return Ok(Applied::default());
    };
    let mut applied = Applied {
        auth: Some(auth),
        ..Applied::default()
    };
    match credential {
        Credential::Header(header) => applied.header = Some(header),
        Credential::Query { name, value } => address.set_query(&name, &value),
        Credential::Grant(flow, config, header) => {
            applied.grant = Some((flow, config));
            applied.header = header;
        }
        Credential::Signing(signing) => {
            applied.header = signing.header();
            applied.signing = Some(signing);
        }
        Credential::Login(login) => {
            applied.header = Some(login.header());
            applied.login = Some(Login {
                is_host_secret: address.host.sensitive,
                ..login
            });
        }
    }
    Ok(applied)
}

/// `None` : aucune authentification, voulue comme telle. Un type que cette version ne connaît pas est
/// une erreur, jamais un envoi sans authentification.
fn resolve(
    chain: &Chain,
    http: &Http,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<Option<(AppliedAuth, Credential)>> {
    let Some((auth, origin)) = effective(chain, http) else {
        return Ok(None);
    };
    let applied = credential(auth, defaults, values).map_err(|error| in_file(&origin, error))?;
    Ok(applied.map(|(kind, credential)| (AppliedAuth { kind, origin }, credential)))
}

fn credential(
    auth: &Auth,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<Option<(&'static str, Credential)>> {
    let signed = |kind, signing: Result<Signing>| Ok(Some((kind, Credential::Signing(signing?))));
    Ok(Some(match auth {
        Auth::Inherit | Auth::None => return Ok(None),
        Auth::Basic(basic) => ("basic", basic_header(basic, values)?),
        Auth::Bearer(bearer) => {
            let token = values.render_sensitive(text(&bearer.token))?;
            // Sans jeton, il ne reste que le mot « Bearer », à ne pas masquer partout.
            let is_secret = token.is_complete && !token.text.trim().is_empty();
            (
                "bearer",
                authorization(&format!("Bearer {}", token.text), is_secret, values)?,
            )
        }
        Auth::ApiKey(key) => ("apikey", api_key(key, values)?),
        Auth::Digest(config) => logged(login::digest(config, values)?),
        Auth::Ntlm(config) => logged(login::ntlm(config, values)?),
        Auth::OAuth2(config) => ("oauth2", oauth2::resolve(config, values)?),
        Auth::AwsV4(config) => return signed("awsv4", signing::aws(config, values)),
        Auth::OAuth1(config) => {
            return signed("oauth1", signing::oauth1(config, defaults, values));
        }
        Auth::Wsse(config) => return signed("wsse", signing::wsse(config, values)),
        Auth::EdgeGrid(config) => {
            return signed("akamai-edgegrid", signing::edge_grid(config, values));
        }
        Auth::Unknown(auth) => return Err(unsupported(short_name(auth["type"].as_str()))),
    }))
}

fn logged(login: Login) -> (&'static str, Credential) {
    (login.method.kind(), Credential::Login(login))
}

/// Premier niveau qui n'hérite pas : requête, dossier le plus proche, …, collection.
///
/// Sans clé `auth`, une requête, un `folder.yml` ou la collection vaut « aucune » et arrête
/// l'héritage : c'est ainsi que l'application Bruno 4.4.0 écrit ce choix (son code exécuté :
/// `toBrunoAuth(undefined)` donne `none`). `bru` 4.4.0 diffère : il saute un tel dossier et enverrait
/// l'authentification de la collection là où l'application n'en montre aucune. Un dossier sans
/// `folder.yml` ne dit rien : les deux le traversent.
pub(crate) fn effective<'a>(chain: &Chain<'a>, http: &'a Http) -> Option<(&'a Auth, Origin)> {
    let no_file = Folder::default();
    let folders = chain.folders.iter().rev();
    let folders = folders
        .filter(|(_, folder)| *folder != no_file)
        .map(|(document, folder)| (&folder.request.auth, Origin::Folder(document.clone())));
    let collection = (&chain.collection.request.auth, Origin::Collection);
    let mut levels = [(&http.auth, Origin::Request)]
        .into_iter()
        .chain(folders)
        .chain([collection]);
    let (auth, origin) = levels.find(|(auth, _)| **auth != Some(Auth::Inherit))?;
    Some((auth.as_ref()?, origin))
}

fn unsupported(kind: String) -> Error {
    Error::new(Code::RequestAuthUnsupported, [("kind", kind)])
}

/// Nomme le fichier d'où vient une authentification refusée : la requête ne montre que « hérité ».
fn in_file(origin: &Origin, error: Error) -> Error {
    let path = match origin {
        Origin::Folder(folder) => format!("{}/folder.yml", folder.path),
        Origin::Collection => "opencollection.yml".to_owned(),
        _ => return error,
    };
    if error.code != Code::RequestAuthUnsupported {
        return error;
    }
    let kind = error.params.get("kind").cloned().unwrap_or_default();
    let params = [("kind", kind), ("path", path)];
    Error::new(Code::RequestAuthUnsupportedInherited, params)
}

/// Nom et mot de passe en UTF-8, comme Bruno. Masqué même incomplet : en base64, le nom d'une variable
/// absente ne se lit pas, et le mot de passe y est.
fn basic_header(basic: &Credentials, values: &mut Values) -> Result<Credential> {
    let user = values.render(text(&basic.username))?;
    let password = values.render_sensitive(text(&basic.password))?;
    let pair = STANDARD.encode(format!("{}:{}", user.text, password.text));
    authorization(&format!("Basic {pair}"), true, values)
}

fn authorization(value: &str, is_secret: bool, values: &mut Values) -> Result<Credential> {
    let value = headers::value(value, AUTHORIZATION)?;
    if is_secret {
        headers::hide_credential(AUTHORIZATION, &value, values);
    }
    Ok(header(AUTHORIZATION.to_owned(), value))
}

fn header(name: String, value: String) -> Credential {
    Credential::Header(Header {
        name,
        value,
        origin: HeaderOrigin::Auth,
        sensitive: true,
    })
}

fn api_key(key: &ApiKey, values: &mut Values) -> Result<Credential> {
    let name = values.render(text(&key.key))?;
    let value = values.render_sensitive(text(&key.value))?;
    // Sans `placement`, Bruno envoie la requête sans la clé et ne le dit pas : ici, en-tête.
    let is_query = match key.placement {
        Some(Placement::Query) => true,
        Some(Placement::Header) | None => false,
        Some(Placement::Body) => return Err(unsupported("apikey-body".into())),
    };
    let refused = || Error::new(Code::RequestApiKeyName, []);
    if is_query {
        if name.text.trim().is_empty() {
            return Err(refused());
        }
        let encoded: String = form_urlencoded::byte_serialize(value.text.as_bytes()).collect();
        if value.is_complete {
            values.hide_text(&encoded);
        }
        return Ok(Credential::Query {
            name: name.text,
            value: value.text,
        });
    }
    let name = headers::name(&name).ok_or_else(refused)?;
    let sent = headers::value(&value.text, text(&key.key))?;
    if value.is_complete && headers::is_credential(&name) {
        headers::hide_credential(&name, &sent, values);
    }
    Ok(header(name, sent))
}
