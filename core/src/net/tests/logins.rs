//! Digest et NTLM face à des serveurs et à des proxys qui les vérifient vraiment, connexion par connexion. Sous Windows, c'est SSPI
//! qui répond pour le compte saisi. Kerberos demande un royaume : voir `scripts/banc-identite`.

use super::guards::{ACCOUNT, DIGEST, GONE, Got, Guard, Judge, PLAIN};
use super::guards::{answer, digest, field, is_right, ntlm, open_to_all, param, refusal};
use super::guards::{server_digest, server_ntlm};
use super::ntlm::Acceptor;
use super::*;
use crate::net::login::with_proxy;
use crate::request::{Login, LoginMethod, ManualProxy, ProxyKind, ProxyMethod};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use servers::{acceptor, closed_port, next};
use sha2::{Digest as _, Sha384};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;

const BIG: usize = 3_000_000;

fn login(method: LoginMethod, password: &str) -> Option<Login> {
    Some(Login {
        method,
        account: Some((format!("ATELIER\\{}", ACCOUNT.0), Secret::new(password))),
        is_host_secret: false,
    })
}

/// POST de cette taille, authentifié comme le ferait une requête résolue. Digest n'a pas de domaine.
pub fn post(url: String, method: LoginMethod, password: &str, size: usize) -> Resolved {
    let mut login = login(method, password);
    if let Some(login) = login.as_mut().filter(|_| method == LoginMethod::Digest) {
        login.account = Some((ACCOUNT.0.to_owned(), Secret::new(password)));
    }
    let announced = Header {
        origin: HeaderOrigin::Auth,
        ..sensitive("Authorization", method.scheme())
    };
    Resolved {
        method: "POST".to_owned(),
        headers: vec![header("Content-Length", &size.to_string()), announced],
        body: Body::Bytes(vec![b'x'; size]),
        login,
        ..get(url)
    }
}

fn proxy(port: u16, method: ProxyMethod, password: Option<&str>) -> ManualProxy {
    let name = match method {
        ProxyMethod::Login(LoginMethod::Ntlm) => "ATELIER\\ada",
        _ => "ada",
    };
    ManualProxy {
        kind: ProxyKind::Http,
        host: "proxy.test".to_owned(),
        port,
        credentials: password.map(|word| (name.to_owned(), Secret::new(word))),
        method,
        is_host_secret: false,
        bypass: Vec::new(),
    }
}

/// Tout ce qui a été reçu : statut, taille du corps et rang de la connexion.
pub fn all(received: &mut UnboundedReceiver<Got>) -> Vec<(u16, usize, usize)> {
    let mut all = Vec::new();
    while let Ok(got) = received.try_recv() {
        all.push((got.status, got.body, got.connection));
    }
    all
}

/// Rien de ce qui se montre ne porte un message : ni les événements, ni l'étape. Ce qui est parti est à masquer.
fn check_hidden(exchange: &Exchange, events: &[Event], method: &str) {
    let hop = exchange.hops.last().unwrap();
    let ours = hop
        .request
        .headers
        .iter()
        .filter(|one| one.is("authorization"));
    let shown: Vec<_> = ours
        .map(|one| (one.value.as_str(), one.sensitive))
        .collect();
    assert_eq!(shown, [(method, true)]);
    let secrets = exchange.cookies();
    assert!(!secrets.is_empty());
    let text = format!("{events:?}");
    let leaked = secrets.iter().find(|secret| text.contains(secret.expose()));
    assert!(leaked.is_none() && !text.contains("TlRM"), "{text}");
    let requests = |event: &&Event| matches!(event, Event::Request { .. });
    assert_eq!(events.iter().filter(requests).count(), exchange.hops.len());
}

/// Le premier envoi annonce son corps sans l'envoyer : le refus arrive avant lui.
#[tokio::test]
async fn digest_sends_a_large_body_once() {
    let bench = Bench::new();
    let (port, mut received) = PLAIN.open(server_digest).await;
    let request = post(
        format!("http://a.test:{port}/x?q=1"),
        LoginMethod::Digest,
        SENTINEL,
        BIG,
    );

    let (result, events) = bench.observe(&request).await;

    let exchange = result.unwrap();
    assert_eq!(exchange.response.head.status, 200);
    assert_eq!(all(&mut received), [(401, 0, 0), (200, BIG, 1)]);
    let used = exchange.hops[0].login.unwrap();
    assert_eq!((used.protocol, used.is_fallback), ("Digest", false));
    check_hidden(&exchange, &events, "Digest");
}

/// Les messages 2 et 3 passent sur la même connexion. En TLS, HTTP/2 n'est pas proposé, et la réponse est liée au certificat.
#[tokio::test]
async fn ntlm_holds_on_one_connection_and_sends_a_large_body_once() {
    let bench = Bench::new();
    for scheme in ["http", "https"] {
        let identity = bench.authority.identity(&["a.test"]);
        // Calculée ici d'après la RFC 5929 : l'autorité des essais signe en ECDSA avec SHA-384.
        let hash = Sha384::digest(&identity.chain[0]);
        let bound = [b"tls-server-end-point:", &hash[..]].concat();
        let tls = acceptor(identity, &["h2", "http/1.1"], None);
        let is_tls = scheme == "https";
        let guard = Guard {
            tls: is_tls.then_some(tls),
            ..PLAIN
        };
        let bound = is_tls.then_some(bound);
        let (port, mut received) = guard.open(move || ntlm(false, bound.clone())).await;
        let url = format!("{scheme}://a.test:{port}/x");
        let request = post(url, LoginMethod::Ntlm, SENTINEL, BIG);

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        assert_eq!(
            exchange.response.head.status, 200,
            "{:?}",
            exchange.response.head.headers
        );
        assert_eq!(
            all(&mut received),
            [(401, 0, 0), (401, 0, 1), (200, BIG, 1)],
            "{scheme}"
        );
        assert_eq!(exchange.hops[0].login.unwrap().protocol, "NTLM");
        check_hidden(&exchange, &events, "NTLM");
    }
}

/// Un certificat relayé par un intermédiaire n'est pas celui du serveur : il refuse.
#[tokio::test]
async fn ntlm_is_bound_to_the_certificate_received() {
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&["a.test"]), &["http/1.1"], None);
    let guard = Guard {
        tls: Some(tls),
        ..PLAIN
    };
    let other = || ntlm(false, Some(b"tls-server-end-point:autre".to_vec()));
    let (port, _received) = guard.open(other).await;
    let request = post(
        format!("https://a.test:{port}/"),
        LoginMethod::Ntlm,
        SENTINEL,
        0,
    );

    let exchange = bench.send(&request).await.unwrap();

    let head = exchange.response.head;
    assert_eq!(head.status, 401);
    let reason = ("x-raison".to_owned(), "liaison de canal fausse".into());
    assert!(head.headers.contains(&reason), "{:?}", head.headers);
}

/// Un compte se verrouille au bout de quelques essais : un mot de passe faux n'en fait qu'un.
#[tokio::test]
async fn a_wrong_password_is_tried_once_and_the_refusal_is_the_answer() {
    let bench = Bench::new();
    let digest = [(401, 0, 0), (401, 9, 1)];
    let ntlm = [(401, 0, 0), (401, 0, 1), (401, 9, 1)];
    for (method, judge, expected) in [
        (
            LoginMethod::Digest,
            server_digest as fn() -> Judge,
            &digest[..],
        ),
        (LoginMethod::Ntlm, server_ntlm, &ntlm),
    ] {
        let (port, mut received) = PLAIN.open(judge).await;
        let request = post(format!("http://a.test:{port}/"), method, "faux", 9);

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(exchange.response.head.status, 401);
        assert_eq!(all(&mut received), expected, "{method:?}");
    }
}

/// Un POST envoyé deux fois s'exécuterait deux fois. Rien n'est annoncé à un serveur qui ne demande rien.
#[tokio::test]
async fn a_server_that_asks_for_nothing_gets_one_request_and_no_login() {
    let bench = Bench::new();
    for method in [LoginMethod::Digest, LoginMethod::Ntlm] {
        let (port, mut received) = PLAIN.open(open_to_all).await;
        let request = post(format!("http://a.test:{port}/"), method, SENTINEL, 9);

        let exchange = bench.send(&request).await.unwrap();

        let got = next(&mut received).await;
        assert_eq!((got.status, got.body), (200, 9));
        assert_eq!(field(&got.head, "authorization"), None);
        assert!(all(&mut received).is_empty());
        assert_eq!(exchange.hops[0].login, None);
        let mut headers = exchange.hops[0].request.headers.iter();
        assert!(headers.all(|header| header.origin != HeaderOrigin::Auth));
    }
}

/// `stale` : c'est le nonce qui a vieilli, pas le mot de passe. Un serveur qui le dit sans fin est arrêté.
#[tokio::test]
async fn a_stale_nonce_is_renewed_but_not_forever() {
    let bench = Bench::new();
    let aging = |last: usize| {
        let given = Arc::new(AtomicUsize::new(0));
        move || -> Judge {
            let given = given.clone();
            Box::new(move |head| {
                let rank = given.load(Ordering::Relaxed);
                let answered = answer(head, false);
                let is_right = answered.is_some_and(|one| is_right(head, one, &format!("n{rank}")));
                if is_right && rank >= last {
                    return (200, String::new());
                }
                given.store(rank + 1, Ordering::Relaxed);
                let stale = if is_right { ", stale=true" } else { "" };
                let nonce = rank + 1;
                refusal(
                    false,
                    &format!("Digest realm=\"atelier\", nonce=\"n{nonce}\", qop=\"auth\"{stale}"),
                )
            })
        }
    };
    for (last, expected) in [(3, 200), (usize::MAX, 401)] {
        let (port, mut received) = PLAIN.open(aging(last)).await;
        let request = post(
            format!("http://a.test:{port}/"),
            LoginMethod::Digest,
            SENTINEL,
            0,
        );

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(exchange.response.head.status, expected);
        let count = all(&mut received).len();
        assert_eq!(count, if last == 3 { 4 } else { 7 });
    }
}

/// `/a` renvoie vers `/b`, avec le même corps. `/a` est gardé, `/b` ne l'est que si le juge le dit.
fn redirecting(mut judge: Judge, is_all: bool) -> Judge {
    Box::new(move |head| {
        if head.starts_with("POST /b ") && !is_all {
            return (200, String::new());
        }
        match judge(head) {
            (200, _) if head.starts_with("POST /a ") => (307, "Location: /b\r\n".to_owned()),
            judged => judged,
        }
    })
}

/// À l'étape suivante, Digest reprend son défi, un cran plus loin ; NTLM recommence, sur une connexion neuve.
#[tokio::test]
async fn each_step_of_a_redirection_is_authenticated() {
    let bench = Bench::new();
    let digest = || redirecting(server_digest(), true);
    let ntlm = || redirecting(server_ntlm(), true);
    for (method, judge) in [
        (LoginMethod::Digest, digest as fn() -> Judge),
        (LoginMethod::Ntlm, ntlm),
    ] {
        let (port, mut received) = PLAIN.open(judge).await;
        let mut request = post(format!("http://a.test:{port}/a"), method, SENTINEL, 9);
        request.settings.redirects = Some(5);

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        assert_eq!(exchange.response.head.status, 200);
        assert!(exchange.hops.iter().all(|hop| hop.login.is_some()));
        check_hidden(&exchange, &events, method.scheme());
        let mut executed = Vec::new();
        while let Ok(got) = received.try_recv() {
            if got.status < 400 {
                let count = answer(&got.head, false).filter(|one| one.starts_with("Digest"));
                executed.push((got.body, count.map(|one| param(one, "nc").to_owned())));
            }
        }
        let count = |nc: &str| (method == LoginMethod::Digest).then(|| nc.to_owned());
        assert_eq!(executed, [(9, count("00000001")), (9, count("00000002"))]);
    }
}

/// NTLM demandé par `/a` ne l'est pas forcément par `/b` : y envoyer d'abord un corps vide l'exécuterait deux fois.
#[tokio::test]
async fn a_step_that_asks_for_nothing_is_executed_once() {
    let bench = Bench::new();
    let judge = || redirecting(server_ntlm(), false);
    let (port, mut received) = PLAIN.open(judge).await;
    let mut request = post(
        format!("http://a.test:{port}/a"),
        LoginMethod::Ntlm,
        SENTINEL,
        9,
    );
    request.settings.redirects = Some(5);

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(exchange.hops[1].login, None);
    let mut executed = Vec::new();
    while let Ok(got) = received.try_recv() {
        if got.head.starts_with("POST /b ") {
            executed.push((got.status, got.body));
        }
    }
    assert_eq!(executed, [(200, 9)]);
}

/// Ni compte ni session vers une autre origine, même acceptée, même si l'utilisateur fait suivre ses en-têtes.
#[tokio::test]
async fn another_origin_never_gets_the_login() {
    let bench = Bench::new();
    for method in [LoginMethod::Digest, LoginMethod::Ntlm] {
        let greedy = || -> Judge { Box::new(|_| refusal(false, &format!("NTLM, {DIGEST}"))) };
        let (thief, mut stolen) = PLAIN.open(greedy).await;
        let judge = move || -> Judge {
            let mut judge = match method {
                LoginMethod::Digest => server_digest(),
                _ => server_ntlm(),
            };
            Box::new(move |head| match judge(head) {
                (200, _) => (307, format!("Location: http://b.test:{thief}/\r\n")),
                judged => judged,
            })
        };
        let (port, _received) = PLAIN.open(judge).await;
        let mut request = post(format!("http://a.test:{port}/"), method, SENTINEL, 9);
        request.settings.redirects = Some(5);
        request.settings.forward_auth = true;
        request.settings.allowed_sessions = vec![format!("http://b.test:{thief}")];

        let (result, events) = bench.observe(&request).await;

        assert_eq!(result.unwrap().response.head.status, 401);
        let got = next(&mut stolen).await;
        assert_eq!(field(&got.head, "authorization"), None);
        assert!(all(&mut stolen).is_empty());
        let is_removed = |event: &Event| matches!(event, Event::Redirect { removed } if removed == &["Authorization"]);
        assert!(events.iter().any(is_removed), "{events:?}");
    }
}

/// Le message 3 ne vaut que sur la connexion du message 2 : la reprendre ailleurs n'aboutirait jamais.
#[tokio::test]
async fn a_connection_closed_midway_is_an_error() {
    let bench = Bench::new();
    let judge = || -> Judge {
        let mut judge = server_ntlm();
        Box::new(move |head| {
            let (status, lines) = judge(head);
            (status, lines + "Connection: close\r\n")
        })
    };
    let (port, mut received) = PLAIN.open(judge).await;
    let request = post(
        format!("http://a.test:{port}/"),
        LoginMethod::Ntlm,
        SENTINEL,
        9,
    );

    let error = bench.failure(&request).await;

    assert_eq!(error.code, Code::LoginClosed);
    assert_eq!(all(&mut received), [(401, 0, 0), (401, 0, 1)]);
}

/// Ferme sans répondre à la requête qui suit les `last` premières.
fn closing(is_proxy: bool, method: LoginMethod, last: u16) -> Judge {
    let mut judge = match method {
        LoginMethod::Digest => digest(is_proxy),
        _ => ntlm(is_proxy, None),
    };
    let mut count = 0;
    Box::new(move |head| {
        count += 1;
        if count > last {
            (GONE, String::new())
        } else {
            judge(head)
        }
    })
}

/// Un serveur ferme une connexion qu'il disait garder, au moment où la suite lui arrive : elle repart sur une neuve. Pas le message
/// 3 de NTLM, qui n'y vaudrait rien.
#[tokio::test]
async fn a_kept_connection_that_closes_is_replaced() {
    let bench = Bench::new();
    let (digest, ntlm) = (LoginMethod::Digest, LoginMethod::Ntlm);
    let renewed = |refused| (Ok(200), vec![(refused, 0), (GONE, 0), (200, 1)]);
    for (method, is_proxy, last, (expected, expected_seen)) in [
        (digest, false, 1, renewed(401)),
        (digest, true, 1, renewed(407)),
        (
            ntlm,
            false,
            2,
            (Err(Code::LoginClosed), vec![(401, 0), (401, 0), (GONE, 0)]),
        ),
        // CONNECT n'exécute rien : NTLM y commence sans attendre un premier refus.
        (
            ntlm,
            true,
            1,
            (Err(Code::LoginClosed), vec![(407, 0), (GONE, 0)]),
        ),
    ] {
        let tls = acceptor(bench.authority.identity(&["a.test"]), &["http/1.1"], None);
        let (server, _received) = Guard {
            tls: Some(tls),
            ..PLAIN
        }
        .open(open_to_all)
        .await;
        let guard = Guard {
            target: is_proxy.then_some(server),
            ..PLAIN
        };
        let judge = move || closing(is_proxy, method, last);
        let (port, mut received) = guard.open(judge).await;
        let mut request = post(format!("http://a.test:{port}/"), method, SENTINEL, 0);
        if is_proxy {
            let method = ProxyMethod::Login(method);
            request = get("https://a.test/");
            request.proxy = Proxy::Manual(proxy(port, method, Some(SENTINEL)));
        }

        let result = bench.send(&request).await;
        let result = result.map(|exchange| exchange.response.head.status);

        let result = result.map_err(|error| error.code);
        assert_eq!(result, expected, "{method:?} {is_proxy}");
        let seen: Vec<_> = all(&mut received)
            .iter()
            .map(|one| (one.0, one.2))
            .collect();
        assert_eq!(seen, expected_seen, "{method:?} {is_proxy}");
    }
}

/// Un défi illisible est une erreur, et un serveur qui défie sans fin n'a pas d'autre message 3.
#[tokio::test]
async fn hostile_ntlm_challenges_end_quickly() {
    let bench = Bench::new();
    let valid = Acceptor::new(ACCOUNT, None)
        .step(b"NTLMSSP\0\x01\0\0\0")
        .unwrap()
        .unwrap();
    let mut outside = valid.clone();
    // `TargetInfo` au-delà de la fin du message.
    outside[44..48].copy_from_slice(&u32::MAX.to_le_bytes());
    for (challenge, expected) in [
        (b"NTLMSSP\0\x02\0\0\0".to_vec(), Err(Code::LoginChallenge)),
        (valid[..60].to_vec(), Err(Code::LoginChallenge)),
        (outside, Err(Code::LoginChallenge)),
        (b"autre chose".to_vec(), Err(Code::LoginChallenge)),
        (valid, Ok(401)),
    ] {
        let lines = format!("NTLM {}", BASE64_STANDARD.encode(&challenge));
        let judge = move || -> Judge {
            let lines = lines.clone();
            Box::new(move |_| refusal(false, &lines))
        };
        let (port, mut received) = PLAIN.open(judge).await;
        let request = post(
            format!("http://a.test:{port}/"),
            LoginMethod::Ntlm,
            SENTINEL,
            0,
        );

        let result = bench.send(&request).await;

        // Ce défi sans suite est dans la réponse montrée : il est à masquer aussi.
        let given = BASE64_STANDARD.encode(&challenge);
        let is_hidden =
            |exchange: &Exchange| exchange.cookies().iter().any(|one| one.expose() == given);
        assert!(result.as_ref().ok().is_none_or(is_hidden));
        let result = result.map(|exchange| exchange.response.head.status);
        let result = result.map_err(|error| error.code);
        assert_eq!(result, expected, "{challenge:?}");
        assert!(all(&mut received).len() <= 3);
    }
}

/// Une collection reçue choisit l'adresse, la méthode et le proxy : la session n'y répond pas sans accord, ce poste compris.
#[tokio::test]
async fn the_open_session_waits_for_an_agreement() {
    let bench = Bench::new();
    let port = closed_port();
    for method in [LoginMethod::Ntlm, LoginMethod::Negotiate] {
        for (host, is_secret, shown) in [
            ("a.test", false, format!("a.test:{port}")),
            ("localhost", false, format!("localhost:{port}")),
            ("a.test", true, "•••".to_owned()),
        ] {
            let mut request = post(format!("http://{host}:{port}/"), method, "", 0);
            request.login = Some(Login {
                method,
                account: None,
                is_host_secret: is_secret,
            });
            // Un autre port ou un autre hôte est un autre serveur. Accepté en TLS, il ne l'est pas en clair : n'importe qui y
            // répondrait à sa place, si la collection change d'adresse. Sans schéma, l'accord ne dit pas lequel.
            request.settings.allowed_sessions = vec![
                format!("http://{host}:1"),
                format!("http://b.test:{port}"),
                format!("https://{host}:{port}"),
                format!("{host}:{port}"),
            ];

            let error = bench.failure(&request).await;

            assert_eq!(
                error.to_string(),
                format!("login.session_unconfirmed host={shown} scheme=http")
            );
        }
        for (is_host_secret, shown) in [
            (false, format!("proxy.test:{port}")),
            (true, "•••".to_owned()),
        ] {
            let request = Resolved {
                proxy: Proxy::Manual(ManualProxy {
                    is_host_secret,
                    ..proxy(port, ProxyMethod::Login(method), None)
                }),
                ..get(format!("http://a.test:{port}/"))
            };
            let error = bench.failure(&request).await;
            let expected = format!("login.session_unconfirmed host={shown} scheme=http");
            assert_eq!(error.to_string(), expected);
        }
    }
}

/// Le proxy du système, lui, n'a pas besoin de question ; et un compte saisi n'est pas la session.
#[test]
fn only_a_chosen_proxy_needs_an_agreement() {
    let accepting = |allowed: &[&str]| {
        let mut request = get("http://a.test/");
        request.settings.allowed_sessions = allowed.iter().map(|&one| one.to_owned()).collect();
        request
    };
    let session = proxy(3128, ProxyMethod::Login(LoginMethod::Ntlm), None);
    let secure = ManualProxy {
        kind: ProxyKind::Https,
        ..session.clone()
    };
    let typed = proxy(3128, ProxyMethod::Login(LoginMethod::Ntlm), Some("x"));
    let system = proxy(3128, ProxyMethod::Session, None);
    for (proxy, is_chosen, allowed, is_accepted) in [
        (&session, true, &[][..], false),
        (&session, true, &["http://PROXY.test:3128"], true),
        (&session, true, &["https://proxy.test:3128"], false),
        (&secure, true, &["https://proxy.test:3128"], true),
        (&secure, true, &["http://proxy.test:3128"], false),
        (&typed, true, &[], true),
        // Choisi par un script saisi : refusé seulement s'il la demande, voir `pac.rs`.
        (&system, true, &[], true),
        (&system, false, &[], true),
    ] {
        let found = with_proxy(proxy, is_chosen, &accepting(allowed).settings);
        assert_eq!(
            found.map(|one| one.is_some()).unwrap_or_default(),
            is_accepted
        );
    }
    // Sans défi à relever, il n'y a pas de dialogue : Basic, et SOCKS qui a le sien.
    let basic = proxy(3128, ProxyMethod::Basic, Some("x"));
    let socks = ManualProxy {
        kind: ProxyKind::Socks5,
        ..system.clone()
    };
    for proxy in [basic, socks] {
        assert!(
            with_proxy(&proxy, true, &accepting(&[]).settings)
                .unwrap()
                .is_none()
        );
    }
}

/// Le proxy vérifie NTLM, le serveur Digest ; en `https`, chacun sur sa connexion. Le corps passe une fois par chacun.
#[tokio::test]
async fn an_ntlm_proxy_and_a_digest_server_work_together() {
    let bench = Bench::new();
    for scheme in ["http", "https"] {
        let tls = acceptor(bench.authority.identity(&["a.test"]), &["http/1.1"], None);
        let tls = (scheme == "https").then_some(tls);
        // Le serveur voit la cible absolue que le proxy lui relaie sans la réécrire.
        let judge = || -> Judge {
            let mut judge = server_digest();
            Box::new(move |head| judge(&head.replacen("http://a.test:81/", "/", 1)))
        };
        let (server, mut received) = Guard { tls, ..PLAIN }.open(judge).await;
        let guard = Guard {
            target: Some(server),
            ..PLAIN
        };
        let (port, mut asked) = guard.open(|| ntlm(true, None)).await;
        let method = ProxyMethod::Login(LoginMethod::Ntlm);
        let url = format!("{scheme}://a.test:81/x");
        let request = Resolved {
            proxy: Proxy::Manual(proxy(port, method, Some(SENTINEL))),
            ..post(url, LoginMethod::Digest, SENTINEL, BIG)
        };

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        assert_eq!(exchange.response.head.status, 200, "{scheme}");
        let bodies: Vec<_> = all(&mut received).iter().map(|one| one.1).collect();
        assert_eq!(bodies.iter().sum::<usize>(), BIG, "{scheme} {bodies:?}");
        assert!(all(&mut asked).len() >= 3);
        let hop = &exchange.hops[0];
        assert_eq!(hop.proxy_login.unwrap().protocol, "NTLM");
        assert_eq!(hop.login.unwrap().protocol, "Digest");
        // Ce qui n'était destiné qu'au proxy n'est pas montré comme envoyé au serveur.
        assert!(
            !hop.request
                .headers
                .iter()
                .any(|one| one.is("proxy-authorization"))
        );
        check_hidden(&exchange, &events, "Digest");
    }
}

/// Un proxy sans compte réglé est le cas ordinaire : tant qu'il ne demande rien, la requête part telle quelle, sans `Expect`.
#[tokio::test]
async fn a_proxy_that_might_ask_for_the_session_changes_nothing_until_it_does() {
    let bench = Bench::new();
    let (server, _received) = PLAIN.open(open_to_all).await;
    let guard = Guard {
        target: Some(server),
        ..PLAIN
    };
    let (port, mut asked) = guard.open(open_to_all).await;
    let mut request = post("http://a.test/".to_owned(), LoginMethod::Digest, "", 9);
    request.login = None;
    request.headers.truncate(1);
    request.proxy = Proxy::Manual(proxy(port, ProxyMethod::Session, None));
    request.settings.allowed_sessions = vec![format!("http://proxy.test:{port}")];

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(exchange.response.head.status, 200);
    let head = next(&mut asked).await.head;
    assert_eq!(
        head,
        "POST http://a.test/ HTTP/1.1\r\nContent-Length: 9\r\n\r\n"
    );
    assert_eq!(exchange.hops[0].proxy_login, None);
}

/// Un proxy qui refuse n'a pas répondu pour le serveur : une erreur, qui dit ce qu'il accepte.
#[tokio::test]
async fn a_proxy_that_refuses_is_an_error_that_names_what_it_accepts() {
    let bench = Bench::new();
    let digest_only: fn() -> Judge = || digest(true);
    let ntlm_only: fn() -> Judge = || ntlm(true, None);
    let by = |method| ProxyMethod::Login(method);
    for scheme in ["http", "https"] {
        for (judge, method, password, expected) in [
            (
                digest_only,
                by(LoginMethod::Digest),
                "faux",
                "net.proxy_auth",
            ),
            (ntlm_only, by(LoginMethod::Ntlm), "faux", "net.proxy_auth"),
            (
                digest_only,
                by(LoginMethod::Ntlm),
                "x",
                "login.proxy_method offered=Digest",
            ),
            (
                ntlm_only,
                ProxyMethod::Basic,
                "x",
                "login.proxy_method offered=Negotiate, NTLM",
            ),
        ] {
            let (port, mut asked) = PLAIN.open(judge).await;
            let mut request = get(format!("{scheme}://a.test/"));
            request.proxy = Proxy::Manual(proxy(port, method, Some(password)));

            let error = bench.failure(&request).await;

            assert_eq!(error.to_string(), expected, "{scheme} {method:?}");
            let given = std::iter::from_fn(|| asked.try_recv().ok());
            let given = given.filter(|got| field(&got.head, "proxy-authorization").is_some());
            assert!(given.count() <= 2, "{scheme} {method:?}");
        }
    }
}

/// Aucune connexion n'est gardée d'un envoi à l'autre : chacun s'authentifie.
#[tokio::test]
async fn fifty_requests_in_a_row_are_each_authenticated() {
    let bench = Bench::new();
    let (port, mut received) = PLAIN.open(server_ntlm).await;
    let request = post(
        format!("http://a.test:{port}/"),
        LoginMethod::Ntlm,
        SENTINEL,
        9,
    );
    for _ in 0..50 {
        assert_eq!(
            bench.send(&request).await.unwrap().response.head.status,
            200
        );
    }
    let accepted = all(&mut received).into_iter().filter(|one| one.0 == 200);
    assert_eq!(accepted.count(), 50);
}

/// Comme Squid, ce serveur refuse une requête partie avec son corps, puis ne lit plus rien sur cette connexion : la suite en prend une autre.
#[tokio::test]
async fn a_refused_body_is_never_followed_on_its_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = tokio::spawn(async move {
        let mut held = Vec::new();
        // Le premier refus précède le corps, le second le suit.
        for stale in ["", ", stale=true"] {
            let (mut stream, _) = listener.accept().await.unwrap();
            read_head(&mut stream).await;
            let challenge = format!("WWW-Authenticate: Digest realm=r, nonce=n{stale}, qop=auth");
            let refusal = format!("HTTP/1.1 401 X\r\n{challenge}\r\nContent-Length: 0\r\n\r\n");
            stream.write_all(refusal.as_bytes()).await.unwrap();
            held.push(stream);
        }
        let (mut last, _) = listener.accept().await.unwrap();
        read_head(&mut last).await;
        last.write_all(servers::OK.as_bytes()).await.unwrap();
        held.push(last);
        held
    });
    let bench = Bench::new();
    let mut request = post(
        format!("http://127.0.0.1:{port}/"),
        LoginMethod::Digest,
        SENTINEL,
        3,
    );
    request.settings.timeout = Some(servers::PATIENCE);
    assert_eq!(
        bench.send(&request).await.unwrap().response.head.status,
        200
    );
    drop(serving.await.unwrap());
}

async fn read_head(stream: &mut TcpStream) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
}
