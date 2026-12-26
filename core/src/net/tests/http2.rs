//! HTTP/2 choisi par ALPN, et repli sur HTTP/1.1.

use super::*;
use crate::request::{FileRef, ProxyKind};
use http_body_util::Empty;
use hyper::server::conn::http2;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use proxies::proxy;
use servers::{OK, PATIENCE, acceptor, http_proxy, negotiating, next, read_head, serve};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};
use tokio_rustls::TlsAcceptor;

fn plain(body: &[u8]) -> http::Response<Vec<u8>> {
    http::Response::new(body.to_vec())
}

#[tokio::test]
async fn version_is_negotiated() {
    let bench = Bench::new();
    let both = ["h2", "http/1.1"];
    for (alpn, method, expected) in [
        (&both[..], "GET", "HTTP/2"),
        (&["http/1.1"], "GET", "HTTP/1.1"),
        (&[], "GET", "HTTP/1.1"),
        (&both, "CONNECT", "HTTP/1.1"),
    ] {
        let tls = acceptor(bench.authority.identity(&["serveur.test"]), alpn, None);
        let (port, _received) = negotiating(tls, plain(b"ok")).await;
        let request = Resolved {
            method: method.to_owned(),
            headers: vec![header("Host", "serveur.test")],
            ..get(format!("https://serveur.test:{port}/"))
        };

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(exchange.response.head.version, expected, "{alpn:?}");
        let tls = exchange.hops[0].tls.as_ref().unwrap();
        assert_eq!((tls.version, &tls.ignored), ("TLS 1.3", &None));
    }
}

/// Le protocole impose des noms en minuscules ; rien d'autre ne change, rien ne s'ajoute.
#[tokio::test]
async fn target_authority_headers_and_body_are_faithful() {
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&["serveur.test"]), &["h2"], None);
    let (port, mut received) = negotiating(tls, plain(b"")).await;
    let target = "/a/../b//c%2Fd?x=1&&x=2&y=%20&z=+é";
    let request = Resolved {
        method: "POST".to_owned(),
        headers: vec![
            header("Host", "autre.exemple"),
            header("X-ZeBre", "1"),
            header("x-zebre", "2"),
        ],
        body: Body::Bytes(b"abc".to_vec()),
        ..get(format!("https://serveur.test:{port}{target}"))
    };

    bench.send(&request).await.unwrap();

    let (head, body) = next(&mut received).await;
    assert_eq!(head.uri.path_and_query().unwrap().as_str(), target);
    assert_eq!(head.uri.authority().unwrap(), "autre.exemple");
    let headers: Vec<_> = head
        .headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.to_str().unwrap()))
        .collect();
    // `content-length` serait un ajout : la liste de `Resolved` n'en contient pas.
    assert_eq!(headers, [("x-zebre", "1"), ("x-zebre", "2")]);
    assert_eq!(body, b"abc");
}

#[tokio::test]
async fn target_that_http2_cannot_carry_is_refused_with_its_position() {
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&["serveur.test"]), &["h2"], None);
    let (port, _received) = negotiating(tls, plain(b"")).await;
    for (target, position) in [("/a?b\"c", 5), ("/a`b", 3), ("/a b", 3)] {
        let request = get(format!("https://serveur.test:{port}{target}"));

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), format!("net.target position={position}"));
    }
}

/// hyper refuse par défaut plus de 16 Kio d'en-têtes en HTTP/2.
#[tokio::test]
async fn large_response_head_and_body_are_received() {
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&["serveur.test"]), &["h2"], None);
    let body: Vec<u8> = (0..3_000_000u32)
        .map(|i| (i.wrapping_mul(i) >> 9) as u8)
        .collect();
    let mut response = plain(&body);
    let long = "v".repeat(60_000);
    let value = long.parse().unwrap();
    response.headers_mut().insert("x-long", value);
    let (port, _received) = negotiating(tls, response).await;

    let exchange = bench
        .send(&get(format!("https://serveur.test:{port}/")))
        .await;

    let exchange = exchange.unwrap();
    let headers = &exchange.response.head.headers;
    let (_, value) = headers.iter().find(|(name, _)| name == "x-long").unwrap();
    assert_eq!(value.len(), 60_000);
    assert_eq!(exchange.response.head.reason, "");
    assert!(content(&exchange) == body);
}

/// Pendant que le serveur réfléchit, la bibliothèque répond à ses PING : ces écritures ne prolongent pas
/// l'envoi. Borne basse, sans marge : la pause est entièrement comprise dans l'attente.
#[tokio::test]
async fn service_frames_are_not_charged_to_the_upload() {
    const PAUSE: Duration = Duration::from_millis(400);
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&["a.test"]), &["h2"], None);
    let port = serve(move |stream| {
        let tls = tls.clone();
        async move {
            let stream = tls.accept(stream).await.unwrap();
            let service = service_fn(|request: http::Request<hyper::body::Incoming>| async {
                let _ = http_body_util::BodyExt::collect(request.into_body()).await;
                tokio::time::sleep(PAUSE).await;
                Ok::<_, Infallible>(http::Response::new(Empty::<bytes::Bytes>::new()))
            });
            let mut server = http2::Builder::new(TokioExecutor::new());
            server.timer(TokioTimer::new());
            server.keep_alive_interval(PAUSE / 8);
            let _ = server.serve_connection(TokioIo::new(stream), service).await;
        }
    })
    .await;
    for body in [Body::Empty, Body::Bytes(vec![b'x'; 300_000])] {
        let request = Resolved {
            method: "POST".to_owned(),
            body,
            ..get(format!("https://a.test:{port}/"))
        };

        let exchange = bench.send(&request).await.unwrap();

        let timings = exchange.hops[0].timings;
        assert!(timings.wait >= PAUSE, "{timings:?}");
    }
}

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
/// Tête complète, le corps suit.
const END_HEADERS: u8 = 4;
/// Pas de corps.
const END_STREAM: u8 = 1;
/// Entrée 8 de la table HPACK : « :status: 200 ».
const STATUS_200: &[u8] = &[0x88];

fn frame(kind: u8, flags: u8, stream: u8, payload: &[u8]) -> Vec<u8> {
    let length = u8::try_from(payload.len()).unwrap();
    [&[0, 0, length, kind, flags, 0, 0, 0, stream], payload].concat()
}

/// Lit la préface, puis les trames jusqu'à la tête de la requête.
async fn read_h2_request(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<()> {
    stream.read_exact(&mut [0; 24]).await?;
    loop {
        let mut head = [0; 9];
        stream.read_exact(&mut head).await?;
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]);
        stream.read_exact(&mut vec![0; length as usize]).await?;
        if head[3] == HEADERS {
            return Ok(());
        }
    }
}

/// Répond par ces octets, puis ferme la connexion ou la laisse au client.
async fn answering_frames(tls: TlsAcceptor, answer: Vec<u8>, closes: bool) -> u16 {
    serve(move |stream| {
        let (tls, answer) = (tls.clone(), answer.clone());
        async move {
            let mut stream = tls.accept(stream).await.unwrap();
            read_h2_request(&mut stream).await.unwrap();
            stream.write_all(&frame(SETTINGS, 0, 0, b"")).await.unwrap();
            stream.write_all(&answer).await.unwrap();
            stream.flush().await.unwrap();
            if closes {
                let _ = stream.shutdown().await;
            }
            // Laisse le client conclure : fermer avant pourrait effacer la réponse chez lui.
            let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
        }
    })
    .await
}

/// Réponse mal formée, refus explicite et coupure ne se confondent pas.
#[tokio::test]
async fn http2_failures_are_told_apart() {
    let bench = Bench::new();
    let reset = |code: u8| frame(RST_STREAM, 0, 1, &[0, 0, 0, code]);
    let ok = frame(HEADERS, END_HEADERS, 1, STATUS_200);
    let interrupted = [ok.clone(), frame(DATA, 0, 1, b"debut"), reset(2)].concat();
    let malformed = "net.malformed_response".to_owned();
    let refused = |reason: &str| format!("net.http2_refused reason={reason}");
    for (answer, expected) in [
        // Une tête sans « :status », seulement « a: b ».
        (
            frame(HEADERS, END_HEADERS, 1, b"\x00\x01a\x01b"),
            malformed.clone(),
        ),
        (frame(DATA, 0, 0, b"x"), malformed.clone()),
        // Entrée 0 de la table HPACK : elle n'existe pas.
        (frame(HEADERS, END_HEADERS, 1, &[0x80]), malformed.clone()),
        (b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(), malformed),
        (reset(13), refused("HTTP_1_1_REQUIRED")),
        (reset(7), refused("REFUSED_STREAM")),
        (interrupted, refused("INTERNAL_ERROR")),
        (
            frame(GOAWAY, 0, 0, &[0, 0, 0, 0, 0, 0, 0, 11]),
            refused("ENHANCE_YOUR_CALM"),
        ),
        (Vec::new(), "net.closed".to_owned()),
        (
            [ok, frame(DATA, 0, 1, b"debut")].concat(),
            "net.closed".to_owned(),
        ),
    ] {
        let tls = acceptor(bench.authority.identity(&["a.test"]), &["h2"], None);
        let closes = expected == "net.closed";
        let shown = answer.escape_ascii().to_string();
        let port = answering_frames(tls, answer, closes).await;

        let error = bench.failure(&get(format!("https://a.test:{port}/"))).await;

        assert_eq!(error.to_string(), expected, "{shown}");
        assert!(std::error::Error::source(&error).is_some(), "{shown}");
    }
}

/// Un serveur qui voudrait renégocier, pour réclamer un certificat client, demande ainsi à passer en HTTP/1.1
/// (RFC 9113, section 9.2.1).
#[tokio::test]
async fn http_1_1_required_tells_the_certificate_was_not_asked_for() {
    let (bench, folder) = (Bench::new(), tempfile::tempdir().unwrap());
    let (certificate, _) = late::planned(&folder, "a.test");
    for (code, expected) in [
        (13, "net.tls_client_unasked host=a.test"),
        (7, "net.http2_refused reason=REFUSED_STREAM"),
    ] {
        let tls = acceptor(bench.authority.identity(&["a.test"]), &["h2"], None);
        let answer = frame(RST_STREAM, 0, 1, &[0, 0, 0, code]);
        let port = answering_frames(tls, answer, false).await;
        let request = Resolved {
            certificates: vec![certificate.clone()],
            ..get(format!("https://a.test:{port}/"))
        };

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), expected);
    }
}

/// Lit la requête, dans le protocole choisi.
async fn read_either(alpn: &str, stream: &mut (impl AsyncRead + Unpin)) {
    if alpn == "h2" {
        read_h2_request(stream).await.unwrap();
    } else {
        read_head(stream).await.unwrap();
    }
}

/// Le serveur lit une fin annoncée (`close_notify`, RFC 8446, section 6.1) après chaque réponse,
/// redirection suivie comprise, avec ou sans tunnel.
#[tokio::test]
async fn answered_tls_connections_announce_their_end() {
    let whole = |payload| frame(HEADERS, END_HEADERS | END_STREAM, 1, payload);
    // « :status: 302 », puis « location: /b » : entrées 8 et 46 de la table HPACK, valeurs en clair.
    let moved = [b"\x08\x03302", &b"\x0f\x1f\x02/b"[..]].concat();
    let h2 = [&moved, STATUS_200].map(|head| [frame(SETTINGS, 0, 0, b""), whole(head)].concat());
    let moved = "HTTP/1.1 302 X\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n";
    let h1 = [moved, OK].map(|answer| answer.as_bytes().to_vec());
    for (alpn, answers) in [("http/1.1", h1), ("h2", h2)] {
        for is_tunneled in [false, true] {
            let bench = Bench::new();
            let tls = acceptor(bench.authority.identity(&["a.test"]), &[alpn], None);
            let answers = Arc::new(Mutex::new(answers.clone().into_iter()));
            let (sender, mut ends) = mpsc::unbounded_channel();
            let port = serve(move |stream| {
                let (tls, sender) = (tls.clone(), sender.clone());
                let answer = answers.lock().unwrap().next().unwrap();
                async move {
                    let mut stream = tls.accept(stream).await.unwrap();
                    read_either(alpn, &mut stream).await;
                    stream.write_all(&answer).await.unwrap();
                    stream.flush().await.unwrap();
                    let end = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
                    sender.send(end.map(drop).map_err(|e| e.kind())).unwrap();
                }
            })
            .await;
            let mut request = get(format!("https://a.test:{port}/a"));
            request.settings.redirects = Some(1);
            if is_tunneled {
                let (tunnel, _asked) = http_proxy(port, None).await;
                request.proxy = proxy(ProxyKind::Http, tunnel, None);
            }

            let exchange = bench.send(&request).await.unwrap();

            assert_eq!(exchange.hops.len(), 2);
            for hop in ["redirection", "réponse finale"] {
                assert_eq!(next(&mut ends).await, Ok(()), "{alpn} {is_tunneled} {hop}");
            }
        }
    }
}

/// Un corps de cette taille, vide sur le disque.
fn hollow_file(size: u64) -> (TempDir, std::fs::File, Body) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("creux");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(size).unwrap();
    (folder, file, Body::File(FileRef { path, size }))
}

/// Le fichier raccourci alors que la réponse a commencé : l'erreur accuse le fichier, pas le réseau.
#[tokio::test]
async fn file_truncated_after_the_answer_has_begun_is_reported() {
    const SIZE: u64 = 256 * 1024 * 1024;
    let begun = frame(HEADERS, END_HEADERS, 1, STATUS_200);
    let begun = [frame(SETTINGS, 0, 0, b""), begun].concat();
    // Le client a dû s'arrêter à la fenêtre initiale de 64 Kio : l'ouvrir en grand.
    let open = |stream| frame(WINDOW_UPDATE, 0, stream, b"\x7f\xff\0\0");
    let open = [open(0), open(1)].concat();
    for (alpn, answer, resuming) in [
        ("http/1.1", b"HTTP/1.1 200 OK\r\n\r\n".to_vec(), Vec::new()),
        ("h2", begun, open),
    ] {
        let bench = Bench::new();
        let (_folder, file, body) = hollow_file(SIZE);
        let tls = acceptor(bench.authority.identity(&["a.test"]), &[alpn], None);
        let truncated = Arc::new(Notify::new());
        let port = serve({
            let truncated = truncated.clone();
            move |stream| {
                let (tls, truncated) = (tls.clone(), truncated.clone());
                let (answer, resuming) = (answer.clone(), resuming.clone());
                async move {
                    let mut stream = tls.accept(stream).await.unwrap();
                    read_either(alpn, &mut stream).await;
                    stream.write_all(&answer).await.unwrap();
                    stream.flush().await.unwrap();
                    truncated.notified().await;
                    stream.write_all(&resuming).await.unwrap();
                    stream.flush().await.unwrap();
                    // Lit jusqu'à la coupure par le client.
                    let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
                }
            }
        })
        .await;
        let request = Resolved {
            method: "POST".to_owned(),
            headers: vec![header("Content-Length", &SIZE.to_string())],
            body,
            ..get(format!("https://a.test:{port}/"))
        };
        let note = |event| {
            if event == Event::Phase(Phase::Download) {
                file.set_len(0).unwrap();
                truncated.notify_one();
            }
        };

        let sending = tokio::time::timeout(PATIENCE, bench.client.send(&request, None, &note));
        let error = sending.await.expect("envoi sans fin").err().unwrap();

        assert_eq!(error.code, Code::NetFileChanged, "{alpn}");
        assert_eq!(bench.stored(), 0);
    }
}
