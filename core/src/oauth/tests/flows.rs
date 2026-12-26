//! Ce qui part vers le serveur de jetons, parcours par parcours.

use super::*;
use crate::net::tests::servers::{http_proxy, secure, serve};

const SCOPE: &str = "lire écrire";

fn granted() -> Value {
    json!({"access_token": "acces-1", "refresh_token": "renouveler-2", "expires_in": 3600})
}

async fn fetched(grant: &Grant) -> Result<Token> {
    fetch(&Bench::new().client, grant, &browser, &silent).await
}

/// Formulaire et en-têtes à l'octet près. RFC 6749, section 2.3.1 : l'identifiant et le secret sont encodés
/// avant le base64, sans quoi un « : » ou un accent serait mal lu.
#[tokio::test]
async fn client_credentials_go_in_the_header_or_in_the_body() {
    let (sso, mut received) = provider(granted()).await;
    let host = sso.strip_prefix("http://").unwrap().to_owned();
    let config = |placement: Value| {
        grant(json!({
            "flow": "client_credentials", "accessTokenUrl": format!("{sso}/jeton"), "scope": SCOPE,
            "credentials": {"clientId": "bou:tique", "clientSecret": "é /+", "placement": placement},
        }))
    };
    let basic = BASE64_STANDARD.encode("bou%3Atique:%C3%A9+%2F%2B");
    let agent = concat!("User-Agent: IamApi/", env!("CARGO_PKG_VERSION"));
    let form = "grant_type=client_credentials";
    let scope = "scope=lire+%C3%A9crire";
    let client = "client_id=bou%3Atique&client_secret=%C3%A9+%2F%2B";
    for (placement, authorization, body) in [
        (
            json!("basic_auth_header"),
            format!("Authorization: Basic {basic}\r\n"),
            format!("{form}&{scope}"),
        ),
        (
            json!("body"),
            String::new(),
            format!("{form}&{scope}&{client}"),
        ),
        // Sans place, le corps, comme l'application Bruno.
        (
            Value::Null,
            String::new(),
            format!("{form}&{scope}&{client}"),
        ),
    ] {
        let token = fetched(&config(placement)).await.ok().unwrap();

        assert_eq!(token.access.expose(), "acces-1");
        let sent = String::from_utf8(next(&mut received).await).unwrap();
        let expected = format!(
            "POST /jeton HTTP/1.1\r\nHost: {host}\r\nAccept: application/json\r\n{authorization}{agent}\r\n\
             Accept-Encoding: gzip, deflate, br, zstd\r\nContent-Type: application/x-www-form-urlencoded\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(sent, expected);
    }
}

#[tokio::test]
async fn the_password_flow_sends_the_account() {
    let (sso, mut received) = provider(granted()).await;
    let config = grant(json!({
        "flow": "resource_owner_password_credentials", "accessTokenUrl": format!("{sso}/jeton"),
        "resourceOwner": {"username": "ada", "password": "m&t"}, "scope": SCOPE,
    }));

    fetched(&config).await.ok().unwrap();

    let expected = [
        ("grant_type", "password"),
        ("username", "ada"),
        ("password", "m&t"),
        ("scope", SCOPE),
        ("client_id", "boutique"),
    ];
    assert_eq!(seen(&mut received).await.form(), expected);
}

/// Chaque paramètre va à sa place et remplace le nôtre de même nom, jamais une autre ligne de
/// l'utilisateur : la RFC 8707 répète `resource`.
#[tokio::test]
async fn additional_parameters_go_where_they_are_placed() {
    let (sso, mut received) = provider(granted()).await;
    let config = grant(json!({
        "flow": "client_credentials", "accessTokenUrl": format!("{sso}/jeton?a=1&b=2"), "scope": "x",
        "additionalParameters": {"accessTokenRequest": [
            {"name": "audience", "placement": "body", "value": "é"},
            {"name": "scope", "placement": "body", "value": "y"},
            {"name": "b", "placement": "query", "value": "3 4"},
            {"name": "accept", "placement": "header", "value": "x/y"},
            {"name": "X-Sans-Place", "value": "5"},
            {"name": "", "placement": "query", "value": "6"},
            {"name": "resource", "placement": "query", "value": "un"},
            {"name": "resource", "placement": "query", "value": "deux"},
            {"name": "resource", "placement": "body", "value": "trois"},
            {"name": "resource", "placement": "body", "value": "quatre"},
            {"name": "X-Double", "placement": "header", "value": "7"},
            {"name": "x-double", "placement": "header", "value": "8"},
        ]},
    }));

    fetched(&config).await.ok().unwrap();

    let sent = seen(&mut received).await;
    let query = "a=1&b=2&b=3+4&resource=un&resource=deux";
    assert_eq!(sent.line, format!("POST /jeton?{query} HTTP/1.1"));
    let foreseen = config.fetching().unwrap();
    assert_eq!(foreseen.as_str(), format!("{sso}/jeton?{query}"));
    let expected = [
        ("grant_type", "client_credentials"),
        ("client_id", "boutique"),
        ("audience", "é"),
        ("scope", "y"),
        ("resource", "trois"),
        ("resource", "quatre"),
    ];
    assert_eq!(sent.form(), expected);
    let doubles = sent.headers.iter().filter(|(name, _)| name == "x-double");
    let doubles: Vec<_> = doubles.map(|(_, value)| &**value).collect();
    assert_eq!(doubles, ["7", "8"]);
    assert_eq!(
        (sent.header("accept"), sent.header("x-sans-place")),
        (Some("x/y"), Some("5"))
    );
}

#[tokio::test]
async fn an_unusable_token_configuration_contacts_no_one() {
    let password = "resource_owner_password_credentials";
    for (flow, url, expected) in [
        (
            "client_credentials",
            "",
            "oauth.missing field=accessTokenUrl",
        ),
        ("client_credentials", "sso.test/jeton", "oauth.url_scheme"),
        ("client_credentials", "ftp://sso.test/", "oauth.url_scheme"),
        (
            "client_credentials",
            "http://moi:mot@sso.test/",
            "oauth.url_scheme",
        ),
        (password, "http://sso.test/", "oauth.missing field=username"),
        (
            "authorization_code",
            " ",
            "oauth.missing field=accessTokenUrl",
        ),
    ] {
        let config =
            json!({"flow": flow, "accessTokenUrl": url, "authorizationUrl": "http://sso.test/"});
        assert_unusable(config, expected).await;
    }
}

/// D-AUTH-03 : rien d'autre que `http` et `https` ne s'ouvre dans le navigateur.
#[tokio::test]
async fn an_unusable_authorization_opens_no_browser() {
    let url = |address: &str| json!({"authorizationUrl": address});
    let header = json!([{"name": "a", "placement": "header", "value": "b"}]);
    for (fields, expected) in [
        (url(""), "oauth.missing field=authorizationUrl"),
        (url("javascript:alert(1)"), "oauth.url_scheme"),
        (url("file:///etc/passwd"), "oauth.url_scheme"),
        (url("https://moi@sso.test/"), "oauth.url_scheme"),
        (
            json!({"callbackUrl": "https://exemple.com/"}),
            "oauth.callback_url",
        ),
        (json!({"credentials": {}}), "oauth.missing field=clientId"),
        (
            json!({"additionalParameters": {"authorizationRequest": header}}),
            "oauth.authorization_parameter",
        ),
    ] {
        let url = "http://sso.test/";
        let base =
            json!({"flow": "authorization_code", "accessTokenUrl": url, "authorizationUrl": url});
        assert_unusable(with(base, fields), expected).await;
    }
}

async fn assert_unusable(config: Value, expected: &str) {
    let bench = Bench::new();
    let no_event = |event| panic!("{event:?}");
    let result = fetch(&bench.client, &grant(config), &no_browser, &no_event).await;
    assert_eq!(result.err().unwrap().to_string(), expected);
}

/// Une redirection emporterait le secret du client vers une autre adresse.
#[tokio::test]
async fn a_redirect_of_the_token_server_is_not_followed() {
    let (other, mut at_other) = provider(granted()).await;
    let moved = format!("HTTP/1.1 307 X\r\nLocation: {other}/jeton\r\nContent-Length: 0\r\n\r\n");
    let (port, _received) = servers::replying(moved).await;
    let url = format!("http://sso.test:{port}/jeton");
    let mut config = grant(json!({"flow": "client_credentials", "accessTokenUrl": url}));
    config.settings.redirects = Some(5);

    let error = fetched(&config).await.err().unwrap();

    assert_eq!(error.to_string(), "oauth.status status=307");
    assert!(at_other.try_recv().is_err());
}

/// Un seul client HTTP : proxy, contrôle du certificat et délai valent aussi ici.
#[tokio::test]
async fn the_token_server_is_reached_like_any_other() {
    let (sso, mut received) = provider(granted()).await;
    let port: u16 = sso.rsplit(':').next().unwrap().parse().unwrap();
    let (proxy, mut asked) = http_proxy(port, None).await;
    let config = |url: &str| grant(json!({"flow": "client_credentials", "accessTokenUrl": url}));
    let mut through = config("http://sso.test/jeton");
    through.proxy = Proxy::Manual(crate::request::ManualProxy {
        kind: crate::request::ProxyKind::Http,
        host: "proxy.test".to_owned(),
        port: proxy,
        credentials: None,
        method: crate::request::ProxyMethod::Basic,
        is_host_secret: false,
        bypass: Vec::new(),
    });

    // Le relais de test ne transmet que la tête : le corps suit par la même connexion.
    fetched(&through).await.ok().unwrap();
    assert!(
        next(&mut asked)
            .await
            .starts_with("POST http://sso.test/jeton HTTP/1.1\r\n")
    );
    next(&mut received).await;

    let own = crate::net::tests::pki::self_signed("sso.test");
    let (port, mut received) = secure(own).await;
    let error = fetched(&config(&format!("https://sso.test:{port}/")))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, Code::NetTlsSelfSigned);
    assert!(received.try_recv().is_err());

    let mute = serve(|mut stream| async move {
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
    });
    let mut slow = config(&format!("http://sso.test:{}/", mute.await));
    slow.settings.timeout = Some(Duration::from_millis(300));
    let error = fetched(&slow).await.err().unwrap();
    assert_eq!(error.to_string(), "net.timeout_wait seconds=0.3");
}

#[tokio::test]
async fn an_endless_answer_is_cut() {
    for head in ["", "Content-Encoding: gzip\r\n"] {
        // 40 Mio de zéros : 40 Kio une fois compressés.
        let body = if head.is_empty() {
            vec![b' '; 2 * 1024 * 1024]
        } else {
            compressed(40 << 20).await
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\n{head}Content-Length: {}\r\n\r\n",
            body.len()
        );
        let (port, _received) = servers::replying([head.into_bytes(), body].concat()).await;
        let url = format!("http://sso.test:{port}/");

        let config = grant(json!({"flow": "client_credentials", "accessTokenUrl": url}));
        let error = fetched(&config).await.err().unwrap();

        assert_eq!(error.to_string(), "net.decompressed_size limit=1048576");
    }
}

async fn compressed(size: usize) -> Vec<u8> {
    let mut encoder = async_compression::tokio::write::GzipEncoder::new(Vec::new());
    encoder.write_all(&vec![0; size]).await.unwrap();
    encoder.shutdown().await.unwrap();
    encoder.into_inner()
}
