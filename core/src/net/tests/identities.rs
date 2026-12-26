//! Certificats client : lequel part, vers qui, et pourquoi il est refusé.

use super::*;
use crate::net::pfx::{MAX_COST, cost};
use crate::request::{CertificateFiles, ManualProxy, ProxyKind, ProxyMethod};
use certificate::fingerprint;
use endpoint::Endpoint;
use p12_keystore::EncryptionAlgorithm as Encryption;
use pkcs8::EncryptedPrivateKeyInfoRef;
use pkcs8::der::asn1::OctetStringRef;
use pkcs8::der::{Decode, Encode};
use pkcs8::pkcs5::EncryptionScheme;
use pkcs8::pkcs5::pbes2::{self, Kdf, Pbkdf2Params, Salt, ScryptParams};
use pki::{Identity, pem};
use rustls::pki_types::CertificateDer;
use rustls::server::WebPkiClientVerifier;
use rustls::version::{TLS12, TLS13};
use rustls::{HandshakeKind, SignatureScheme, SupportedProtocolVersion};
use servers::{OK, accepting, acceptor, answering, check, http_proxy, negotiating};
use servers::{next, serve, witnessing};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const HOST: &str = "serveur.test";
const PHRASE: &str = "clé à accents";
const VERSIONS: [&SupportedProtocolVersion; 2] = [&TLS12, &TLS13];

/// Dossier de certificats, tous émis par l'autorité intermédiaire d'une entreprise.
struct Folder {
    root: TempDir,
    company: Authority,
    office: Authority,
}

impl Folder {
    fn new() -> Self {
        Self::of("Entreprise")
    }

    fn of(company: &str) -> Self {
        let company_root = Authority::new(company);
        Self {
            root: tempfile::tempdir().unwrap(),
            office: company_root.intermediate(&format!("Bureau de {company}")),
            company: company_root,
        }
    }

    /// Avec son intermédiaire, que le serveur ne connaît pas.
    fn identity(&self, name: &str) -> Identity {
        let mut identity = self.office.identity(&[name]);
        identity.chain.push(self.office.certificate());
        identity
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.root.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    /// Certificat et clé dans le même fichier, pour ce domaine. Rend aussi son empreinte.
    fn issue(&self, name: &str, domain: &str) -> (ClientCertificate, String) {
        let identity = self.identity(name);
        let text = identity.chain_pem() + &identity.key_pem();
        let file = self.file(&format!("{name}.pem"), text);
        (one_file(domain, &file), fingerprint(&identity.chain[0]))
    }

    /// Serveur qui demande un certificat de cette entreprise.
    async fn witness(
        &self,
        bench: &Bench,
        is_optional: bool,
        versions: &[&'static SupportedProtocolVersion],
    ) -> (
        u16,
        tokio::sync::mpsc::UnboundedReceiver<(Vec<CertificateDer<'static>>, HandshakeKind)>,
    ) {
        let own = bench.authority.identity(&[HOST, "autre.test"]);
        let client = check(self.company.certificate(), is_optional);
        witnessing(accepting(own, &["http/1.1"], Some(client), versions)).await
    }
}

fn one_file(domain: &str, path: &Path) -> ClientCertificate {
    certificate_for(
        domain,
        CertificateFiles::Pem {
            certificate: path.to_owned(),
            key: path.to_owned(),
        },
    )
}

fn certificate_for(domain: &str, files: CertificateFiles) -> ClientCertificate {
    ClientCertificate {
        domain: domain.to_owned(),
        files: Ok(files),
        passphrase: Secret::new(PHRASE),
    }
}

fn with(url: impl Into<String>, certificates: Vec<ClientCertificate>) -> Resolved {
    Resolved {
        certificates,
        ..get(url)
    }
}

/// Empreinte du certificat que l'échange dit avoir présenté.
fn presented(exchange: &Exchange) -> Option<&str> {
    match &exchange.hops.last().unwrap().tls.as_ref().unwrap().client {
        ClientAuth::Sent(identity) => Some(&identity.fingerprint),
        _ => None,
    }
}

/// PEM en un ou deux fichiers, dans le désordre, et PFX d'hier et d'aujourd'hui : le serveur reçoit le certificat et
/// son intermédiaire, sans la racine.
#[tokio::test]
async fn each_kind_of_file_is_presented_with_its_intermediate() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let identity = folder.identity("Alice");
    let own = identity.chain_pem();
    let root = pem("CERTIFICATE", &folder.company.certificate());
    let middle = pem("CERTIFICATE", &folder.office.certificate());
    let leaf = pem("CERTIFICATE", &identity.chain[0]);
    let key = identity.key_pem();
    let mixed = format!("Nom : Soci\u{e9}t\u{e9}\r\n{root}{middle}{key}{leaf}");
    let latin: Vec<u8> = mixed.chars().map(|c| c as u8).collect();
    let two = CertificateFiles::Pem {
        certificate: folder.file("a.crt", own.replace('\n', "\r\n")),
        key: folder.file("a.key", &key),
    };
    let pfx = |name: &str, algorithm| {
        let file = folder.file(name, identity.pfx(PHRASE, algorithm));
        certificate_for(HOST, CertificateFiles::Pkcs12(file))
    };
    let cases = [
        one_file(HOST, &folder.file("mixte.pem", latin)),
        certificate_for(HOST, two),
        pfx("aes.pfx", Encryption::PbeWithHmacSha256AndAes256),
        pfx("3des.pfx", Encryption::PbeWithShaAnd3KeyTripleDesCbc),
        pfx("rc2.pfx", Encryption::PbeWithShaAnd40BitRc4Cbc),
    ];
    for version in VERSIONS {
        let (port, mut shown) = folder.witness(&bench, false, &[version]).await;
        for certificate in &cases {
            let url = format!("https://{HOST}:{port}/");

            let exchange = bench.send(&with(url, vec![certificate.clone()])).await;

            let exchange = exchange.unwrap();
            assert_eq!(next(&mut shown).await.0, identity.chain);
            let client = &exchange.hops[0].tls.as_ref().unwrap().client;
            let expected = ClientIdentity {
                subject: "CN=Alice".to_owned(),
                fingerprint: fingerprint(&identity.chain[0]),
            };
            assert_eq!(*client, ClientAuth::Sent(expected));
        }
    }
}

/// Une autorité renouvelée garde son nom et change de clé : un fichier peut porter ses deux certificats, dans n'importe
/// quel ordre.
#[tokio::test]
async fn the_intermediate_sent_is_the_one_that_signed() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let former = folder.company.intermediate("Bureau de Entreprise");
    let identity = folder.identity("Alice");
    let block = |der: &CertificateDer<'_>| pem("CERTIFICATE", der);
    let (leaf, key) = (block(&identity.chain[0]), identity.key_pem());
    let (old, new) = (block(&former.certificate()), block(&identity.chain[1]));
    let (port, mut shown) = folder.witness(&bench, true, rustls::ALL_VERSIONS).await;
    for text in [
        format!("{leaf}{old}{new}{key}"),
        format!("{leaf}{new}{old}{key}"),
    ] {
        let certificate = one_file(HOST, &folder.file("a.pem", text));

        let request = with(format!("https://{HOST}:{port}/"), vec![certificate]);

        bench.send(&request).await.unwrap();
        assert_eq!(next(&mut shown).await.0, identity.chain);
    }
}

/// Une signature que notre lecteur de certificats ne sait pas vérifier (P-521) : le nom de l'émetteur suffit alors.
#[tokio::test]
async fn an_intermediate_whose_signature_cannot_be_checked_is_still_sent() {
    let (bench, mut folder) = (Bench::new(), Folder::new());
    let algorithm = &rcgen::PKCS_ECDSA_P521_SHA512;
    folder.office = folder.company.intermediate_signing("Bureau", algorithm);
    let (certificate, _) = folder.issue("Alice", HOST);
    let (port, mut shown) = folder.witness(&bench, false, &[&TLS13]).await;

    let request = with(format!("https://{HOST}:{port}/"), vec![certificate]);

    bench.send(&request).await.unwrap();
    assert_eq!(next(&mut shown).await.0[1], folder.office.certificate());
}

#[tokio::test]
async fn a_certificate_leaves_only_if_the_server_asks() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (own, print) = folder.issue("Alice", HOST);
    let (other, _) = folder.issue("Bob", "autre.test");
    let kept = ClientIdentity {
        subject: "CN=Alice".to_owned(),
        fingerprint: print,
    };
    let silent = acceptor(bench.authority.identity(&[HOST]), &["http/1.1"], None);
    let (silent, mut unasked) = witnessing(silent).await;
    let (asking, mut asked) = folder.witness(&bench, true, rustls::ALL_VERSIONS).await;
    for (port, certificate, expected) in [
        (silent, own, ClientAuth::Withheld(kept)),
        (asking, other, ClientAuth::Unanswered),
    ] {
        let url = format!("https://{HOST}:{port}/");

        let exchange = bench.send(&with(url, vec![certificate])).await.unwrap();

        assert_eq!(exchange.hops[0].tls.as_ref().unwrap().client, expected);
    }
    assert_eq!(next(&mut unasked).await.0, []);
    assert_eq!(next(&mut asked).await.0, []);
}

/// Le serveur ne veut que des signatures RSA, et la clé est ECDSA : rien ne part, et l'échange ne dit pas le contraire.
#[tokio::test]
async fn a_key_the_server_cannot_check_is_not_said_to_be_sent() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (own, _) = folder.issue("Alice", HOST);
    let mut provider = tls::provider();
    let known = provider.signature_verification_algorithms.mapping;
    let is_rsa = |(scheme, _): &(_, _)| *scheme == SignatureScheme::RSA_PSS_SHA256;
    let rsa = known.iter().position(is_rsa).unwrap();
    provider.signature_verification_algorithms.mapping = &known[rsa..=rsa];
    let mut roots = rustls::RootCertStore::empty();
    roots.add(folder.company.certificate()).unwrap();
    let check = WebPkiClientVerifier::builder_with_provider(roots.into(), provider.into());
    let check = check.allow_unauthenticated().build().unwrap();
    for version in VERSIONS {
        let server = bench.authority.identity(&[HOST]);
        let tls = accepting(server, &["http/1.1"], Some(check.clone()), &[version]);
        let (port, mut shown) = witnessing(tls).await;
        let request = with(format!("https://{HOST}:{port}/"), vec![own.clone()]);

        let exchange = bench.send(&request).await.unwrap();

        let client = &exchange.hops[0].tls.as_ref().unwrap().client;
        assert_eq!(*client, ClientAuth::Unanswered);
        assert_eq!(next(&mut shown).await.0, []);
    }
}

fn best(domains: &[&str], url: &str) -> Option<usize> {
    let endpoint = Endpoint::parse(url).unwrap().0;
    best_domain(domains.iter().copied(), &endpoint)
}

#[test]
fn the_most_precise_domain_wins_whatever_the_order() {
    let url = "https://api.interne.example:8443/";
    // Du moins précis au plus précis.
    let ordered = [
        "*",
        "*:8443",
        "*.example",
        "*.interne.example",
        "*.interne.example:8443",
        "api.interne.example",
        "api.interne.example:8443",
    ];
    for count in 1..=ordered.len() {
        let mut domains = ordered[..count].to_vec();
        assert_eq!(best(&domains, url), Some(count - 1), "{domains:?}");
        domains.reverse();
        assert_eq!(best(&domains, url), Some(0), "{domains:?}");
    }
    let equal = ["*", "API.interne.example.", "api.interne.example"];
    assert_eq!(best(&equal, url), Some(1), "à égalité, le premier");
}

#[test]
fn a_domain_never_reaches_beyond_its_host() {
    const URL: &str = "https://api.interne.example:8443/";
    for (domain, url) in [
        (
            "api.interne.example",
            "https://api.interne.example.pirate.test:8443/",
        ),
        ("api.interne.example", "https://pirate-api.interne.example/"),
        ("interne.example", URL),
        ("*.interne.example", "https://interne.example/"),
        ("*.interne.example", "https://pirateinterne.example/"),
        (
            "*.interne.example",
            "https://a.interne.example.pirate.test/",
        ),
        ("api.interne.example:443", URL),
        ("api.interne.example/v1", URL),
        ("10.0.0.1", "https://10.0.0.10/"),
        // Une plage d'adresses n'est pas un début de nom : n'importe qui peut déposer celui-ci.
        ("10.*", "https://10.pirate.test/"),
        ("10.0.*", "https://10.0.pirate.test/"),
        ("192.168.1.*:443", "https://192.168.1.pirate.test/"),
        ("*.0.0.1", "https://10.0.0.1.pirate.test/"),
        ("192.168.*.10", "https://192.168.3.11/"),
        ("2001:db8::*", "https://[2001:db9::5]/"),
        ("[2001:db8::*]:8443", "https://[2001:db8::5]/"),
        ("", URL),
        (":8443", URL),
        ("https://", URL),
        ("a b", URL),
    ] {
        assert_eq!(best(&[domain], url), None, "{domain:?} {url}");
    }
}

#[test]
fn a_domain_covers_its_host_however_both_are_written() {
    for (domain, url) in [
        (
            "https://api.interne.example/",
            "https://api.interne.example/",
        ),
        ("*.interne.example", "https://a.b.interne.example/"),
        ("*.münchen.example", "https://api.MÜNCHEN.example/"),
        ("api.interne.example", "https://api.interne.example./"),
        ("10.0.*", "https://10.0.3.4/"),
        ("192.168.*.10", "https://192.168.3.10/"),
        ("10.*.*.1:9", "https://10.2.3.1:9/"),
        ("*.168.1.10", "https://192.168.1.10/"),
        ("*.1", "https://10.0.0.1/"),
        ("*", "https://10.0.0.1/"),
        ("2001:DB8::*", "https://[2001:db8::5]:9/"),
        ("https://[2001:db8::*]:9/", "https://[2001:db8::5]:9/"),
        ("::1", "https://[::1]:9/"),
        ("[::1]:9", "https://[::1]:9/"),
        ("localhost:9", "https://localhost:9/"),
    ] {
        assert_eq!(best(&[domain], url), Some(0), "{domain:?} {url}");
    }
}

/// À précision égale, la requête passe avant l'application ; sinon, le plus précis l'emporte d'où qu'il vienne.
#[tokio::test]
async fn the_application_gives_way_only_to_an_equally_precise_certificate() {
    let folder = Folder::new();
    let (wide, wide_print) = folder.issue("Large", "*.test");
    let (exact, exact_print) = folder.issue("Exact", HOST);
    let (shared, shared_print) = folder.issue("Commun", HOST);
    let bench = Bench::with(|options| options.certificates = vec![exact]).unwrap();
    let (port, _shown) = folder.witness(&bench, false, rustls::ALL_VERSIONS).await;
    for (host, certificates, expected) in [
        (HOST, vec![], &exact_print),
        (HOST, vec![wide.clone()], &exact_print),
        (HOST, vec![wide.clone(), shared], &shared_print),
        ("autre.test", vec![wide], &wide_print),
    ] {
        let request = with(format!("https://{host}:{port}/"), certificates);
        let exchange = bench.send(&request).await.unwrap();
        assert_eq!(presented(&exchange), Some(expected.as_str()), "{host}");
    }
}

/// Une redirection mène à un hôte que le certificat ne couvre pas : il n'y part pas, et l'erreur nomme cet hôte.
#[tokio::test]
async fn a_certificate_does_not_follow_a_redirection_to_another_host() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (own, print) = folder.issue("Alice", HOST);
    let (other, mut at_other) = folder.witness(&bench, true, rustls::ALL_VERSIONS).await;
    let (strict, _) = folder.witness(&bench, false, rustls::ALL_VERSIONS).await;
    for target in [other, strict] {
        let tls = accepting(
            bench.authority.identity(&[HOST]),
            &["http/1.1"],
            Some(check(folder.company.certificate(), false)),
            rustls::ALL_VERSIONS,
        );
        let moved = http::Response::builder()
            .status(302)
            .header("Location", format!("https://autre.test:{target}/"));
        let (port, _) = negotiating(tls, moved.body(Vec::new()).unwrap()).await;
        let mut request = with(format!("https://{HOST}:{port}/"), vec![own.clone()]);
        request.settings.redirects = Some(5);

        let sent = bench.send(&request).await;

        if target == strict {
            let refused = sent.err().unwrap().to_string();
            assert_eq!(refused, "net.tls_client_certificate host=autre.test");
            continue;
        }
        let exchange = sent.unwrap();
        let client = |at: usize| &exchange.hops[at].tls.as_ref().unwrap().client;
        assert!(matches!(client(0), ClientAuth::Sent(one) if one.fingerprint == print));
        assert_eq!(*client(1), ClientAuth::Unanswered);
        assert_eq!(next(&mut at_other).await.0, []);
    }
}

/// Le serveur propose de reprendre la session, et reprendrait avec elle le certificat d'avant.
#[tokio::test]
async fn a_session_never_brings_back_the_certificate_of_another_request() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (alice, _) = folder.issue("Alice", HOST);
    let (bob, _) = folder.issue("Bob", HOST);
    for version in VERSIONS {
        let (port, mut shown) = folder.witness(&bench, true, &[version]).await;
        for certificates in [
            vec![alice.clone()],
            vec![bob.clone()],
            vec![],
            vec![alice.clone()],
        ] {
            let request = with(format!("https://{HOST}:{port}/"), certificates.clone());

            let exchange = bench.send(&request).await.unwrap();

            let (chain, kind) = next(&mut shown).await;
            assert_ne!(kind, HandshakeKind::Resumed);
            assert_eq!(chain.is_empty(), certificates.is_empty());
            let print = chain.first().map(|der| fingerprint(der));
            assert_eq!(presented(&exchange), print.as_deref());
        }
    }
}

/// Le fichier est remplacé par n'importe quoi, sans que sa taille ni sa date changent : la clé déjà ouverte sert
/// toujours. Sa date change, et il est relu.
#[tokio::test]
async fn a_hundred_sends_open_the_key_once() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let identity = folder.identity("Alice");
    let pfx = identity.pfx(PHRASE, Encryption::PbeWithHmacSha256AndAes256);
    let path = folder.file("a.pfx", &pfx);
    let certificate = certificate_for(HOST, CertificateFiles::Pkcs12(path.clone()));
    let (port, mut shown) = folder.witness(&bench, false, rustls::ALL_VERSIONS).await;
    let mut request = with(format!("https://{HOST}:{port}/"), vec![certificate]);
    let written = std::fs::metadata(&path).unwrap().modified().unwrap();
    let date = |at| {
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(at).unwrap();
    };
    for count in 0..100 {
        bench.send(&request).await.unwrap();
        assert_eq!(next(&mut shown).await.0, identity.chain);
        if count == 0 {
            std::fs::write(&path, vec![b'x'; pfx.len()]).unwrap();
            date(written);
        }
    }

    // Même fichier, autre phrase de passe : la clé ouverte ne sert pas à qui ne l'a pas.
    request.certificates[0].passphrase = Secret::new("devinette");
    let guessed = bench.failure(&request).await;
    request.certificates[0].passphrase = Secret::new(PHRASE);
    date(written + std::time::Duration::from_secs(60));
    let replaced = bench.failure(&request).await;

    for error in [guessed, replaced] {
        assert_eq!(error.code, Code::NetCertificateFormat);
    }
    std::fs::write(&path, &pfx).unwrap();
    request.certificates[0].passphrase = Secret::new("devinette");
    let error = bench.failure(&request).await;
    assert_eq!(error.code, Code::NetPassphraseWrong);
}

/// Nom, contenu et code attendu. `None` : pas de fichier.
type Unusable = (&'static str, Option<Vec<u8>>, &'static str);

/// Le même fichier, dont le seul contrôle d'intégrité demanderait un tour de trop.
fn costly(pfx: &[u8]) -> Vec<u8> {
    let mut pfx = pkcs12::Pfx::from_der(pfx).unwrap();
    pfx.mac_data.as_mut().unwrap().iterations = i32::try_from(MAX_COST).unwrap() + 1;
    pfx.to_der().unwrap()
}

fn unusable(folder: &Folder) -> Vec<Unusable> {
    let identity = folder.identity("Alice");
    let (chain, key) = (identity.chain_pem(), identity.key_pem());
    let foreign = folder.identity("Bob").key_pem();
    let pfx = identity.pfx(PHRASE, Encryption::PbeWithShaAnd3KeyTripleDesCbc);
    let old = "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\
        DEK-Info: AES-128-CBC,00\n\nAAAA\n-----END RSA PRIVATE KEY-----\n";
    let ssh = pem("OPENSSH PRIVATE KEY", b"openssh-key-v1");
    let huge = " ".repeat(4 * 1024 * 1024 + 1);
    let damaged = pem("CERTIFICATE", b"abc");
    // Un serveur le refuserait sans dire pourquoi.
    let trailing = pem("CERTIFICATE", &[&identity.chain[0][..], b"\n"].concat());
    let text = |name, text: &str, code| (name, Some(text.as_bytes().to_vec()), code);
    vec![
        ("absent.pem", None, "net.certificate_file"),
        text("enorme.pem", &huge, "net.certificate_file"),
        text("vide.pem", "", "net.certificate_missing"),
        text("cle.pem", &key, "net.certificate_missing"),
        text("texte.pem", "bonjour", "net.certificate_format"),
        text("abime.pem", &damaged, "net.certificate_format"),
        text("suivi.pem", &(trailing + &key), "net.certificate_format"),
        text("sans-cle.pem", &chain, "net.key_missing"),
        text("autre.pem", &(chain.clone() + &foreign), "net.key_mismatch"),
        text("ancien.pem", &(chain.clone() + old), "net.key_format"),
        text("ssh.pem", &(chain.clone() + &ssh), "net.key_format"),
        text("vide.pfx", "", "net.certificate_format"),
        text("texte.pfx", "bonjour", "net.certificate_format"),
        (
            "coupe.pfx",
            Some(pfx[..pfx.len() / 2].to_vec()),
            "net.certificate_format",
        ),
        ("cher.pfx", Some(costly(&pfx)), "net.certificate_format"),
        ("faux.pfx", Some(pfx.clone()), "net.passphrase_wrong"),
        ("muet.pfx", Some(pfx), "net.passphrase_missing"),
    ]
}

/// Chaque fichier inutilisable est nommé avec sa raison, et personne n'est contacté, pas même le proxy.
#[tokio::test]
async fn unusable_files_are_named_before_any_contact() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let contacts = Arc::new(AtomicUsize::new(0));
    let count = contacts.clone();
    let port = serve(move |_| {
        count.fetch_add(1, Ordering::Relaxed);
        async {}
    });
    let port = port.await;
    let (plain, _) = answering(|_| OK.into()).await;
    for (name, content, expected) in unusable(&folder) {
        let path = folder.root.path().join(name);
        if let Some(content) = content {
            folder.file(name, content);
        }
        let mut certificate = match name.ends_with(".pfx") {
            true => certificate_for(HOST, CertificateFiles::Pkcs12(path.clone())),
            false => one_file(HOST, &path),
        };
        match name {
            "faux.pfx" => certificate.passphrase = Secret::new(SENTINEL),
            "muet.pfx" => certificate.passphrase = Secret::new(""),
            _ => {}
        }
        for proxy in [Proxy::Off, proxy_at(ProxyKind::Http, port)] {
            let url = format!("https://{HOST}:{port}/");
            let mut request = with(url, vec![certificate.clone()]);
            request.proxy = proxy;

            let error = bench.failure(&request).await;

            let expected = format!("{expected} path={}", path.display());
            assert_eq!(error.to_string(), expected);
        }
        // En clair, aucun certificat ne sert : son fichier n'est pas lu.
        let request = with(format!("http://{HOST}:{plain}/"), vec![certificate]);
        bench.send(&request).await.unwrap();
    }
    assert_eq!(contacts.load(Ordering::Relaxed), 0);
}

/// Une clé en binaire n'est pas « aucune clé », et le certificat seul n'est pas une clé.
#[tokio::test]
async fn a_binary_key_is_told_apart_from_no_key() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let identity = folder.identity("Alice");
    let certificate = folder.file("a.crt", identity.chain_pem());
    let kdf = Kdf::Pbkdf2(Pbkdf2Params::hmac_sha256(2_048, &[0; 8]).unwrap());
    let locked = locked_key(kdf);
    for (name, content, expected) in [
        ("cle.der", identity.key.secret_der(), "net.key_format"),
        ("chiffree.der", &locked, "net.key_format"),
        ("certificat.cer", &identity.chain[0], "net.key_missing"),
        ("texte.key", b"bonjour", "net.key_missing"),
    ] {
        let files = CertificateFiles::Pem {
            certificate: certificate.clone(),
            key: folder.file(name, content),
        };
        let request = with(
            "https://serveur.test:9/",
            vec![certificate_for(HOST, files)],
        );

        let error = bench.failure(&request).await;

        assert_eq!(error.code.as_str(), expected, "{name}");
    }
}

/// PKCS#8 chiffré, dont le contenu ne s'ouvre avec aucune phrase de passe : le découvrir coûte ce que dit `kdf`.
fn locked_key(kdf: Kdf) -> Vec<u8> {
    let encryption = pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] };
    let parameters = pbes2::Parameters { kdf, encryption };
    let locked = EncryptedPrivateKeyInfoRef {
        encryption_algorithm: EncryptionScheme::Pbes2(parameters),
        encrypted_data: OctetStringRef::new(&[0; 32]).unwrap(),
    };
    locked.to_der().unwrap()
}

/// Ouvrir la clé n'est pas une phase de la connexion : personne n'a encore été contacté.
#[tokio::test]
async fn a_time_limit_reached_while_a_key_opens_says_so() {
    let (bench, folder) = (Bench::new(), Folder::new());
    // Cent fois la limite au moins, même sur une machine rapide.
    let kdf = Kdf::Pbkdf2(Pbkdf2Params::hmac_sha256(200_000, &[0; 8]).unwrap());
    let key = pem("ENCRYPTED PRIVATE KEY", &locked_key(kdf));
    let file = folder.file("a.pem", folder.identity("Alice").chain_pem() + &key);
    let mut request = with("https://serveur.test:9/", vec![one_file(HOST, &file)]);
    request.settings.timeout = Some(std::time::Duration::from_millis(1));

    let error = bench.failure(&request).await;

    assert_eq!(error.to_string(), "net.timeout_certificate seconds=0.001");
}

/// Un fichier choisit ce que coûte sa phrase de passe : les réglages d'usage passent, pas ceux qui occuperaient la
/// machine.
#[test]
fn a_key_that_would_cost_too_much_to_open_is_refused() {
    let salt = Salt::new([0; 8]).unwrap();
    let rounds = |rounds| Kdf::Pbkdf2(Pbkdf2Params::hmac_sha256(rounds, &[0; 8]).unwrap());
    let scrypt = |cost_parameter, parallelization| {
        Kdf::Scrypt(ScryptParams {
            salt,
            cost_parameter,
            block_size: 8,
            parallelization,
            key_length: None,
        })
    };
    for (kdf, expected) in [
        (rounds(2_048), true),
        (rounds(10_000_000), true),
        (rounds(10_000_001), false),
        (scrypt(1 << 14, 1), true),
        (scrypt(1 << 14, 17), true),
        (scrypt(1 << 18, 2), true),
        (scrypt(1 << 18, 3), false),
        (scrypt(1 << 19, 1), false),
        (scrypt(1 << 60, 1), false),
    ] {
        let shown = format!("{kdf:?}");
        let encryption = pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] };
        let parameters = pbes2::Parameters { kdf, encryption };
        let cost = cost(&EncryptionScheme::Pbes2(parameters));
        let is_accepted = cost.is_some_and(|cost| cost <= MAX_COST);
        assert_eq!(is_accepted, expected, "{shown}");
    }
}

/// L'erreur d'un fichier refusé à la résolution attend que son certificat doive servir.
#[tokio::test]
async fn a_refusal_kept_from_the_resolution_stops_only_its_own_host() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (port, _shown) = folder.witness(&bench, true, rustls::ALL_VERSIONS).await;
    let path = ("path", "ailleurs.pem".to_owned());
    let refused = ClientCertificate {
        domain: "autre.test".to_owned(),
        files: Err(Error::new(Code::RequestFileOutside, [path])),
        passphrase: Secret::new(""),
    };
    let request = |host: &str| with(format!("https://{host}:{port}/"), vec![refused.clone()]);

    bench.send(&request(HOST)).await.unwrap();
    let error = bench.failure(&request("autre.test")).await;

    assert_eq!(error.to_string(), "request.file_outside path=ailleurs.pem");
}

fn proxy_at(kind: ProxyKind, port: u16) -> Proxy {
    Proxy::Manual(ManualProxy {
        kind,
        host: "proxy.test".to_owned(),
        port,
        credentials: None,
        method: ProxyMethod::Basic,
        is_host_secret: false,
        bypass: Vec::new(),
    })
}

/// Absent ou d'une autre autorité : la raison se dit, que l'alerte arrive pendant la négociation (TLS 1.2) ou après.
#[tokio::test]
async fn a_missing_and_a_refused_certificate_are_told_apart() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let elsewhere = Folder::of("Filiale");
    let (foreign, print) = elsewhere.issue("Intrus", HOST);
    for (version, alpn) in [(&TLS12, "http/1.1"), (&TLS13, "http/1.1"), (&TLS13, "h2")] {
        let own = bench.authority.identity(&[HOST]);
        let client = check(folder.company.certificate(), false);
        let tls = accepting(own, &[alpn], Some(client), &[version]);
        let (port, _received) = negotiating(tls, http::Response::new(Vec::new())).await;
        let url = format!("https://{HOST}:{port}/");
        // Répété : l'alerte du serveur et notre envoi se croisent.
        for _ in 0..20 {
            let missing = bench.failure(&get(&url)).await;
            let refused = bench.failure(&with(&url, vec![foreign.clone()])).await;

            let expected = format!("net.tls_client_certificate host={HOST}");
            assert_eq!(missing.to_string(), expected, "{version:?} {alpn}");
            let expected = format!(
                "net.tls_client_refused fingerprint={print} host={HOST} reason=UnknownCA subject=CN=Intrus"
            );
            assert_eq!(refused.to_string(), expected, "{version:?} {alpn}");
        }
    }
}

/// Le proxy HTTPS et le serveur demandent chacun le leur, et reçoivent chacun le leur.
#[tokio::test]
async fn an_https_proxy_and_the_server_each_get_their_own_certificate() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (for_server, server_print) = folder.issue("Alice", HOST);
    let (for_proxy, proxy_print) = folder.issue("Poste 12", "proxy.test");
    let (server, mut shown) = folder.witness(&bench, false, rustls::ALL_VERSIONS).await;
    for version in VERSIONS {
        let own = bench.authority.identity(&["proxy.test"]);
        let client = check(folder.company.certificate(), false);
        let tls = accepting(own, &["http/1.1"], Some(client), &[version]);
        let (port, _asked) = http_proxy(server, Some(tls)).await;
        let both = vec![for_server.clone(), for_proxy.clone()];
        let mut request = with(format!("https://{HOST}/"), both);
        request.proxy = proxy_at(ProxyKind::Https, port);

        let exchange = bench.send(&request).await.unwrap();
        request.certificates.pop();
        let without = bench.failure(&request).await;
        request.url = format!("http://{HOST}/");
        let plain = bench.failure(&request).await;

        assert_eq!(presented(&exchange), Some(server_print.as_str()));
        let to_proxy = &exchange.hops[0].proxy_client;
        assert!(matches!(to_proxy, ClientAuth::Sent(one) if one.fingerprint == proxy_print));
        assert_eq!(fingerprint(&next(&mut shown).await.0[0]), server_print);
        for error in [without, plain] {
            let expected = "net.tls_client_certificate host=proxy.test";
            assert_eq!(error.to_string(), expected, "{version:?}");
        }
    }
}

#[tokio::test]
async fn a_certificate_goes_through_every_kind_of_tunnel() {
    let (bench, folder) = (Bench::new(), Folder::new());
    let (own, print) = folder.issue("Alice", HOST);
    let (server, mut shown) = folder.witness(&bench, false, rustls::ALL_VERSIONS).await;
    let (http, mut asked) = http_proxy(server, None).await;
    let (socks, _) = servers::socks_proxy(server, None, 0).await;
    for (kind, port) in [(ProxyKind::Http, http), (ProxyKind::Socks5, socks)] {
        let mut request = with(format!("https://{HOST}/"), vec![own.clone()]);
        request.proxy = proxy_at(kind, port);

        let exchange = bench.send(&request).await.unwrap();

        assert_eq!(presented(&exchange), Some(print.as_str()));
        assert_eq!(fingerprint(&next(&mut shown).await.0[0]), print);
    }
    assert!(
        next(&mut asked)
            .await
            .starts_with("CONNECT serveur.test:443 ")
    );
}
