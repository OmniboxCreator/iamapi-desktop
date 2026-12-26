//! Serveurs qui ne réclament un certificat client qu'après avoir lu la requête. rustls ne sait pas leur répondre : il faut
//! le dire, sans quoi le certificat prévu semble avoir servi. La renégociation elle-même est dans `openssl`.

use super::*;
use crate::request::{CertificateFiles, ProxyKind};
use pki::self_signed;
use proxies::proxy;
use rustls::pki_types::CertificateDer;
use servers::{acceptor, negotiating, read_request, serve};
use tokio::io::AsyncWriteExt;
use tokio_rustls::TlsAcceptor;

const HOST: &str = "serveur.test";

/// Certificat client destiné à cet hôte, et ce qu'un serveur doit connaître pour l'accepter.
pub(super) fn planned(
    folder: &TempDir,
    domain: &str,
) -> (ClientCertificate, CertificateDer<'static>) {
    let identity = self_signed("Alice");
    let file = folder.path().join("alice.pem");
    std::fs::write(&file, identity.chain_pem() + &identity.key_pem()).unwrap();
    let certificate = ClientCertificate {
        domain: domain.to_owned(),
        files: Ok(CertificateFiles::Pem {
            certificate: file.clone(),
            key: file,
        }),
        passphrase: Secret::new(""),
    };
    (certificate, identity.chain[0].clone())
}

/// Lit la requête, répond ces octets et coupe.
async fn cutting(tls: TlsAcceptor, answer: &'static str) -> u16 {
    serve(move |stream| {
        let tls = tls.clone();
        async move {
            let mut stream = tls.accept(stream).await.unwrap();
            read_request(&mut stream).await.unwrap();
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
        }
    })
    .await
}

/// Une coupure ordinaire reste une coupure : sans certificat prévu, ou une fois la réponse commencée.
#[tokio::test]
async fn a_cut_before_any_answer_tells_the_certificate_was_not_asked_for() {
    const BEGUN: &str = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\ndebut";
    let (bench, folder) = (Bench::new(), tempfile::tempdir().unwrap());
    let (certificate, _) = planned(&folder, HOST);
    for (answer, certificates, expected) in [
        (
            "",
            vec![certificate.clone()],
            "net.tls_client_unasked host=serveur.test",
        ),
        ("", vec![], "net.closed"),
        (BEGUN, vec![certificate], "net.closed"),
    ] {
        let tls = acceptor(bench.authority.identity(&[HOST]), &["http/1.1"], None);
        let port = cutting(tls, answer).await;
        let request = Resolved {
            certificates,
            ..get(format!("https://{HOST}:{port}/"))
        };

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), expected, "{answer:?}");
        assert!(std::error::Error::source(&error).is_some());
    }
}

/// Refus en bonne et due forme : la réponse est rendue, et l'étape dit ce qui l'explique peut-être.
#[tokio::test]
async fn a_refusal_tells_the_certificate_was_not_asked_for() {
    let (bench, folder) = (Bench::new(), tempfile::tempdir().unwrap());
    let (certificate, known) = planned(&folder, HOST);
    for (status, is_planned, is_asked, is_told) in [
        (401_u16, true, false, true),
        (403, true, false, true),
        (200, true, false, false),
        (404, true, false, false),
        (403, false, false, false),
        // Demandé et présenté : le refus a une autre raison.
        (403, true, true, false),
    ] {
        let client = is_asked.then(|| known.clone());
        let tls = acceptor(bench.authority.identity(&[HOST]), &[], client);
        let response = http::Response::builder().status(status);
        let (port, _received) = negotiating(tls, response.body(Vec::new()).unwrap()).await;
        let certificates = is_planned.then(|| certificate.clone());
        let request = Resolved {
            certificates: certificates.into_iter().collect(),
            ..get(format!("https://{HOST}:{port}/"))
        };

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(exchange.response.head.status, status);
        let told = exchange.hops[0].unasked().map(|error| error.to_string());
        let expected = is_told.then(|| "net.tls_client_unasked host=serveur.test".to_owned());
        assert_eq!(told, expected, "{status} {is_planned} {is_asked}");
    }
}

/// Un proxy HTTPS qui coupe au lieu d'ouvrir le tunnel : c'est lui qui est nommé.
#[tokio::test]
async fn an_https_proxy_that_did_not_ask_is_named() {
    let (bench, folder) = (Bench::new(), tempfile::tempdir().unwrap());
    let (certificate, _) = planned(&folder, "proxy.test");
    let own = bench.authority.identity(&["proxy.test"]);
    let port = cutting(acceptor(own, &["http/1.1"], None), "").await;
    for (certificates, expected) in [
        (vec![certificate], "net.tls_client_unasked host=proxy.test"),
        (vec![], "net.proxy_protocol"),
    ] {
        let request = Resolved {
            certificates,
            proxy: proxy(ProxyKind::Https, port, None),
            ..get(format!("https://{HOST}/"))
        };

        let error = bench.failure(&request).await;

        assert_eq!(error.to_string(), expected);
    }
}
