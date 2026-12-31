//! Seules les signatures passent en Rust. Les règles de validation des claims restent celles du paquet npm.
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jsonwebtoken::{Algorithm, AlgorithmFamily, DecodingKey, EncodingKey, crypto};
use rquickjs::{Ctx, Exception, Result};

/// Une clé en base64 est un secret partagé qui n'est pas du texte. Une clé PEM est toujours du texte.
fn bytes_of(ctx: &Ctx<'_>, key: String, is_base64: bool) -> Result<Vec<u8>> {
    let decoded = match is_base64 {
        true => STANDARD.decode(key),
        false => Ok(key.into_bytes()),
    };
    decoded.map_err(|_| Exception::throw_type(ctx, "invalid key"))
}

fn algorithm(ctx: &Ctx<'_>, name: &str, key: &[u8]) -> Result<Algorithm> {
    let invalid = || Exception::throw_type(ctx, "invalid algorithm or key");
    let alg = name.parse::<Algorithm>().map_err(|_| invalid())?;
    // Une clé PEM, même invalide, ne doit jamais servir de secret partagé.
    match alg.family() {
        AlgorithmFamily::Hmac if !key.is_empty() && !is_pem(key) => Ok(alg),
        AlgorithmFamily::Ec | AlgorithmFamily::Rsa if key.len() <= 65536 => Ok(alg),
        _ => Err(invalid()),
    }
}

fn is_pem(key: &[u8]) -> bool {
    memchr::memmem::find(key, b"-----BEGIN").is_some()
}

pub(super) fn is_ec(key: String) -> bool {
    key.len() <= 65536 && DecodingKey::from_ec_pem(key.as_bytes()).is_ok()
}

pub(super) fn sign(
    ctx: Ctx<'_>,
    name: String,
    key: String,
    is_base64: bool,
    message: String,
) -> Result<String> {
    let bytes = &*bytes_of(&ctx, key, is_base64)?;
    let alg = algorithm(&ctx, &name, bytes)?;
    match alg.family() {
        AlgorithmFamily::Hmac => EncodingKey::from_secret(bytes),
        AlgorithmFamily::Rsa => EncodingKey::from_rsa_pem(bytes),
        AlgorithmFamily::Ec => EncodingKey::from_ec_pem(bytes),
        _ => return Err(Exception::throw_type(&ctx, "invalid algorithm")),
    }
    .and_then(|key| crypto::sign(message.as_bytes(), &key, alg))
    .map_err(|_| Exception::throw_type(&ctx, "invalid signing key"))
}

pub(super) fn verify(
    ctx: Ctx<'_>,
    name: String,
    key: String,
    is_base64: bool,
    message: String,
    signature: String,
) -> Result<bool> {
    let bytes = &*bytes_of(&ctx, key, is_base64)?;
    let alg = algorithm(&ctx, &name, bytes)?;
    let result = match alg.family() {
        AlgorithmFamily::Hmac => DecodingKey::from_secret(bytes),
        AlgorithmFamily::Rsa => DecodingKey::from_rsa_pem(bytes),
        AlgorithmFamily::Ec => DecodingKey::from_ec_pem(bytes),
        _ => return Ok(false),
    };
    Ok(result
        .and_then(|key| crypto::verify(&signature, message.as_bytes(), &key, alg))
        .unwrap_or(false))
}
