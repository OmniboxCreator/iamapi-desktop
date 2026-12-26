//! Bocal consulté et rempli à chaque étape. Les règles elles-mêmes : `cookies::tests`.

use super::*;
use crate::cookies::SiteContext;
use crate::vault::Redactor;
use servers::{OK, acceptor, answering, negotiating, next, replying};
use tokio::sync::mpsc::UnboundedReceiver;
use url::Url;

fn at(host: &str, port: u16) -> Url {
    Url::parse(&format!("http://{host}:{port}/")).unwrap()
}

fn jar(from: &Url, received: &[&str]) -> Jar {
    let jar = Jar::default();
    for set_cookie in received {
        jar.receive(from, set_cookie.as_bytes());
    }
    jar
}

fn following(url: impl Into<String>) -> Resolved {
    let mut request = get(url);
    request.settings.redirects = Some(5);
    request
}

/// Première ligne et en-tête `Cookie` de la requête suivante.
async fn asked(received: &mut UnboundedReceiver<Vec<u8>>) -> (String, Option<String>) {
    let request = String::from_utf8(next(received).await).unwrap();
    let mut lines = request.lines().map(str::to_owned);
    let first = lines.next().unwrap();
    let mut cookies = lines.filter_map(|line| line.strip_prefix("Cookie: ").map(str::to_owned));
    let cookie = cookies.next();
    assert!(cookies.next().is_none(), "deux en-têtes Cookie");
    (first, cookie)
}

/// Une connexion ordinaire : la page de connexion pose la session, puis renvoie à l'accueil, qui renvoie
/// ailleurs. Rend le premier port, ce que chacun a reçu, et le bocal de départ.
async fn login() -> (
    u16,
    UnboundedReceiver<Vec<u8>>,
    UnboundedReceiver<Vec<u8>>,
    Jar,
) {
    let (other, at_other) = answering(|_| {
        b"HTTP/1.1 200 OK\r\nSet-Cookie: la-bas=3\r\nContent-Length: 0\r\n\r\n".to_vec()
    })
    .await;
    let (port, received) = answering(move |request| {
        let to = match request {
            r if r.starts_with("POST /login ") => {
                format!("/accueil\r\nSet-Cookie: session={SENTINEL}")
            }
            _ => format!(
                "http://b.test:{other}/\r\nSet-Cookie: vu=2\r\nSet-Cookie: vieux=; Max-Age=0"
            ),
        };
        format!("HTTP/1.1 302 X\r\nLocation: {to}\r\n\r\n").into()
    })
    .await;
    let jar = jar(&at("a.test", port), &["vieux=1"]);
    (port, received, at_other, jar)
}

fn post(port: u16) -> Resolved {
    Resolved {
        method: "POST".to_owned(),
        ..following(format!("http://a.test:{port}/login"))
    }
}

#[tokio::test]
async fn each_hop_sends_its_own_cookies_and_keeps_what_it_receives() {
    let (port, mut received, mut at_other, jar) = login().await;

    // Vérifie aussi qu'aucun événement ne cite la session.
    let (result, _) = Bench::new().observe_with(&post(port), Some(&jar)).await;

    result.unwrap();
    let line = |text: &str| text.to_owned();
    let login = (line("POST /login HTTP/1.1"), Some(line("vieux=1")));
    assert_eq!(asked(&mut received).await, login);
    let session = format!("vieux=1; session={SENTINEL}");
    let home = (line("GET /accueil HTTP/1.1"), Some(session));
    assert_eq!(asked(&mut received).await, home);
    assert_eq!(asked(&mut at_other).await, (line("GET / HTTP/1.1"), None));
    let names: Vec<_> = jar
        .list()
        .into_iter()
        .map(|cookie| cookie.key.name)
        .collect();
    assert_eq!(names, ["session", "vu", "la-bas"]);
}

/// Ce qu'il faut pour masquer : chaque étape dit ce qu'elle a envoyé et reçu.
#[tokio::test]
async fn an_exchange_tells_every_cookie_it_carried() {
    let (port, _received, _at_other, jar) = login().await;

    let (result, events) = Bench::new().observe_with(&post(port), Some(&jar)).await;

    let exchange = result.unwrap();
    let sent = &exchange.hops[1].request.headers;
    let cookie = sent.iter().find(|header| header.name == "Cookie").unwrap();
    assert!(cookie.sensitive && cookie.value.contains(SENTINEL));
    let redactor = Redactor::new(&exchange.cookies());
    let shown = redactor
        .redact(&format!("{SENTINEL} vieux=1 la-bas=3"))
        .into_owned();
    assert_eq!(shown, "••• ••• •••");
    // Et sans attendre la fin : ceux de chaque réponse, avec elle.
    let told = events.iter().filter_map(|event| match event {
        Event::Response { cookies, .. } => Some(Redactor::new(cookies)),
        _ => None,
    });
    let text = format!("{SENTINEL} vieux=1 vu=2 la-bas=3");
    let told: Vec<_> = told.map(|one| one.redact(&text).into_owned()).collect();
    let expected = [
        "••• ••• vu=2 la-bas=3".to_owned(),
        "••• ••• ••• la-bas=3".to_owned(),
        format!("{SENTINEL} vieux=1 vu=2 •••"),
    ];
    assert_eq!(told, expected);
    let shown = |event: &Event| match event {
        Event::Request { headers, .. } => Some(headers.clone()),
        _ => None,
    };
    let shown: Vec<_> = events.iter().filter_map(shown).collect();
    assert_eq!(
        shown,
        [
            vec![("Cookie".to_owned(), None)],
            vec![("Cookie".to_owned(), None)],
            vec![]
        ]
    );
}

#[tokio::test]
async fn cookies_are_kept_even_when_redirects_are_not_followed() {
    let moved = "HTTP/1.1 302 X\r\nLocation: /b\r\nSet-Cookie: a=1\r\nContent-Length: 0\r\n\r\n";
    let (port, _received) = replying(moved).await;
    let jar = Jar::default();

    let request = get(format!("http://a.test:{port}/"));
    Bench::new()
        .observe_with(&request, Some(&jar))
        .await
        .0
        .unwrap();

    assert_eq!(jar.list().len(), 1);
}

/// L'en-tête de l'utilisateur remplace tout le bocal, là où il est envoyé. Il ne suit pas vers une autre
/// origine, qui reçoit alors ses propres cookies.
#[tokio::test]
async fn a_written_header_replaces_the_jar_where_it_is_sent() {
    let (other, mut at_other) = replying(OK).await;
    let (port, mut received) = answering(move |request| {
        let to = if request.starts_with("GET /a ") {
            "/b".to_owned()
        } else {
            format!("http://b.test:{other}/")
        };
        format!("HTTP/1.1 302 X\r\nLocation: {to}\r\nSet-Cookie: recu=1\r\n\r\n").into()
    })
    .await;
    let jar = jar(&at("a.test", port), &["bocal=1"]);
    jar.receive(&at("b.test", other), b"chez-b=1");
    let mut request = following(format!("http://a.test:{port}/a"));
    request.headers = vec![header("cookie", "ecrit=1")];

    Bench::new()
        .observe_with(&request, Some(&jar))
        .await
        .0
        .unwrap();

    for _ in 0..2 {
        let sent = String::from_utf8(next(&mut received).await).unwrap();
        assert!(
            sent.ends_with("HTTP/1.1\r\ncookie: ecrit=1\r\n\r\n"),
            "{sent}"
        );
    }
    assert_eq!(asked(&mut at_other).await.1.as_deref(), Some("chez-b=1"));
    assert_eq!(jar.list().len(), 3, "réponses rangées quand même");
}

/// Après un détour par un autre site, `Strict` ne part plus, même de retour au premier et même s'il ne le
/// quitte plus ; `Lax` seulement en lecture.
#[tokio::test]
async fn a_detour_by_another_site_restricts_what_follows() {
    const COOKIES: [&str; 2] = ["strict=1; SameSite=Strict", "lax=2; SameSite=Lax"];
    for (method, after) in [("GET", Some("lax=2")), ("POST", None)] {
        let (port, mut received) = answering(|request| {
            let host = |name: &str| {
                let line = request.lines().find_map(|line| line.strip_prefix("Host: "));
                format!("{name}:{}", line.unwrap().split(':').nth(1).unwrap())
            };
            let to = match request.split(' ').nth(1).unwrap() {
                "/1" => format!("http://{}/2", host("x.a.test")),
                "/2" => format!("http://{}/3", host("b.test")),
                "/3" => format!("http://{}/4", host("a.test")),
                "/4" => "/5".to_owned(),
                _ => return OK.into(),
            };
            format!("HTTP/1.1 307 X\r\nLocation: {to}\r\n\r\n").into()
        })
        .await;
        let jar = jar(
            &at("a.test", port),
            &COOKIES
                .map(|cookie| format!("{cookie}; Domain=a.test"))
                .each_ref()
                .map(|c| &**c),
        );
        for cookie in COOKIES {
            jar.receive(&at("b.test", port), cookie.as_bytes());
        }
        let request = Resolved {
            method: method.to_owned(),
            headers: vec![header("Host", &format!("a.test:{port}"))],
            ..following(format!("http://a.test:{port}/1"))
        };

        Bench::new()
            .observe_with(&request, Some(&jar))
            .await
            .0
            .unwrap();

        for expected in [
            Some("strict=1; lax=2"),
            Some("strict=1; lax=2"),
            after,
            after,
            after,
        ] {
            let (line, cookie) = asked(&mut received).await;
            assert_eq!(cookie.as_deref(), expected, "{line}");
        }
    }
}

/// Un serveur pose un cookie, puis renvoie à la même adresse : ce n'est une boucle que s'il ne revient pas.
#[tokio::test]
async fn returning_with_a_new_cookie_is_not_a_loop() {
    let (port, _received) = answering(|request| {
        if request.contains("Cookie: essai=1") {
            return OK.into();
        }
        b"HTTP/1.1 302 X\r\nLocation: /\r\nSet-Cookie: essai=1\r\n\r\n".to_vec()
    })
    .await;
    let bench = Bench::new();
    let request = following(format!("http://a.test:{port}/"));

    let with_jar = bench.observe_with(&request, Some(&Jar::default())).await.0;
    let without = bench.failure(&request).await;

    assert_eq!(with_jar.unwrap().hops.len(), 2);
    assert_eq!(without.code, Code::NetRedirectLoop);
}

/// À l'octet près dans les deux protocoles, valeur hors UTF-8 et fausse variable comprises (D-SAFE-03).
#[tokio::test]
async fn received_bytes_go_back_unchanged() {
    const VALUE: &[u8] = b"a={{host}}\xe9\xff";
    let bench = Bench::new();
    for alpn in ["http/1.1", "h2"] {
        let answer = http::Response::builder()
            .header("set-cookie", http::HeaderValue::from_bytes(VALUE).unwrap())
            .body(Vec::new());
        let tls = acceptor(bench.authority.identity(&["a.test"]), &[alpn], None);
        let (port, mut received) = negotiating(tls, answer.unwrap()).await;
        let request = get(format!("https://a.test:{port}/"));
        let jar = Jar::default();

        bench.observe_with(&request, Some(&jar)).await.0.unwrap();
        bench.observe_with(&request, Some(&jar)).await.0.unwrap();

        assert!(!next(&mut received).await.0.headers.contains_key("cookie"));
        let sent = next(&mut received).await.0.headers["cookie"]
            .as_bytes()
            .to_vec();
        assert_eq!(sent, VALUE, "{alpn}");
    }
}

/// L'aperçu montre l'en-tête qui partira.
#[tokio::test]
async fn the_previewed_header_is_the_one_sent() {
    let (port, mut received) = replying(OK).await;
    let jar = jar(&at("a.test", port), &["a=1", "b=2"]);
    let shown = jar.header(&at("a.test", port), SiteContext::Same).unwrap();

    let request = get(format!("http://a.test:{port}/"));
    Bench::new()
        .observe_with(&request, Some(&jar))
        .await
        .0
        .unwrap();

    assert_eq!(asked(&mut received).await.1, Some(shown.value));
}

/// Un cookie `Secure` ne part en `http` que vers ce poste : ni un proxy lointain, ni un DNS ne le mènent ailleurs.
/// Le résolveur des tests refuserait ces noms.
#[tokio::test]
async fn a_secure_cookie_for_this_computer_stays_there() {
    let (port, mut received) = replying(OK).await;
    let (proxy, mut at_proxy) = servers::http_proxy(port, None).await;
    for host in ["localhost", "app.localhost"] {
        let jar = jar(&at(host, port), &[&format!("session={SENTINEL}; Secure")]);
        let mut request = get(at(host, port));
        request.proxy = proxies::proxy(crate::request::ProxyKind::Http, proxy, None);

        let exchange = Bench::new().observe_with(&request, Some(&jar)).await.0;

        let hop = &exchange.unwrap().hops[0];
        assert!(hop.remote.ip().is_loopback() && hop.proxy.is_none());
        let session = format!("session={SENTINEL}");
        assert_eq!(asked(&mut received).await.1, Some(session));
    }
    assert!(at_proxy.try_recv().is_err());
}

/// Une ligne écartée par hyper se montre à l'utilisateur : son cookie est aussi secret que les autres.
#[tokio::test]
async fn a_discarded_cookie_is_hidden_too() {
    let answer = format!(
        "HTTP/1.1 200 OK\r\nset-COOKIE : sid={SENTINEL}\x01; Path=/\r\nSet-Cookie: b=1\r\n\
         X-Autre: visible\x01\r\nContent-Length: 0\r\n\r\n"
    );
    let (port, _received) = replying(answer).await;

    let exchange = Bench::new().send(&get(at("a.test", port))).await.unwrap();

    let redactor = Redactor::new(&exchange.cookies());
    let discarded = &exchange.response.head.discarded;
    let shown = discarded.iter().map(|line| {
        let line = String::from_utf8_lossy(line);
        redactor.redact(&line).into_owned()
    });
    let shown: Vec<_> = shown.collect();
    assert_eq!(
        shown,
        ["set-COOKIE : sid=•••; Path=/", "X-Autre: visible\u{1}"]
    );
}

/// Un serveur choisit la taille de ses cookies, et les chercher tous coûte cher : chacun n'est rendu
/// qu'une fois, et un échange qui en porte trop est abandonné plutôt que montré sans les masquer.
#[tokio::test]
async fn what_must_be_hidden_is_bounded() {
    let value = |n: usize| format!("{n:04}{}", "v".repeat(4000 - 4));
    let whole = MAX_COOKIES / 4000;
    for (cookies, is_shown) in [(whole, true), (whole + 1, false)] {
        // La moitié à chaque réponse, et le premier dans les deux.
        let (port, _received) = answering(move |request| {
            let is_first = request.starts_with("GET / ");
            let half = if is_first {
                0..cookies / 2
            } else {
                cookies / 2..cookies
            };
            let set = |n| format!("Set-Cookie: c{n}={}\r\n", value(n));
            let lines: String = half.chain([0]).map(set).collect();
            let (status, to) = if is_first { (302, "/b") } else { (200, "") };
            format!("HTTP/1.1 {status} X\r\nLocation: {to}\r\n{lines}Content-Length: 0\r\n\r\n")
                .into()
        })
        .await;
        let bench = Bench::new();
        let result = bench.send(&following(at("a.test", port))).await;

        if is_shown {
            let hidden = result.unwrap().cookies();
            assert_eq!(hidden.len(), cookies);
            assert!(hidden.iter().all(|secret| secret.expose().len() == 4000));
        } else {
            let error = result.err().unwrap().to_string();
            assert_eq!(
                error,
                format!("net.cookies_size host=a.test limit={MAX_COOKIES}")
            );
            assert_eq!(bench.stored(), 0);
        }
    }
}

/// `Set-Cookie` numérotés de 4000 octets, et d'un dernier de `last` octets. Leur valeur seule est comptée.
fn heavy(last: usize) -> Vec<String> {
    let sizes = std::iter::repeat_n(4000, MAX_COOKIES / 4000).chain([last]);
    let cookies = sizes.enumerate();
    cookies
        .map(|(n, size)| format!("c{n}={n:04}{}", "v".repeat(size - 4)))
        .collect()
}

/// La part envoyée est connue d'avance : le serveur exécuterait une requête dont la réponse serait jetée, et
/// l'utilisateur, qui lit une erreur, recommencerait.
#[tokio::test]
async fn too_many_cookies_to_send_stop_the_request_before_the_server() {
    let bench = Bench::new();
    let room = MAX_COOKIES % 4000;
    for (last, is_sent) in [(room, true), (room + 1, false)] {
        let (port, mut received) = replying(OK).await;
        let url = at("a.test", port);
        let cookies = heavy(last);
        let jar = jar(&url, &cookies.iter().map(|one| &**one).collect::<Vec<_>>());
        let written = jar.header(&url, SiteContext::Same).unwrap();
        let mut request = post(port);
        for (jar, headers) in [(Some(&jar), vec![]), (None, vec![written])] {
            request.headers = headers;

            let result = bench.observe_with(&request, jar).await.0;

            if is_sent {
                assert!(result.is_ok());
                next(&mut received).await;
            } else {
                let error = result.err().unwrap().to_string();
                assert_eq!(
                    error,
                    format!("net.cookies_unsent host=a.test limit={MAX_COOKIES}")
                );
                assert!(received.try_recv().is_err(), "le serveur a reçu la requête");
            }
        }
    }
}

/// Une réponse trop chargée est refusée après coup. Ses cookies restent au bocal, comme dans un navigateur : les
/// requêtes suivantes ne partent plus. Une redirection n'est pas suivie, même vers un site qui n'en recevrait aucun.
#[tokio::test]
async fn cookies_received_in_excess_stop_what_follows_before_the_server() {
    let bench = Bench::new();
    let (other, mut at_other) = replying(OK).await;
    let elsewhere = at("b.test", other);
    for (status, to) in [("200 OK", ""), ("302 X", elsewhere.as_str())] {
        let set: String = heavy(MAX_COOKIES % 4000 + 1)
            .iter()
            .map(|cookie| format!("Set-Cookie: {cookie}\r\n"))
            .collect();
        let answer =
            format!("HTTP/1.1 {status}\r\nLocation: {to}\r\n{set}Content-Length: 0\r\n\r\n");
        let (port, mut received) = replying(answer).await;
        let jar = Jar::default();
        let request = following(at("a.test", port));
        for expected in ["net.cookies_size", "net.cookies_unsent"] {
            let result = bench.observe_with(&request, Some(&jar)).await.0;

            let error = result.err().unwrap().to_string();
            assert_eq!(
                error,
                format!("{expected} host=a.test limit={MAX_COOKIES}"),
                "{status}"
            );
        }
        next(&mut received).await;
        assert!(received.try_recv().is_err(), "{status} : reçu deux fois");
    }
    assert!(at_other.try_recv().is_err(), "redirection suivie");
}

/// Après une redirection, l'adresse saisie ne dit plus quel site a trop de cookies : l'erreur le nomme.
#[tokio::test]
async fn too_many_cookies_name_the_site_that_has_them() {
    let bench = Bench::new();
    let (other, mut at_other) = replying(OK).await;
    let elsewhere = at("b.test", other);
    let cookies = heavy(MAX_COOKIES % 4000 + 1);
    let jar = jar(
        &elsewhere,
        &cookies.iter().map(|one| &**one).collect::<Vec<_>>(),
    );
    let answer = format!("HTTP/1.1 302 X\r\nLocation: {elsewhere}\r\nContent-Length: 0\r\n\r\n");
    let (port, _received) = replying(answer).await;
    let result = bench
        .observe_with(&following(at("a.test", port)), Some(&jar))
        .await
        .0;
    let error = result.err().unwrap().to_string();
    assert_eq!(
        error,
        format!("net.cookies_size host=b.test limit={MAX_COOKIES}")
    );
    assert!(at_other.try_recv().is_err());
}
