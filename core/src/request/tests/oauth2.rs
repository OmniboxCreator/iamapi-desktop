//! Configuration OAuth 2.0 rendue par la résolution. La suite est dans `oauth::tests`.

use super::*;

fn oauth2(fields: Value) -> Value {
    let mut auth = json!({"type": "oauth2", "flow": "client_credentials"});
    let fields = fields.as_object().unwrap().clone();
    auth.as_object_mut().unwrap().extend(fields);
    auth
}

/// Chaque champ cite une variable. `id` en rend une autre : ce que rend une variable n'est jamais relu.
#[test]
fn every_field_is_rendered_once() {
    let texts = [
        "authorizationUrl",
        "accessTokenUrl",
        "refreshTokenUrl",
        "callbackUrl",
        "scope",
        "state",
    ];
    let mut fields = json!({
        "credentials": {"clientId": "{{id}}", "clientSecret": "{{id}}"},
        "resourceOwner": {"username": "{{id}}", "password": "{{id}}"},
        "tokenConfig": {"id": "{{id}}", "placement": {"header": "{{id}}"}},
    });
    let list = json!([{"name": "{{id}}", "value": "{{id}}"}]);
    let lists = [
        "authorizationRequest",
        "accessTokenRequest",
        "refreshTokenRequest",
    ];
    let lists: serde_json::Map<_, _> = lists
        .map(|name| (name.to_owned(), list.clone()))
        .into_iter()
        .collect();
    fields["additionalParameters"] = lists.into();
    for name in texts {
        fields[name] = "{{id}}".into();
    }

    let resolved = http(json!({"auth": oauth2(fields)}))
        .add("id", VarValue::Literal(json!("{{autre}}")))
        .ok();

    let grant = resolved.grant.unwrap();
    let auth = model::Auth::OAuth2(grant.config);
    let mut request = Request::from_value(&get("").request).value;
    let Details::Http(http) = &mut request.details else {
        panic!()
    };
    http.auth = Some(auth);
    let written = request.to_value().to_string();
    assert_eq!(
        written.matches("{{autre}}").count(),
        texts.len() + 12,
        "{written}"
    );
    assert!(!written.contains("{{id}}"), "{written}");
    assert!(resolved.missing.is_empty());
}

#[test]
fn secrets_of_the_configuration_are_hidden() {
    let added =
        json!({"accessTokenRequest": [{"name": "a", "placement": "body", "value": "{{autre}}"}]});
    let resolved = http(json!({"auth": oauth2(json!({
        "credentials": {"clientSecret": "{{secret}}"},
        "resourceOwner": {"password": "en clair"},
        "additionalParameters": added,
    }))}))
    .secret("secret", "s3cr3t")
    .secret("autre", "s3cr3t-2")
    .ok();

    for hidden in ["s3cr3t", "s3cr3t-2", "en clair"] {
        assert!(resolved.hides(hidden), "{hidden}");
    }
}

/// Ni redirection, ni certificat passé outre : la demande de jeton porte le secret du client.
#[test]
fn the_token_request_borrows_the_settings_of_the_request() {
    let mut case = http(json!({"auth": oauth2(json!({}))}))
        .settings(json!({"timeout": 1500, "followRedirects": true, "maxRedirects": 9}));
    case.defaults.verify_tls = false;
    case.defaults.proxy = Proxy::Off;

    let grant = case.ok().grant.unwrap();

    let expected = Settings {
        timeout: Some(Duration::from_millis(1500)),
        redirects: None,
        forward_auth: false,
        verify_tls: false,
        insecure: None,
        allowed_sessions: Vec::new(),
    };
    assert_eq!(grant.settings, expected);
    assert!(matches!(grant.proxy, Proxy::Off));
}

/// L'aperçu montre où ira le jeton, et l'en-tête écrit à la main n'y figure plus.
#[test]
fn a_header_holds_the_place_of_the_token() {
    let headers = json!([{"name": "authorization", "value": "{{absente}}"}]);
    for (placement, expected) in [
        (json!({}), Some("Bearer")),
        (json!({"header": "Jeton "}), Some("Jeton")),
        (json!({"header": ""}), Some("")),
        // Comme dans Bruno, l'en-tête l'emporte si les deux sont écrits.
        (json!({"header": "X", "query": "q"}), Some("X")),
        (json!({"query": "q"}), None),
    ] {
        let auth = oauth2(json!({"tokenConfig": {"placement": placement}}));
        let resolved = http(json!({"headers": headers, "auth": auth}))
            .var("absente", "écrit")
            .ok();

        assert_eq!(resolved.auth.as_ref().unwrap().kind, "oauth2");
        if let Some(expected) = expected {
            let header = resolved.header("Authorization");
            assert_eq!(header.value, expected);
            assert!(header.sensitive && header.origin == HeaderOrigin::Auth);
        } else {
            assert_eq!(resolved.values("Authorization"), ["écrit"]);
        }
        assert_eq!(resolved.url, "http://h/x");
    }
    let auth = oauth2(json!({"tokenConfig": {"placement": {"header": "a\nb"}}}));
    assert_eq!(http(json!({"auth": auth})).code(), Code::RequestHeaderValue);
}

#[test]
fn an_incomplete_configuration_says_what_is_missing() {
    let resolved = http(json!({"auth": oauth2(json!({
        "accessTokenUrl": "{{sso}}/jeton", "state": "{{$guid}}",
        "credentials": {"clientSecret": "{{secret}}"},
    }))}))
    .add("secret", VarValue::MissingSecret)
    .ok();

    let missing: Vec<_> = resolved.missing.iter().map(|one| &*one.name).collect();
    assert_eq!(missing, ["sso", "$guid", "secret"]);
    assert!(resolved.secrets.is_empty());

    for flow in [Value::Null, json!("device_code")] {
        let error = http(json!({"auth": oauth2(json!({"flow": flow}))})).error();
        assert_eq!(error.to_string(), "request.auth_unsupported kind=oauth2");
    }
}
