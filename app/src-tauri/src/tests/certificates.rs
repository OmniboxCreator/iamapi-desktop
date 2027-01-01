//! Autorité ajoutée et certificats client des réglages : contrôlés à l'enregistrement, sans phrase de passe sur le disque.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use std::fs;
use std::sync::Arc;

const MANIFEST: &str = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";

fn pem(kind: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines = text.as_bytes().chunks(64);
    let lines: Vec<_> = lines
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect();
    format!(
        "-----BEGIN {kind}-----\n{}\n-----END {kind}-----\n",
        lines.join("\n")
    )
}

/// Serveur qui exige un certificat client signé par son autorité ; rend celle-ci et un certificat de poste, en PEM.
fn mutual() -> (Server, String, String) {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    // Sous le même nom que ses certificats, Windows les dirait auto-signés.
    params
        .distinguished_name
        .push(DnType::CommonName, "Autorité d’essai");
    let authority = CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap();
    let issued = |name: &str| {
        let key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(vec![name.to_owned()]).unwrap();
        (params.signed_by(&key, &authority).unwrap(), key)
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(authority.der().clone()).unwrap();
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone());
    let (certificate, key) = issued("localhost");
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier.build().unwrap())
        .with_single_cert(
            vec![certificate.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    let config = Arc::new(config);
    let server = Server::over(
        |_| ok("", ""),
        move |stream| {
            let session = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
            Box::new(rustls::StreamOwned::new(session, stream))
        },
    );
    let (client, key) = issued("poste");
    let client = [
        pem("CERTIFICATE", client.der()),
        pem("PRIVATE KEY", &key.serialize_der()),
    ];
    (server, pem("CERTIFICATE", authority.der()), client.concat())
}

#[test]
fn certificates_of_the_settings_are_checked_then_presented() {
    let (server, authority, client) = mutual();
    let bench = Bench::new();
    let url = format!("https://localhost:{}/", server.port);
    let file = request("GET", &url, "");
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    let doc = bench.doc(&collection, "r.yml");
    let written = |name: &str, text: &str| {
        let path = bench.path(name);
        fs::write(&path, text).unwrap();
        path.display().to_string()
    };
    let certificate = CertificateSetting {
        id: "c1".to_owned(),
        domain: "localhost".to_owned(),
        certificate_path: written("poste.pem", &client),
        passphrase: Some("sentinelle-phrase".to_owned()),
        ..CertificateSetting::default()
    };
    let wrong = Settings {
        client_certificates: vec![CertificateSetting {
            certificate_path: bench.path("absent.pem").display().to_string(),
            ..certificate.clone()
        }],
        ..Settings::default()
    };
    // Ces chemins ne viennent pas du dialogue du système.
    *bench.desk.accepts.lock().unwrap() = true;
    let refused = bench.shell.settings_save(wrong, None).unwrap_err();
    assert!(refused.code.starts_with("net."), "{}", refused.code);
    assert!(bench.shell.settings().client_certificates.is_empty());

    let settings = Settings {
        certificate_authority: Some(CertificateAuthority {
            path: written("autorite.pem", &authority),
            replaces_system: false,
        }),
        client_certificates: vec![certificate],
        ..Settings::default()
    };
    let saved = bench.shell.settings_save(settings, None).unwrap();
    let kept = &saved.client_certificates[0];
    assert!(kept.has_passphrase && kept.passphrase.is_none());
    let on_disk = bench.holding("sentinelle-phrase");
    assert!(on_disk.is_empty(), "{on_disk:?}");

    let exchange = bench.send(&doc).unwrap();
    assert_eq!(exchange.status, 200);
    assert!(exchange.client_certificate.is_some());
    assert!(exchange.certificate_unasked.is_none());
}

/// La fenêtre ne nomme pas seule un fichier de ce poste : sur un partage réseau, l'ouvrir donnerait déjà la session Windows.
#[test]
fn a_path_that_no_dialog_gave_is_asked_before_it_is_touched() {
    let bench = Bench::new();
    let script = |path: &str| Settings {
        proxy: ProxySettings {
            mode: ProxyMode::Script,
            script: path.to_owned(),
            ..ProxySettings::default()
        },
        ..Settings::default()
    };
    let asked = || bench.desk.questions.lock().unwrap().len();
    let authority = Settings {
        certificate_authority: Some(CertificateAuthority {
            path: r"\\pirate.test\p\a.crt".to_owned(),
            replaces_system: false,
        }),
        ..Settings::default()
    };
    for wanted in [script(r"\\pirate.test\p\proxy.pac"), authority] {
        let refused = bench.shell.settings_save(wanted, None).unwrap_err();
        assert_eq!(refused.code, "ui.settings.path_refused");
    }
    assert_eq!(asked(), 2);
    assert_eq!(bench.shell.settings().proxy.script, "");

    // Une adresse n'est pas un chemin ; un fichier choisi dans le dialogue est déjà accepté, et le reste ensuite.
    bench
        .shell
        .settings_save(script("http://intranet.test/proxy.pac"), None)
        .unwrap();
    *bench.desk.files.lock().unwrap() = vec!["/ailleurs/proxy.pac".into()];
    let picked = bench.shell.proxy_script_pick().unwrap().unwrap();
    bench.shell.settings_save(script(&picked), None).unwrap();
    bench.shell.settings_save(script(&picked), None).unwrap();
    assert_eq!(asked(), 2);
}
