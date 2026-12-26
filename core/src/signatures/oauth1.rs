//! OAuth 1.0 (RFC 5849), et empreinte du corps (`draft-eaton-oauth-bodyhash-00`).

use super::{Message, Moment, encoded, pairs, path_and_query};
use crate::error::{Code, Error, Result};
use crate::model::{OAuth1, Placement, SignatureMethod, Text};
use crate::request::oauth2::AUTHORIZATION;
use crate::request::signing::is_form;
use crate::request::{FileRef, url};
use ::url::form_urlencoded::byte_serialize;
use aws_lc_rs::digest::{Algorithm, Digest, SHA1_FOR_LEGACY_USE_ONLY, SHA256, SHA512, digest};
use aws_lc_rs::hmac::{self, HMAC_SHA1_FOR_LEGACY_USE_ONLY, HMAC_SHA256, HMAC_SHA512, Key};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::sha2::{Sha256, Sha512};
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject;
use sha1::Sha1;
use std::borrow::Cow;
use zeroize::Zeroizing;

const SIGNATURE: &str = "oauth_signature";
/// Bien plus qu'une clé RSA de 8192 bits.
const MAX_KEY: u64 = 64 * 1024;

fn method(config: &OAuth1) -> SignatureMethod {
    config.signature_method.unwrap_or(SignatureMethod::HmacSha1)
}

/// Algorithme de `oauth_body_hash` : celui de la signature, SHA-1 si elle n'en a pas.
pub(super) fn algorithm(config: &OAuth1) -> &'static Algorithm {
    match method(config) {
        SignatureMethod::HmacSha256 | SignatureMethod::RsaSha256 => &SHA256,
        SignatureMethod::HmacSha512 | SignatureMethod::RsaSha512 => &SHA512,
        _ => &SHA1_FOR_LEGACY_USE_ONLY,
    }
}

/// Un formulaire est déjà dans la signature : sa norme interdit alors `oauth_body_hash`.
pub(super) fn has_body_hash(config: &OAuth1, message: &Message) -> bool {
    config.include_body_hash == Some(true) && !is_form(&message.headers)
}

pub(super) async fn sign(
    config: &OAuth1,
    key: Option<&FileRef>,
    message: &mut Message<'_>,
    body: Option<Digest>,
    moment: &Moment,
) -> Result<()> {
    // Après une redirection qui retire le corps, il ne reste que l'en-tête.
    let placement = match config.placement {
        Some(Placement::Body) if message.form.is_none() => Placement::Header,
        placement => placement.unwrap_or(Placement::Header),
    };
    let mut shown = Vec::new();
    for (name, value) in parameters(config, message, body, moment) {
        match placement {
            Placement::Header => shown.push((name.to_owned(), encoded(value.as_bytes()))),
            Placement::Query | Placement::Body => put(message, placement, name, &value),
        }
    }
    let signature = signature(config, key, &base_string(message, &shown)).await?;
    // Encodée comme elle part : un serveur peut répéter l'adresse ou le formulaire en les encodant une fois de plus.
    let sent: String = match placement {
        Placement::Header => encoded(signature.as_bytes()),
        Placement::Query | Placement::Body => byte_serialize(signature.as_bytes()).collect(),
    };
    // PLAINTEXT sans aucun secret : « & » ne cache rien, et tout `%26` de la réponse serait masqué.
    if signature != "&" {
        message.hide(&sent);
        message.hide(&signature);
    }
    if placement != Placement::Header {
        put(message, placement, SIGNATURE, &signature);
        return Ok(());
    }
    shown.push((SIGNATURE.to_owned(), sent));
    shown.sort_unstable();
    let shown = shown
        .iter()
        .map(|(name, value)| format!("{name}=\"{value}\""));
    let realm = text(&config.realm).map(|realm| {
        let realm = realm.replace('\\', "\\\\").replace('"', "\\\"");
        format!("realm=\"{realm}\"")
    });
    let shown: Vec<_> = realm.into_iter().chain(shown).collect();
    let value = format!("OAuth {}", shown.join(", "));
    message.hide(&value);
    message.set(AUTHORIZATION, value, true);
    Ok(())
}

fn text(field: &Option<Text>) -> Option<&str> {
    field.as_deref().filter(|text| !text.is_empty())
}

/// Paramètres du protocole, sans la signature. Bruno envoie toujours `oauth_version`.
fn parameters(
    config: &OAuth1,
    message: &Message,
    body: Option<Digest>,
    moment: &Moment,
) -> Vec<(&'static str, String)> {
    let given = |field: &Option<Text>| text(field).map(str::to_owned);
    let time = || moment.time.unix_timestamp().to_string();
    let hash = has_body_hash(config, message).then(|| {
        // Sans corps, celle d'un texte vide.
        let hash = body.unwrap_or_else(|| digest(algorithm(config), b""));
        STANDARD.encode(hash)
    });
    let all = [
        (
            "oauth_consumer_key",
            Some(given(&config.consumer_key).unwrap_or_default()),
        ),
        (
            "oauth_nonce",
            given(&config.nonce).or_else(|| Some(moment.nonce())),
        ),
        (
            "oauth_signature_method",
            Some(method(config).as_str().to_owned()),
        ),
        (
            "oauth_timestamp",
            given(&config.timestamp).or_else(|| Some(time())),
        ),
        (
            "oauth_version",
            given(&config.version).or_else(|| Some("1.0".into())),
        ),
        ("oauth_token", given(&config.access_token)),
        ("oauth_callback", given(&config.callback_url)),
        ("oauth_verifier", given(&config.verifier)),
        ("oauth_body_hash", hash),
    ];
    let present = all.into_iter();
    present
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
}

/// Met ce paramètre dans l'adresse ou dans le formulaire, à la place de celui du même nom : une redirection a pu rendre
/// ceux de l'étape précédente.
fn put(message: &mut Message, placement: Placement, name: &str, value: &str) {
    if placement == Placement::Query {
        message.url = url::with_query(&message.url, name, value);
        return;
    }
    let form = message.form.take().unwrap_or_default();
    let form = url::with_query(&format!("?{form}"), name, value);
    message.form = Some(Cow::Owned(form[1..].to_owned()));
}

/// Texte signé (RFC 5849, section 3.4.1). `shown` : paramètres de l'en-tête, déjà encodés. Les autres se lisent dans
/// l'adresse et dans le formulaire.
pub(super) fn base_string(message: &Message, shown: &[(String, String)]) -> String {
    let (scheme, _, target) = url::split(&message.url);
    let (path, query) = path_and_query(target);
    let scheme = scheme.to_ascii_lowercase();
    let host = url::host_of(&message.url, &message.headers);
    let form = message.form.as_deref().unwrap_or_default();
    let mut all: Vec<_> = pairs(query).chain(pairs(form)).collect();
    all.extend_from_slice(shown);
    all.retain(|(name, _)| name != SIGNATURE);
    all.sort_unstable();
    let all = all.iter().map(|(name, value)| format!("{name}={value}"));
    let all = all.collect::<Vec<_>>().join("&");
    let address = format!("{scheme}://{host}{path}");
    let method = message.method.to_ascii_uppercase();
    [&*method, &address, &all]
        .map(|part| encoded(part.as_bytes()))
        .join("&")
}

pub(super) async fn signature(
    config: &OAuth1,
    key: Option<&FileRef>,
    base: &str,
) -> Result<String> {
    let secret = |field: &Option<Text>| encoded(text(field).unwrap_or_default().as_bytes());
    let secrets = Zeroizing::new(format!(
        "{}&{}",
        secret(&config.consumer_secret),
        secret(&config.access_token_secret)
    ));
    let algorithm = match method(config) {
        SignatureMethod::Plaintext => return Ok(secrets.to_string()),
        SignatureMethod::HmacSha1 => Some(HMAC_SHA1_FOR_LEGACY_USE_ONLY),
        SignatureMethod::HmacSha256 => Some(HMAC_SHA256),
        SignatureMethod::HmacSha512 => Some(HMAC_SHA512),
        SignatureMethod::RsaSha1 | SignatureMethod::RsaSha256 | SignatureMethod::RsaSha512 => None,
    };
    let base = base.as_bytes();
    if let Some(algorithm) = algorithm {
        let key = Key::new(algorithm, secrets.as_bytes());
        return Ok(STANDARD.encode(hmac::sign(&key, base)));
    }
    let key = private_key(config, key).await?;
    let signature = match method(config) {
        SignatureMethod::RsaSha512 => key.pkcs1v15_sign::<Sha512>(base),
        SignatureMethod::RsaSha256 => key.pkcs1v15_sign::<Sha256>(base),
        _ => key.pkcs1v15_sign::<Sha1>(base),
    };
    signature
        .map(|signature| STANDARD.encode(signature))
        .map_err(|cause| Error::new(Code::SignaturesKey, []).caused_by(cause))
}

/// Clé RSA en PEM, PKCS#1 ou PKCS#8, d'un fichier ou du champ lui-même.
async fn private_key(config: &OAuth1, file: Option<&FileRef>) -> Result<rsa::PrivateKey> {
    let refused = || Error::new(Code::SignaturesKey, []);
    let pem = match (file, &config.private_key) {
        (Some(file), _) => {
            let read = super::read(&file.path, MAX_KEY).await;
            read.map_err(|cause| refused().caused_by(cause))?
        }
        // Comme dans Bruno : un champ d'une ligne peut l'écrire avec des `\n`.
        (None, Some(key)) => Zeroizing::new(key.value.replace("\\n", "\n")),
        (None, None) => return Err(refused()),
    };
    let der = PrivateKeyDer::from_pem_slice(pem.as_bytes());
    match der.map_err(|cause| refused().caused_by(cause))? {
        PrivateKeyDer::Pkcs1(der) => rsa::PrivateKey::from_pkcs1_der(der.secret_pkcs1_der())
            .map_err(|cause| refused().caused_by(cause)),
        PrivateKeyDer::Pkcs8(der) => rsa::PrivateKey::from_pkcs8_der(der.secret_pkcs8_der())
            .map_err(|cause| refused().caused_by(cause)),
        _ => Err(refused()),
    }
}
