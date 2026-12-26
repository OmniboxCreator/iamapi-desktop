//! Cookies d'un envoi. Les règles du bocal : `cookies::tests` ; son emploi à chaque étape : `net::tests::cookies`.

use super::*;
use crate::request::header_text;
use std::sync::Mutex;

const SESSION: &str = "S3ssion-{{cle}}";

/// La connexion pose la session et la répète dans l'adresse où elle renvoie, comme le font des serveurs Java ;
/// la page suivante la répète dans un en-tête et dans son corps.
fn login(request: &[u8]) -> Vec<u8> {
    if request.starts_with(b"POST /login ") {
        let to = format!("/accueil;jsessionid={SESSION}");
        let head = format!("HTTP/1.1 302 X\r\nLocation: {to}\r\nSet-Cookie: id={SESSION}");
        return format!("{head}\r\nContent-Length: 0\r\n\r\n").into();
    }
    let body = String::from_utf8_lossy(request);
    let head = format!("HTTP/1.1 200 {SESSION}\r\nX-Session: {SESSION}");
    format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into()
}

fn context(port: u16) -> Context {
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "valeur-du-coffre");
    let mut request = get(&format!("http://127.0.0.1:{port}/login"));
    request["http"]["method"] = "POST".into();
    source.load("r.yml", "", &request)
}

/// D-SAFE-03 : ni un cookie, ni une réponse qui contient `{{cle}}` n'est relu comme gabarit.
#[tokio::test]
async fn a_cookie_goes_back_as_it_came_and_is_hidden_everywhere() {
    let (port, received) = serve(login);
    let prepared = prepared(&context(port));
    let (client, _folder) = client();
    let events = Mutex::new(Vec::new());
    let note = |event| events.lock().unwrap().push(event);

    let sent = prepared.send(&client, Some(&Jar::default()), &note).await;

    let exchange = sent.unwrap();
    let requests: Vec<_> = received.try_iter().collect();
    let second = String::from_utf8(requests[1].clone()).unwrap();
    assert!(
        second.contains(&format!("\r\nCookie: id={SESSION}\r\n")),
        "{second}"
    );
    let body = std::fs::read_to_string(&exchange.response.body.path).unwrap();
    assert_eq!(body, second, "réponse gardée telle quelle");

    let mut shown = body + &exchange.response.head.reason;
    for hop in &exchange.hops {
        shown += &hop.request.url;
        let headers = hop.request.headers.iter();
        shown.extend(headers.map(|header| header.value.clone()));
        let headers = hop.response.headers.iter();
        shown.extend(headers.map(|(_, value)| header_text(value)));
    }
    assert!(shown.matches("S3ssion").count() > 5, "{shown}");
    let cookies = exchange.cookies();
    let redactor = Redactor::new(prepared.resolved.secrets.iter().chain(&cookies));
    let shown = redactor.redact(&shown);
    assert!(!shown.contains("S3ssion"), "{shown}");
}

/// Ce que l'appelant montre au fil de l'eau : chaque réponse apporte de quoi masquer ce qu'elle répète, et l'échange
/// n'a pas à être fini.
#[tokio::test]
async fn a_response_event_brings_the_cookies_to_hide_in_it() {
    let (port, _received) = serve(login);
    let prepared = prepared(&context(port));
    let (client, _folder) = client();
    let known = Mutex::new((Vec::new(), String::new()));
    let note = |event| {
        let Event::Response {
            headers,
            reason,
            cookies,
            ..
        } = event
        else {
            return;
        };
        let (secrets, shown) = &mut *known.lock().unwrap();
        secrets.extend(cookies);
        let text = format!("{reason} {headers:?}");
        assert!(text.contains("S3ssion"), "rien à masquer : {text}");
        shown.push_str(&Redactor::new(&*secrets).redact(&text));
    };

    let sent = prepared.send(&client, Some(&Jar::default()), &note).await;

    sent.unwrap();
    let (_, shown) = known.into_inner().unwrap();
    assert!(!shown.contains("S3ssion"), "{shown}");
}

/// `/login` pose la session ainsi écrite et renvoie ailleurs ; chaque réponse la répète autrement.
fn repeating(
    written: &'static [u8],
    repeated: &'static [u8],
) -> impl Fn(&[u8]) -> Vec<u8> + Send + 'static {
    move |request| {
        let type_and_other = [b"\r\nContent-Type: ", repeated, b"\r\nX-S: ", repeated].concat();
        let end = b"\r\nContent-Length: 0\r\n\r\n";
        if !request.starts_with(b"POST /login ") {
            return [b"HTTP/1.1 200 ", repeated, &type_and_other, end].concat();
        }
        let to = [b"\r\nLocation: /accueil;jsessionid=", repeated].concat();
        let cookie = [b"\r\nSet-Cookie: id=", written, b"; Path=/"].concat();
        [
            b"HTTP/1.1 302 ",
            repeated,
            &type_and_other,
            &to,
            &cookie,
            end,
        ]
        .concat()
    }
}

/// Des serveurs entourent la valeur de guillemets, ou l'encodent, puis la répètent telle qu'ils la lisent. Hors UTF-8, elle
/// se montre en ISO-8859-1. Chaque réponse apporte de quoi masquer ce qu'elle répète d'un cookie reçu, puis envoyé.
#[tokio::test]
async fn a_cookie_repeated_in_another_form_is_hidden() {
    for (written, repeated) in [
        (&b"\"S3ssion-abcdef\""[..], &b"S3ssion-abcdef"[..]),
        (b"s%3AS3ssion.abc%2Bdef", b"s:S3ssion.abc+def"),
        (b"\"S3ssion%2fabc%3D%3D\"", b"S3ssion/abc=="),
        (b"S3ssion+a%20b", b"S3ssion a b"),
        (b"S3ssion-\xe9\xe0-fin", b"S3ssion-\xe9\xe0-fin"),
        (b"S3ssion-%E9-fin", b"S3ssion-\xe9-fin"),
    ] {
        let (port, received) = serve(repeating(written, repeated));
        let prepared = prepared(&context(port));
        let (client, _folder) = client();
        let shown = Mutex::new(String::new());
        let note = |event| {
            let Event::Response {
                headers,
                reason,
                cookies,
                ..
            } = event
            else {
                return;
            };
            let text = format!("{reason} {headers:?}");
            assert!(text.contains("S3ssion"), "rien à masquer : {text}");
            shown
                .lock()
                .unwrap()
                .push_str(&Redactor::new(&cookies).redact(&text));
        };

        let sent = prepared.send(&client, Some(&Jar::default()), &note).await;

        let exchange = sent.unwrap();
        let second = received.try_iter().nth(1).unwrap();
        let cookie = [b"\r\nCookie: id=", written, b"\r\n"].concat();
        assert!(second.windows(cookie.len()).any(|part| part == cookie));
        let mut text = exchange.response.body.content_type.clone().unwrap();
        for hop in &exchange.hops {
            text += &format!("\n{}\n{}\n", hop.request.url, hop.response.reason);
            text.extend(
                hop.request
                    .headers
                    .iter()
                    .map(|header| header.value.clone()),
            );
        }
        let shown = shown.into_inner().unwrap() + &Redactor::new(&exchange.cookies()).redact(&text);
        assert!(
            !shown.contains("S3ssion") && !shown.contains("fin"),
            "{shown}"
        );
    }
}
