//! Lecture de la réponse d'un serveur de jetons, aussi tolérante que sans danger.

use super::*;
use std::time::SystemTime;

fn asked_at() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1000)
}

fn read(status: u16, body: &str) -> Result<Token> {
    answer::token(status, body.as_bytes(), asked_at())
}

fn error(status: u16, body: &str) -> String {
    read(status, body).err().unwrap().to_string()
}

#[test]
fn json_and_encoded_forms_are_read_alike() {
    for body in [
        r#"{"access_token": "a b", "token_type": "bearer", "refresh_token": "r", "id_token": "i", "expires_in": 60, "scope": "x"}"#,
        "access_token=a+b&token_type=bearer&refresh_token=r&id_token=i&expires_in=60&scope=x",
    ] {
        let token = read(200, body).ok().unwrap();
        let text = |secret: &Option<Secret>| secret.as_ref().map(|one| one.expose().to_owned());
        assert_eq!(token.access.expose(), "a b");
        assert_eq!(
            (text(&token.refresh).unwrap(), text(&token.id).unwrap()),
            ("r".into(), "i".into())
        );
        assert_eq!(token.expires_at, Some(asked_at() + Duration::from_secs(60)));
    }
}

#[test]
fn any_expiry_is_understood_or_unknown() {
    let after = |seconds| Some(asked_at() + Duration::from_secs(seconds));
    for (given, expected) in [
        ("3600", after(3600)),
        ("\"3600\"", after(3600)),
        ("\" 3600 \"", after(3600)),
        ("3600.0", after(3600)),
        ("null", None),
        ("\"bientôt\"", None),
        ("\"\"", None),
        ("true", None),
        ("[1]", None),
        ("1e300", None),
        ("\"NaN\"", None),
        ("\"inf\"", None),
        // Déjà expiré : employé une fois, jamais gardé pour valable.
        ("0", after(0)),
        ("-1", after(0)),
        ("\"-99999999999999999999\"", after(0)),
    ] {
        let token = read(
            200,
            &format!(r#"{{"access_token": "a", "expires_in": {given}}}"#),
        );
        assert_eq!(token.ok().unwrap().expires_at, expected, "{given}");
    }
    let mut old = token("a");
    assert!(!old.is_expired(), "durée inconnue");
    old.expires_at = after(0);
    assert!(old.is_expired());
}

/// Le type annoncé est souvent autre chose qu'un type d'authentification : `BearerToken`, `bot`, `N_A`.
/// L'envoi reste celui de l'aperçu, comme dans Bruno.
#[test]
fn the_announced_type_does_not_change_what_is_sent() {
    let config = grant(json!({"flow": "client_credentials"}));
    for kind in [
        "null",
        "7",
        "\"bearer\"",
        "\"BearerToken\"",
        "\"bot\"",
        "\"N_A\"",
        "\"a\\r\\nX-Pirate: 1\"",
    ] {
        let body = format!(r#"{{"access_token": "t", "token_type": {kind}}}"#);
        let mut request = get("http://a.test/");

        let token = read(200, &body).ok().unwrap();
        config.place(&token, &mut request).unwrap();

        assert_eq!(request.headers[0].value, "Bearer t", "{kind}");
    }
}

#[test]
fn a_refusal_is_named_and_nothing_else_is_quoted() {
    for (status, body, expected) in [
        (
            400,
            r#"{"error": "invalid_grant", "error_description": "s3cr3t"}"#,
            "oauth.refused reason=invalid_grant",
        ),
        (
            400,
            "error=invalid_client&error_description=s3cr3t",
            "oauth.refused reason=invalid_client",
        ),
        // GitHub refuse avec le statut 200.
        (
            200,
            r#"{"error": "unauthorized_client"}"#,
            "oauth.refused reason=unauthorized_client",
        ),
        (400, r#"{"error": "s3cr3t"}"#, "oauth.refused reason=?"),
        (
            403,
            r#"{"error": {"message": "s3cr3t"}}"#,
            "oauth.status status=403",
        ),
        (500, "<html>s3cr3t</html>", "oauth.status status=500"),
        (307, "", "oauth.status status=307"),
        // Un jeton rendu avec un statut d'erreur n'en est pas un.
        (
            401,
            r#"{"access_token": "s3cr3t"}"#,
            "oauth.status status=401",
        ),
    ] {
        assert_eq!(error(status, body), expected, "{body}");
    }
}

#[test]
fn an_answer_without_a_usable_token_is_refused() {
    for body in [
        "",
        "null",
        "[]",
        "<html>access_token</html>",
        r#"{"access_token": ""}"#,
        r#"{"access_token": " "}"#,
        r#"{"access_token": 7}"#,
        r#"{"access_token": null, "error": null}"#,
        // Un saut de ligne ajouterait un en-tête à la requête.
        r#"{"access_token": "a\r\nX-Pirate: 1"}"#,
        "\u{fffd}\u{0}",
    ] {
        assert_eq!(error(200, body), "oauth.response", "{body}");
    }
    let token = read(
        200,
        r#"{"access_token": "a", "error": "", "refresh_token": "", "id_token": "\n"}"#,
    );
    let token = token.ok().unwrap();
    assert!(token.refresh.is_none() && token.id.is_none());
}
