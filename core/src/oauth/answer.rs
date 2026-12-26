//! Réponse d'un serveur de jetons, ou retour du parcours implicite.

use super::Token;
use crate::error::{Code, Error, Result};
use crate::vault::Secret;
use serde_json::{Map, Value};
use std::time::{Duration, SystemTime};
use url::form_urlencoded;

pub(super) type Fields = Map<String, Value>;

/// Motifs de la norme : RFC 6749 (sections 4.1.2.1 et 5.2) et OpenID Connect Core (section 3.1.2.6). Un
/// autre texte peut contenir n'importe quoi : il n'est pas cité.
const REASONS: [&str; 18] = [
    "access_denied",
    "account_selection_required",
    "consent_required",
    "interaction_required",
    "invalid_client",
    "invalid_grant",
    "invalid_request",
    "invalid_request_object",
    "invalid_request_uri",
    "invalid_scope",
    "login_required",
    "request_not_supported",
    "server_error",
    "temporarily_unavailable",
    "unauthorized_client",
    "unsupported_grant_type",
    "unsupported_response_type",
    "unsupported_token_type",
];

/// Un formulaire encodé, sous la même forme qu'un objet JSON.
pub(super) fn form(text: &[u8]) -> Fields {
    let pairs = form_urlencoded::parse(text);
    pairs
        .map(|(name, value)| (name.into_owned(), Value::from(value)))
        .collect()
}

/// JSON, ou formulaire encodé comme en rendent encore quelques serveurs, quel que soit le type annoncé.
pub(super) fn token(status: u16, body: &[u8], asked_at: SystemTime) -> Result<Token> {
    let fields = match serde_json::from_slice(body) {
        Ok(Value::Object(fields)) => fields,
        _ => form(body),
    };
    // Certains serveurs annoncent un refus avec le statut 200.
    if let Some(error) = refusal(&fields) {
        return Err(error);
    }
    if !(200..300).contains(&status) {
        return Err(Error::new(
            Code::OauthStatus,
            [("status", status.to_string())],
        ));
    }
    read(&fields, asked_at)
}

/// Refus annoncé par le serveur.
pub(super) fn refusal(fields: &Fields) -> Option<Error> {
    let error = fields
        .get("error")?
        .as_str()
        .filter(|error| !error.is_empty())?;
    let reason = REASONS.into_iter().find(|known| *known == error);
    let reason = ("reason", reason.unwrap_or("?").to_owned());
    Some(Error::new(Code::OauthRefused, [reason]))
}

/// `asked_at` : début de la demande, d'où part la durée annoncée.
pub(super) fn read(fields: &Fields, asked_at: SystemTime) -> Result<Token> {
    let secret = |name: &str| {
        let text = fields.get(name)?.as_str()?;
        // Un saut de ligne ajouterait un en-tête à la requête.
        let is_usable = !text.trim().is_empty() && !text.contains(char::is_control);
        is_usable.then(|| Secret::new(text))
    };
    let access = secret("access_token").ok_or_else(|| Error::new(Code::OauthResponse, []))?;
    Ok(Token {
        access,
        refresh: secret("refresh_token"),
        id: secret("id_token"),
        expires_at: fields
            .get("expires_in")
            .and_then(|given| expiry(given, asked_at)),
    })
}

/// Durée en secondes, écrite en nombre ou en texte. Nulle ou négative : jeton déjà expiré.
fn expiry(given: &Value, asked_at: SystemTime) -> Option<SystemTime> {
    let seconds = match given {
        Value::Number(seconds) => seconds.as_f64()?,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };
    let seconds = if seconds < 0.0 { 0.0 } else { seconds };
    asked_at.checked_add(Duration::try_from_secs_f64(seconds).ok()?)
}
