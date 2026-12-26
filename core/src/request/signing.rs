//! Authentifications qui signent la requête (F-AUTH-14 à F-AUTH-17) : configuration prête à servir.
//!
//! Une signature dépend de l'adresse, des en-têtes, du corps et de l'heure. `signatures` la calcule donc à l'envoi, et de
//! nouveau à chaque redirection. D'ici là, [`Resolved`](super::Resolved) annonce ses en-têtes : leur valeur est vide, ou
//! réduite au nom de la méthode.

use super::files::Purpose;
use super::headers::{self, content_type};
use super::oauth2::AUTHORIZATION;
use super::values::Values;
use super::{Body, Defaults, FileRef, Header, HeaderOrigin, files, text};
use crate::error::{Code, Error, Result};
use crate::model::{
    AwsV4, Credentials, EdgeGrid, OAuth1, Placement, PrivateKeyKind, SignatureMethod, Text,
};
use crate::signatures::encoded;
use std::path::PathBuf;
use url::form_urlencoded::byte_serialize;

pub(crate) const FORM: &str = "application/x-www-form-urlencoded";
pub(crate) const X_WSSE: &str = "X-WSSE";
pub(crate) const X_AMZ_DATE: &str = "X-Amz-Date";
pub(crate) const X_AMZ_TOKEN: &str = "X-Amz-Security-Token";
pub(crate) const X_AMZ_HASH: &str = "X-Amz-Content-Sha256";
pub(crate) const CONTENT_LENGTH: &str = "Content-Length";

/// Services qui veulent l'empreinte du corps en en-tête, et le chemin tel quel : ceux que les SDK d'AWS signent en `s3v4`.
const S3: [&str; 4] = ["s3", "s3-outposts", "s3-object-lambda", "s3express"];
/// Région que Bruno prend si rien ne la dit.
const DEFAULT_REGION: &str = "us-east-1";

/// De quoi signer chaque étape, variables remplacées.
///
/// Pas de `Debug` : la configuration porte ses secrets en clair.
#[derive(Clone)]
pub enum Signing {
    AwsV4 {
        config: Box<AwsV4>,
        /// Lus à l'envoi, et seulement si la requête nomme un profil.
        files: AwsFiles,
        /// Vide après la résolution : c'est l'appelant qui y met les accords de l'utilisateur. Sans eux, l'envoi d'une
        /// requête qui nomme un profil est refusé, voir `signatures.aws_unconfirmed`.
        allowed: Vec<AllowedProfile>,
        /// L'hôte de l'adresse vient d'un secret : le refus ne le cite pas. Mis par `request::resolve`, même si l'en-tête
        /// `Host`, qui le dirait aussi, est écrit à la main.
        is_host_secret: bool,
    },
    OAuth1 {
        config: Box<OAuth1>,
        /// Clé privée gardée dans un fichier. Dans la configuration, sinon.
        key: Option<FileRef>,
    },
    Wsse(Credentials),
    EdgeGrid(Box<EdgeGrid>),
}

/// Accord de l'utilisateur : ce profil AWS de son poste peut signer pour ce serveur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowedProfile {
    pub name: String,
    /// `https://hôte:port`, tel que le cite `signatures.aws_unconfirmed`, sauf s'il vient d'un secret : l'erreur dit alors `•••`.
    pub host: String,
}

/// Profils AWS de ce poste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwsFiles {
    pub credentials: PathBuf,
    pub config: PathBuf,
}

impl AwsFiles {
    /// Là où les outils d'AWS les cherchent.
    fn of_this_machine() -> Self {
        let file = |variable: &str, name: &str| {
            let given = std::env::var_os(variable).filter(|path| !path.is_empty());
            let usual = || std::env::home_dir().unwrap_or_default().join(".aws");
            given.map_or_else(|| usual().join(name), PathBuf::from)
        };
        Self {
            credentials: file("AWS_SHARED_CREDENTIALS_FILE", "credentials"),
            config: file("AWS_CONFIG_FILE", "config"),
        }
    }
}

pub(super) fn aws(config: &AwsV4, values: &mut Values) -> Result<Signing> {
    let mut config = Box::new(config.clone());
    let plain = [
        &mut config.access_key_id,
        &mut config.service,
        &mut config.region,
        &mut config.profile_name,
    ];
    render(plain, values)?;
    render_sensitive(
        [&mut config.secret_access_key, &mut config.session_token],
        values,
    )?;
    if present(&config.profile_name).is_none() {
        required(&config.access_key_id, "accessKeyId")?;
        required(&config.secret_access_key, "secretAccessKey")?;
    }
    let shown = [&config.access_key_id, &config.service, &config.region];
    check(&shown, AUTHORIZATION)?;
    check(&[&config.session_token], X_AMZ_TOKEN)?;
    let files = AwsFiles::of_this_machine();
    Ok(Signing::AwsV4 {
        config,
        files,
        allowed: Vec::new(),
        is_host_secret: false,
    })
}

/// La clé privée n'est cherchée que si la méthode s'en sert. Son fichier signe sans partir : il suit les règles d'un certificat.
pub(super) fn oauth1(config: &OAuth1, defaults: &Defaults, values: &mut Values) -> Result<Signing> {
    let mut config = Box::new(config.clone());
    let others = values.secrets.len();
    let plain = [
        &mut config.consumer_key,
        &mut config.callback_url,
        &mut config.verifier,
        &mut config.timestamp,
        &mut config.nonce,
        &mut config.version,
        &mut config.realm,
    ];
    render(plain, values)?;
    let secret = [
        &mut config.consumer_secret,
        &mut config.access_token,
        &mut config.access_token_secret,
    ];
    render_sensitive(secret, values)?;
    // Formes envoyées, dans l'adresse ou le formulaire, puis dans l'en-tête : un serveur peut les encoder une fois de plus.
    let secrets = values.secrets[others..].iter();
    let secrets = secrets.map(|secret| secret.expose().as_bytes());
    let sent = secrets.flat_map(|bytes| [byte_serialize(bytes).collect(), encoded(bytes)]);
    let sent: Vec<String> = sent.collect();
    sent.iter().for_each(|sent| values.hide_text(sent));
    check(&[&config.realm], AUTHORIZATION)?;
    let is_rsa = matches!(
        config.signature_method,
        Some(SignatureMethod::RsaSha1 | SignatureMethod::RsaSha256 | SignatureMethod::RsaSha512)
    );
    let mut key = None;
    let written = config.private_key.as_mut().filter(|_| is_rsa);
    if let Some(written) = written.filter(|written| !written.value.trim().is_empty()) {
        if written.kind == Some(PrivateKeyKind::File) {
            key = Some(files::open(&written.value, Purpose::Certificate, defaults, values)?.0);
        } else {
            written.value = values.render_sensitive(&written.value)?.text.into();
        }
    } else if is_rsa {
        return Err(missing("privateKey"));
    }
    Ok(Signing::OAuth1 { config, key })
}

pub(super) fn wsse(config: &Credentials, values: &mut Values) -> Result<Signing> {
    let mut config = config.clone();
    render([&mut config.username], values)?;
    render_sensitive([&mut config.password], values)?;
    check(&[&config.username], X_WSSE)?;
    Ok(Signing::Wsse(config))
}

pub(super) fn edge_grid(config: &EdgeGrid, values: &mut Values) -> Result<Signing> {
    let mut config = Box::new(config.clone());
    let plain = [
        &mut config.nonce,
        &mut config.timestamp,
        &mut config.base_url,
        &mut config.headers_to_sign,
    ];
    render(plain, values)?;
    let secret = [
        &mut config.access_token,
        &mut config.client_token,
        &mut config.client_secret,
    ];
    render_sensitive(secret, values)?;
    required(&config.access_token, "accessToken")?;
    required(&config.client_token, "clientToken")?;
    required(&config.client_secret, "clientSecret")?;
    let shown = [
        &config.access_token,
        &config.client_token,
        &config.nonce,
        &config.timestamp,
    ];
    check(&shown, AUTHORIZATION)?;
    Ok(Signing::EdgeGrid(config))
}

fn render<const N: usize>(fields: [&mut Option<Text>; N], values: &mut Values) -> Result<()> {
    for field in fields.into_iter().flatten() {
        *field = values.render(field)?.text.into();
    }
    Ok(())
}

fn render_sensitive<const N: usize>(
    fields: [&mut Option<Text>; N],
    values: &mut Values,
) -> Result<()> {
    for field in fields.into_iter().flatten() {
        *field = values.render_sensitive(field)?.text.into();
    }
    Ok(())
}

/// Champ sans les blancs de ses bords, que rien n'y justifie. `None` : vide.
pub(crate) fn present(field: &Option<Text>) -> Option<&str> {
    Some(text(field).trim()).filter(|text| !text.is_empty())
}

fn required(field: &Option<Text>, name: &str) -> Result<()> {
    present(field).map(drop).ok_or_else(|| missing(name))
}

pub(super) fn missing(field: &str) -> Error {
    Error::new(Code::SignaturesMissing, [("field", field.to_owned())])
}

/// Ces champs iront tels quels dans l'en-tête `name` : un saut de ligne en ajouterait un autre.
fn check(fields: &[&Option<Text>], name: &str) -> Result<()> {
    let mut texts = fields.iter().filter_map(|field| present(field));
    texts.try_for_each(|text| headers::value(text, name).map(drop))
}

/// Voir [`Signing::announce`].
pub(super) fn announce(
    signing: &mut Option<Signing>,
    host: &Header,
    written: &mut Vec<Header>,
) -> Result<()> {
    let signing = signing.as_mut();
    signing.map_or(Ok(()), |one| one.announce(host, written))
}

/// Voir [`Signing::frame`].
pub(super) fn frame(
    signing: &Option<Signing>,
    body: &Body,
    headers: &mut Vec<Header>,
) -> Result<()> {
    let signing = signing.as_ref();
    signing.map_or(Ok(()), |one| one.frame(body, headers))
}

impl Signing {
    /// En-tête de la signature, à la place qu'elle prendra. `None` : elle ira dans l'adresse ou dans le corps.
    pub(super) fn header(&self) -> Option<Header> {
        let (name, scheme) = match self {
            Self::AwsV4 { .. } => (AUTHORIZATION, "AWS4-HMAC-SHA256"),
            Self::EdgeGrid(_) => (AUTHORIZATION, "EG1-HMAC-SHA256"),
            Self::Wsse(_) => (X_WSSE, "UsernameToken"),
            Self::OAuth1 { config, .. } => match config.placement {
                Some(Placement::Header) | None => (AUTHORIZATION, "OAuth"),
                Some(Placement::Query | Placement::Body) => return None,
            },
        };
        Some(announced(name, scheme, true))
    }

    /// Autres en-têtes que la signature ajoutera, sauf ceux que l'utilisateur écrit lui-même. `host` : en-tête `Host` tiré
    /// de l'adresse, vide sans elle, et encore avec ses accolades s'il lui manque une variable.
    pub(super) fn announce(&mut self, host: &Header, headers: &mut Vec<Header>) -> Result<()> {
        let Self::AwsV4 {
            config,
            is_host_secret,
            ..
        } = self
        else {
            return Ok(());
        };
        *is_host_secret = host.sensitive;
        let host = Some(&*host.value).filter(|host| !host.is_empty() && !host.contains('{'));
        let scope = host.map(|host| aws_scope(config, host)).transpose()?;
        // Celui d'un profil n'est connu qu'à l'envoi, comme son absence.
        let token = present(&config.session_token);
        let token = token.filter(|_| present(&config.profile_name).is_none());
        let is_s3 = scope.is_some_and(|(service, _)| is_s3(&service));
        let added = [
            Some(announced(X_AMZ_DATE, "", false)),
            token.map(|token| announced(X_AMZ_TOKEN, token, true)),
            is_s3.then(|| announced(X_AMZ_HASH, "", false)),
        ];
        for header in added.into_iter().flatten() {
            if !headers.iter().any(|one| one.is(&header.name)) {
                headers.push(header);
            }
        }
        Ok(())
    }

    /// OAuth 1.0 signe aussi les champs d'un formulaire, ou s'y ajoute : il doit être écrit dans la requête.
    pub(super) fn frame(&self, body: &Body, headers: &mut Vec<Header>) -> Result<()> {
        let Self::OAuth1 { config, .. } = self else {
            return Ok(());
        };
        let is_in_body = config.placement == Some(Placement::Body);
        let new = |name, value: &str| {
            let value = value.to_owned();
            Header::automatic(name, value, HeaderOrigin::Body)
        };
        if is_in_body && body.is_empty() && content_type(headers).is_none() {
            headers.push(new("Content-Type", FORM));
        }
        let is_form = is_form(headers);
        let is_written = matches!(body, Body::Empty | Body::Bytes(_));
        if is_in_body && !is_form || is_form && !is_written {
            return Err(Error::new(Code::SignaturesForm, []));
        }
        if !is_in_body {
            return Ok(());
        }
        // Taille connue une fois la signature ajoutée. Celle que l'utilisateur a écrite reste.
        let is_framing =
            |header: &&mut Header| header.is(CONTENT_LENGTH) || header.is("Transfer-Encoding");
        match headers.iter_mut().find(is_framing) {
            Some(header) if header.origin == HeaderOrigin::Body && header.is(CONTENT_LENGTH) => {
                header.value.clear();
            }
            Some(_) => {}
            None => headers.push(new(CONTENT_LENGTH, "")),
        }
        Ok(())
    }
}

pub(super) fn announced(name: &str, value: &str, sensitive: bool) -> Header {
    Header {
        sensitive,
        ..Header::automatic(name, value.to_owned(), HeaderOrigin::Auth)
    }
}

/// Le corps est-il annoncé comme un formulaire simple ?
pub(crate) fn is_form(headers: &[Header]) -> bool {
    let media = content_type(headers).and_then(|value| value.split(';').next());
    media.is_some_and(|media| media.trim().eq_ignore_ascii_case(FORM))
}

pub(crate) fn is_s3(service: &str) -> bool {
    S3.contains(&service)
}

/// Nom sous lequel signer pour ce nom d'hôte. Points d'accès, S3 Control et FIPS signent pour `s3` ; `s3-outposts`,
/// `s3-object-lambda` et `s3express` pour eux-mêmes, quel que soit leur suffixe.
fn signing_name(label: &str) -> &str {
    let own = S3[1..].iter().find(|name| label.starts_with(**name));
    match own {
        Some(name) => name,
        None if label.starts_with("s3-") => S3[0],
        None => label,
    }
}

/// Service et région, pour l'en-tête `Host`. S'ils manquent, un hôte d'AWS les donne : `file.eu-west-3.amazonaws.com`,
/// `seau.s3.amazonaws.com`, `s3-eu-west-1.amazonaws.com`, `domaine.eu-west-3.es.amazonaws.com`.
pub(crate) fn aws_scope(config: &AwsV4, host: &str) -> Result<(String, String)> {
    let host = host.to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or_default();
    let host = host.strip_suffix(".cn").unwrap_or(host);
    let labels = host.strip_suffix(".amazonaws.com").unwrap_or_default();
    let mut labels = labels.rsplit('.').filter(|label| *label != "dualstack");
    let last = labels.next().filter(|label| !label.is_empty());
    let (service, region) = match (labels.next(), last) {
        (_, Some("s3")) => (Some("s3"), None),
        (region, Some(last @ ("es" | "aoss"))) => (Some(last), region),
        (_, Some(old)) if old.starts_with("s3-") => (Some("s3"), old.strip_prefix("s3-")),
        (Some(service), region) => (Some(signing_name(service)), region),
        (None, service) => (service, None),
    };
    let service = present(&config.service).or(service);
    let service = service.ok_or_else(|| Error::new(Code::SignaturesAwsService, []))?;
    // SES est joint sous un autre nom que le sien.
    let service = if service == "email" { "ses" } else { service };
    let region = present(&config.region).or(region);
    Ok((
        service.to_owned(),
        region.unwrap_or(DEFAULT_REGION).to_owned(),
    ))
}
