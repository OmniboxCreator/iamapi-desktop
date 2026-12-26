//! Akamai EdgeGrid, `EG1-HMAC-SHA256`.
//! <https://techdocs.akamai.com/developer/docs/authenticate-with-edgegrid>

use super::{Message, Moment, one_spaced, path_and_query};
use crate::error::{Code, Error, Result};
use crate::model::{EdgeGrid, Text};
use crate::request::oauth2::AUTHORIZATION;
use crate::request::signing::present;
use crate::request::url;
use aws_lc_rs::digest::Digest;
use aws_lc_rs::hmac::{self, HMAC_SHA256, Key};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

const DEFAULT_MAX_BODY: u32 = 128 * 1024;

/// Octets du corps compris dans la signature. Zéro vaut « non réglé », comme dans Bruno.
pub(super) fn max_body(config: &EdgeGrid) -> u64 {
    let max = config.max_body_size.filter(|&max| max > 0);
    max.unwrap_or(DEFAULT_MAX_BODY).into()
}

pub(super) fn sign(
    config: &EdgeGrid,
    message: &mut Message,
    body: Option<Digest>,
    moment: &Moment,
) -> Result<()> {
    let given = |field: &Option<Text>| present(field).map(str::to_owned);
    let timestamp = given(&config.timestamp)
        .unwrap_or_else(|| format!("{}T{}+0000", moment.day(), moment.clock()));
    let nonce = given(&config.nonce).unwrap_or_else(|| {
        let nonce = uuid::Builder::from_random_bytes(moment.random);
        nonce.into_uuid().to_string()
    });
    let value = |field| present(field).unwrap_or_default();
    let unsigned = format!(
        "EG1-HMAC-SHA256 client_token={};access_token={};timestamp={timestamp};nonce={nonce};",
        value(&config.client_token),
        value(&config.access_token),
    );
    let (scheme, host, target) = destination(config, message)?;
    let hash = body.map(|digest| STANDARD.encode(digest));
    let signed = [
        message.method,
        &scheme,
        &host,
        &target,
        &headers(config, message),
        &hash.unwrap_or_default(),
        &unsigned,
    ];
    // La clé est le texte en base64 du premier condensé, pas ses octets.
    let key = hmac(value(&config.client_secret), &timestamp);
    let signature = hmac(&key, &signed.join("\t"));
    message.authenticate(
        AUTHORIZATION,
        format!("{unsigned}signature={signature}"),
        &signature,
    );
    Ok(())
}

fn hmac(key: &str, data: &str) -> String {
    let key = Key::new(HMAC_SHA256, key.as_bytes());
    STANDARD.encode(hmac::sign(&key, data.as_bytes()))
}

/// Schéma, hôte et cible signés. `baseURL` remplace les deux premiers ; sans schéma, il prend celui de la requête.
fn destination(config: &EdgeGrid, message: &Message) -> Result<(String, String, String)> {
    let (scheme, _, target) = url::split(&message.url);
    let (path, query) = path_and_query(target);
    let mut signed = path.to_owned();
    if !query.is_empty() {
        signed = format!("{path}?{query}");
    }
    let scheme = scheme.to_ascii_lowercase();
    let Some(base) = present(&config.base_url) else {
        return Ok((scheme, url::host_of(&message.url, &message.headers), signed));
    };
    let base = match base.contains("://") {
        true => base.to_owned(),
        false => format!("{scheme}://{base}"),
    };
    let refused = |cause| Error::new(Code::SignaturesBaseUrl, []).caused_by(cause);
    let base = ::url::Url::parse(&base).map_err(refused)?;
    let port = base.port().map(|port| format!(":{port}"));
    let host = base.host_str().unwrap_or_default();
    if host.is_empty() {
        return Err(Error::new(Code::SignaturesBaseUrl, []));
    }
    let host = format!("{host}{}", port.unwrap_or_default());
    Ok((base.scheme().to_owned(), host, signed))
}

/// En-têtes demandés, dans l'ordre demandé ; ceux qui ne partent pas sont passés.
fn headers(config: &EdgeGrid, message: &Message) -> String {
    let names = present(&config.headers_to_sign).unwrap_or_default();
    let names = names
        .split(',')
        .map(|name| name.trim().to_ascii_lowercase());
    let found = names.filter_map(|name| {
        let value = message.written(&name)?;
        Some(format!("{name}:{}", one_spaced(value)))
    });
    found.collect::<Vec<_>>().join("\t")
}
