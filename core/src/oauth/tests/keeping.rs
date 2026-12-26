//! Garder, renouveler et placer un jeton.

use super::*;
use std::time::SystemTime;

fn config(sso: &str, fields: Value) -> Grant {
    let url = format!("{sso}/jeton");
    grant(with(
        json!({"flow": "client_credentials", "accessTokenUrl": url}),
        fields,
    ))
}

fn expired() -> Token {
    Token {
        refresh: Some(Secret::new("vieux-renouvellement")),
        expires_at: Some(SystemTime::now() - Duration::from_secs(1)),
        ..token("mort")
    }
}

async fn refreshed(grant: &Grant, held: &Token) -> Result<Token> {
    refresh(&Bench::new().client, grant, held, &silent).await
}

#[tokio::test]
async fn a_renewal_has_its_own_address_and_parameters() {
    let (sso, mut received) = provider(json!({"access_token": "neuf"})).await;
    let added =
        |name: &str, placement: &str| json!([{"name": name, "placement": placement, "value": "1"}]);
    let own = json!({
        "refreshTokenUrl": format!("{sso}/renouveler"), "scope": "lire",
        "credentials": {"clientId": "id", "clientSecret": "s", "placement": "basic_auth_header"},
        "additionalParameters": {
            "accessTokenRequest": added("jamais", "body"), "refreshTokenRequest": added("motif", "query"),
        },
    });
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", "vieux-renouvellement"),
    ];

    refreshed(&config(&sso, own), &expired())
        .await
        .ok()
        .unwrap();
    // Sans adresse propre, celle du jeton.
    refreshed(&config(&sso, json!({"refreshTokenUrl": ""})), &expired())
        .await
        .ok()
        .unwrap();

    let sent = seen(&mut received).await;
    assert_eq!(sent.line, "POST /renouveler?motif=1 HTTP/1.1");
    assert_eq!(sent.header("authorization"), Some("Basic aWQ6cw=="));
    assert_eq!(sent.form(), form);
    let sent = seen(&mut received).await;
    assert_eq!(sent.line, "POST /jeton HTTP/1.1");
    assert_eq!(sent.form()[..2], form);
}

#[tokio::test]
async fn a_renewal_keeps_the_old_refresh_token_unless_replaced() {
    for (answer, kept) in [
        (json!({"access_token": "neuf"}), "vieux-renouvellement"),
        (
            json!({"access_token": "neuf", "refresh_token": "autre"}),
            "autre",
        ),
    ] {
        let (sso, _received) = provider(answer).await;

        let token = refreshed(&config(&sso, json!({})), &expired())
            .await
            .ok()
            .unwrap();

        assert_eq!(token.access.expose(), "neuf");
        assert_eq!(token.refresh.unwrap().expose(), kept);
        assert_eq!(token.expires_at, None, "inconnue, et non celle de l'ancien");
    }
    let error = refreshed(&config("", json!({})), &token("a")).await;
    assert_eq!(error.err().unwrap().to_string(), "oauth.token_needed");
}

/// Un serveur choisit la taille de ses jetons, et les masquer coûte cher. Ils comptent ensemble, l'ancien jeton de
/// renouvellement compris.
#[tokio::test]
async fn tokens_too_large_to_be_hidden_are_refused() {
    const LIMIT: usize = 64 * 1024;
    let outcome = |result: Result<Token>| match result {
        Ok(token) => token.access.expose().len().to_string(),
        Err(error) => error.to_string(),
    };
    let refused = format!("oauth.token_size limit={LIMIT}");
    let client = Bench::new().client;
    let held = Token {
        refresh: Some(Secret::new("r".repeat(1000))),
        ..token("mort")
    };
    for (size, is_kept) in [(LIMIT - 1000, true), (LIMIT - 999, false)] {
        let expected = if is_kept {
            size.to_string()
        } else {
            refused.clone()
        };
        let access = "a".repeat(size);
        let whole = json!({"access_token": access, "refresh_token": "r".repeat(400), "id_token": "i".repeat(600)});
        let (sso, _received) = provider(whole).await;

        let asked = fetch(&client, &config(&sso, json!({})), &no_browser, &silent).await;

        assert_eq!(outcome(asked), expected);
        let (sso, _received) = provider(json!({"access_token": access})).await;
        assert_eq!(
            outcome(refreshed(&config(&sso, json!({})), &held).await),
            expected
        );
    }
}

/// Emploi d'un jeton gardé, contre un serveur qui refuse ou non le renouvellement. Rend le jeton ou
/// l'erreur, puis ce qui a été demandé.
async fn used(held: Option<Token>, settings: Value, is_refused: bool) -> (String, Vec<String>) {
    let (port, mut received) = answering(move |request| {
        if request.contains("grant_type=client_credentials") {
            json_answer("200 OK", &json!({"access_token": "neuf"}))
        } else if is_refused {
            json_answer("400 Bad Request", &json!({"error": "invalid_grant"}))
        } else {
            json_answer("200 OK", &json!({"access_token": "renouvelé"}))
        }
    })
    .await;
    let grant = config(
        &format!("http://sso.test:{port}"),
        json!({"settings": settings}),
    );
    let client = Bench::new().client;
    let result = obtain(&client, &grant, held.as_ref(), &no_browser, &silent).await;
    let mut asked = Vec::new();
    while let Ok(request) = received.try_recv() {
        let request = String::from_utf8(request).unwrap();
        let kind = request.split("grant_type=").nth(1).unwrap();
        asked.push(kind.split('&').next().unwrap().to_owned());
    }
    let result = result.map(|token| token.access.expose().to_owned());
    (result.unwrap_or_else(|error| error.to_string()), asked)
}

#[tokio::test]
async fn a_token_still_valid_costs_nothing() {
    let valid = Token {
        expires_at: Some(SystemTime::now() + Duration::from_secs(3600)),
        ..token("vivant")
    };
    let never = json!({"autoFetchToken": false});
    assert_eq!(
        used(Some(valid), never.clone(), false).await,
        ("vivant".to_owned(), vec![])
    );
    let undated = used(Some(token("sans-date")), never, false).await;
    assert_eq!(undated, ("sans-date".to_owned(), vec![]));
}

/// Un jeton mort n'est jamais rendu, même si le renouvellement échoue.
#[tokio::test]
async fn a_dead_token_is_renewed_or_asked_again() {
    const FETCH: &str = "client_credentials";
    const REFRESH: &str = "refresh_token";
    let settings =
        |fetch: bool, refresh: bool| json!({"autoFetchToken": fetch, "autoRefreshToken": refresh});
    let refused = "oauth.refused reason=invalid_grant";
    for (is_held, settings, is_refused, expected, asked) in [
        (false, json!({}), false, "neuf", &[FETCH][..]),
        (true, settings(true, true), false, "renouvelé", &[REFRESH]),
        (true, settings(true, true), true, "neuf", &[REFRESH, FETCH]),
        // Bruno ne renouvelle que si le fichier le demande.
        (true, json!({}), false, "neuf", &[FETCH]),
        (true, settings(false, true), true, refused, &[REFRESH]),
        (
            true,
            settings(false, false),
            false,
            "oauth.token_needed",
            &[],
        ),
        (
            false,
            settings(false, true),
            false,
            "oauth.token_needed",
            &[],
        ),
    ] {
        let case = format!("{is_held} {settings} {is_refused}");
        let (found, sent) = used(is_held.then(expired), settings, is_refused).await;
        assert_eq!(
            (&*found, sent),
            (
                expected,
                asked.iter().map(|&kind| kind.to_owned()).collect()
            ),
            "{case}"
        );
    }
}

/// Ce que l'appelant fait accepter avant [`obtain`] : ce qui partirait, dans l'ordre, et rien d'autre.
#[test]
fn the_posts_to_come_are_known_before_any_contact() {
    let own = json!({
        "refreshTokenUrl": "http://sso.test/renouveler",
        "additionalParameters": {
            "refreshTokenRequest": [{"name": "motif", "placement": "query", "value": "1"}],
        },
    });
    let configured = |more: Value| config("http://sso.test", with(own.clone(), more));
    let renews = json!({"settings": {"autoRefreshToken": true}});
    let never = json!({"settings": {"autoFetchToken": false}});
    let valid = Token {
        expires_at: Some(SystemTime::now() + Duration::from_secs(3600)),
        ..expired()
    };
    const FETCH: &str = "http://sso.test/jeton";
    const REFRESH: &str = "http://sso.test/renouveler?motif=1";
    for (more, held, expected) in [
        (json!({}), None, &[FETCH][..]),
        (json!({}), Some(expired()), &[FETCH]),
        (renews.clone(), None, &[FETCH]),
        (renews.clone(), Some(expired()), &[REFRESH, FETCH]),
        (renews, Some(valid), &[]),
        (never, None, &[]),
        (json!({"flow": "implicit"}), None, &[]),
        (json!({"accessTokenUrl": "ftp://sso.test/x"}), None, &[]),
    ] {
        let posts = configured(more.clone()).obtaining(held.as_ref());
        let posts: Vec<_> = posts.iter().map(Url::as_str).collect();
        assert_eq!(posts, expected, "{more}");
    }
    // Un geste en demande un quoi que dise le fichier.
    let manual = configured(json!({"settings": {"autoFetchToken": false}}));
    assert_eq!(manual.fetching().unwrap().as_str(), FETCH);
}

/// `Authorization` et adresse de la requête, une fois ce jeton placé.
fn placed(token_config: Value) -> (String, String) {
    let held = Token {
        refresh: Some(Secret::new("r")),
        id: Some(Secret::new("identité")),
        ..token("a b&c")
    };
    let mut resolved = get("http://a.test/x?q=1&jeton=ancien");
    resolved.headers = vec![header("Authorization", "Bearer"), header("X-A", "1")];
    // Dans l'adresse, le jeton est aussi masqué comme il y est écrit.
    let sent = token_config["placement"]["query"]
        .is_string()
        .then_some("a+b%26c");
    let grant = config_of(token_config);
    resolved.grant = Some(grant.clone());
    grant.place(&held, &mut resolved).unwrap();
    assert!(resolved.grant.is_none());
    let names: Vec<_> = resolved.headers.iter().map(|one| &*one.name).collect();
    assert_eq!(
        names,
        ["Authorization", "X-A"],
        "ni double, ni changement d'ordre"
    );
    let hidden: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
    let expected = sent.into_iter().chain(["a b&c", "r", "identité"]);
    assert_eq!(hidden, expected.collect::<Vec<_>>());
    let is_sent = |header: &&Header| header.name.eq_ignore_ascii_case("authorization");
    let sent = resolved.headers.iter().find(is_sent).unwrap();
    assert!(sent.sensitive);
    (sent.value.clone(), resolved.url)
}

#[test]
fn the_token_goes_where_the_configuration_says() {
    for (token_config, expected) in [
        (json!({"placement": {"header": "Bearer"}}), "Bearer a b&c"),
        (json!({"placement": {"header": ""}}), "a b&c"),
        (json!({"placement": {"header": "Jeton"}}), "Jeton a b&c"),
        (json!({}), "Bearer a b&c"),
        (
            json!({"source": "id_token", "placement": {"header": "Bearer"}}),
            "Bearer identité",
        ),
    ] {
        let (header, url) = placed(token_config);
        assert_eq!(
            (&*header, &*url),
            (expected, "http://a.test/x?q=1&jeton=ancien")
        );
    }
    for (name, expected) in [
        ("jeton", "http://a.test/x?q=1&jeton=a+b%26c"),
        ("", "http://a.test/x?q=1&jeton=ancien&access_token=a+b%26c"),
    ] {
        let (header, url) = placed(json!({"placement": {"query": name}}));
        assert_eq!((&*header, &*url), ("Bearer", expected));
    }
    let grant = config_of(json!({"source": "id_token"}));
    let error = grant.place(&token("a"), &mut get("http://a.test/"));
    assert_eq!(error.unwrap_err().to_string(), "oauth.id_token");
}

fn config_of(token_config: Value) -> Grant {
    config("http://sso.test", json!({"tokenConfig": token_config}))
}

/// Oublier de placer le jeton ne fait pas partir la requête sans lui.
#[tokio::test]
async fn a_request_still_waiting_for_its_token_is_not_sent() {
    let (port, mut received) = servers::replying(servers::OK).await;
    let mut request = get(format!("http://a.test:{port}/"));
    request.grant = Some(config_of(json!({})));
    let bench = Bench::new();

    let error = bench
        .client
        .send(&request, None, &silent)
        .await
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "oauth.token_needed");
    assert!(received.try_recv().is_err());

    let grant = request.grant.take().unwrap();
    grant.place(&token("acces"), &mut request).unwrap();
    bench
        .client
        .send(&request, None, &silent)
        .await
        .ok()
        .unwrap();
    assert_eq!(
        seen(&mut received).await.header("authorization"),
        Some("Bearer acces")
    );
}

/// D-AUTH-01 : ce qui change le jeton change la clé, et rien d'autre.
#[test]
fn the_fingerprint_follows_what_decides_of_the_token() {
    let base = json!({
        "flow": "authorization_code", "authorizationUrl": "http://sso.test/a", "accessTokenUrl": "http://sso.test/t",
        "credentials": {"clientId": "id", "clientSecret": "s"}, "scope": "lire",
        "additionalParameters": {"accessTokenRequest": [{"name": "audience", "placement": "body", "value": "x"}]},
    });
    let print = |changes: Value| grant(with(base.clone(), changes)).fingerprint();
    let same = print(json!({}));
    for unrelated in [
        json!({"state": "autre"}),
        json!({"settings": {"autoFetchToken": false, "autoRefreshToken": true}}),
        json!({"tokenConfig": {"placement": {"query": "jeton"}}}),
        json!({"callbackUrl": "http://localhost:1/", "pkce": {"disabled": true}}),
    ] {
        assert_eq!(print(unrelated.clone()), same, "{unrelated}");
    }
    let parameter = |name: &str, value: &str| json!({"additionalParameters": {"accessTokenRequest": [{"name": name, "placement": "body", "value": value}]}});
    let mut seen = vec![same];
    for related in [
        json!({"flow": "client_credentials"}),
        json!({"accessTokenUrl": "http://recette.test/t"}),
        json!({"authorizationUrl": "http://recette.test/a"}),
        json!({"credentials": {"clientId": "autre", "clientSecret": "s"}}),
        json!({"credentials": {"clientId": "id", "clientSecret": "autre"}}),
        // Deux champs voisins n'échangent pas un morceau.
        json!({"credentials": {"clientId": "ids", "clientSecret": ""}}),
        json!({"resourceOwner": {"username": "ada"}}),
        json!({"resourceOwner": {"password": "ada"}}),
        json!({"scope": "écrire"}),
        json!({"tokenConfig": {"id": "second"}}),
        parameter("audience", "y"),
        parameter("audiencex", ""),
    ] {
        let print = print(related.clone());
        assert!(!seen.contains(&print), "{related}");
        seen.push(print);
    }
}
