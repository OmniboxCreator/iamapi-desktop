//! Le jeton OAuth 2.0 d'une requête : demandé, gardé, renouvelé, posé. Les règles elles-mêmes : `oauth::tests`.

use super::*;
use crate::oauth::Open;
use std::sync::Mutex;
use std::time::SystemTime;
use url::Url;

fn no_browser(url: &Url) -> Result<()> {
    panic!("navigateur ouvert : {url}");
}

/// Requête vers `/a` du serveur `port`, dont le jeton se demande à `/jeton`. `fields` remplace ceux de `auth`.
fn protected(port: u16, fields: Value) -> Value {
    let mut request = get(&format!("http://127.0.0.1:{port}/a"));
    let mut auth = json!({
        "type": "oauth2", "flow": "client_credentials",
        "accessTokenUrl": format!("http://127.0.0.1:{port}/jeton"),
        "authorizationUrl": format!("http://127.0.0.1:{port}/autoriser"),
        "credentials": {"clientId": "boutique", "clientSecret": "s3cr3t"},
    });
    let Value::Object(fields) = fields else {
        panic!()
    };
    auth.as_object_mut().unwrap().extend(fields);
    request["http"]["auth"] = auth;
    request
}

/// `/jeton` rend un jeton qui porte le rang de la demande ; tout le reste, `ok`.
fn numbered() -> (u16, Receiver<Vec<u8>>) {
    let count = Mutex::new(0);
    serve(move |request| {
        if !request.starts_with(b"POST /jeton ") {
            return ok(request);
        }
        let mut count = count.lock().unwrap();
        *count += 1;
        let (access, refresh) = (format!("acces-{count}"), format!("renouveler-{count}"));
        json_answer(&json!({"access_token": access, "refresh_token": refresh, "expires_in": 3600}))
    })
}

/// Méthode, chemin, `grant_type` et `Authorization` de chaque requête reçue jusqu'ici.
fn asked(received: &Receiver<Vec<u8>>) -> Vec<String> {
    let summary = |request: Vec<u8>| {
        let text = String::from_utf8(request).unwrap();
        let (line, _) = text.split_once(" HTTP/1.1").unwrap();
        let after = |mark: &str| Some(text.split_once(mark)?.1);
        let kind = after("grant_type=").map(|rest| rest.split('&').next().unwrap());
        let sent = after("\r\nAuthorization: ").map(|rest| rest.lines().next().unwrap());
        format!("{line} {}", kind.or(sent).unwrap_or("sans jeton"))
    };
    received.try_iter().map(summary).collect()
}

/// Un envoi complet, comme l'application : le jeton rendu est celui qu'elle gardera.
async fn sent(context: &Context, client: &Client, held: Option<&Token>) -> Token {
    let mut prepared = prepared(context);
    let kept = prepared.authorize(client, held, &no_browser, &|_| {}).await;
    let kept = kept.unwrap().expect("aucun jeton");
    prepared.send(client, None, &|_| {}).await.unwrap();
    kept
}

#[tokio::test]
async fn a_token_is_asked_once_then_renewed_when_it_expires() {
    let (port, received) = numbered();
    let request = protected(port, json!({"settings": {"autoRefreshToken": true}}));
    let context = Memory::default().load("r.yml", "", &request);
    let (client, _folder) = client();

    let first = sent(&context, &client, None).await;
    let same = sent(&context, &client, Some(&first)).await;
    let expired = Token {
        expires_at: Some(SystemTime::UNIX_EPOCH),
        ..same
    };
    let renewed = sent(&context, &client, Some(&expired)).await;
    sent(&context, &client, Some(&renewed)).await;

    let expected = [
        "POST /jeton client_credentials",
        "GET /a Bearer acces-1",
        "GET /a Bearer acces-1",
        "POST /jeton refresh_token",
        "GET /a Bearer acces-2",
        "GET /a Bearer acces-2",
    ];
    assert_eq!(asked(&received), expected);
}

/// Une requête sans OAuth 2.0 passe par le même chemin.
#[tokio::test]
async fn a_request_that_needs_no_token_asks_for_none() {
    let (port, received) = serve(ok);
    let context = Memory::default().load("", "", &get(&format!("http://127.0.0.1:{port}/a")));
    let mut prepared = prepared(&context);
    let (client, _folder) = client();
    let note = |event| panic!("{event:?}");

    let kept = prepared.authorize(&client, None, &no_browser, &note).await;

    assert!(kept.unwrap().is_none());
    assert!(asked(&received).is_empty());
}

/// Le fichier interdit d'en demander un d'office. La requête ne part pas pour autant sans authentification.
#[tokio::test]
async fn a_token_the_file_forbids_to_fetch_is_an_error() {
    let (port, received) = numbered();
    let request = protected(port, json!({"settings": {"autoFetchToken": false}}));
    let mut prepared = prepared(&Memory::default().load("r.yml", "", &request));
    let (client, _folder) = client();

    let kept = prepared
        .authorize(&client, None, &no_browser, &|_| {})
        .await;
    let sent = prepared.send(&client, None, &|_| {}).await;

    assert_eq!(kept.err().unwrap().code, Code::OauthTokenNeeded);
    assert_eq!(sent.err().unwrap().code, Code::OauthTokenNeeded);
    assert!(asked(&received).is_empty());
}

/// Un jeton gardé sans `id_token`, quand le fichier demande de l'envoyer : ni remplacé, ni oublié en silence.
#[tokio::test]
async fn a_token_that_cannot_be_placed_leaves_the_request_waiting() {
    let (port, received) = numbered();
    let request = protected(port, json!({"tokenConfig": {"source": "id_token"}}));
    let mut prepared = prepared(&Memory::default().load("r.yml", "", &request));
    let (client, _folder) = client();
    let held = Token {
        access: Secret::new("acces"),
        refresh: None,
        id: None,
        expires_at: None,
    };

    let kept = prepared
        .authorize(&client, Some(&held), &no_browser, &|_| {})
        .await;
    let sent = prepared.send(&client, None, &|_| {}).await;

    assert_eq!(kept.err().unwrap().code, Code::OauthIdToken);
    assert_eq!(sent.err().unwrap().code, Code::OauthTokenNeeded);
    assert!(asked(&received).is_empty());
}

/// Une requête incomplète ne contacte pas le serveur de jetons, et n'ouvre pas le navigateur.
#[tokio::test]
async fn an_incomplete_request_asks_for_no_token() {
    let (port, received) = numbered();
    let (client, _folder) = client();
    let no_event = |event| panic!("{event:?}");
    for flow in ["client_credentials", "authorization_code"] {
        let mut missing = protected(port, json!({"flow": flow}));
        missing["http"]["headers"] = json!([plain("X-A", "{{absente}}")]);
        let mut empty = protected(port, json!({"flow": flow}));
        empty["http"]["url"] = "".into();
        for (request, expected) in [
            (missing, Code::RequestMissingVariables),
            (empty, Code::RequestUrlHost),
        ] {
            let mut prepared = prepared(&Memory::default().load("r.yml", "", &request));
            let kept = prepared
                .authorize(&client, None, &no_browser, &no_event)
                .await;
            assert_eq!(kept.err().unwrap().code, expected);
        }
    }
    assert!(asked(&received).is_empty());
}

/// L'hôte du serveur de jetons peut venir du coffre, seul, avec son port, dans une adresse entière ou en majuscules.
/// Écrit dans le fichier ou tiré d'une variable publique, il se montre, même si un secret le suit : l'erreur ne
/// servirait à rien sans lui.
#[tokio::test]
async fn an_error_of_the_token_server_names_no_secret() {
    let port = closed_port();
    let (client, _folder) = client();
    for (secret, url, host) in [
        ("127.0.0.1", format!("http://{{{{s}}}}:{port}/jeton"), "•••"),
        (
            &*format!("127.0.0.1:{port}"),
            "http://{{s}}/".to_owned(),
            "•••",
        ),
        (
            &*format!("http://LocalHost:{port}/x"),
            "{{s}}/jeton".to_owned(),
            "•••",
        ),
        (
            "locataire",
            format!("http://LocalHost:{port}/{{{{s}}}}"),
            "localhost",
        ),
        ("cle", "{{base}}/jeton?cle={{s}}".to_owned(), "localhost"),
        ("locataire", "{{locataire}}/jeton".to_owned(), "localhost"),
        (
            &*port.to_string(),
            "http://LocalHost:{{s}}/jeton".to_owned(),
            "localhost",
        ),
        // Une partie seulement de l'hôte : le reste ne se devinerait que trop bien.
        ("Local", format!("http://{{{{s}}}}Host:{port}/"), "•••"),
    ] {
        let variables = [
            hidden("s"),
            plain("base", &format!("http://LocalHost:{port}")),
            plain("locataire", "{{base}}/{{s}}"),
        ];
        let source = Memory::default()
            .file("opencollection.yml", declaring(&variables))
            .with_secret("collection", "s", secret);
        let request = protected(port, json!({"accessTokenUrl": url}));
        let mut prepared = prepared(&source.load("r.yml", "", &request));

        let kept = prepared
            .authorize(&client, None, &no_browser, &|_| {})
            .await;

        let error = kept.err().unwrap();
        assert_eq!(error.code, Code::NetRefused);
        assert_eq!(error.params["host"], host, "{url}");
    }
}

/// Après la demande, le jeton est connu du masquage : un serveur le renvoie dans l'adresse d'une redirection.
#[tokio::test]
async fn an_error_of_the_request_does_not_name_the_token() {
    let port = closed_port();
    let (own, _received) = serve(move |request| match request.starts_with(b"POST /jeton ") {
        true => json_answer(&json!({"access_token": "jeton-secret"})),
        false => {
            let to = format!("http://jeton-secret.test:{port}/");
            format!("HTTP/1.1 302 X\r\nLocation: {to}\r\n\r\n").into()
        }
    });
    let context = Memory::default().load("r.yml", "", &protected(own, json!({})));
    let mut prepared = prepared(&context);
    let (client, _folder) = client();
    let kept = prepared.authorize(&client, None, &no_browser, &|_| {});
    kept.await.unwrap();

    let error = prepared.send(&client, None, &|_| {}).await.err().unwrap();

    assert_eq!(error.code, Code::NetRefused);
    assert_eq!(error.params["host"], "•••.test");
}

/// Un serveur choisit son jeton : il n'est jamais relu comme gabarit (D-SAFE-03).
#[tokio::test]
async fn a_token_that_looks_like_a_variable_is_sent_as_it_is() {
    let (port, received) = serve(|request| match request.starts_with(b"POST /jeton ") {
        true => json_answer(&json!({"access_token": "{{cle}}"})),
        false => ok(request),
    });
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "s3cr3t-du-coffre");
    let context = source.load("r.yml", "", &protected(port, json!({})));
    let (client, _folder) = client();

    sent(&context, &client, None).await;

    let expected = ["POST /jeton client_credentials", "GET /a Bearer {{cle}}"];
    assert_eq!(asked(&received), expected);
}

/// Annuler, c'est abandonner le futur : plus personne n'écoute, et rien n'est à moitié posé.
#[tokio::test]
async fn abandoning_the_browser_step_leaves_nothing_behind() {
    let callback = ("127.0.0.1", closed_port());
    let (port, received) = numbered();
    let fields = json!({"flow": "authorization_code", "callbackUrl": format!("http://127.0.0.1:{}/", callback.1)});
    let mut prepared = prepared(&Memory::default().load("r.yml", "", &protected(port, fields)));
    let before = prepared.resolved.secrets.len();
    let (client, folder) = client();
    let opened = tokio::sync::Notify::new();
    let open: Open = &|_| {
        assert!(TcpListener::bind(callback).is_err(), "personne n'écoute");
        opened.notify_one();
        Ok(())
    };

    tokio::select! {
        _ = prepared.authorize(&client, None, open, &|_| {}) => panic!("terminé seul"),
        () = opened.notified() => {}
    }

    TcpListener::bind(callback).expect("port encore pris");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    assert_eq!(prepared.resolved.secrets.len(), before);
    let sent = prepared.send(&client, None, &|_| {}).await;
    assert_eq!(sent.err().unwrap().code, Code::OauthTokenNeeded);
    assert!(asked(&received).is_empty());
}

/// La demande de jeton passe par le proxy de la collection : elle ne cite pas non plus son hôte secret.
#[tokio::test]
async fn a_token_request_does_not_name_a_secret_proxy() {
    let config = json!({"hostname": "{{s}}", "port": 3128, "auth": {"username": "negotiate:"}});
    let mut manifest = declaring(&[hidden("s")]);
    manifest["config"] = json!({"proxy": {"inherit": false, "config": config}});
    let source = Memory::default()
        .file("opencollection.yml", manifest)
        .with_secret("collection", "s", "Relais.Interne.test");
    let request = protected(1, json!({"accessTokenUrl": "http://jetons.test/jeton"}));
    let prepared = prepared(&source.load("r.yml", "", &request));
    let grant = prepared.resolved.grant.as_ref().unwrap();

    let (client, _folder) = client();
    let asked = crate::oauth::obtain(&client, grant, None, &no_browser, &|_| {}).await;

    let error = asked.err().unwrap().to_string();
    assert_eq!(error, "login.session_unconfirmed host=••• scheme=http");
}

/// L'application envoie depuis un exécuteur à plusieurs fils.
#[test]
fn sending_can_move_between_threads() {
    fn movable<T: Send>(_: &T) {}
    let mut prepared = prepared(&Memory::default().load("", "", &get("http://h/")));
    let ((client, _folder), jar) = (client(), Jar::default());
    movable(&prepared.authorize(&client, None, &no_browser, &|_| {}));
    movable(&prepared.send(&client, Some(&jar), &|_| {}));
}
