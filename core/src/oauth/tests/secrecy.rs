//! Un jeton n'apparaît ni dans un événement, ni dans une erreur, ni sur le disque.

use super::*;

/// Tout ce qu'un serveur de jetons peut glisser une valeur sensible où il ne devrait pas.
fn talkative(status: &str, body: &str) -> Vec<u8> {
    let headers =
        format!("X-Jeton: {SENTINEL}\r\nSet-Cookie: a={SENTINEL}\r\nLocation: /{SENTINEL}");
    let head = format!("HTTP/1.1 {status} {SENTINEL}\r\n{headers}\r\n: {SENTINEL}");
    format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into()
}

/// Chaque champ sensible de la configuration porte la même valeur.
fn sentinel_grant(port: u16) -> Grant {
    let added = |name: &str, placement: &str| json!({"name": name, "placement": placement, "value": SENTINEL});
    grant(json!({
        "flow": "resource_owner_password_credentials", "accessTokenUrl": format!("http://sso.test:{port}/"),
        "credentials": {"clientId": "id", "clientSecret": SENTINEL, "placement": "basic_auth_header"},
        "resourceOwner": {"username": "ada", "password": SENTINEL},
        "additionalParameters": {"accessTokenRequest": [added("q", "query"), added("X-Cle", "header")]},
    }))
}

#[tokio::test]
async fn no_event_and_no_error_quotes_a_secret() {
    let tokens = json!({
        "access_token": SENTINEL, "refresh_token": SENTINEL, "id_token": SENTINEL,
        "token_type": SENTINEL, "expires_in": SENTINEL,
    });
    let refusal = json!({"error": SENTINEL, "error_description": SENTINEL, "error_uri": SENTINEL});
    for (status, body, is_token) in [
        ("200", tokens.to_string(), true),
        ("400", refusal.to_string(), false),
        ("500", SENTINEL.to_owned(), false),
        ("200", format!("{{\"access_token\": \"{SENTINEL}"), false),
        ("302", String::new(), false),
    ] {
        let (port, _received) = answering(move |_| talkative(status, &body)).await;
        let events = Mutex::new(Vec::new());
        let note = |event| events.lock().unwrap().push(event);
        let bench = Bench::new();

        let result = fetch(&bench.client, &sentinel_grant(port), &no_browser, &note).await;

        let events = events.into_inner().unwrap();
        let is_answer = |event: &Event| matches!(event, Event::Response { .. });
        assert!(events.iter().any(is_answer), "{events:?}");
        assert!(!format!("{events:?}").contains(SENTINEL), "{events:?}");
        assert_eq!(result.is_ok(), is_token);
        if let Err(error) = &result {
            let json = serde_json::to_string(error).unwrap();
            assert!(
                !format!("{error} {error:?} {json}").contains(SENTINEL),
                "{error}"
            );
        }
        assert_eq!(bench.stored(), 0, "réponse écrite sur le disque");
    }
}

/// Un envoi peut changer de fil, et l'appelant l'abandonner à tout moment.
#[test]
fn asking_can_move_between_threads() {
    fn movable<T: Send>(_: &T) {}
    let (client, config) = (Bench::new().client, grant(json!({"flow": "implicit"})));
    movable(&obtain(&client, &config, None, &no_browser, &silent));
}
