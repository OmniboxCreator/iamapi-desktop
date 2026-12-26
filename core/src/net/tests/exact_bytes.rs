//! Ce que reçoit un serveur TCP brut, à l'octet près (D-NET-03).

use super::*;
use crate::request::{FileRef, Part, PartContent};
use servers::{OK, next, replying, secure, serve};
use std::net::{Ipv4Addr, Ipv6Addr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use url::Host;

async fn received(bench: &Bench, request: Resolved) -> Vec<u8> {
    let (port, mut received) = replying(OK).await;
    let url = request.url.replace("PORT", &port.to_string());
    bench.send(&Resolved { url, ..request }).await.unwrap();
    next(&mut received).await
}

#[track_caller]
fn assert_same(received: &[u8], expected: &[u8]) {
    assert_eq!(
        received.escape_ascii().to_string(),
        expected.escape_ascii().to_string()
    );
}

#[tokio::test]
async fn target_is_sent_byte_for_byte() {
    let bench = Bench::new();
    for target in [
        "/a/../b",
        "/a/./b/../../c",
        "/x%2Fy%2fz%20",
        "//double//slash/",
        "/a:b;c=d",
        "/q?a=1&a=2&b=&&a=1",
        "/q?x=%20&y=+&z=a%20b+c",
        "/q?u=http://hote/p?x=1",
        "/q?j={\"a\":[1,2]}|<x>\\^`",
        "/é/€?n=ü",
        "/%zz%",
    ] {
        let request = get(format!("http://serveur.test:PORT{target}"));

        let received = received(&bench, request).await;

        assert_same(
            &received,
            format!("GET {target} HTTP/1.1\r\n\r\n").as_bytes(),
        );
    }
}

#[test]
fn url_is_split_without_being_rewritten() {
    let name = |name: &str| Host::Domain(name.to_owned());
    let v6 = |ip: Ipv6Addr| Host::Ipv6(ip);
    for (url, tls, host, port, target) in [
        ("http://a.test", false, name("a.test"), 80, "/"),
        ("HTTPS://A.test/B", true, name("a.test"), 443, "/B"),
        ("http://a.test:/x", false, name("a.test"), 80, "/x"),
        ("http://a.test:81?q=1", false, name("a.test"), 81, "/?q=1"),
        ("http://a.test/x#ancre", false, name("a.test"), 80, "/x"),
        (
            "http://a.test/?u=b@c:1",
            false,
            name("a.test"),
            80,
            "/?u=b@c:1",
        ),
        (
            "https://[::1]:8443/",
            true,
            v6(Ipv6Addr::LOCALHOST),
            8443,
            "/",
        ),
        ("http://[::1]", false, v6(Ipv6Addr::LOCALHOST), 80, "/"),
        (
            "http://127.0.0.1/",
            false,
            Host::Ipv4(Ipv4Addr::LOCALHOST),
            80,
            "/",
        ),
        (
            "http://bücher.test/é",
            false,
            name("xn--bcher-kva.test"),
            80,
            "/é",
        ),
        ("http://mon_service/", false, name("mon_service"), 80, "/"),
    ] {
        let endpoint = Endpoint { tls, host, port };
        let expected = (endpoint, target.to_owned());
        assert_eq!(Endpoint::parse(url).unwrap(), expected, "{url}");
    }
}

#[test]
fn unusable_url_is_refused_without_being_cited() {
    let too_long = format!("http://{}.test/", "a".repeat(250));
    for url in [
        "a.test/x",
        "ftp://a.test/",
        "http://",
        "http:///x",
        "http://a.test:port/",
        "http://a.test:70000/",
        "http://moi:s3cr3t@a.test/",
        "http://moi@a.test/",
        "http://::1/",
        "http://[::1/",
        "http://a b/",
        too_long.as_str(),
    ] {
        let error = Endpoint::parse(url).unwrap_err();
        assert_eq!(error.to_string(), "net.url", "{url}");
    }
}

#[test]
fn host_header_omits_the_default_port_only() {
    for (url, expected) in [
        ("http://a.test:80/", "a.test"),
        ("https://a.test:443/", "a.test"),
        ("http://a.test:443/", "a.test:443"),
        ("https://[::1]:80/", "[::1]:80"),
        ("https://[::1]/", "[::1]"),
    ] {
        assert_eq!(Endpoint::parse(url).unwrap().0.host_header(), expected);
    }
}

#[tokio::test]
async fn headers_keep_case_order_and_duplicates() {
    let request = Resolved {
        method: "pUrGe".to_owned(),
        headers: vec![
            header("X-ZeBre", "1"),
            header("X-Double", "a"),
            header("hOST", "autre.exemple:81"),
            header("ACCEPT", "*/*"),
            header("x-double", "b"),
            header("X-DOUBLE", "a"),
            header("X-Vide", ""),
            header("X-Espaces", "  deux  "),
            header("X-Utf8", "café €"),
        ],
        ..get("http://serveur.test:PORT/")
    };

    let received = received(&Bench::new(), request).await;

    let expected = "pUrGe / HTTP/1.1\r\nX-ZeBre: 1\r\nX-Double: a\r\nhOST: autre.exemple:81\r\n\
        ACCEPT: */*\r\nx-double: b\r\nX-DOUBLE: a\r\nX-Vide: \r\nX-Espaces:   deux  \r\n\
        X-Utf8: café €\r\n\r\n";
    assert_same(&received, expected.as_bytes());
}

#[tokio::test]
async fn very_long_head_is_sent_whole() {
    let long = "v".repeat(300_000);
    let request = Resolved {
        headers: vec![header("X-Long", &long)],
        ..get("http://serveur.test:PORT/")
    };

    let received = received(&Bench::new(), request).await;

    assert!(received == format!("GET / HTTP/1.1\r\nX-Long: {long}\r\n\r\n").as_bytes());
}

/// `Content-Length` et `Transfer-Encoding` viennent de `Resolved`, même faux ou absents.
#[tokio::test]
async fn body_framing_follows_the_given_headers() {
    let bench = Bench::new();
    for (headers, body, expected) in [
        (
            vec![header("content-LENGTH", "10")],
            "a\r\n\r\nb\r\n\r\n",
            "POST / HTTP/1.1\r\ncontent-LENGTH: 10\r\n\r\na\r\n\r\nb\r\n\r\n",
        ),
        (
            vec![header("Transfer-ENCODING", "chunked")],
            "abc",
            "POST / HTTP/1.1\r\nTransfer-ENCODING: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
        ),
        (
            vec![header("Transfer-Encoding", "chunked")],
            "",
            "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        ),
        (
            vec![
                header("Transfer-Encoding", "gzip"),
                header("Transfer-Encoding", "Chunked"),
            ],
            "abc",
            "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\nTransfer-Encoding: Chunked\r\n\r\n\
             3\r\nabc\r\n0\r\n\r\n",
        ),
        // Sans « chunked » à la fin, la tête n'annonce aucun découpage : le corps part brut.
        (
            vec![
                header("Transfer-Encoding", "identity"),
                header("Content-Length", "3"),
            ],
            "abc",
            "POST / HTTP/1.1\r\nTransfer-Encoding: identity\r\nContent-Length: 3\r\n\r\nabc",
        ),
    ] {
        let request = Resolved {
            method: "POST".to_owned(),
            headers,
            body: Body::Bytes(body.as_bytes().to_vec()),
            ..get("http://serveur.test:PORT/")
        };
        assert_same(&received(&bench, request).await, expected.as_bytes());
    }
}

/// La longueur déclarée est celle de l'utilisateur, même plus courte que le corps, qui part entier.
#[tokio::test]
async fn short_declared_length_does_not_cut_the_body() {
    const SENT: &[u8] = b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\nab, et la suite";
    let (sender, mut received) = mpsc::unbounded_channel();
    let port = serve(move |mut stream| {
        let sender = sender.clone();
        async move {
            let mut request = vec![0; SENT.len()];
            stream.read_exact(&mut request).await.unwrap();
            sender.send(request).unwrap();
            stream.write_all(OK.as_bytes()).await.unwrap();
        }
    });
    let request = Resolved {
        method: "POST".to_owned(),
        headers: vec![header("Content-Length", "2")],
        body: Body::Bytes(b"ab, et la suite".to_vec()),
        ..get(format!("http://serveur.test:{}/", port.await))
    };

    Bench::new().send(&request).await.unwrap();

    assert_same(&next(&mut received).await, SENT);
}

/// Même dans un GET, et avec un fichier de plusieurs morceaux de lecture.
#[tokio::test]
async fn multipart_streams_files_between_its_parts() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("gros.bin");
    let binary: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &binary).unwrap();
    let part = |name: &str, content| Part {
        name: name.to_owned(),
        content,
        content_type: None,
    };
    let file = FileRef {
        path,
        size: binary.len() as u64,
    };
    let empty = FileRef {
        path: folder.path().join("vide"),
        size: 0,
    };
    std::fs::write(&empty.path, "").unwrap();
    let attached = |file: FileRef| PartContent::File {
        file,
        file_name: "f".to_owned(),
    };
    let body = Body::Multipart {
        boundary: "B".to_owned(),
        parts: vec![
            part("a", PartContent::Text("un".to_owned())),
            part("b", attached(file)),
            part("c", attached(empty)),
        ],
    };
    let length = body.len().to_string();
    let request = Resolved {
        headers: vec![header("Content-Length", &length)],
        body,
        ..get("http://serveur.test:PORT/")
    };

    let received = received(&bench, request).await;

    let head = format!("GET / HTTP/1.1\r\nContent-Length: {length}\r\n\r\n");
    let disposition = "Content-Disposition: form-data; name=";
    let start = format!(
        "{head}--B\r\n{disposition}\"a\"\r\n\r\nun\r\n--B\r\n{disposition}\"b\"; filename=\"f\"\r\n\r\n"
    );
    let end = format!("\r\n--B\r\n{disposition}\"c\"; filename=\"f\"\r\n\r\n\r\n--B--\r\n");
    assert!(received == [start.as_bytes(), &binary, end.as_bytes()].concat());
}

#[tokio::test]
async fn nothing_that_would_split_the_message_is_sent() {
    let bench = Bench::new();
    let url = "http://serveur.test:PORT/";
    let with = |name: &str, value: &str| Resolved {
        headers: vec![header(name, value)],
        ..get(url)
    };
    let method = |method: &str| Resolved {
        method: method.to_owned(),
        ..get(url)
    };
    for (request, expected) in [
        (get(format!("{url}a b")), "net.target position=3"),
        (get(format!("{url}a\r\nX: 1")), "net.target position=3"),
        (with("X", "a\r\nY: b"), "net.header_value name=X"),
        // Beaucoup de serveurs acceptent un saut de ligne seul comme fin d'en-tête.
        (with("X", "a\nY: b"), "net.header_value name=X"),
        (with("X", "a\rY: b"), "net.header_value name=X"),
        (with("X", "a\0b"), "net.header_value name=X"),
        // Une ligne entière collée dans le nom : le nom n'est pas cité.
        (
            with(&format!("Authorization: {SENTINEL}"), "a"),
            "net.header_name position=1",
        ),
        (with("", "a"), "net.header_name position=1"),
        (method("GET /x"), "net.method"),
        (method(""), "net.method"),
    ] {
        let (port, mut received) = replying(OK).await;
        let url = request.url.replace("PORT", &port.to_string());

        let error = bench.failure(&Resolved { url, ..request }).await;

        assert_eq!(error.to_string(), expected);
        assert!(
            received.try_recv().is_err(),
            "{expected} : reçu malgré tout"
        );
    }
}

#[tokio::test]
async fn bytes_are_the_same_under_tls() {
    let bench = Bench::new();
    let (port, mut received) = secure(bench.authority.identity(&["serveur.test"])).await;
    let request = Resolved {
        method: "POST".to_owned(),
        headers: vec![header("X-ZeBre", "1"), header("Content-Length", "3")],
        body: Body::Bytes(b"abc".to_vec()),
        ..get(format!("https://serveur.test:{port}/a/../b"))
    };

    bench.send(&request).await.unwrap();

    let expected = b"POST /a/../b HTTP/1.1\r\nX-ZeBre: 1\r\nContent-Length: 3\r\n\r\nabc";
    assert_same(&next(&mut received).await, expected);
}

#[tokio::test]
async fn ipv6_address_is_reached() {
    let listener = tokio::net::TcpListener::bind("[::1]:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = servers::read_request(&mut stream).await.unwrap();
        stream.write_all(OK.as_bytes()).await.unwrap();
        request
    });

    let exchange = Bench::new()
        .send(&get(format!("http://[::1]:{port}/v6")))
        .await;

    assert!(exchange.unwrap().hops[0].remote.is_ipv6());
    assert_same(&server.await.unwrap(), b"GET /v6 HTTP/1.1\r\n\r\n");
}
