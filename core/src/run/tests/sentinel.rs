//! Une valeur sentinelle dans chaque champ sensible et dans le coffre ne ressort de rien de ce qu'un envoi montre
//! (D-SEC-04).
//!
//! Qu'elle ne soit écrite dans aucun fichier (D-SEC-01) ne se prouve pas ici : `store` écrit ce qu'on lui donne, et c'est
//! l'application qui refuse. Son test est `a_sentinel_typed_in_every_sensitive_field_is_written_nowhere`.

use super::*;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use std::sync::Mutex;

/// Une par endroit : celle qui fuit dit d'où elle vient. Le « " », le « & » et l'espace changent d'écriture en
/// JSON, dans une URL et dans un formulaire.
fn sentinel(place: &str) -> String {
    format!("S3nt\"{place}& \u{e9}nelle")
}

/// Morceau de chaque forme sous laquelle `secret` peut se lire.
fn traces(secret: &str) -> Vec<String> {
    let mut traces = vec![secret.to_owned(), secret.replace('"', "\\\"")];
    let encode =
        |text: &str| -> String { url::form_urlencoded::byte_serialize(text.as_bytes()).collect() };
    let encoded = encode(secret);
    // OAuth 1.0 l'encode jusqu'à deux fois dans une adresse, que le serveur peut encoder une fois de plus.
    for mut text in [encoded.replace('+', "%20"), encoded] {
        for _ in 0..3 {
            traces.push(text.clone());
            text = encode(&text);
        }
    }
    traces.push(
        secret
            .replace('"', "%22")
            .replace(' ', "%20")
            .replace('é', "%C3%A9"),
    );
    // Les bords d'un base64 dépendent des voisins : le milieu suffit à reconnaître le secret.
    for shift in 0..3 {
        let padded = [&vec![b'x'; shift], secret.as_bytes()].concat();
        for text in [STANDARD.encode(&padded), URL_SAFE_NO_PAD.encode(&padded)] {
            traces.push(text[4..text.len() - 6].to_owned());
        }
    }
    traces
}

const PLACES: [&str; 11] = [
    "url", "chemin", "entete", "cookie", "auth", "corps", "via", "proxy", "nom", "objet", "clair",
];

/// Ce que rend un serveur de jetons.
const TOKENS: [&str; 3] = ["access_token", "refresh_token", "id_token"];

/// Requête qui emploie un secret du coffre à chaque endroit, sauf `clair`, écrit dans le fichier.
fn request(port: u16, auth: Value) -> Value {
    json!({
        "info": {"name": "r", "type": "http"},
        "http": {
            "method": "POST",
            "url": format!("http://127.0.0.1:{port}/:id/x?q={{{{url}}}}"),
            "params": [{"name": "id", "value": "{{chemin}}", "type": "path"}],
            "headers": [
                plain("X-Cle", "a{{entete}}b"),
                plain("Cookie", "session={{cookie}}"),
                plain("Proxy-Authorization", "Jeton {{proxy}}"),
            ],
            "body": {"type": "json", "data": "{\"a\": \"{{corps}}\", \"b\": {{objet}}, \"c\": \"{{indirect}}\"}"},
            "auth": auth,
        },
    })
}

fn source() -> Memory {
    let hidden_all: Vec<_> = PLACES.iter().map(|name| hidden(name)).collect();
    let mut variables = hidden_all;
    variables.push(plain("indirect", "[{{via}}]"));
    let mut source = Memory::default().file("opencollection.yml", declaring(&variables));
    for place in PLACES {
        let value = match place {
            "objet" => json!({"mdp": sentinel(place)}).to_string(),
            // Un cookie ne peut pas contenir ces signes, mais rien ne l'interdit à l'envoi.
            _ => sentinel(place),
        };
        source = source.with_secret("collection", place, &value);
    }
    source
}

/// Renvoie tout ce qu'il a reçu : tel quel, en base64 et encodé en URL, dans la tête comme dans le corps.
fn echo(request: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(request);
    let encoded: String = url::form_urlencoded::byte_serialize(request).collect();
    let head = text.split("\r\n\r\n").next().unwrap();
    let mut response = format!("HTTP/1.1 200 {}\r\n", STANDARD.encode(head));
    for line in head.lines() {
        response += &format!("X-Recu: {line}\r\nX-Url: {}\r\n", STANDARD.encode(line));
    }
    let body = format!("{text}\n{}\n{encoded}", STANDARD.encode(request));
    response += &format!(
        "X-Tout: {encoded}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    response.into_bytes()
}

/// De même, après un défi à qui annonce Digest. Personne d'autre n'en envoie le nom seul.
fn challenging(request: &[u8]) -> Vec<u8> {
    let head = String::from_utf8_lossy(request);
    // Sans réponse, une authentification par défi n'annonce rien.
    if head.contains("\r\nAuthorization: ") || !head.contains("\r\nExpect: ") {
        return echo(request);
    }
    // Ce serveur ferme chaque connexion : une réponse partie sur celle-ci ne serait répétée par personne.
    b"HTTP/1.1 401 \r\nWWW-Authenticate: Digest realm=r, nonce=n, qop=auth\r\nConnection: close\r\n\
      Content-Length: 0\r\n\r\n"
        .into()
}

/// Textes d'un événement. Pas `{:?}`, qui échapperait les guillemets une fois de plus.
fn event_text(event: Event) -> String {
    let lines = |headers: Vec<(String, Option<String>)>| {
        let line = |(name, value): (String, Option<String>)| {
            format!("{name}: {}\n", value.unwrap_or_default())
        };
        headers.into_iter().map(line).collect::<String>()
    };
    match event {
        Event::Request {
            method,
            url,
            headers,
        } => {
            let url = url.as_ref().map_or("", |url| url.expose());
            format!("{method} {url}\n{}", lines(headers))
        }
        Event::Response {
            reason, headers, ..
        } => reason + "\n" + &lines(headers),
        other => format!("{other:?}\n"),
    }
}

fn exchange_text(exchange: &Exchange) -> String {
    let mut text = std::fs::read_to_string(&exchange.response.body.path).unwrap();
    for hop in &exchange.hops {
        text += &format!("{}\n{}\n", hop.request.url, hop.response.reason);
        for header in &hop.request.headers {
            text += &format!("{}: {}\n", header.name, header.value);
        }
        for (name, value) in &hop.response.headers {
            text += &format!("{name}: {}\n", String::from_utf8_lossy(value));
        }
    }
    text
}

/// Tout ce qu'un appelant peut montrer d'un envoi, masqué comme il doit l'être.
async fn everything_shown(prepared: &Prepared) -> String {
    let (client, _folder) = client();
    let raw = Mutex::new((String::new(), prepared.resolved.secrets.clone()));
    let note = |event| {
        let mut raw = raw.lock().unwrap();
        if let Event::Response { cookies, .. } = &event {
            raw.1.extend_from_slice(cookies);
        }
        raw.0.push_str(&event_text(event));
    };
    let exchange = prepared.send(&client, None, &note).await.unwrap();
    let (events, mut secrets) = raw.into_inner().unwrap();
    let raw = events + &exchange_text(&exchange);
    let echoed = raw.matches("S3nt").count();
    assert!(
        echoed > 20,
        "le serveur n'a rien renvoyé : ce test ne prouve rien"
    );
    let heard = Redactor::new(&secrets).redact(&raw).into_owned();
    secrets.clone_from(&prepared.resolved.secrets);
    secrets.extend(exchange.cookies());
    let shown = Redactor::new(&secrets).redact(&raw).into_owned();
    assert_eq!(
        heard, shown,
        "les événements ne disent pas tous les secrets"
    );
    for signature in &exchange.hops[0].request.signature {
        let traces = traces(signature.expose());
        assert!(traces.iter().any(|trace| raw.contains(trace)));
        let left = traces.iter().find(|trace| shown.contains(*trace));
        assert_eq!(left, None);
    }
    shown
}

fn assert_hidden(shown: &str) {
    for place in PLACES.into_iter().chain(TOKENS) {
        for trace in traces(&sentinel(place)) {
            let at = shown.find(&trace);
            let around = at.map(|at| {
                let from = shown.floor_char_boundary(at.saturating_sub(60));
                &shown[from..shown.ceil_char_boundary(at + 60)]
            });
            assert_eq!(around, None, "{place} : {trace}");
        }
    }
}

#[tokio::test]
async fn no_secret_comes_back_from_a_server_that_repeats_everything() {
    let basic =
        |user: &str, word: &str| json!({"type": "basic", "username": user, "password": word});
    let key = |placement: &str| json!({"type": "apikey", "key": "X-Api", "value": "{{auth}}", "placement": placement});
    let clear = sentinel("clair");
    let oauth1 = |method: &str, placement: &str| {
        json!({"type": "oauth1", "consumerKey": "{{nom}}", "consumerSecret": "{{auth}}", "accessToken": "{{auth}}",
               "accessTokenSecret": clear, "signatureMethod": method, "placement": placement})
    };
    for auth in [
        basic("{{nom}}", "{{auth}}"),
        basic("ada", &clear),
        json!({"type": "bearer", "token": "{{auth}}"}),
        json!({"type": "bearer", "token": clear}),
        key("header"),
        key("query"),
        json!({"type": "apikey", "key": "k", "value": clear, "placement": "query"}),
        json!({"type": "wsse", "username": "{{nom}}", "password": "{{auth}}"}),
        json!({"type": "awsv4", "accessKeyId": "{{nom}}", "secretAccessKey": clear, "sessionToken": "{{auth}}", "service": "s3"}),
        json!({"type": "akamai-edgegrid", "accessToken": "{{auth}}", "clientToken": clear, "clientSecret": "{{auth}}"}),
        oauth1("HMAC-SHA256", "header"),
        oauth1("HMAC-SHA1", "query"),
        oauth1("PLAINTEXT", "header"),
        oauth1("PLAINTEXT", "query"),
        oauth1("HMAC-SHA256", "body"),
        oauth1("PLAINTEXT", "body"),
        json!({"type": "digest", "username": "{{nom}}", "password": "{{auth}}"}),
    ] {
        let (port, _received) = serve(challenging);
        let mut request = request(port, auth.clone());
        if auth["placement"] == "body" {
            let field = plain("champ", "{{corps}}");
            request["http"]["body"] = json!({"type": "form-urlencoded", "data": [field]});
        }
        let context = source().load("r.yml", "", &request);
        let prepared = prepared(&context);
        assert!(prepared.resolved.missing.is_empty());

        let shown = everything_shown(&prepared).await;

        assert!(shown.contains("•••"));
        assert_hidden(&shown);
    }
}

/// Répète tout ce qu'il a reçu, et tous les jetons : dans sa tête quand on lui en demande un, partout ensuite.
fn talkative(request: &[u8]) -> Vec<u8> {
    let tokens = TOKENS.map(|name| (name.to_owned(), Value::from(sentinel(name))));
    let tokens = Value::Object(tokens.into_iter().collect());
    let echoed = echo(&[request, tokens.to_string().as_bytes()].concat());
    if !request.starts_with(b"POST /jeton") {
        return echoed;
    }
    let echoed = String::from_utf8(echoed).unwrap();
    let (head, _) = echoed.split_once("Content-Length: ").unwrap();
    let body = tokens.to_string();
    format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).into()
}

/// Jeton en en-tête et dans l'adresse. Ce que la demande de jeton annonce se montre sans masquage : l'appelant ne
/// connaît pas encore le jeton.
#[tokio::test]
async fn no_token_comes_back_from_a_server_that_repeats_everything() {
    let added = |place: &str| json!({"name": format!("X-{place}"), "value": "{{auth}}", "placement": place});
    for (token, client_place) in [
        (json!({"placement": {"header": "Bearer"}}), "body"),
        (
            json!({"placement": {"query": "jeton"}, "source": "id_token"}),
            "basic_auth_header",
        ),
    ] {
        let (port, _received) = serve(talkative);
        let auth = json!({
            "type": "oauth2", "flow": "resource_owner_password_credentials",
            "accessTokenUrl": format!("http://127.0.0.1:{port}/jeton?q={{{{url}}}}"),
            "credentials": {
                "clientId": "{{nom}}", "clientSecret": sentinel("clair"), "placement": client_place,
            },
            "resourceOwner": {"username": "{{nom}}", "password": "{{auth}}"},
            "additionalParameters": {"accessTokenRequest": [added("header"), added("query"), added("body")]},
            "tokenConfig": token,
        });
        let mut prepared = prepared(&source().load("r.yml", "", &request(port, auth)));
        let (client, _folder) = client();
        let raw = Mutex::new(String::new());
        let note = |event| raw.lock().unwrap().push_str(&event_text(event));
        let no_browser = |_: &url::Url| panic!("navigateur ouvert");

        let kept = prepared.authorize(&client, None, &no_browser, &note).await;

        assert_eq!(
            kept.unwrap().unwrap().access.expose(),
            sentinel("access_token")
        );
        let raw = raw.into_inner().unwrap();
        assert!(raw.to_lowercase().contains("x-recu: \n"), "{raw}");
        assert_hidden(&raw);
        assert_hidden(&everything_shown(&prepared).await);
    }
}

/// Requêtes qui portent une valeur sensible là où elle fait échouer la préparation ou l'envoi.
fn wrong_requests() -> Vec<Value> {
    let clear = sentinel("clair");
    // Chaque champ sensible du modèle, sous chaque type.
    let filled = |kind: &str| {
        json!({
            "type": kind, "username": "{{nom}}", "password": clear, "token": "{{auth}}", "value": clear,
            "secretAccessKey": clear, "sessionToken": "{{auth}}", "consumerSecret": clear,
            "accessToken": clear, "accessTokenSecret": "{{auth}}", "accessKeyId": "{{nom}}", "service": "s3",
            "clientToken": clear, "clientSecret": clear, "signatureMethod": "RSA-SHA1",
            "privateKey": {"type": "text", "value": clear},
            "credentials": {"clientId": "{{nom}}", "clientSecret": clear},
            "resourceOwner": {"username": "{{nom}}", "password": clear},
        })
    };
    let kinds = [
        "digest",
        "wsse",
        "ntlm",
        "awsv4",
        "oauth1",
        "oauth2",
        "akamai-edgegrid",
    ];
    let mut wrong: Vec<_> = kinds.map(|kind| request(1, filled(kind))).into();
    wrong.extend([
        request(1, json!({"type": "bearer", "token": format!("{clear}\n")})),
        request(1, json!({"type": "bearer", "token": [clear]})),
        request(1, json!({"type": "inconnu", "secret": clear})),
    ]);
    for (field, value) in [
        ("url", json!("http://{{url}}/")),
        ("url", json!("http://ada:{{url}}@h/")),
        ("headers", json!([plain("{{entete}}", "1")])),
        ("headers", json!([plain("Cookie", &format!("{clear}\r\n"))])),
        (
            "body",
            json!({"type": "file", "data": [{"filePath": "{{corps}}", "selected": true}]}),
        ),
    ] {
        let mut request = request(1, json!("none"));
        request["http"][field] = value;
        wrong.push(request);
    }
    wrong
}

/// Aucune erreur, avant ou pendant l'envoi, ni aucune variable montrée.
#[tokio::test]
async fn no_secret_is_in_an_error_or_in_the_list_of_variables() {
    let source = source();
    let (client, _folder) = client();
    for request in wrong_requests() {
        let context = source.load("r.yml", "", &request);
        let error = match context.prepare(&defaults("")) {
            Err(error) => error,
            // Jeton à demander, clé illisible, ou personne sur ce port.
            Ok(prepared) => {
                let resolved = &prepared.resolved;
                let is_later = resolved.grant.is_some() || resolved.signing.is_some();
                assert!(is_later || resolved.login.is_some());
                let sent = prepared.send(&client, None, &|_| {}).await;
                sent.err().expect("envoi réussi")
            }
        };
        let json = serde_json::to_string(&error).unwrap();
        assert_hidden(&format!("{error} {error:?} {json}"));
    }

    let context = source.load("r.yml", "", &request(1, json!("none")));
    let listed = context.variables();
    assert_hidden(&format!("{listed:?}"));
    let indirect = listed.iter().find(|one| one.name == "indirect").unwrap();
    assert_eq!(indirect.value.as_deref(), Some("[•••]"));
}

/// Lettre à lettre, le secret passerait à côté du masquage, dans l'adresse comme dans une erreur.
#[tokio::test]
async fn a_secret_spelled_letter_by_letter_is_not_sent() {
    let (port, received) = serve(ok);
    let letters = 0..sentinel("s").chars().count();
    let spelled: String = letters.map(|at| format!("{{{{s[{at}]}}}}")).collect();
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("s")]))
        .with_secret("collection", "s", &sentinel("s"));
    let request = get(&format!("http://127.0.0.1:{port}/{spelled}"));
    let prepared = prepared(&source.load("r.yml", "", &request));
    let (client, _folder) = client();

    let refused = prepared.send(&client, None, &|_| {}).await;

    assert!(!prepared.resolved.url.contains("S3nt"));
    let refused = refused.err().expect("envoi permis");
    assert_eq!(refused.code, Code::RequestMissingVariables);
    assert!(received.try_recv().is_err());
}

/// `{:?}` finirait dans un journal. La constante du type cache celle du trait s'il a `Debug`.
#[test]
fn no_type_that_carries_a_value_can_be_printed() {
    use std::marker::PhantomData;
    trait Silent {
        const PRINTS: bool = false;
    }
    struct Probe<T>(PhantomData<T>);
    impl<T> Silent for Probe<T> {}
    impl<T: std::fmt::Debug> Probe<T> {
        const PRINTS: bool = true;
    }
    let printed = [
        <Probe<Context>>::PRINTS,
        <Probe<Prepared>>::PRINTS,
        <Probe<Target>>::PRINTS,
        <Probe<Ignored>>::PRINTS,
    ];
    assert_eq!(printed, [false, false, false, true]);
}
