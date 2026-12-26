//! OAuth 2.0 : configuration prête à servir. Le jeton, lui, se demande juste avant l'envoi, par `oauth`.

use super::auth::Credential;
use super::headers;
use super::values::Values;
use super::{Body, ClientCertificate, Header, HeaderOrigin, Proxy, Resolved, Settings};
use crate::error::{Code, Error, Result};
use crate::model::{OAuth2, OAuth2Flow, Text};
use url::Url;

pub(crate) const AUTHORIZATION: &str = "Authorization";
pub(crate) const BEARER: &str = "Bearer";

/// De quoi demander un jeton, puis le placer dans la requête.
///
/// Pas de `Debug` : la configuration porte ses secrets en clair.
#[derive(Clone)]
pub struct Grant {
    pub flow: OAuth2Flow,
    /// Variables remplacées.
    pub config: Box<OAuth2>,
    /// Réglages de la requête, sauf deux : une demande de jeton ne suit aucune redirection, qui
    /// emporterait le secret du client, et le certificat du serveur reste contrôlé malgré `insecure`.
    pub settings: Settings,
    pub proxy: Proxy,
    /// Ceux de la requête : un serveur de jetons peut en exiger un (RFC 8705).
    pub certificates: Vec<ClientCertificate>,
}

/// Remplace les variables. L'en-tête rendu tient la place du jeton : il n'en porte que le préfixe.
pub(super) fn resolve(config: &OAuth2, values: &mut Values) -> Result<Credential> {
    let Some(flow) = config.flow else {
        let kind = ("kind", "oauth2".to_owned());
        return Err(Error::new(Code::RequestAuthUnsupported, [kind]));
    };
    let config = Box::new(render(config, values)?);
    let mut header = None;
    if query_name(&config).is_none() {
        let prefix = config.token_config.placement.header.as_deref();
        let prefix = prefix.unwrap_or(BEARER);
        header = Some(Header {
            name: AUTHORIZATION.to_owned(),
            value: headers::value(prefix, AUTHORIZATION)?,
            origin: HeaderOrigin::Auth,
            sensitive: true,
        });
    }
    Ok(Credential::Grant(flow, config, header))
}

fn render(config: &OAuth2, values: &mut Values) -> Result<OAuth2> {
    let mut config = config.clone();
    let addresses = [
        &mut config.authorization_url,
        &mut config.access_token_url,
        &mut config.refresh_token_url,
    ];
    for address in addresses.into_iter().flatten() {
        *address = server(address, values)?.into();
    }
    let placement = &mut config.token_config.placement;
    let plain: [&mut Option<Text>; 8] = [
        &mut config.callback_url,
        &mut config.credentials.client_id,
        &mut config.resource_owner.username,
        &mut config.scope,
        &mut config.state,
        &mut config.token_config.id,
        &mut placement.header,
        &mut placement.query,
    ];
    for field in plain.into_iter().flatten() {
        *field = values.render(field)?.text.into();
    }
    let secret = [
        &mut config.credentials.client_secret,
        &mut config.resource_owner.password,
    ];
    for field in secret.into_iter().flatten() {
        *field = values.render_sensitive(field)?.text.into();
    }
    let added = &mut config.additional_parameters;
    let lists = [
        &mut added.authorization_request,
        &mut added.access_token_request,
        &mut added.refresh_token_request,
    ];
    for parameter in lists.into_iter().flatten() {
        parameter.name = values.render(&parameter.name)?.text.into();
        parameter.value = values.render(&parameter.value)?.text.into();
    }
    Ok(config)
}

/// Adresse d'un serveur. Tiré d'un secret, son hôte se masque aussi seul : c'est ainsi que `net` le cite dans une
/// erreur. S'il se lit sans aucun secret, dans le fichier ou une variable publique, il se montre.
fn server(template: &str, values: &mut Values) -> Result<String> {
    let address = values.render(template)?;
    let host = |text: &str| Some(Url::parse(text).ok()?.host_str()?.to_owned());
    if address.is_secret
        && let Some(joined) = host(&address.text)
        && host(&values.without_secrets(template)?).as_ref() != Some(&joined)
    {
        values.hide_text(&joined);
    }
    Ok(address.text)
}

/// Paramètre d'adresse qui reçoit le jeton. `None` : il va dans l'en-tête, comme dans Bruno si les deux
/// sont écrits.
pub(crate) fn query_name(config: &OAuth2) -> Option<&str> {
    let placement = &config.token_config.placement;
    let name = placement.query.as_deref();
    let name = name.filter(|_| placement.header.is_none())?;
    // Nom de la norme (RFC 6750, section 2.3).
    Some(if name.is_empty() {
        "access_token"
    } else {
        name
    })
}

impl Grant {
    pub(super) fn new(
        (flow, config): (OAuth2Flow, Box<OAuth2>),
        settings: &Settings,
        proxy: &Proxy,
        certificates: &[ClientCertificate],
    ) -> Self {
        Self {
            flow,
            config,
            settings: Settings {
                redirects: None,
                insecure: None,
                ..settings.clone()
            },
            proxy: proxy.clone(),
            certificates: certificates.to_vec(),
        }
    }

    /// Formulaire envoyé au serveur de jetons, avec les en-têtes automatiques de toute requête.
    pub(crate) fn post(&self, url: &Url, headers: Vec<Header>, form: String) -> Resolved {
        let body = Body::Bytes(form.into_bytes());
        let kind = Some("application/x-www-form-urlencoded");
        Resolved {
            certificates: self.certificates.clone(),
            ..Resolved::own(
                ("POST", url),
                headers,
                (body, kind),
                &self.proxy,
                self.settings.clone(),
            )
        }
    }
}
