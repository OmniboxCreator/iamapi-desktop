//! Digest et NTLM face aux serveurs qui sortent de l'ordinaire : ce qu'ils reçoivent du corps, et ce qu'ils répètent.

use super::guards::{Expected, Guard, Judge, PLAIN, answer, field, open_to_all};
use super::guards::{server_digest, server_ntlm};
use super::logins::{all, post};
use super::*;
use crate::request::LoginMethod;
use crate::vault::Redactor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Un serveur qui réclame le corps avant de refuser, ou qui ignore `Expect`, le reçoit avec la requête refusée, puis avec la vraie. Il
/// ne l'exécute qu'une fois. La suite, l'échange NTLM entier compris, prend une connexion neuve : ce corps refusé peut bloquer l'autre.
#[tokio::test]
async fn a_server_that_reads_before_refusing_executes_the_request_once() {
    let bench = Bench::new();
    let digest = [(401, 9, 0), (200, 9, 1)];
    let ntlm = [(401, 9, 0), (401, 0, 1), (200, 9, 1)];
    for expected in [Expected::Eager, Expected::Ignored] {
        for (method, judge, wanted) in [
            (
                LoginMethod::Digest,
                server_digest as fn() -> Judge,
                &digest[..],
            ),
            (LoginMethod::Ntlm, server_ntlm, &ntlm),
        ] {
            let guard = Guard { expected, ..PLAIN };
            let (port, mut received) = guard.open(judge).await;
            let request = post(format!("http://a.test:{port}/"), method, SENTINEL, 9);

            let exchange = bench.send(&request).await.unwrap();

            assert_eq!(exchange.response.head.status, 200);
            assert_eq!(all(&mut received), wanted, "{expected:?} {method:?}");
        }
    }
}

/// Un refus de `Expect` fait partir le corps aussitôt.
#[tokio::test]
async fn a_server_that_refuses_to_be_asked_first_gets_the_body_at_once() {
    let bench = Bench::new();
    let strict = || -> Judge {
        let mut digest = server_digest();
        Box::new(move |head| match field(head, "expect") {
            Some(_) => (417, String::new()),
            None => digest(head),
        })
    };
    let (port, mut received) = PLAIN.open(strict).await;
    let request = post(
        format!("http://a.test:{port}/"),
        LoginMethod::Digest,
        SENTINEL,
        9,
    );

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(exchange.response.head.status, 200);
    let statuses: Vec<_> = all(&mut received).iter().map(|one| one.0).collect();
    assert_eq!(statuses, [417, 401, 200]);
}

/// Ce serveur ne demande NTLM qu'une fois, et accepte la requête sans corps qui devait être refusée : la vraie part ensuite, et c'est
/// sa réponse qui est rendue.
#[tokio::test]
async fn a_bare_request_that_is_accepted_does_not_replace_the_real_one() {
    let bench = Bench::new();
    let is_asked = Arc::new(AtomicBool::new(false));
    let once = move || match is_asked.swap(true, Ordering::Relaxed) {
        false => server_ntlm(),
        true => open_to_all(),
    };
    let (port, mut received) = PLAIN.open(once).await;
    let request = post(
        format!("http://a.test:{port}/"),
        LoginMethod::Ntlm,
        SENTINEL,
        9,
    );

    let exchange = bench.send(&request).await.unwrap();

    assert_eq!(exchange.response.head.status, 200);
    let seen = all(&mut received);
    assert_eq!(seen, [(401, 0, 0), (200, 0, 1), (200, 9, 1)]);
}

/// Un serveur qui répète le message d'authentification reçu, dans un en-tête et dans l'adresse où il renvoie : il est masqué partout où
/// il revient, pour qui suit les événements comme pour qui attend la fin.
#[tokio::test]
async fn a_login_message_repeated_by_the_server_is_hidden() {
    let bench = Bench::new();
    for (method, judge) in [
        (LoginMethod::Digest, server_digest as fn() -> Judge),
        (LoginMethod::Ntlm, server_ntlm),
    ] {
        let repeating = move || -> Judge {
            let mut judge = judge();
            Box::new(move |head| match (judge(head), answer(head, false)) {
                ((200, _), Some(given)) if head.starts_with("POST /a ") => {
                    let (_, token) = given.split_once(' ').unwrap();
                    let token = token.split("response=\"").last().unwrap();
                    let token = token.split('"').next().unwrap();
                    let lines = format!("X-Echo: {given}\r\nLocation: /b?t={token}\r\n");
                    (307, lines)
                }
                (judged, _) => judged,
            })
        };
        let (port, mut received) = PLAIN.open(repeating).await;
        let mut request = post(format!("http://a.test:{port}/a"), method, SENTINEL, 9);
        request.settings.redirects = Some(5);

        let (result, events) = bench.observe(&request).await;

        let exchange = result.unwrap();
        let mut tokens = Vec::new();
        while let Ok(got) = received.try_recv() {
            let path = got.head.split(' ').nth(1).unwrap();
            tokens.extend(path.strip_prefix("/b?t=").map(str::to_owned));
        }
        let token = tokens.first().expect("rien de répété");
        let mut heard = Vec::new();
        for event in &events {
            if let Event::Response { cookies, .. } = event {
                heard.extend_from_slice(cookies);
            }
        }
        let shown = events.iter().filter_map(|event| match event {
            Event::Response { headers, .. } => Some(format!("{headers:?}")),
            Event::Request { url, .. } => url.as_ref().map(|url| url.expose().to_owned()),
            _ => None,
        });
        let shown = shown.collect::<String>();
        assert!(shown.matches(token.as_str()).count() >= 3, "{shown}");
        for secrets in [heard, exchange.cookies()] {
            let shown = Redactor::new(&secrets).redact(&shown).into_owned();
            assert!(!shown.contains(token.as_str()), "{method:?} {shown}");
        }
    }
}
