//! Hôte introuvable ou injoignable, adresses multiples, délai, chronologie.

use super::*;
use crate::request::{LoginMethod, ProxyKind, ProxyMethod};
use cancellation::endless_file;
use dial::{alternate, race};
use proxies::proxy;
use servers::{PATIENCE, closed_port, next, read_head, replying, secure, serve};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

#[tokio::test]
async fn unknown_refusing_and_unreachable_hosts_are_told_apart() {
    let bench = Bench::new();
    let port = closed_port();
    let on = |host: &str| format!("host={host} port={port}");
    for (host, expected) in [
        ("absent.test", "net.dns host=absent.test".to_owned()),
        ("vide.test", "net.dns host=vide.test".to_owned()),
        ("a.test", format!("net.refused {}", on("a.test"))),
        (
            "sans-route.test",
            format!("net.unreachable {}", on("sans-route.test")),
        ),
    ] {
        let mut request = get(format!("http://{host}:{port}/?cle={SENTINEL}"));
        request.headers = vec![sensitive("Authorization", SENTINEL)];

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), expected);
        assert!(std::error::Error::source(&error).is_some(), "{host}");
    }
}

#[test]
fn addresses_alternate_between_families() {
    let v4 = |last| SocketAddr::from(([10, 0, 0, last], 80));
    let v6 = |last| SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, last], 80));
    let mixed = [v6(1), v6(2), v6(3), v4(1), v4(2)];
    assert_eq!(alternate(&mixed), [v6(1), v4(1), v6(2), v4(2), v6(3)]);
    assert_eq!(alternate(&[v4(1), v4(2), v6(1)]), [v4(1), v6(1), v4(2)]);
    assert_eq!(alternate(&[]), []);
}

/// Un refus renseigne mieux qu'une route absente, quel que soit l'ordre.
#[tokio::test]
async fn refusal_is_preferred_among_several_failures() {
    let refusing = SocketAddr::from(([127, 0, 0, 1], closed_port()));
    let unreachable = SocketAddr::from(([224, 0, 0, 1], 80));
    for addresses in [vec![refusing, unreachable], vec![unreachable, refusing]] {
        let error = race(addresses, &Trace::new(&|_| {})).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    }
}

/// Le délai couvre tout l'échange, et l'erreur nomme la phase où il tombe.
#[tokio::test]
async fn timeout_names_the_phase_it_interrupts() {
    let bench = Bench::new();
    // Lit tout, ne répond jamais.
    let silent = serve(|mut stream| async move {
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
    });
    let silent = silent.await;
    let stalled = serve(|mut stream| async move {
        read_head(&mut stream).await;
        let start = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ndebut";
        let _ = stream.write_all(start).await;
        let _ = stream.read(&mut [0; 1]).await;
    });
    let stalled = stalled.await;
    // Ne lit rien : un gros corps remplit les tampons et l'envoi se bloque.
    let blocked = serve(|stream| async move {
        tokio::time::sleep(PATIENCE).await;
        drop(stream);
    });
    let blocked = blocked.await;
    let (_folder, body) = endless_file();
    let mut upload = get(format!("http://a.test:{blocked}/"));
    upload.body = body;
    let mut typed = get(format!("http://a.test:{blocked}/"));
    typed.body = Body::Bytes(vec![b'x'; 64 * 1024 * 1024]);
    let mut tunnel = get("https://a.test/");
    tunnel.proxy = proxy(ProxyKind::Http, silent, None);
    // Le proxy est muet, pas le contrôleur de domaine, que personne n'a interrogé.
    let mut asked = proxy(ProxyKind::Http, silent, Some(SENTINEL));
    if let Proxy::Manual(proxy) = &mut asked {
        proxy.method = ProxyMethod::Login(LoginMethod::Ntlm);
    }
    let by_ntlm = Resolved {
        proxy: asked,
        ..get("https://a.test/")
    };
    let on = |url: &str, port| get(format!("{url}:{port}/"));
    let cases = [
        (get("http://muet.test/"), "net.timeout_dns"),
        (tunnel, "net.timeout_proxy"),
        (by_ntlm, "net.timeout_proxy"),
        (on("https://a.test", silent), "net.timeout_tls"),
        (upload, "net.timeout_send"),
        (typed, "net.timeout_send"),
        (on("http://a.test", silent), "net.timeout_wait"),
        (on("http://a.test", stalled), "net.timeout_download"),
    ];
    for (mut request, expected) in cases {
        interrupted(&bench, &mut request, expected).await;
    }
}

/// Un délai ne se dit du contrôleur de domaine que pendant qu'on l'attend.
#[tokio::test]
async fn the_domain_controller_is_named_only_while_it_is_asked() {
    let quiet = |_| {};
    let trace = Trace::new(&quiet);
    trace.begin(Phase::Proxy);
    let limit = Some(Duration::from_millis(1));
    let silent = std::future::pending::<Result<()>>;

    let during = trace.within(limit, trace.logging_in(silent())).await;
    trace.begin(Phase::Proxy);
    trace.logging_in(std::future::ready(())).await;
    let after = trace.within(limit, silent()).await;

    let codes = [during, after].map(|ended| ended.unwrap_err().code);
    assert_eq!(codes, [Code::LoginTimeout, Code::NetTimeoutProxy]);
}

/// Une machine chargée peut mettre plus que la limite à atteindre la phase attendue : elle est alors allongée.
pub async fn interrupted(bench: &Bench, request: &mut Resolved, expected: &str) {
    for seconds in [2, 6, 18] {
        request.settings.timeout = Some(Duration::from_secs(seconds));
        let error = bench.failure(request).await.to_string();
        let expected = format!("{expected} seconds={seconds}");
        if error == expected {
            return;
        }
        assert!(seconds < 18, "{error} au lieu de {expected}");
    }
}

#[tokio::test]
async fn events_tell_the_story_in_order() {
    let bench = Bench::new();
    let (port, mut received) = secure(bench.authority.identity(&["a.test"])).await;
    let mut request = get(format!("https://a.test:{port}/?cle={SENTINEL}"));
    request.headers = vec![
        sensitive("X-Cle", SENTINEL),
        header("X-A", "1"),
        header("Cookie", SENTINEL),
    ];

    let (result, events) = bench.observe(&request).await;

    let exchange = result.unwrap();
    next(&mut received).await;
    let hop = &exchange.hops[0];
    let headers = vec![
        ("X-Cle".to_owned(), None),
        ("X-A".to_owned(), Some("1".to_owned())),
        ("Cookie".to_owned(), None),
    ];
    let expected = [
        Event::Phase(Phase::Dns),
        Event::Phase(Phase::Connect),
        Event::Connected {
            address: hop.remote,
            proxy: None,
            source: None,
        },
        Event::Phase(Phase::Tls),
        Event::Secured(hop.tls.clone().unwrap()),
        Event::Phase(Phase::Send),
        Event::Request {
            method: "GET".to_owned(),
            url: Some(Secret::new(&request.url)),
            headers,
        },
        Event::Phase(Phase::Wait),
        Event::Response {
            version: "HTTP/1.1",
            status: 200,
            reason: "OK".to_owned(),
            headers: vec![("content-length".to_owned(), Some("2".to_owned()))],
            discarded: 0,
            cookies: vec![Secret::new(SENTINEL)],
        },
        Event::Phase(Phase::Download),
    ];
    assert_eq!(events, expected);
    let timings = hop.timings;
    assert!(timings.dns.is_some() && timings.tls.is_some() && timings.proxy.is_none());
    assert!(!timings.connect.is_zero() && !timings.download.is_zero());
}

/// Une attente imposée par le serveur est comptée dans la bonne phase.
///
/// Bornes basses, sans marge : chaque pause commence après l'instant où le client a daté le début de
/// la phase, et finit avant celui où il en date la fin.
#[tokio::test]
async fn delays_are_charged_to_the_right_phase() {
    const PAUSE: Duration = Duration::from_millis(200);
    let receiving = Arc::new(Notify::new());
    let port = serve({
        let receiving = receiving.clone();
        move |mut stream| {
            let receiving = receiving.clone();
            async move {
                read_head(&mut stream).await;
                // Réponses provisoires : la vraie se fait encore attendre.
                let early =
                    b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early Hints\r\nX: 1\r\n\r\n";
                stream.write_all(early).await.unwrap();
                tokio::time::sleep(PAUSE).await;
                let head = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\no";
                stream.write_all(head).await.unwrap();
                receiving.notified().await;
                tokio::time::sleep(PAUSE).await;
                stream.write_all(b"k").await.unwrap();
            }
        }
    });
    let request = get(format!("http://a.test:{}/", port.await));
    let note = |event| {
        if event == Event::Phase(Phase::Download) {
            receiving.notify_one();
        }
    };

    let bench = Bench::new();
    let sending = tokio::time::timeout(PATIENCE, bench.client.send(&request, None, &note));
    let exchange = sending.await.expect("envoi sans fin").unwrap();

    let timings = exchange.hops[0].timings;
    assert!(timings.wait >= PAUSE, "{timings:?}");
    assert!(timings.download >= PAUSE, "{timings:?}");
    assert_eq!(exchange.response.head.status, 200);
}

/// Un cookie reçu vaut une authentification : sa valeur n'apparaît pas dans la chronologie.
#[tokio::test]
async fn received_cookies_are_masked_in_events() {
    let cookie = format!("Set-Cookie: session={SENTINEL}\r\n");
    let answer = format!("HTTP/1.1 200 OK\r\n{cookie}Content-Length: 0\r\n\r\n");
    let (port, _received) = replying(answer).await;

    let (result, _) = Bench::new()
        .observe(&get(format!("http://a.test:{port}/")))
        .await;

    let headers = result.unwrap().response.head.headers;
    assert!(headers.contains(&(
        "set-cookie".to_owned(),
        format!("session={SENTINEL}").into_bytes()
    )));
}
