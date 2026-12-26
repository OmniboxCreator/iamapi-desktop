//! Corps reçus sur disque, décompression, réponses abîmées, corps envoyés.

use super::*;
use crate::request::FileRef;
use decode::Coding;
use failures::interrupted;
use http_body_util::BodyExt;
use hyper::client::conn::http1::handshake;
use hyper_util::rt::TokioIo;
use received::ReceivedHead;
use servers::{OK, PATIENCE, acceptor, answering, read_head, replying, serve};
use std::fs::OpenOptions;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use tokio::io::{AsyncBufRead, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::oneshot;
use tokio_rustls::TlsAcceptor;
use wire::{Probe, Wire};

/// « IamApi » et une espace, vingt fois, compressé par gzip, brotli, zstd et le zlib de Python : pas
/// par la bibliothèque que nous employons.
const GZIP: &str = "1f8b0800000000000003f34ccc752cc854f01c0c14003ccf913b8c000000";
const ZLIB: &str = "789cf34ccc752cc854f01c0c1400cb822e55";
const DEFLATE: &str = "f34ccc752cc854f01c0c1400";
const BROTLI: &str = "1f8b00f88d94aadba34e0a6b8393204169115b24f0633d";
const ZSTD: &str = "28b52ffd04587500003849616d4170692001000251c508132d25cf";
/// Fenêtre annoncée de 128 Mio (`zstd --long=27`).
const ZSTD_WIDE: &str = "28b52ffd04887500003849616d4170692001000251c508132d25cf";
const GZIP_BROTLI: &str = "8f0e801f8b0800000000000003f34ccc752cc854f01c0c14003ccf913b8c00000003";
/// `GZIP` suivi de douze octets nuls, compressé par zstd.
const GZIP_ZEROS_ZSTD: &str =
    "28b52ffd0058fd0000b81f8b080003f34ccc752cc854f01c0c14003ccf913b8c000200810c02c802";
/// Membre gzip vide : vingt octets lus, aucun rendu.
const EMPTY_GZIP: &str = "1f8b080000000000020303000000000000000000";
/// Dix millions de membres gzip vides (200 Mo), compressés deux fois par `zstd -19`.
const BOMB: &str = "28b52ffd0068a5030072441016c03d20ffe3c70ad19453bd5f4bdcd4c4ef8384dc2405e1d565e1d57132\
    14d5f78327ffed38f96a8561bbeefcc1ffbf3653c70f5e88f0ffff241afa9fe1f354510d0060103849b0\
    ea0341a81c98d8c0a03fe472afe303c1a00ce0952fe84fb620067d308a032f462d978b6f61baeb0562";

fn clear() -> Vec<u8> {
    "IamApi ".repeat(20).into_bytes()
}

fn bytes(hex: &str) -> Vec<u8> {
    let digit = |at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
    (0..hex.len()).step_by(2).map(digit).collect()
}

fn response(head: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\n{head}Content-Length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

async fn fetch(bench: &Bench, response: Vec<u8>) -> Result<Exchange> {
    let (port, _received) = replying(response).await;
    bench
        .send(&get(format!("http://serveur.test:{port}/")))
        .await
}

/// L'égalité des octets, plus forte qu'une empreinte : le fichier est celui que le serveur a servi.
#[tokio::test]
async fn large_binary_body_is_stored_unchanged_in_a_private_file() {
    let bench = Bench::with_limit(Some(10));
    let binary: Vec<u8> = (0..5_000_000u32)
        .map(|i| (i.wrapping_mul(i) >> 7) as u8)
        .collect();

    let first = fetch(&bench, response("Content-Type: image/x\r\n", &binary)).await;
    let second = fetch(&bench, response("", &binary)).await;

    let (first, second) = (first.unwrap(), second.unwrap());
    assert!(content(&first) == binary && content(&second) == binary);
    let body = &first.response.body;
    assert_eq!((body.wire_size, body.size), (5_000_000, 5_000_000));
    assert_eq!(body.content_type.as_deref(), Some("image/x"));
    assert_eq!(second.response.body.content_type, None);
    assert_eq!(body.path.parent(), Some(bench.folder.path()));
    assert_ne!(body.path, second.response.body.path);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&body.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test]
async fn status_phrase_and_every_header_are_kept() {
    let head = b"HTTP/1.1 299 Presque bon\r\nSet-Cookie: a=1\r\nX-Latin: caf\xe9\r\n\
        Set-Cookie: a=2\r\nX-Vide:\r\nContent-Length: 0\r\n\r\n";

    let exchange = fetch(&Bench::new(), head.to_vec()).await.unwrap();

    let head = &exchange.response.head;
    assert_eq!((head.status, head.reason.as_str()), (299, "Presque bon"));
    assert_eq!(head.version, "HTTP/1.1");
    let mut headers = head.headers.clone();
    headers.sort();
    let expected: [(&str, &[u8]); 5] = [
        ("content-length", b"0"),
        ("set-cookie", b"a=1"),
        ("set-cookie", b"a=2"),
        ("x-latin", b"caf\xe9"),
        ("x-vide", b""),
    ];
    let expected = expected.map(|(name, value)| (name.to_owned(), value.to_vec()));
    assert_eq!(headers, expected);
}

/// Une ligne irrégulière ne fait pas perdre la réponse, et une ligne écartée est signalée. L'événement
/// n'en donne que le nombre : elle peut porter un cookie.
#[tokio::test]
async fn irregular_header_lines_do_not_lose_the_response() {
    let bench = Bench::new();
    let cookie = format!("Set Cookie: session={SENTINEL}");
    let with_cookie = format!("X: a\r\n{cookie}\r\n");
    let cases: [(&str, &[&str], &[&str]); 9] = [
        // Valeur repliée sur la ligne suivante (RFC 9112, section 5.2).
        ("X: a\r\n b\r\n", &["a b"], &[]),
        ("X: a\r\n\t  b\r\n c\r\nX: d\r\n", &["a b c", "d"], &[]),
        ("X : a\r\n", &["a"], &[]),
        ("X: a\nX: b\n", &["a", "b"], &[]),
        ("Foo Bar: x\r\n y\r\nX: a\r\n", &["a"], &["Foo Bar: x y"]),
        (&with_cookie, &["a"], &[&cookie]),
        ("X: a\r\nX\r\n: vide\r\n", &["a"], &["X", ": vide"]),
        ("X: a\r\nX: b\x01c\r\n", &["a"], &["X: b\x01c"]),
        (" X: a\r\n", &[], &[" X: a"]),
    ];
    for (lines, kept, discarded) in cases {
        let (port, _received) = replying(response(lines, b"ok")).await;

        let (result, events) = bench.observe(&get(format!("http://a.test:{port}/"))).await;

        let exchange = result.unwrap();
        assert_eq!(content(&exchange), b"ok", "{lines:?}");
        let head = &exchange.response.head;
        let values = head.headers.iter().filter(|(name, _)| name == "x");
        let values: Vec<_> = values.map(|(_, value)| value.as_slice()).collect();
        let kept: Vec<_> = kept.iter().map(|value| value.as_bytes()).collect();
        assert_eq!(values, kept, "{lines:?}");
        assert_eq!(head.headers.len(), kept.len() + 1, "{lines:?}");
        let expected: Vec<_> = discarded.iter().map(|line| line.as_bytes()).collect();
        assert_eq!(head.discarded, expected, "{lines:?}");
        let mut events = events.iter().filter_map(|event| match event {
            Event::Response { discarded, .. } => Some(*discarded),
            _ => None,
        });
        assert_eq!(events.next(), Some(discarded.len()), "{lines:?}");
    }
}

/// `Transfer-Encoding` annule `Content-Length` (RFC 9112, section 6.3) : hyper retire le second, qui
/// reste signalé. Une réponse provisoire a ses propres lignes, qui ne comptent pas.
#[tokio::test]
async fn overridden_length_is_reported_and_provisional_answers_are_ignored() {
    let answer = "HTTP/1.1 103 Early Hints\r\nFoo Bar: 1\r\n\r\n\
        HTTP/1.1 200 OK\r\nContent-Length: 9\r\nTransfer-Encoding: chunked\r\n\r\n\
        c\r\nFoo Bar: 2\r\n\r\n0\r\n\r\n";

    let bench = Bench::new();
    let exchange = fetch(&bench, answer.into()).await.unwrap();

    let head = &exchange.response.head;
    assert_eq!(content(&exchange), b"Foo Bar: 2\r\n");
    assert_eq!(head.headers.len(), 1);
    assert_eq!(head.discarded, [b"Content-Length: 9"]);
}

/// Le système coupe les lectures n'importe où. Le corps, lui, n'est ni gardé ni examiné.
#[test]
fn discarded_lines_do_not_depend_on_how_reads_are_cut() {
    let provisional = "HTTP/1.1 100 Continue\r\nFoo Bar: 1\r\n\r\n";
    for end in ["\r\n", "\n"] {
        let head = format!("{provisional}HTTP/1.1 200 OK{end}Foo Bar: 2{end}{end}");
        let answer = head + "corps\r\nFoo Bar: 3\r\n\r\n";
        for size in [1, 2, 3, answer.len()] {
            let mut received = ReceivedHead::default();

            let reads = answer.as_bytes().chunks(size);
            reads.for_each(|read| received.push(read));

            let discarded = received.discarded(&http::HeaderMap::new());
            assert_eq!(discarded, [b"Foo Bar: 2"], "{end:?} {size}");
        }
    }
}

#[tokio::test]
async fn more_headers_than_hyper_accepts_by_default() {
    let many: String = (0..500).map(|i| format!("X-{i}: {i}\r\n")).collect();

    let exchange = fetch(&Bench::new(), response(&many, b"ok")).await.unwrap();

    assert_eq!(exchange.response.head.headers.len(), 501);
}

#[tokio::test]
async fn body_is_decompressed_according_to_content_encoding() {
    let bench = Bench::new();
    let twice = [bytes(GZIP), bytes(GZIP)].concat();
    for (encoding, body, expected) in [
        ("gzip", bytes(GZIP), clear()),
        ("X-GZIP", twice, clear().repeat(2)),
        ("deflate", bytes(ZLIB), clear()),
        ("deflate", bytes(DEFLATE), clear()),
        ("br", bytes(BROTLI), clear()),
        ("zstd", bytes(ZSTD).repeat(2), clear().repeat(2)),
        ("gzip, br", bytes(GZIP_BROTLI), clear()),
        ("identity", clear(), clear()),
        // Codage inconnu : le corps reste tel qu'il est à ce niveau.
        ("inconnu", bytes(GZIP), bytes(GZIP)),
        ("inconnu, gzip", bytes(GZIP), clear()),
        ("gzip", Vec::new(), Vec::new()),
        // Un reste qui n'est pas du gzip suit le dernier membre : bourrage, saut de ligne.
        ("gzip", [bytes(GZIP), vec![0; 12]].concat(), clear()),
        ("gzip", [bytes(GZIP), b"\n".to_vec()].concat(), clear()),
        ("gzip, zstd", bytes(GZIP_ZEROS_ZSTD), clear()),
    ] {
        let head = format!("Content-Encoding: {encoding}\r\n");

        let exchange = fetch(&bench, response(&head, &body)).await.unwrap();

        assert_eq!(content(&exchange), expected, "{encoding}");
        let stored = &exchange.response.body;
        let sizes = (body.len() as u64, expected.len() as u64);
        assert_eq!((stored.wire_size, stored.size), sizes, "{encoding}");
    }
}

#[tokio::test]
async fn damaged_compressed_body_is_an_error_and_leaves_no_file() {
    let bench = Bench::new();
    for (encoding, body) in [
        ("gzip", bytes(GZIP)[..20].to_vec()),
        ("gzip", clear()),
        ("br", clear()),
        ("zstd", bytes(ZSTD_WIDE)),
        // Un second membre commence, mais il est coupé.
        ("gzip", [bytes(GZIP), bytes(GZIP)[..12].to_vec()].concat()),
        ("br, br, br, br, br", clear()),
    ] {
        let head = format!("Content-Encoding: {encoding}\r\n");
        let (port, _received) = replying(response(&head, &body)).await;

        let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;

        assert_eq!(error.to_string(), format!("net.decode encoding={encoding}"));
    }
}

/// Une bombe s'arrête à la limite ; un corps reçu en clair n'est jamais coupé.
#[tokio::test]
async fn decompression_stops_at_the_limit() {
    let bench = Bench::with_limit(Some(139));
    let (port, _received) = replying(response("Content-Encoding: gzip\r\n", &bytes(GZIP))).await;

    let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;
    let plain = fetch(&bench, response("", &clear())).await.unwrap();

    assert_eq!(error.to_string(), "net.decompressed_size limit=139");
    assert_eq!(plain.response.body.size, 140);
    let bench = Bench::with_limit(Some(140));
    let exact = fetch(&bench, response("Content-Encoding: gzip\r\n", &bytes(GZIP))).await;
    assert_eq!(exact.unwrap().response.body.size, 140);
}

/// Chaque codage ajoute un décodeur emboîté : sans borne, un en-tête suffirait à faire tomber
/// l'application (pile ou mémoire épuisée). L'erreur ne recopie pas la liste du serveur.
#[tokio::test]
async fn too_many_encodings_are_refused() {
    let head = format!("Content-Encoding: {}identity\r\n", "br, ".repeat(6));
    let (port, _received) = replying(response(&head, &clear())).await;

    let error = Bench::new()
        .failure(&get(format!("http://a.test:{port}/")))
        .await;

    assert_eq!(error.to_string(), "net.encodings max=5");
}

/// Deux codages suffisent pour qu'une réponse minuscule donne une sortie intermédiaire énorme et rien
/// à la fin : la limite vaut donc pour chaque étage.
#[tokio::test]
async fn intermediate_output_counts_towards_the_limit() {
    let bench = Bench::with_limit(Some(1_000_000));
    let head = "Content-Encoding: gzip, zstd, zstd\r\n";
    let (port, _received) = replying(response(head, &bytes(BOMB))).await;

    let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;

    assert_eq!(error.to_string(), "net.decompressed_size limit=1000000");
}

/// Sans limite de taille, le délai agit quand même : le décodage rend la main, bien que son entrée soit
/// toujours prête et qu'il n'ait rien à rendre. L'annulation en dépend aussi.
#[tokio::test]
async fn timeout_interrupts_a_decoder_that_produces_nothing() {
    let bench = Bench::with_limit(None);
    let head = "Content-Encoding: gzip, zstd, zstd\r\n";
    let (port, _received) = replying(response(head, &bytes(BOMB))).await;
    let mut request = get(format!("http://a.test:{port}/"));

    interrupted(&bench, &mut request, "net.timeout_download").await;
}

/// Même chose quand c'est le serveur qui envoie plus vite que nous ne décodons.
#[test]
fn decoder_yields_while_its_input_is_always_ready() {
    let input = io::Cursor::new(bytes(EMPTY_GZIP).repeat(20_000));
    let mut context = Context::from_waker(Waker::noop());
    let mut decoding = pin!(decode::decoder(&[Coding::Gzip], Box::new(input), None));
    let Poll::Ready(Ok(mut reader)) = decoding.as_mut().poll(&mut context) else {
        panic!("le décodeur se construit sans attendre");
    };

    let mut pauses = 0;
    while Pin::new(&mut reader)
        .poll_fill_buf(&mut context)
        .is_pending()
    {
        pauses += 1;
    }

    // 400 Ko lus : au moins une pause tous les 128 Kio.
    assert!(pauses >= 3, "{pauses}");
}

/// Le second membre est lu où que tombe la coupure, même si seul son premier octet (`1f`) est arrivé.
/// Essayé sur le décodeur : une socket réunirait les deux morceaux.
#[tokio::test]
async fn second_gzip_member_is_read_wherever_the_input_is_cut() {
    let twice = bytes(GZIP).repeat(2);
    for cut in 1..twice.len() {
        let (start, rest) = twice.split_at(cut);
        let input = io::Cursor::new(start.to_vec()).chain(io::Cursor::new(rest.to_vec()));
        let decoding = decode::decoder(&[Coding::Gzip], Box::new(input), None);

        let mut decoded = Vec::new();
        let mut reader = decoding.await.unwrap();
        reader.read_to_end(&mut decoded).await.unwrap();

        assert_eq!(decoded, clear().repeat(2), "{cut}");
    }
}

/// Un corps coupé en route n'est jamais présenté comme complet.
#[tokio::test]
async fn truncated_or_malformed_response_is_an_error() {
    let bench = Bench::new();
    for (response, expected) in [
        ("", "net.closed"),
        ("HTTP/1.1 200 OK\r\nContent-Le", "net.closed"),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\ndebut",
            "net.closed",
        ),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\ndebut\r\n",
            "net.closed",
        ),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\ndebut\r\n",
            "net.malformed_response",
        ),
        ("SSH-2.0-OpenSSH_9.6\r\n\r\n", "net.malformed_response"),
        // Alerte TLS : le port attend https://.
        ("\x15\x03\x01\x00\x02\x02\x46", "net.tls_expected"),
    ] {
        let (port, _received) = replying(response).await;

        let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;

        assert_eq!(error.to_string(), expected, "{response:?}");
    }
    // La coupure traverse le décodeur : elle ne passe pas pour un corps compressé abîmé.
    let head = b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 30\r\n\r\n";
    let (port, _received) = replying([&head[..], &bytes(GZIP)[..20]].concat()).await;
    let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;
    assert_eq!(error.to_string(), "net.closed");
}

/// Le décodeur peut avoir fini avant le message : la coupure est signalée pour tous les codages.
#[tokio::test]
async fn message_cut_after_its_whole_compressed_body_is_an_error() {
    let bench = Bench::new();
    for (encoding, body) in [
        ("identity", clear()),
        ("gzip", bytes(GZIP)),
        // Un reste qui n'est pas du gzip arrête aussi le décodeur.
        ("gzip", [bytes(GZIP), vec![0; 12]].concat()),
        ("deflate", bytes(ZLIB)),
        ("deflate", bytes(DEFLATE)),
        ("br", bytes(BROTLI)),
        ("zstd", bytes(ZSTD)),
    ] {
        let size = body.len();
        // Sans morceau final, puis plus court que sa taille.
        let chunked = format!("Transfer-Encoding: chunked\r\n\r\n{size:x}\r\n");
        let sized = format!("Content-Length: {}\r\n\r\n", size + 50);
        for (framing, end) in [(chunked, "\r\n"), (sized, "")] {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Encoding: {encoding}\r\n{framing}");
            let response = [head.as_bytes(), &body, end.as_bytes()].concat();
            let (port, _received) = replying(response).await;

            let error = bench.failure(&get(format!("http://a.test:{port}/"))).await;

            assert_eq!(error.to_string(), "net.closed", "{head:?}");
        }
    }
}

/// Répond sous TLS puis ferme la connexion, en l'annonçant ou non.
async fn closing(tls: TlsAcceptor, response: &'static str, is_announced: bool) -> u16 {
    serve(move |stream| {
        let tls = tls.clone();
        async move {
            let mut stream = tls.accept(stream).await.unwrap();
            read_head(&mut stream).await;
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            if is_announced {
                stream.shutdown().await.unwrap();
            }
        }
    })
    .await
}

/// Bien des serveurs ferment TLS sans l'annoncer (`close_notify`). Une réponse dont la taille est connue
/// se juge sans cela ; les autres sont gardées, et leur fin signalée comme non confirmée.
#[tokio::test]
async fn unannounced_end_of_tls_is_judged_by_the_framing() {
    let bench = Bench::new();
    for (response, is_announced, expected) in [
        ("HTTP/1.0 200 OK\r\n\r\ncomplet", false, Ok(true)),
        ("HTTP/1.0 200 OK\r\n\r\ncomplet", true, Ok(false)),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\ncomplet",
            false,
            Ok(false),
        ),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\ncomplet\r\n0\r\n\r\n",
            false,
            Ok(false),
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ncomplet",
            false,
            Err("net.closed"),
        ),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\ncomplet\r\n",
            false,
            Err("net.closed"),
        ),
    ] {
        let tls = acceptor(bench.authority.identity(&["a.test"]), &[], None);
        let port = closing(tls, response, is_announced).await;

        let result = bench.send(&get(format!("https://a.test:{port}/"))).await;

        let case = format!("{response:?} {is_announced}");
        let shown = match &result {
            Ok(exchange) => {
                assert_eq!(content(exchange), b"complet", "{case}");
                Ok(exchange.response.body.end_unconfirmed)
            }
            Err(error) => Err(error.to_string()),
        };
        assert_eq!(shown, expected.map_err(str::to_owned), "{case}");
    }
}

#[tokio::test]
async fn response_without_a_body_does_not_wait_for_one() {
    let bench = Bench::new();
    let gzip = "Content-Encoding: gzip\r\nContent-Length: 30\r\n\r\n";
    for (method, status) in [
        ("HEAD", "200 OK"),
        ("GET", "204 No Content"),
        ("GET", "304 X"),
    ] {
        let (port, _received) = replying(format!("HTTP/1.1 {status}\r\n{gzip}")).await;
        let request = Resolved {
            method: method.to_owned(),
            ..get(format!("http://a.test:{port}/"))
        };

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(content(&exchange), b"", "{method} {status}");
    }
}

/// La réponse arrive avant la fin de l'envoi, que le serveur ne lit pas : elle est rendue aussitôt.
#[tokio::test]
async fn early_answer_does_not_wait_for_the_end_of_the_upload() {
    let bench = Bench::new();
    let port = serve(|mut stream| async move {
        stream.read_exact(&mut [0; 1000]).await.unwrap();
        let refusal = b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 4\r\n\r\ntrop";
        stream.write_all(refusal).await.unwrap();
        // Garde la connexion ouverte : la fermer sans tout lire peut effacer la réponse dans le
        // système du client, quel que soit ce client (RFC 9112, section 9.6).
        tokio::time::sleep(PATIENCE).await;
    })
    .await;
    let request = Resolved {
        method: "POST".to_owned(),
        headers: vec![header("Content-Length", "20000000")],
        body: Body::Bytes(vec![b'x'; 20_000_000]),
        ..get(format!("http://a.test:{port}/"))
    };

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(exchange.response.head.status, 413);
    assert_eq!(content(&exchange), b"trop");
}

/// Connexion coupée par le serveur : l'écriture échoue avant que la réponse, déjà là, soit lue.
#[derive(Default)]
struct Cut {
    answer: &'static [u8],
    is_cut: bool,
    reader: Option<Waker>,
}

impl AsyncRead for Cut {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.is_cut {
            self.reader = Some(cx.waker().clone());
            return Poll::Pending;
        }
        buf.put_slice(std::mem::take(&mut self.answer));
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Cut {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.is_cut = true;
        self.reader.take().inspect(Waker::wake_by_ref);
        Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Un 413 suivi d'une coupure : la réponse l'emporte sur l'échec d'envoi.
#[tokio::test]
async fn failed_write_does_not_hide_the_answer() {
    let probe = Probe::default();
    let cut = Cut {
        answer: b"HTTP/1.1 413 X\r\nContent-Length: 4\r\n\r\ntrop",
        ..Cut::default()
    };
    let wire = TokioIo::new(Wire::new(Box::new(cut), probe.clone()));
    let (mut sender, connection) = handshake(wire).await.unwrap();
    tokio::spawn(connection);
    let body = Body::Bytes(vec![b'x'; 1_000_000]);
    let request = http::Request::new(Upload::open(&body).await.unwrap());
    probe.arm(Some(b"POST / HTTP/1.1\r\n\r\n".to_vec()));

    let response = sender.send_request(request).await.unwrap();

    assert_eq!(response.status(), 413);
    let body = response.into_body().collect().await.unwrap();
    assert_eq!(body.to_bytes(), "trop");
}

/// La taille est contrôlée avant que rien ne parte.
#[tokio::test]
async fn file_changed_since_the_resolution_is_not_sent() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("corps");
    std::fs::write(&path, "abcd").unwrap();
    let request = |path: PathBuf, size, port| Resolved {
        body: Body::File(FileRef { path, size }),
        ..get(format!("http://a.test:{port}/"))
    };
    let (port, mut received) = replying(OK).await;

    let changed = bench.failure(&request(path.clone(), 3, port)).await;
    let missing = bench
        .failure(&request(folder.path().join("absent"), 3, port))
        .await;
    let directory = bench
        .failure(&request(folder.path().to_owned(), 3, port))
        .await;

    let actual = format!("actual=4 expected=3 path={}", path.display());
    assert_eq!(changed.to_string(), format!("net.file_changed {actual}"));
    assert_eq!(missing.code, Code::NetFileRead);
    assert!(matches!(
        directory.code,
        Code::NetFileRead | Code::NetFileChanged
    ));
    assert!(received.try_recv().is_err());
}

/// Le fichier raccourci pendant l'envoi : l'erreur le dit, plutôt que « connexion coupée ».
#[tokio::test]
async fn file_truncated_during_the_upload_is_reported() {
    const SIZE: u64 = 256 * 1024 * 1024;
    let bench = Arc::new(Bench::new());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("creux");
    let file = OpenOptions::new().create_new(true).write(true).open(&path);
    let file = file.unwrap();
    file.set_len(SIZE).unwrap();
    let (started, start) = oneshot::channel();
    let (resume, resumed) = oneshot::channel::<()>();
    let slots = Arc::new(Mutex::new(Some((started, resumed))));
    let port = serve(move |mut stream| {
        let (started, resumed) = slots.lock().unwrap().take().unwrap();
        async move {
            read_head(&mut stream).await.unwrap();
            started.send(()).unwrap();
            resumed.await.unwrap();
            // Lit jusqu'à la coupure par le client.
            let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
        }
    })
    .await;
    let request = Resolved {
        headers: vec![header("Content-Length", &SIZE.to_string())],
        body: Body::File(FileRef { path, size: SIZE }),
        ..get(format!("http://a.test:{port}/"))
    };
    let sending = tokio::spawn({
        let bench = bench.clone();
        async move { bench.failure(&request).await }
    });

    start.await.unwrap();
    file.set_len(0).unwrap();
    resume.send(()).unwrap();

    assert_eq!(sending.await.unwrap().code, Code::NetFileChanged);
}

/// Réponse qui dépend du corps reçu : le serveur a bien lu tout l'envoi avant de répondre.
#[tokio::test]
async fn uploaded_file_arrives_whole() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("corps");
    let body: String = (0..200_000).map(|i| format!("{i} ")).collect();
    std::fs::write(&path, &body).unwrap();
    let size = body.len() as u64;
    let (port, _received) = answering(move |request| {
        let is_same = request.ends_with(&format!("\r\n\r\n{body}"));
        response("", if is_same { b"identique" } else { b"different" })
    })
    .await;
    let request = Resolved {
        method: "PUT".to_owned(),
        headers: vec![header("Content-Length", &size.to_string())],
        body: Body::File(FileRef { path, size }),
        ..get(format!("http://a.test:{port}/"))
    };

    let bench = Bench::new();
    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(content(&exchange), b"identique");
}

#[tokio::test]
async fn missing_response_folder_is_a_storage_error() {
    let bench = Bench::new();
    let (port, _received) = replying(OK).await;
    std::fs::remove_dir(bench.folder.path()).unwrap();

    let result = bench.send(&get(format!("http://a.test:{port}/"))).await;

    assert_eq!(result.err().unwrap().code, Code::NetStore);
}
