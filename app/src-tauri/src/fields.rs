//! Champ du document que vise un refus d'envoyer (docs/06, section 8) : l'erreur se lit alors à côté de lui.

use crate::api::{DocKind, Failure};
use serde_json::Value;

/// Désigne le champ fautif de ce document. Un défaut hérité n'en a pas : son texte cite le niveau. Ce que répond un serveur non
/// plus.
pub fn on_field(mut failure: Failure, kind: DocKind, value: &Value) -> Failure {
    let is_oauth = failure.code.starts_with("oauth.");
    if failure.field.is_none() || is_oauth {
        failure.field = field_of(&failure, kind, value);
    }
    failure
}

fn field_of(failure: &Failure, kind: DocKind, value: &Value) -> Option<String> {
    let auth = match kind {
        DocKind::Request => "/http/auth",
        _ => "/request/auth",
    };
    let is_own = value.pointer(auth).is_some_and(Value::is_object);
    let in_auth = |name: &str| is_own.then(|| format!("{auth}/{name}"));
    let param = |name: &str| failure.params.get(name).map(String::as_str);
    match failure.code.as_str() {
        "request.method" => Some("/http/method".to_owned()),
        "request.header_name" => {
            let position: usize = param("position")?.parse().ok()?;
            Some(format!("/http/headers/{}/name", position.checked_sub(1)?))
        }
        "request.header_value" => own_header(value, param("name")?),
        "request.body_unsupported" | "request.boundary" => Some("/http/body".to_owned()),
        "request.auth_unsupported" => is_own.then(|| auth.to_owned()),
        "request.api_key_name" => in_auth("key"),
        "oauth.callback_url" | "oauth.port" => in_auth("callbackUrl"),
        "oauth.missing" => in_auth(place_of(param("field")?)),
        "oauth.url_scheme" => in_auth(failure.field.as_deref()?),
        code if code.starts_with("request.url_") => Some("/http/url".to_owned()),
        _ => None,
    }
}

/// Ligne active de ce nom, tel qu'écrit. `None` : cet en-tête vient d'un parent.
fn own_header(value: &Value, name: &str) -> Option<String> {
    let headers = value.pointer("/http/headers")?.as_array()?;
    let is_it = |header: &Value| header["name"] == name && header["disabled"] != true;
    let at = headers.iter().rposition(is_it)?;
    Some(format!("/http/headers/{at}/value"))
}

/// Place, dans le fichier, d'un champ OAuth 2.0 que `core::oauth` cite par son seul nom.
fn place_of(name: &str) -> &str {
    match name {
        "clientId" => "credentials/clientId",
        "clientSecret" => "credentials/clientSecret",
        "username" => "resourceOwner/username",
        "password" => "resourceOwner/password",
        name => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Code, avec un paramètre ou le champ que le cœur désigne lui-même ; document ; champ attendu.
    const CASES: &str = "
        request.url_scheme own /http/url
        request.method own /http/method
        request.header_name:position=2 own /http/headers/1/name
        request.header_value:name=X own /http/headers/1/value
        request.header_value:name=X inherited -
        request.body_unsupported own /http/body
        request.auth_unsupported own /http/auth
        oauth.missing:field=clientId own /http/auth/credentials/clientId
        oauth.missing:field=clientId inherited -
        oauth.missing:field=password folder /request/auth/resourceOwner/password
        oauth.url_scheme@accessTokenUrl own /http/auth/accessTokenUrl
        oauth.url_scheme@accessTokenUrl inherited -
        oauth.port folder /request/auth/callbackUrl
        oauth.status own -
        request.file_missing@/http/body/data/1/filePath own /http/body/data/1/filePath";

    #[test]
    fn a_refusal_points_at_the_field_of_the_document_that_has_it() {
        let headers = json!([
            { "name": "X", "value": "a" },
            { "name": "X", "value": "b" },
            { "name": "X", "disabled": true },
        ]);
        let own = json!({ "http": { "auth": { "type": "oauth2" }, "headers": headers } });
        let inherited = json!({ "http": { "auth": "inherit" } });
        let folder = json!({ "request": { "auth": { "type": "oauth2" } } });
        for case in CASES.lines().map(str::trim).filter(|case| !case.is_empty()) {
            let mut words = case.split(' ');
            let [refusal, document, expected] = [(); 3].map(|()| words.next().unwrap());
            let mut failure = Failure::ui(refusal.split([':', '@']).next().unwrap());
            if let Some((_, param)) = refusal.split_once(':') {
                let (name, value) = param.split_once('=').unwrap();
                failure = failure.with(name, value);
            }
            failure.field = refusal.split_once('@').map(|(_, field)| field.to_owned());
            let (kind, value) = match document {
                "own" => (DocKind::Request, &own),
                "inherited" => (DocKind::Request, &inherited),
                _ => (DocKind::Folder, &folder),
            };
            let placed = on_field(failure, kind, value).field;
            assert_eq!(placed.as_deref().unwrap_or("-"), expected, "{case}");
        }
    }
}
