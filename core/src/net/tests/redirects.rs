//! Redirections : méthode, corps, adresse, limites, et protection de l'authentification (D-SEC-07).

use super::*;
use redirect::next as next_step;
use servers::{OK, answering, next, read_head, replying, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

const SECRETS: [&str; 4] = [
    "Authorization",
    "Cookie",
    "Proxy-Authorization",
    "X-Cle-Maison",
];

fn step(method: &str, url: &str) -> Step {
    Step {
        method: method.to_owned(),
        url: url.to_owned(),
        headers: vec![
            header("Host", "a.test"),
            // Reconnus à leur nom, même si `Resolved` ne les marque pas.
            header("Authorization", SENTINEL),
            header("cookie", SENTINEL),
            header("Proxy-Authorization", SENTINEL),
            sensitive("X-Cle-Maison", SENTINEL),
            header("Accept", "*/*"),
            header("Content-Type", "text/plain"),
            header("content-length", "3"),
        ],
        has_body: true,
        cookie: None,
        is_signed: false,
        logs_in: false,
        signature: Default::default(),
    }
}

fn redirection(status: u16, location: impl AsRef<[u8]>) -> Head {
    Head {
        version: "HTTP/1.1",
        status,
        reason: String::new(),
        headers: vec![("location".to_owned(), location.as_ref().to_vec())],
        names: vec!["Location".to_owned()],
        discarded: Vec::new(),
    }
}

fn names(step: &Step) -> Vec<&str> {
    step.headers.iter().map(|h| h.name.as_str()).collect()
}

#[test]
fn method_and_body_follow_the_browsers() {
    for (status, method, expected, keeps_body) in [
        (301, "POST", "GET", false),
        (302, "POST", "GET", false),
        (303, "POST", "GET", false),
        (307, "POST", "POST", true),
        (308, "POST", "POST", true),
        (301, "PUT", "PUT", true),
        (302, "DELETE", "DELETE", true),
        (303, "PUT", "GET", false),
        (303, "HEAD", "HEAD", true),
        (302, "GET", "GET", true),
    ] {
        let step = step(method, "http://a.test/");
        // Une autre origine reçoit le même corps, sans l'authentification.
        for (location, is_same_origin) in [("/b", true), ("http://b.test/b", false)] {
            let (next, removed) = next_step(&step, &redirection(status, location), false)
                .unwrap()
                .unwrap();

            let case = format!("{status} {method} {location}");
            assert_eq!(next.method, expected, "{case}");
            assert_eq!(next.has_body, keeps_body, "{case}");
            assert_eq!(names(&next).contains(&"Content-Type"), keeps_body, "{case}");
            let has_length = names(&next).contains(&"content-length");
            assert_eq!(has_length, keeps_body, "{case}");
            assert_eq!(removed.is_empty(), is_same_origin, "{case}");
            assert_eq!(names(&next).contains(&"Authorization"), is_same_origin);
        }
    }
}

/// Le corps suit, comme dans un navigateur, sauf s'il porte un secret et que ce serveur n'a pas été accepté pour lui.
#[test]
fn a_secret_body_does_not_follow_to_an_unknown_server() {
    let a = "https://a.test/";
    let b = "https://b.test/b";
    let clear = "http://b.test/";
    let port = "https://a.test:8443/";
    let [here, there] = ["http://localhost:1/", "http://127.0.0.1:2/"];
    let accepted = ["https://b.test".to_owned()];
    let none = Some(&[][..]);
    for (status, from, to, servers, refused) in [
        (307, a, b, None, None),
        (307, a, b, none, Some("https://b.test")),
        (308, a, b, Some(&accepted), None),
        // Le corps n'est plus là.
        (303, a, b, none, None),
        (307, a, "/b", none, None),
        (307, "http://a.test/", a, none, None),
        (307, a, "http://a.test/", none, Some("http://a.test")),
        (307, a, clear, Some(&accepted), Some("http://b.test")),
        (307, a, port, none, Some("https://a.test:8443")),
        (307, here, there, none, None),
        (307, a, there, none, Some("http://127.0.0.1:2")),
    ] {
        let step = step("POST", from);
        let head = redirection(status, to);
        let (next, _) = next_step(&step, &head, false).unwrap().unwrap();

        let mut request = get(from);
        // Sans corps, rien ne partirait avec elle.
        request.body_servers = Some(Vec::new());
        assert!(redirect::keep_secrets(&step, &next, &request).is_ok());
        request.body = Body::Bytes(b"secret".to_vec());
        request.body_servers = servers.map(<[_]>::to_vec);
        // Retirés avant même ce contrôle : ils ne le concernent pas.
        request.header_servers = Some(Vec::new());
        let kept = redirect::keep_secrets(&step, &next, &request);

        let shown = kept.err().map(|error| error.to_string());
        let expected = refused.map(|server| format!("net.redirect_secret server={server}"));
        assert_eq!(shown, expected, "{status} {from} {to}");
    }
}

/// `forwardAuthorizationHeader` est écrit par la collection : il ne suffit pas à livrer un secret à un serveur que personne n'a accepté.
#[test]
fn a_kept_header_follows_only_where_its_secrets_may() {
    let (from, to) = ("https://a.test/", "https://b.test/");
    let accepted = vec!["https://b.test".to_owned()];
    for (status, forward_auth, servers, is_kept) in [
        (302, true, Some(Vec::new()), false),
        (302, true, Some(accepted), true),
        // Écrits en clair dans le fichier : c'est le choix de qui l'a écrit.
        (302, true, None, true),
        (302, false, Some(Vec::new()), true),
    ] {
        let step = step("GET", from);
        let (next, _) = next_step(&step, &redirection(status, to), forward_auth)
            .unwrap()
            .unwrap();
        let mut request = get(from);
        request.header_servers = servers;
        let kept = redirect::keep_secrets(&step, &next, &request);
        assert_eq!(kept.is_ok(), is_kept, "{forward_auth}");
    }
}

/// Le premier serveur a répondu, le second n'est jamais joint.
#[tokio::test]
async fn a_refused_body_is_not_sent() {
    let (other, mut at_other) = replying(OK).await;
    let answer = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://b.test:{other}/\r\nContent-Length: 0\r\n\r\n"
    );
    let (port, _) = replying(answer).await;
    let mut request = Resolved {
        method: "POST".to_owned(),
        headers: vec![header("Content-Length", "3")],
        body: Body::Bytes(b"abc".to_vec()),
        body_servers: Some(Vec::new()),
        ..get(format!("http://a.test:{port}/"))
    };
    request.settings.redirects = Some(2);
    let bench = Bench::new();

    let error = bench.failure(&request).await;

    let expected = format!("net.redirect_secret server=http://b.test:{other}");
    assert_eq!(error.to_string(), expected);
    assert!(at_other.try_recv().is_err());
    request.body_servers = Some(vec![format!("http://b.test:{other}")]);
    bench.send(&request).await.unwrap();
    assert!(next(&mut at_other).await.ends_with(b"abc"));
}

#[test]
fn location_is_resolved_like_a_browser() {
    let base = "https://a.test:8443/dossier/page?x=1";
    for (location, expected) in [
        ("/b", "https://a.test:8443/b"),
        ("b?y=2", "https://a.test:8443/dossier/b?y=2"),
        ("../c", "https://a.test:8443/c"),
        ("?z", "https://a.test:8443/dossier/page?z"),
        ("//b.test/d", "https://b.test/d"),
        ("http://b.test:81/%2F+#ancre", "http://b.test:81/%2F+"),
        ("/é à", "https://a.test:8443/%C3%A9%20%C3%A0"),
        ("https://bücher.test/", "https://xn--bcher-kva.test/"),
    ] {
        let next = next_step(&step("GET", base), &redirection(302, location), false);
        assert_eq!(next.unwrap().unwrap().0.url, expected, "{location}");
    }
}

/// Une adresse en Latin-1 garde ses octets, au lieu de mener à une autre ressource.
#[test]
fn location_that_is_not_utf8_keeps_its_bytes() {
    let head = redirection(302, b"/caf\xe9%20?q=\xe9+");

    let next = next_step(&step("GET", "http://a.test/"), &head, false);

    let url = next.unwrap().unwrap().0.url;
    assert_eq!(url, "http://a.test/caf%E9%20?q=%E9+");
    // L'événement montre ce qui est suivi : un appelant en déduit l'adresse de l'étape suivante.
    let Event::Response { headers, .. } = head.event(Vec::new()) else {
        panic!("autre événement");
    };
    let shown = Some("/caf%E9%20?q=%E9+".to_owned());
    assert_eq!(headers, [("location".to_owned(), shown)]);
}

#[test]
fn credentials_are_dropped_when_scheme_host_or_port_changes() {
    for (from, to, crosses) in [
        ("https://a.test/", "https://a.test/b", false),
        ("https://a.test/", "https://A.test:443/b", false),
        ("https://a.test/", "http://a.test/b", true),
        ("https://a.test/", "https://b.test/b", true),
        ("https://a.test/", "https://sous.a.test/b", true),
        ("https://a.test/", "https://a.test:444/b", true),
    ] {
        let head = redirection(307, to);

        let (next, removed) = next_step(&step("GET", from), &head, false)
            .unwrap()
            .unwrap();
        let (forwarded, kept) = next_step(&step("GET", from), &head, true).unwrap().unwrap();

        let secrets = names(&next)
            .iter()
            .filter(|name| SECRETS.iter().any(|s| s.eq_ignore_ascii_case(name)))
            .count();
        let expected = if crosses { (0, 4) } else { (4, 0) };
        assert_eq!((secrets, removed.len()), expected, "{from} -> {to}");
        assert_eq!((forwarded.headers.len(), kept.len()), (8, 0));
        let host = next.headers.iter().find(|h| h.name == "Host").unwrap();
        let (endpoint, _) = Endpoint::parse(to).unwrap();
        assert_eq!(host.value, endpoint.host_header());
    }
}

#[test]
fn host_chosen_by_the_user_stays_on_the_same_origin_only() {
    let mut step = step("GET", "http://a.test/");
    step.headers[0].value = "virtuel.test".to_owned();
    let host = |location| {
        let next = next_step(&step, &redirection(302, location), false);
        next.unwrap().unwrap().0.headers[0].value.clone()
    };
    assert_eq!(host("/b"), "virtuel.test");
    assert_eq!(host("http://b.test:81/"), "b.test:81");
    // Un hôte tiré d'un secret : la nouvelle valeur ne le contient plus, l'en-tête reste donc.
    step.headers[0] = sensitive("Host", SENTINEL);
    let next = next_step(&step, &redirection(302, "http://b.test:81/"), false);
    let (next, removed) = next.unwrap().unwrap();
    let host = &next.headers[0];
    assert_eq!(
        (host.name.as_str(), host.value.as_str()),
        ("Host", "b.test:81")
    );
    assert!(!host.sensitive && !removed.contains(&"Host".to_owned()));
    step.headers.remove(0);
    let next = next_step(&step, &redirection(302, "http://b.test/"), false);
    assert!(!names(&next.unwrap().unwrap().0).contains(&"Host"));
}

#[test]
fn only_http_addresses_are_followed() {
    for location in [
        "ftp://b.test/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "http://moi:s3cr3t@b.test/",
        "http://",
    ] {
        let next = next_step(
            &step("GET", "http://a.test/"),
            &redirection(302, location),
            false,
        );
        let error = next.err().expect(location);
        assert_eq!(error.to_string(), "net.redirect_target", "{location}");
    }
}

#[test]
fn other_answers_are_final() {
    for (status, location) in [(200, "/b"), (300, "/b"), (304, "/b"), (302, "")] {
        let next = next_step(
            &step("GET", "http://a.test/"),
            &redirection(status, location),
            false,
        );
        assert!(next.unwrap().is_none(), "{status} {location:?}");
    }
}

/// Origine A vers origine B, puis retour vers A : ce qui a été retiré ne revient pas.
#[tokio::test]
async fn sensitive_headers_never_reach_the_other_origin() {
    for forward_auth in [false, true] {
        let bench = Bench::new();
        let (last, mut at_last) = replying(OK).await;
        let back = format!("Location: http://a.test:{last}/fin\r\n");
        let (other, mut at_other) = replying(format!("HTTP/1.1 302 Found\r\n{back}\r\n")).await;
        let to_other = format!("Location: http://b.test:{other}/etape\r\n");
        let (first, mut at_first) = replying(format!("HTTP/1.1 307 X\r\n{to_other}\r\n")).await;
        let mut request = get(format!("http://a.test:{first}/depart?cle={SENTINEL}"));
        request.headers = vec![
            header("Host", &format!("a.test:{first}")),
            header("Accept", "*/*"),
            sensitive("Authorization", SENTINEL),
            sensitive("X-Cle-Maison", SENTINEL),
        ];
        request.settings.redirects = Some(5);
        request.settings.forward_auth = forward_auth;

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        let auth = format!("Authorization: {SENTINEL}\r\nX-Cle-Maison: {SENTINEL}\r\n");
        let kept = if forward_auth { auth.as_str() } else { "" };
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        assert!(text(next(&mut at_first).await).ends_with(&format!("{auth}\r\n")));
        assert_eq!(
            text(next(&mut at_other).await),
            format!("GET /etape HTTP/1.1\r\nHost: b.test:{other}\r\nAccept: */*\r\n{kept}\r\n")
        );
        assert_eq!(
            text(next(&mut at_last).await),
            format!("GET /fin HTTP/1.1\r\nHost: a.test:{last}\r\nAccept: */*\r\n{kept}\r\n")
        );
        let statuses: Vec<_> = exchange.hops.iter().map(|h| h.response.status).collect();
        assert_eq!(statuses, [307, 302, 200]);
        let removed = if forward_auth { 0 } else { 2 };
        let count = |event: &Event| match event {
            Event::Redirect { removed } => Some(removed.len()),
            _ => None,
        };
        let counts: Vec<_> = events.iter().filter_map(count).collect();
        assert_eq!(counts, [removed, 0]);
    }
}

#[tokio::test]
async fn every_hop_is_reported_with_its_request_answer_and_timings() {
    let (port, mut received) = answering(|request| match request {
        r if r.starts_with("POST /a ") => {
            b"HTTP/1.1 308 Permanent Redirect\r\nLocation: b\r\nContent-Length: 0\r\n\r\n".to_vec()
        }
        r if r.starts_with("POST /b ") => {
            b"HTTP/1.1 303 See Other\r\nLocation: /c\r\nContent-Length: 0\r\n\r\n".to_vec()
        }
        _ => OK.into(),
    })
    .await;
    let mut request = Resolved {
        method: "POST".to_owned(),
        headers: vec![header("Content-Length", "3"), header("X-A", "1")],
        body: Body::Bytes(b"abc".to_vec()),
        ..get(format!("http://a.test:{port}/a"))
    };
    request.settings.redirects = Some(2);

    let bench = Bench::new();
    let exchange = bench.send(&request).await.unwrap();

    let received = [
        next(&mut received).await,
        next(&mut received).await,
        next(&mut received).await,
    ];
    let expected: [&[u8]; 3] = [
        b"POST /a HTTP/1.1\r\nContent-Length: 3\r\nX-A: 1\r\n\r\nabc",
        b"POST /b HTTP/1.1\r\nContent-Length: 3\r\nX-A: 1\r\n\r\nabc",
        b"GET /c HTTP/1.1\r\nX-A: 1\r\n\r\n",
    ];
    assert_eq!(received, expected);
    let hops = exchange.hops.iter().map(|hop| {
        assert!(hop.timings.dns.is_some() && hop.timings.wait.as_nanos() > 0);
        let path = hop.request.url.rsplit('/').next().unwrap();
        (hop.request.method.as_str(), path, hop.response.status)
    });
    let hops: Vec<_> = hops.collect();
    assert_eq!(
        hops,
        [("POST", "a", 308), ("POST", "b", 303), ("GET", "c", 200)]
    );
    assert_eq!(content(&exchange), b"ok");
}

#[tokio::test]
async fn redirects_are_bounded_and_loops_detected() {
    let bench = Bench::new();
    let (endless, _received) = answering(|request| {
        let step: u32 = request[5..].split(' ').next().unwrap().parse().unwrap();
        format!("HTTP/1.1 302 Found\r\nLocation: /{}\r\n\r\n", step + 1).into()
    })
    .await;
    let (looping, _received) = answering(|request| {
        let to = if request.starts_with("GET /a ") {
            "b"
        } else {
            "a"
        };
        format!("HTTP/1.1 302 Found\r\nLocation: /{to}\r\n\r\n").into()
    })
    .await;
    let follow = |url: String, max| {
        let mut request = get(url);
        request.settings.redirects = Some(max);
        request
    };

    let bounded = bench
        .failure(&follow(format!("http://a.test:{endless}/1"), 3))
        .await;
    let looped = bench
        .failure(&follow(format!("http://a.test:{looping}/a"), 30))
        .await;

    assert_eq!(bounded.to_string(), "net.redirect_limit max=3");
    assert_eq!(looped.to_string(), "net.redirect_loop");
}

#[tokio::test]
async fn redirect_is_an_ordinary_answer_when_not_followed() {
    let answer = "HTTP/1.1 302 Found\r\nLocation: http://b.test/\r\nContent-Length: 4\r\n\r\nvoir";
    let (port, _received) = replying(answer).await;

    let bench = Bench::new();
    let request = get(format!("http://a.test:{port}/"));
    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(
        (exchange.hops.len(), exchange.response.head.status),
        (1, 302)
    );
    assert_eq!(content(&exchange), b"voir");
}

/// Le serveur lit une fin normale après chaque réponse, redirection suivie comprise : une coupure (RST)
/// passerait chez lui pour une erreur du client.
#[tokio::test]
async fn answered_connections_are_closed_normally() {
    const MOVED: &str = "HTTP/1.1 302 X\r\nLocation: /b\r\nContent-Length: 4\r\n\r\nvoir";
    let (sender, mut ends) = mpsc::unbounded_channel();
    let port = serve(move |mut stream| {
        let sender = sender.clone();
        async move {
            let head = read_head(&mut stream).await.unwrap();
            let answer = if head.starts_with(b"GET /a ") {
                MOVED
            } else {
                OK
            };
            stream.write_all(answer.as_bytes()).await.unwrap();
            let end = stream.read(&mut [0; 1]).await;
            sender.send(end.map_err(|error| error.kind())).unwrap();
        }
    });
    let mut request = get(format!("http://a.test:{}/a", port.await));
    request.settings.redirects = Some(1);

    Bench::new().send(&request).await.unwrap();

    assert_eq!(next(&mut ends).await, Ok(0), "redirection");
    assert_eq!(next(&mut ends).await, Ok(0), "réponse finale");
}
