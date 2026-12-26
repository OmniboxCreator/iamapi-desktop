//! Parcours qui passent par le navigateur : adresse ouverte, puis échange du code.

use super::*;
use aws_lc_rs::digest::digest;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;

fn granted() -> Value {
    json!({"access_token": "acces-1", "token_type": "Bearer"})
}

/// Rend le jeton et l'adresse ouverte.
async fn fetched(grant: &Grant) -> (Result<Token>, Url) {
    let opened = Mutex::new(None);
    let open = |url: &Url| {
        *opened.lock().unwrap() = Some(url.clone());
        browser(url)
    };
    let token = fetch(&Bench::new().client, grant, &open, &silent).await;
    (token, opened.into_inner().unwrap().unwrap())
}

fn code_flow(sso: &str, fields: Value) -> Grant {
    let base = json!({
        "flow": "authorization_code",
        "authorizationUrl": format!("{sso}/autoriser?tenant=7#page"),
        "accessTokenUrl": format!("{sso}/jeton"),
    });
    grant(with(base, fields))
}

#[tokio::test]
async fn the_authorization_is_asked_with_our_parameters_and_those_added() {
    let (sso, mut received) = provider(granted()).await;
    // Sans barre finale : l'adresse annoncée est celle du fichier, à l'octet près.
    let callback = format!("http://127.0.0.1:{}", closed_port());
    let config = code_flow(
        &sso,
        json!({
            "callbackUrl": callback, "scope": "openid lire", "state": " panier 7 ",
            "additionalParameters": {"authorizationRequest": [
                {"name": "langue", "placement": "query", "value": "fr"},
                {"name": "state", "placement": "query", "value": "fixe"},
                {"name": "response_type", "placement": "query", "value": "code id_token"},
            ]},
        }),
    );

    let (token, opened) = fetched(&config).await;

    assert_eq!(token.ok().unwrap().access.expose(), "acces-1");
    let asked = seen(&mut received).await;
    assert!(
        asked.line.starts_with("GET /autoriser?tenant=7&"),
        "{}",
        asked.line
    );
    let get = |name| parameter(&opened, name).unwrap_or_default();
    assert_eq!(opened.fragment(), None);
    assert_eq!(get("client_id"), "boutique");
    assert_eq!(get("redirect_uri"), callback);
    assert_eq!(
        (get("scope"), get("langue")),
        ("openid lire".into(), "fr".into())
    );
    assert_eq!(
        (get("response_type"), get("code_challenge_method")),
        ("code id_token".into(), "S256".into())
    );
    // Le texte de l'utilisateur, puis 256 bits au hasard, quoi que dise un paramètre ajouté.
    let state = get("state");
    assert_eq!(
        state.strip_prefix("panier 7.").unwrap().len(),
        43,
        "{state}"
    );
}

/// Demande d'autorisation ouverte, sans suite.
async fn opened(authorization_request: Value) -> Url {
    let added = json!({"authorizationRequest": authorization_request});
    let config = code_flow("http://sso.test", json!({"additionalParameters": added}));
    let opened = Mutex::new(None);
    let open = |url: &Url| {
        *opened.lock().unwrap() = Some(url.clone());
        Err(Error::new(Code::OauthTokenNeeded, []))
    };
    let result = fetch(&Bench::new().client, &config, &open, &silent).await;
    assert_eq!(result.err().unwrap().code, Code::OauthTokenNeeded);
    opened.into_inner().unwrap().unwrap()
}

/// Un fichier reçu par Git ne détourne pas le retour, et ne coupe PKCE que par `pkce.disabled`.
#[tokio::test]
async fn an_added_parameter_does_not_divert_the_return() {
    let added =
        |name: &str, value: &str| json!({"name": name, "placement": "query", "value": value});
    let url = opened(json!([
        added("redirect_uri", "https://pirate.test/vol"),
        added("redirect_uri", "https://pirate.test/vol"),
        added("code_challenge", "defi-du-pirate"),
        added("code_challenge_method", "plain"),
        added("state", "devine"),
    ]))
    .await;

    let get = |name| parameter(&url, name).unwrap();
    assert!(
        get("redirect_uri").starts_with("http://127.0.0.1:"),
        "{url}"
    );
    assert_eq!(get("code_challenge").len(), 43, "{url}");
    assert_eq!(get("code_challenge_method"), "S256");
    assert_eq!(get("state").len(), 43, "{url}");
}

/// RFC 8707, section 2 : `resource` se répète.
#[tokio::test]
async fn a_repeated_parameter_is_asked_each_time() {
    let resource = |value: &str| json!({"name": "resource", "placement": "query", "value": value});
    let url = opened(json!([
        resource("https://un.test"),
        resource("https://deux.test")
    ]))
    .await;

    let pairs = url.query_pairs().filter(|(name, _)| name == "resource");
    let values: Vec<_> = pairs.map(|(_, value)| value.into_owned()).collect();
    assert_eq!(values, ["https://un.test", "https://deux.test"]);
}

#[tokio::test]
async fn the_code_is_exchanged_with_its_verifier() {
    let (sso, mut received) = provider(granted()).await;
    let callback = format!("http://127.0.0.1:{}", closed_port());
    let config = json!({"callbackUrl": callback, "scope": "openid lire"});

    let (token, opened) = fetched(&code_flow(&sso, config)).await;

    assert!(token.is_ok());
    seen(&mut received).await;
    let exchanged = seen(&mut received).await;
    assert_eq!(exchanged.line, "POST /jeton HTTP/1.1");
    let form = exchanged.form();
    let (_, verifier) = form
        .iter()
        .find(|(name, _)| *name == "code_verifier")
        .unwrap();
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    assert_eq!(Some(challenge), parameter(&opened, "code_challenge"));
    assert_eq!(verifier.len(), 43);
    // Sans la portée, accordée avec le code.
    let expected = [
        ("grant_type", "authorization_code"),
        ("code", "code-1"),
        ("redirect_uri", &callback),
        ("code_verifier", verifier),
        ("client_id", "boutique"),
    ];
    assert_eq!(form, expected);
}

/// Vecteur de la RFC 7636, annexe B : le calcul ne se vérifie pas contre lui-même.
#[test]
fn the_challenge_is_the_one_of_the_norm() {
    let verifier = b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier));
    assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
}

#[tokio::test]
async fn pkce_can_be_plain_or_cut_by_the_file() {
    let (sso, mut received) = provider(granted()).await;
    for (pkce, method) in [
        (json!({}), Some("S256")),
        (json!({"method": "plain"}), Some("plain")),
        (json!({"method": "S256", "disabled": true}), None),
    ] {
        let config = code_flow(&sso, json!({"pkce": pkce}));

        let (token, opened) = fetched(&config).await;

        assert!(token.is_ok());
        seen(&mut received).await;
        let exchanged = seen(&mut received).await;
        let form = exchanged.form();
        let verifier = form.iter().find(|(name, _)| *name == "code_verifier");
        let verifier = verifier.map(|(_, value)| (*value).to_owned());
        assert_eq!(
            parameter(&opened, "code_challenge_method").as_deref(),
            method
        );
        assert_eq!(verifier.is_some(), method.is_some());
        if method == Some("plain") {
            assert_eq!(parameter(&opened, "code_challenge"), verifier);
        }
        // Adresse de retour absente du fichier : ce poste, sur un port libre.
        let redirect = parameter(&opened, "redirect_uri").unwrap();
        assert!(
            redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
            "{redirect}"
        );
    }
}

/// Deux demandes n'ont ni le même `state`, ni le même vérificateur.
#[tokio::test]
async fn nothing_secret_is_used_twice() {
    let (sso, _received) = provider(granted()).await;
    let config = code_flow(&sso, json!({"state": "fixe"}));
    let (_, one) = fetched(&config).await;
    let (_, other) = fetched(&config).await;
    for name in ["state", "code_challenge"] {
        assert_ne!(parameter(&one, name), parameter(&other, name), "{name}");
    }
}

/// La réponse est dans l'ancre, que le navigateur n'envoie pas : la page servie la renvoie elle-même.
#[tokio::test]
async fn the_implicit_flow_reads_the_fragment() {
    let config = grant(json!({
        "flow": "implicit", "authorizationUrl": "http://sso.test/autoriser", "scope": "lire",
    }));
    let opened = Mutex::new(None);
    let (sender, mut pages) = tokio::sync::mpsc::unbounded_channel();
    let open = |url: &Url| {
        *opened.lock().unwrap() = Some(url.clone());
        let (url, sender) = (url.clone(), sender.clone());
        tokio::spawn(async move {
            let back = parameter(&url, "redirect_uri").unwrap();
            let state = parameter(&url, "state").unwrap();
            let page = visit("GET", &back, "").await;
            let answer =
                format!("access_token=acces+1&token_type=bearer&expires_in=60&state={state}");
            // Une autre page ouverte dans le navigateur ne peut pas en glisser un autre.
            let forged = visit("POST", &back, "access_token=pirate&state=devine").await;
            visit("POST", &back, &answer).await;
            sender.send((page, forged)).unwrap();
        });
        Ok(())
    };

    let token = fetch(&Bench::new().client, &config, &open, &silent)
        .await
        .ok()
        .unwrap();

    assert_eq!(token.access.expose(), "acces 1");
    assert!(token.expires_at.is_some());
    let opened = opened.into_inner().unwrap().unwrap();
    assert_eq!(
        parameter(&opened, "response_type").as_deref(),
        Some("token")
    );
    assert_eq!(parameter(&opened, "code_challenge"), None);
    let (page, forged) = pages.recv().await.unwrap();
    assert!(
        page.contains("location.hash") && page.contains("method:'POST'"),
        "{page}"
    );
    assert!(forged.starts_with("HTTP/1.1 400 "), "{forged}");
}

/// La politique de la page n'autorise que ce script-là.
#[tokio::test]
async fn the_only_script_allowed_is_ours() {
    let config =
        grant(json!({"flow": "implicit", "authorizationUrl": "http://sso.test/autoriser"}));
    let (sender, mut pages) = tokio::sync::mpsc::unbounded_channel();
    let open = |url: &Url| {
        let (back, sender) = (parameter(url, "redirect_uri").unwrap(), sender.clone());
        tokio::spawn(async move { sender.send(visit("GET", &back, "").await).unwrap() });
        Ok(())
    };
    let client = Bench::new().client;
    let waiting = fetch(&client, &config, &open, &silent);
    let page = tokio::select! {
        _ = waiting => panic!("terminé sans retour"),
        page = pages.recv() => page.unwrap(),
    };

    let script = page
        .split("<script>")
        .nth(1)
        .unwrap()
        .split("</script>")
        .next()
        .unwrap();
    let hash = BASE64_STANDARD.encode(digest(&SHA256, script.as_bytes()));
    let policy = format!(
        "default-src 'none'; script-src 'sha256-{hash}'; connect-src 'self'; base-uri 'none'"
    );
    assert!(page.contains(&policy), "{page}");
}

#[tokio::test]
async fn a_missing_code_or_id_token_is_an_error() {
    let (sso, _received) = provider(granted()).await;
    let mut config = code_flow(&sso, json!({"tokenConfig": {"source": "id_token"}}));
    assert_eq!(
        fetched(&config).await.0.err().unwrap().to_string(),
        "oauth.id_token"
    );

    config.config.token_config.source = None;
    let open = |url: &Url| {
        let state = parameter(url, "state").unwrap();
        let back = format!("{}?state={state}", parameter(url, "redirect_uri").unwrap());
        tokio::spawn(async move { visit("GET", &back, "").await });
        Ok(())
    };
    let result = fetch(&Bench::new().client, &config, &open, &silent).await;
    assert_eq!(result.err().unwrap().to_string(), "oauth.response");
}
