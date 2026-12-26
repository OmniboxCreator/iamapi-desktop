//! Proxys HTTP, HTTPS, SOCKS4 et SOCKS5 : ce que chacun reçoit, et ses refus.

use super::*;
use crate::request::{ManualProxy, ProxyKind, ProxyMethod};
use crate::vault::Secret;
use servers::{Asked, OK, acceptor, closed_port, http_proxy, negotiating, next, replying};
use servers::{read_head, secure, serve, socks_proxy};
use tokio::io::AsyncWriteExt;

/// `moi:s3cr3t-Sentinelle` en base64.
const ACCOUNT: &str = "Basic bW9pOnMzY3IzdC1TZW50aW5lbGxl";

pub fn proxy(kind: ProxyKind, port: u16, password: Option<&str>) -> Proxy {
    let account = password.map(|word| ("moi".to_owned(), Secret::new(word.to_owned())));
    Proxy::Manual(ManualProxy {
        kind,
        host: "proxy.test".to_owned(),
        port,
        credentials: account,
        method: ProxyMethod::Basic,
        is_host_secret: false,
        bypass: Vec::new(),
    })
}

/// Le même, seul et sans compte.
pub fn manual(kind: ProxyKind, port: u16) -> ManualProxy {
    match proxy(kind, port, None) {
        Proxy::Manual(manual) => manual,
        _ => unreachable!(),
    }
}

fn through(proxy: Proxy, url: impl Into<String>) -> Resolved {
    Resolved {
        proxy,
        headers: vec![sensitive("Authorization", SENTINEL)],
        ..get(url)
    }
}

#[tokio::test]
async fn plain_request_goes_through_an_http_proxy_in_absolute_form() {
    let bench = Bench::new();
    for kind in [ProxyKind::Http, ProxyKind::Https] {
        let (server, _received) = replying(OK).await;
        let identity = bench.authority.identity(&["proxy.test"]);
        let tls = (kind == ProxyKind::Https).then(|| acceptor(identity, &["http/1.1"], None));
        let (port, mut asked) = http_proxy(server, tls).await;
        let request = through(
            proxy(kind, port, Some(SENTINEL)),
            "http://interne.test:81/a/../b?",
        );

        let (result, events) = bench.observe(&request).await;

        let hop = &result.unwrap().hops[0];
        assert_eq!(
            next(&mut asked).await,
            format!(
                "GET http://interne.test:81/a/../b? HTTP/1.1\r\nAuthorization: {SENTINEL}\r\n\
                 Proxy-Authorization: {ACCOUNT}\r\n\r\n"
            )
        );
        assert_eq!(hop.proxy, Some(format!("proxy.test:{port}")));
        assert_eq!(hop.request.headers.len(), 1);
        assert!(!format!("{events:?}").contains(ACCOUNT));
    }
}

/// Le proxy ne voit que CONNECT et son compte ; le serveur ne voit jamais ce compte.
#[tokio::test]
async fn secure_request_goes_through_a_tunnel_that_hides_it() {
    let bench = Bench::new();
    for kind in [ProxyKind::Http, ProxyKind::Https] {
        let (server, mut received) = secure(bench.authority.identity(&["interne.test"])).await;
        let identity = bench.authority.identity(&["proxy.test"]);
        let tls = (kind == ProxyKind::Https).then(|| acceptor(identity, &["http/1.1"], None));
        let (port, mut asked) = http_proxy(server, tls).await;
        let request = through(proxy(kind, port, Some(SENTINEL)), "https://interne.test/x");

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        assert_eq!(
            next(&mut asked).await,
            format!(
                "CONNECT interne.test:443 HTTP/1.1\r\nHost: interne.test:443\r\n\
                 Proxy-Authorization: {ACCOUNT}\r\n\r\n"
            )
        );
        let seen = String::from_utf8(next(&mut received).await).unwrap();
        let expected = format!("GET /x HTTP/1.1\r\nAuthorization: {SENTINEL}\r\n\r\n");
        assert_eq!(seen, expected);
        assert_eq!(content(&exchange), b"ok");
        let timings = exchange.hops[0].timings;
        assert!(timings.proxy.is_some() && timings.tls.is_some());
        assert!(!format!("{events:?}").contains(ACCOUNT));
    }
}

/// Le nom est résolu par le proxy : `absent.test` n'existe pas ici.
#[tokio::test]
async fn socks_proxies_receive_the_name_and_the_account() {
    let bench = Bench::new();
    let asked = |version, account: &str, destination: &str| Asked {
        version,
        account: account.to_owned(),
        destination: destination.to_owned(),
    };
    let both = format!("moi:{SENTINEL}");
    let name = "nom absent.test:81";
    let (v4, v5) = (ProxyKind::Socks4, ProxyKind::Socks5);
    for (kind, password, host, expected) in [
        (v4, None, "absent.test", asked(4, "", name)),
        (v4, Some(SENTINEL), "absent.test", asked(4, "moi", name)),
        (v4, None, "10.0.0.7", asked(4, "", "10.0.0.7:81")),
        (v5, None, "absent.test", asked(5, "", name)),
        (v5, Some(SENTINEL), "absent.test", asked(5, &both, name)),
        // Compte sans mot de passe : c'est au proxy d'en juger.
        (v5, Some(""), "absent.test", asked(5, "moi:", name)),
        (v5, None, "10.0.0.7", asked(5, "", "10.0.0.7:81")),
        (v5, None, "[2001:db8::7]", asked(5, "", "2001:db8::7:81")),
    ] {
        let (server, mut received) = replying(OK).await;
        let account = match password {
            Some("") => Some("moi:"),
            Some(_) if kind == v5 => Some("moi:s3cr3t-Sentinelle"),
            _ => None,
        };
        let accepted = if kind == v4 { 90 } else { 0 };
        let (port, mut seen) = socks_proxy(server, account, accepted).await;
        let request = through(proxy(kind, port, password), format!("http://{host}:81/x"));

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(next(&mut seen).await, expected);
        assert!(
            next(&mut received)
                .await
                .starts_with(b"GET /x HTTP/1.1\r\n")
        );
        assert!(exchange.hops[0].timings.proxy.is_some());
        assert_eq!(exchange.hops[0].timings.tls, None);
    }
}

#[tokio::test]
async fn secure_request_goes_through_a_socks_proxy() {
    let bench = Bench::new();
    let (server, mut received) = secure(bench.authority.identity(&["interne.test"])).await;
    let (port, _seen) = socks_proxy(server, None, 0).await;
    let request = through(
        proxy(ProxyKind::Socks5, port, None),
        "https://interne.test/",
    );

    bench.send(&request).await.unwrap();

    assert!(next(&mut received).await.starts_with(b"GET / HTTP/1.1\r\n"));
}

#[tokio::test]
async fn http_proxy_refusals_are_named() {
    let bench = Bench::new();
    for (answer, url, expected) in [
        (
            "HTTP/1.1 407 X\r\n\r\n",
            "https://a.test/",
            "net.proxy_auth",
        ),
        ("HTTP/1.1 407 X\r\n\r\n", "http://a.test/", "net.proxy_auth"),
        (
            "HTTP/1.1 403 X\r\n\r\n",
            "https://a.test/",
            "net.proxy_status status=403",
        ),
        ("SSH-2.0-X\r\n\r\n", "https://a.test/", "net.proxy_protocol"),
        ("", "https://a.test/", "net.proxy_protocol"),
        // Alerte TLS : ce proxy se joint en HTTPS. L'URL n'y est pour rien.
        (
            "\x15\x03\x01\x00\x02\x02\x46",
            "http://a.test/",
            "net.proxy_protocol",
        ),
    ] {
        let port = serve(move |mut stream| async move {
            read_head(&mut stream).await;
            let _ = stream.write_all(answer.as_bytes()).await;
        });
        let request = through(proxy(ProxyKind::Http, port.await, Some(SENTINEL)), url);

        assert_eq!(bench.failure(&request).await.to_string(), expected, "{url}");
    }
}

#[tokio::test]
async fn socks_proxy_refusals_are_named() {
    let bench = Bench::new();
    let target = "host=a.test port=81";
    let (v4, v5) = (ProxyKind::Socks4, ProxyKind::Socks5);
    let locked = Some("moi:autre");
    for (kind, account, password, reply, expected) in [
        (v5, None, None, 5, format!("net.proxy_target {target}")),
        (v5, None, None, 4, format!("net.proxy_target {target}")),
        (v5, None, None, 2, format!("net.proxy_denied {target}")),
        (v4, None, None, 91, format!("net.proxy_target {target}")),
        (v4, None, None, 93, "net.proxy_auth".to_owned()),
        (v5, locked, Some(SENTINEL), 0, "net.proxy_auth".to_owned()),
        (v5, locked, None, 0, "net.proxy_auth".to_owned()),
    ] {
        let (port, _seen) = socks_proxy(1, account, reply).await;
        let request = through(proxy(kind, port, password), "http://a.test:81/");

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), expected, "{kind:?} {reply}");
    }
    // Un serveur HTTP pris pour un proxy SOCKS.
    let port = serve(|mut stream| async move {
        let _ = stream.write_all(b"HTTP/1.1 400 X\r\n\r\n").await;
        let _ = read_head(&mut stream).await;
    });
    let request = through(proxy(v5, port.await, None), "http://a.test/");
    assert_eq!(
        bench.failure(&request).await.to_string(),
        "net.proxy_protocol"
    );
}

#[tokio::test]
async fn unreachable_proxy_is_not_confused_with_the_server() {
    let bench = Bench::new();
    let port = closed_port();
    let request = through(proxy(ProxyKind::Http, port, None), "https://a.test/");

    let error = bench.failure(&request).await;

    let expected = format!("net.proxy_unreachable host=proxy.test port={port}");
    assert_eq!(error.to_string(), expected);
    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(cause.starts_with("net.refused"), "{cause}");
}

/// Une URL entière collée dans le champ de l'hôte peut contenir un mot de passe.
#[tokio::test]
async fn unreadable_proxy_host_is_not_cited() {
    let mut manual = manual(ProxyKind::Http, 8080);
    manual.host = format!("http://moi:{SENTINEL}@proxy.test");
    let request = through(Proxy::Manual(manual), "https://a.test/");

    let error = Bench::new().failure(&request).await;

    assert_eq!(error.to_string(), "net.proxy_host");
}

/// `verify_tls` ne vise que le serveur : le compte du proxy ne part pas vers un inconnu.
#[tokio::test]
async fn certificate_of_an_https_proxy_is_always_verified() {
    let bench = Bench::new();
    let tls = acceptor(pki::self_signed("proxy.test"), &["http/1.1"], None);
    let (port, mut asked) = http_proxy(1, Some(tls)).await;
    let mut request = through(
        proxy(ProxyKind::Https, port, Some(SENTINEL)),
        "https://a.test/",
    );
    request.settings.verify_tls = false;
    request.settings.insecure = Some(("proxy.test".to_owned(), port));

    let error = bench.failure(&request).await;

    assert_eq!(error.code, Code::NetTlsSelfSigned);
    assert_eq!(error.params["host"], "proxy.test");
    assert_eq!(error.params["port"], port.to_string());
    assert!(asked.try_recv().is_err());
}

/// Le proxy est choisi à chaque étape : la redirection sort du proxy si son hôte est exclu.
/// `http://` par un proxy HTTPS : TLS s'arrête au proxy, qui est donc nommé, pas le serveur.
#[tokio::test]
async fn tls_refusal_of_an_https_proxy_names_the_proxy() {
    let bench = Bench::new();
    let root = bench.authority.certificate();
    let identity = bench.authority.identity(&["proxy.test"]);
    let tls = acceptor(identity, &["http/1.1"], Some(root));
    let (port, _received) = negotiating(tls, http::Response::new(Vec::new())).await;
    let request = through(proxy(ProxyKind::Https, port, None), "http://a.test/");

    let error = bench.failure(&request).await;

    assert_eq!(
        error.to_string(),
        "net.tls_client_certificate host=proxy.test"
    );
}

#[tokio::test]
async fn proxy_is_chosen_again_after_a_redirect() {
    let bench = Bench::new();
    let (direct, mut at_direct) = replying(OK).await;
    let location = format!("HTTP/1.1 302 X\r\nLocation: http://exclu.test:{direct}/\r\n\r\n");
    let (behind, _received) = replying(location).await;
    let (port, _asked) = http_proxy(behind, None).await;
    let Proxy::Manual(mut manual) = proxy(ProxyKind::Http, port, Some(SENTINEL)) else {
        unreachable!();
    };
    manual.bypass = vec!["exclu.test".to_owned()];
    let mut request = through(Proxy::Manual(manual), "http://interne.test/");
    request.settings.redirects = Some(1);

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(next(&mut at_direct).await, b"GET / HTTP/1.1\r\n\r\n");
    let proxies: Vec<_> = exchange.hops.iter().map(|h| h.proxy.is_some()).collect();
    assert_eq!(proxies, [true, false]);
}

/// Un compte que le protocole ne peut pas porter sans changer le sens de la demande.
#[tokio::test]
async fn account_that_socks_cannot_carry_is_refused() {
    let bench = Bench::new();
    for (kind, user, password) in [
        // SOCKS4 finit le compte par un octet nul.
        (ProxyKind::Socks4, "u\0x".to_owned(), "x".to_owned()),
        // SOCKS5 range chaque longueur dans un octet.
        (ProxyKind::Socks5, "u".repeat(256), "x".to_owned()),
        (ProxyKind::Socks5, "u".to_owned(), "x".repeat(256)),
    ] {
        let (port, mut seen) = socks_proxy(1, Some("jamais"), 90).await;
        let mut manual = manual(kind, port);
        manual.credentials = Some((user, Secret::new(password)));
        let request = through(Proxy::Manual(manual), "http://a.test/");

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), "net.proxy_auth");
        assert!(seen.try_recv().is_err());
    }
}

/// SOCKS4 ne sait pas désigner une adresse IPv6.
#[tokio::test]
async fn ipv6_target_through_socks4_is_refused() {
    let (port, _seen) = socks_proxy(1, None, 90).await;
    let request = through(
        proxy(ProxyKind::Socks4, port, None),
        "http://[2001:db8::7]/",
    );

    let error = Bench::new().failure(&request).await;

    assert_eq!(
        error.to_string(),
        "net.proxy_target host=[2001:db8::7] port=80"
    );
}

/// Un 407 du serveur lui-même, en direct ou au bout d'un tunnel, est une réponse comme une autre.
#[tokio::test]
async fn status_407_from_the_server_is_an_ordinary_answer() {
    let bench = Bench::new();
    let (direct, _received) = replying("HTTP/1.1 407 X\r\nContent-Length: 4\r\n\r\nnon!").await;
    let tls = acceptor(bench.authority.identity(&["a.test"]), &["http/1.1"], None);
    let mut refusal = http::Response::new(b"non!".to_vec());
    *refusal.status_mut() = http::StatusCode::PROXY_AUTHENTICATION_REQUIRED;
    let (server, _received) = negotiating(tls, refusal).await;
    let (tunnel, _asked) = http_proxy(server, None).await;
    for (route, url) in [
        (Proxy::Off, format!("http://a.test:{direct}/")),
        (
            proxy(ProxyKind::Http, tunnel, Some(SENTINEL)),
            "https://a.test/".to_owned(),
        ),
    ] {
        let exchange = bench.send(&through(route, url)).await.unwrap();

        assert_eq!(exchange.response.head.status, 407);
        assert_eq!(content(&exchange), b"non!");
    }
}

/// Un proxy d'analyse ou un tunnel SSH écoute sur ce poste : il doit voir les envois au serveur local.
#[tokio::test]
async fn a_chosen_proxy_on_this_computer_also_serves_this_computer() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let (port, mut asked) = http_proxy(server, None).await;
    for host in ["127.0.0.1", "localhost"] {
        let manual = manual(ProxyKind::Http, port);
        let host = host.to_owned();
        let url = format!("http://localhost:{server}/");
        let request = through(Proxy::Manual(ManualProxy { host, ..manual }), &*url);

        assert!(matches!(proxy_for(&request).unwrap(), Planned::Through(_)));
        let hop = bench.send(&request).await.unwrap().hops.remove(0);

        assert!(next(&mut asked).await.starts_with(&format!("GET {url} ")));
        assert!(hop.proxy.is_some() && !hop.proxy_set_aside);
    }
}

/// Le proxy choisi par l'utilisateur, sur un autre poste, ne sert pas pour celui-ci : l'aperçu peut le dire avant l'envoi, chaque étape
/// le dit après. Une exclusion écrite par l'utilisateur n'est pas une surprise.
#[tokio::test]
async fn a_chosen_proxy_that_is_set_aside_is_told() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let to_this_computer = format!("http://localhost:{server}/");
    let moved = format!("HTTP/1.1 302 X\r\nLocation: {to_this_computer}\r\n\r\n");
    let (behind, _received) = replying(moved).await;
    let (port, _asked) = http_proxy(behind, None).await;
    let chosen = |bypass: &[&str]| {
        let manual = manual(ProxyKind::Http, port);
        let bypass = bypass.iter().map(|&host| host.to_owned()).collect();
        Proxy::Manual(ManualProxy { bypass, ..manual })
    };
    let here = &*to_this_computer;
    for (proxy, url, is_used, expected) in [
        (chosen(&[]), here, false, vec![true]),
        (chosen(&["localhost"]), here, false, vec![false]),
        (Proxy::Off, here, false, vec![false]),
        (Proxy::System, here, false, vec![false]),
        // La première étape passe par le proxy, la seconde mène à ce poste.
        (chosen(&[]), "http://a.test/", true, vec![false, true]),
    ] {
        let mut request = through(proxy, url);
        request.settings.redirects = Some(1);

        let announced = proxy_for(&request).unwrap();
        let hops = bench.send(&request).await.unwrap().hops;

        let announced = match announced {
            Planned::Through(proxy) => Some(format!("{}:{}", proxy.host, proxy.port)),
            Planned::Direct | Planned::ByScript => None,
        };
        assert_eq!(announced.is_some(), is_used);
        assert_eq!(hops[0].proxy, announced);
        let told: Vec<_> = hops.iter().map(|hop| hop.proxy_set_aside).collect();
        assert_eq!(told, expected, "{url}");
    }
}
