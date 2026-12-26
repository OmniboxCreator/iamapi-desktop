//! Certificats refusés avec leur raison, et autres échecs TLS.

use super::*;
use pki::{Identity, self_signed};
use rcgen::date_time_ymd;
use servers::{OK, accepting, acceptor, negotiating, secure, secure_with, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsAcceptor;

const HOST: &str = "serveur.test";

/// Ce que l'erreur doit dire d'un certificat, le port mis à part : code, émetteur, empreinte, puis le reste.
struct Said {
    code: &'static str,
    issuer: &'static str,
    /// Certificat en cause.
    guilty: Vec<u8>,
    own: &'static [(&'static str, &'static str)],
}

fn said(
    identity: &Identity,
    code: &'static str,
    issuer: &'static str,
    own: &'static [(&'static str, &'static str)],
) -> Said {
    Said {
        code,
        issuer,
        guilty: identity.chain[0].to_vec(),
        own,
    }
}

#[tokio::test]
async fn each_defect_is_named_whether_or_not_it_is_ignored() {
    const OURS: &str = "CN=Autorite de test";
    const SUBJECT: (&str, &str) = ("subject", "CN=serveur.test");
    let bench = Bench::new();
    let good = &bench.authority;
    let stranger = Authority::new("Autorite inconnue");
    let link = good.intermediate("Maillon");
    let on = |year| date_time_ymd(year, 2, 1) + std::time::Duration::from_secs(3 * 3600 + 5);
    let expired = good.identity_with(&[HOST], |params| params.not_after = on(2020));
    let early = good.identity_with(&[HOST], |params| params.not_before = on(2090));
    let elsewhere = good.identity(&["autre.test", "10.0.0.1"]);
    let own = self_signed(HOST);
    let unknown = stranger.identity(&[HOST]);
    // Le serveur oublie d'envoyer le certificat intermédiaire.
    let cut = link.identity(&[HOST]);
    let cases = [
        said(
            &expired,
            "net.tls_expired",
            OURS,
            &[SUBJECT, ("date", "2020-02-01T03:00:05Z")],
        ),
        said(
            &early,
            "net.tls_not_yet_valid",
            OURS,
            &[SUBJECT, ("date", "2090-02-01T03:00:05Z")],
        ),
        said(
            &elsewhere,
            "net.tls_wrong_name",
            OURS,
            &[("names", "autre.test, 10.0.0.1")],
        ),
        said(&own, "net.tls_self_signed", "CN=serveur.test", &[SUBJECT]),
        said(
            &unknown,
            "net.tls_unknown_issuer",
            "CN=Autorite inconnue",
            &[],
        ),
        said(&cut, "net.tls_unknown_issuer", "CN=Maillon", &[]),
    ];
    for (identity, expected) in [expired, early, elsewhere, own, unknown, cut]
        .into_iter()
        .zip(cases)
    {
        assert_named(&bench, acceptor(identity, &[], None), &expected).await;
    }
}

/// C'est le maillon expiré qui est décrit, pas le certificat du serveur.
#[tokio::test]
async fn the_guilty_certificate_of_the_chain_is_the_one_described() {
    let bench = Bench::new();
    let old = date_time_ymd(2020, 2, 1);
    let link = bench
        .authority
        .intermediate_with("Maillon", |params| params.not_after = old);
    let mut identity = link.identity(&[HOST]);
    identity.chain.push(link.certificate());
    let expected = Said {
        code: "net.tls_expired",
        issuer: "CN=Autorite de test",
        guilty: link.certificate().to_vec(),
        own: &[("subject", "CN=Maillon"), ("date", "2020-02-01T00:00:00Z")],
    };

    assert_named(&bench, acceptor(identity, &[], None), &expected).await;
}

/// Ces textes viennent du serveur et s'affichent : ni ligne de plus, ni texte retourné, ni page entière.
#[tokio::test]
async fn hostile_names_are_cleaned_and_bounded() {
    let bench = Bench::new();
    let lines = "\u{2028}\u{2029}\u{85}\r\n";
    let name = format!("a\u{202e}b{lines}\u{61c}c\u{2066}{}", "z".repeat(5000));
    let identity = Authority::new(&name).identity(&[HOST]);
    let (port, _received) = secure(identity).await;

    let error = bench.failure(&get(format!("https://{HOST}:{port}/"))).await;

    let issuer = &error.params["issuer"];
    assert!(issuer.starts_with("CN=abczzz"), "{issuer}");
    assert_eq!(issuer.chars().count(), 201);
}

/// Condensat publié par le NIST pour « abc ».
#[test]
fn the_fingerprint_is_the_usual_one() {
    let expected = "BA:78:16:BF:8F:01:CF:EA:41:41:40:DE:5D:AE:22:23:\
        B0:03:61:A3:96:17:7A:9C:B4:10:FF:61:F2:00:15:AD";
    assert_eq!(certificate::fingerprint(b"abc"), expected);
}

/// Windows rend le même code pour un certificat expiré et pour un certificat pas encore valable.
#[test]
fn dates_decide_when_the_system_only_says_expired() {
    let authority = Authority::new("Autorite de test");
    let on = |year| date_time_ymd(year, 2, 1);
    let early = authority.identity_with(&[HOST], |params| params.not_before = on(2090));
    let late = authority.identity_with(&[HOST], |params| params.not_after = on(2020));
    let said = rustls::Error::InvalidCertificate(rustls::CertificateError::Expired);
    for (identity, expected) in [(early, "net.tls_not_yet_valid"), (late, "net.tls_expired")] {
        let problem = certificate::diagnose(&said, &identity.chain, (443, [127, 0, 0, 1].into()));
        let error = problem.error(HOST).to_string();
        assert_eq!(error.split(' ').next(), Some(expected), "{error}");
    }
}

/// Le serveur montre le certificat d'un autre, sans en avoir la clé : seule la signature le trahit,
/// et chaque version de TLS a la sienne.
#[tokio::test]
async fn certificate_shown_without_its_key_is_refused() {
    let bench = Bench::new();
    for build in [|stolen| acceptor(stolen, &[], None), tls_1_2] {
        let stolen = Identity {
            chain: bench.authority.identity(&[HOST]).chain,
            ..self_signed(HOST)
        };
        let expected = said(&stolen, "net.tls_certificate", "CN=Autorite de test", &[]);
        assert_named(&bench, build(stolen), &expected).await;
    }
}

/// Le défaut est refusé avec sa raison, et signalé à l'identique quand on passe outre, pour tout serveur ou
/// pour celui-ci seulement.
async fn assert_named(bench: &Bench, tls: TlsAcceptor, expected: &Said) {
    let (port, mut received) = secure_with(tls).await;
    let mut request = get(format!("https://{HOST}:{port}/"));
    request.headers = vec![sensitive("Authorization", SENTINEL)];
    let mut params: std::collections::BTreeMap<_, _> = expected.own.iter().copied().collect();
    let (port_text, print) = (port.to_string(), certificate::fingerprint(&expected.guilty));
    params.extend([
        ("host", HOST),
        ("port", &port_text),
        ("address", "127.0.0.1"),
    ]);
    params.extend([("issuer", expected.issuer), ("fingerprint", &print)]);

    let error = bench.failure(&request).await;
    assert!(received.try_recv().is_err(), "envoyé malgré le refus");

    assert_eq!(error.code.as_str(), expected.code);
    let found: std::collections::BTreeMap<_, _> = error
        .params
        .iter()
        .map(|(name, value)| (*name, &**value))
        .collect();
    assert_eq!(found, params);
    for insecure in [None, Some((HOST.to_uppercase(), port))] {
        request.settings.verify_tls = insecure.is_some();
        request.settings.insecure = insecure;
        let (exchange, events) = bench.observe(&request).await;
        let hop = &exchange.unwrap().hops[0];
        let info = hop.tls.clone().unwrap();
        let ignored = info.ignored.as_ref().unwrap();
        assert_eq!(ignored.error(HOST).to_string(), error.to_string());
        assert!(events.contains(&Event::Secured(info)));
    }
}

/// « Envoyer une fois sans vérifier » : ni un autre port, ni un autre nom, ni l'étape suivante.
#[tokio::test]
async fn one_exempt_server_leaves_all_others_checked() {
    let bench = Bench::new();
    let (other, mut at_other) = secure(self_signed("autre.test")).await;
    let moved = format!("HTTP/1.1 302 X\r\nLocation: https://autre.test:{other}/\r\n\r\n");
    let tls = acceptor(self_signed(HOST), &[], None);
    let port = serve(move |stream| {
        let (tls, moved) = (tls.clone(), moved.clone());
        async move {
            // Le client refuse d'abord le certificat : cas normal.
            if let Ok(mut stream) = tls.accept(stream).await {
                servers::read_head(&mut stream).await;
                let _ = stream.write_all(moved.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        }
    })
    .await;
    let mut request = get(format!("https://{HOST}:{port}/"));
    for insecure in [
        (HOST, port + 1),
        ("autre.test", port),
        ("x.serveur.test", port),
        ("", port),
    ] {
        request.settings.insecure = Some((insecure.0.to_owned(), insecure.1));
        let error = bench.failure(&request).await;
        assert_eq!(error.code, Code::NetTlsSelfSigned, "{insecure:?}");
    }

    request.settings.insecure = Some((HOST.to_owned(), port));
    let direct = bench.send(&request).await.unwrap();
    request.settings.redirects = Some(5);
    let redirected = bench.failure(&request).await;

    assert_eq!(direct.response.head.status, 302);
    assert_eq!(redirected.code, Code::NetTlsSelfSigned);
    assert_eq!(redirected.params["host"], "autre.test");
    assert!(at_other.try_recv().is_err());
}

#[tokio::test]
async fn valid_certificate_is_accepted_without_reservation() {
    let bench = Bench::new();
    let link = bench.authority.intermediate("Maillon");
    let mut complete = link.identity(&[HOST, "127.0.0.1"]);
    complete.chain.push(link.certificate());
    let (port, _received) = secure(complete).await;
    for host in [HOST, "127.0.0.1", "serveur.test."] {
        for verify in [true, false] {
            let mut request = get(format!("https://{host}:{port}/"));
            request.settings.verify_tls = verify;

            let exchange = bench.send(&request).await.unwrap();

            let tls = exchange.hops[0].tls.as_ref().unwrap();
            assert_eq!(tls.ignored, None, "{host}");
            assert!(tls.cipher.is_some());
        }
    }
}

fn tls_1_2(identity: Identity) -> TlsAcceptor {
    accepting(identity, &[], None, &[&rustls::version::TLS12])
}

/// Beaucoup de serveurs d'entreprise en sont encore là. La signature y suit un autre chemin.
#[tokio::test]
async fn tls_1_2_is_still_accepted() {
    let bench = Bench::new();
    let (port, _received) = secure_with(tls_1_2(bench.authority.identity(&[HOST]))).await;
    for verify in [true, false] {
        let mut request = get(format!("https://{HOST}:{port}/"));
        request.settings.verify_tls = verify;

        let exchange = bench.send(&request).await.unwrap();

        let tls = exchange.hops[0].tls.as_ref().unwrap();
        assert_eq!((tls.version, &tls.ignored), ("TLS 1.2", &None));
    }
}

/// Répond aux premiers octets de la négociation par `answer`, puis attend la fin.
async fn answers_hello_with(answer: &'static [u8]) -> u16 {
    serve(move |mut stream| async move {
        let _ = stream.read(&mut [0; 4096]).await;
        let _ = stream.write_all(answer).await;
        let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
    })
    .await
}

#[tokio::test]
async fn other_tls_failures_are_told_apart() {
    let bench = Bench::new();
    // ServerHello TLS 1.0 : version 3.1, 32 octets aléatoires, session vide, AES128-SHA.
    const OLD: &[u8] = b"\x16\x03\x01\x00\x2a\x02\x00\x00\x26\x03\x01\
        0123456789abcdef0123456789abcdef\x00\x00\x2f\x00";
    for (answer, expected) in [
        (OK.as_bytes(), "net.tls_absent"),
        (OLD, "net.tls_version"),
        (b"\x15\x03\x01\x00\x02\x02\x46", "net.tls_version"),
        (b"\x15\x03\x03\x00\x02\x02\x28", "net.tls_refused"),
    ] {
        let port = answers_hello_with(answer).await;

        let error = bench.failure(&get(format!("https://{HOST}:{port}/"))).await;

        let mut shown = format!("{expected} host={HOST}");
        if expected == "net.tls_absent" {
            shown.push_str(&format!(" port={port}"));
        }
        assert_eq!(error.to_string(), shown);
    }
    // Coupure sans un mot.
    let port = serve(|mut stream| async move {
        let _ = stream.read(&mut [0; 4096]).await;
    });
    let error = bench
        .failure(&get(format!("https://{HOST}:{}/", port.await)))
        .await;
    assert_eq!(error.to_string(), "net.closed");
}

/// En TLS 1.3 le refus arrive après la négociation : il ne doit pas passer pour une coupure.
#[tokio::test]
async fn required_client_certificate_is_reported() {
    let bench = Bench::new();
    let root = bench.authority.certificate();
    for alpn in ["h2", "http/1.1"] {
        let Identity { chain, key } = bench.authority.identity(&[HOST]);
        let tls = acceptor(Identity { chain, key }, &[alpn], Some(root.clone()));
        let (port, _received) = negotiating(tls, http::Response::new(Vec::new())).await;
        // Répété : l'alerte du serveur et notre envoi se croisent.
        for _ in 0..20 {
            let error = bench.failure(&get(format!("https://{HOST}:{port}/"))).await;
            let expected = format!("net.tls_client_certificate host={HOST}");
            assert_eq!(error.to_string(), expected, "{alpn}");
        }
    }
}

/// Un enregistrement chiffré abîmé après la négociation, avant la réponse ou au milieu du corps : une
/// erreur TLS, ni du HTTP mal formé, ni une coupure.
#[tokio::test]
async fn damaged_record_after_the_negotiation_is_a_tls_error() {
    const DAMAGED: &[u8] = b"\x17\x03\x03\x00\x20abcdefghijklmnopqrstuvwxyz012345";
    const BEGUN: &str = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ndebut";
    let bench = Bench::new();
    for (alpn, start) in [("http/1.1", ""), ("http/1.1", BEGUN), ("h2", "")] {
        let tls = acceptor(bench.authority.identity(&[HOST]), &[alpn], None);
        let port = serve(move |stream| {
            let tls = tls.clone();
            async move {
                let mut stream = tls.accept(stream).await.unwrap();
                stream.read_u8().await.unwrap();
                stream.write_all(start.as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
                let (socket, _) = stream.get_mut();
                socket.write_all(DAMAGED).await.unwrap();
                let _ = tokio::io::copy(socket, &mut tokio::io::sink()).await;
            }
        })
        .await;

        let error = bench.failure(&get(format!("https://{HOST}:{port}/"))).await;

        let shown = error.to_string();
        assert_eq!(
            shown,
            format!("net.tls_damaged host={HOST}"),
            "{alpn} {start}"
        );
        assert!(std::error::Error::source(&error).is_some());
    }
}

/// `http://` vers un port TLS : le serveur répond par une alerte, et l'erreur donne le remède.
#[tokio::test]
async fn plain_request_to_a_tls_port_is_named() {
    let bench = Bench::new();
    let tls = acceptor(bench.authority.identity(&[HOST]), &[], None);
    let (port, _received) = negotiating(tls, http::Response::new(Vec::new())).await;

    let error = bench.failure(&get(format!("http://{HOST}:{port}/"))).await;

    assert_eq!(error.to_string(), "net.tls_expected");
}
