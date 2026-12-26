//! Autorité ajoutée à celles du système, ou à leur place.

use super::*;
use pki::{Identity, pem, self_signed};
use servers::{accepting, acceptor, http_proxy, secure, secure_with};
use std::path::Path;

const HOST: &str = "serveur.test";

/// Client qui se fie à ce fichier, en plus du système ou à sa place.
fn trusting(file: &Path, replaces_system: bool) -> Result<Bench> {
    Bench::with(|options| {
        options.authority = Some(crate::net::Authority {
            file: file.to_owned(),
            replaces_system,
        });
    })
}

struct Company {
    folder: TempDir,
    root: pki::Authority,
    office: pki::Authority,
}

impl Company {
    fn new() -> Self {
        let root = pki::Authority::new("Entreprise");
        Self {
            folder: tempfile::tempdir().unwrap(),
            office: root.intermediate("Bureau"),
            root,
        }
    }

    fn file(&self, name: &str, content: impl AsRef<[u8]>) -> std::path::PathBuf {
        let path = self.folder.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }
}

fn block(authority: &pki::Authority) -> String {
    pem("CERTIFICATE", &authority.certificate())
}

/// Un serveur bien réglé envoie son intermédiaire.
fn complete(office: &pki::Authority) -> Identity {
    let mut identity = office.identity(&[HOST]);
    identity.chain.push(office.certificate());
    identity
}

async fn reaches(bench: &Bench, identity: Identity) -> Result<u16> {
    let (port, _received) = secure(identity).await;
    let sent = bench.send(&get(format!("https://{HOST}:{port}/"))).await;
    sent.map(|exchange| exchange.response.head.status)
}

#[tokio::test]
async fn an_added_authority_counts_with_those_of_the_system_or_alone() {
    let company = Company::new();
    let other = pki::Authority::new("Filiale");
    let several = format!("Racine :\r\n{}\n{}", block(&other), block(&company.root));
    for file in [
        company.file("une.pem", block(&company.root)),
        company.file("plusieurs.crt", several),
        company.file("binaire.cer", company.root.certificate()),
    ] {
        for replaces_system in [false, true] {
            let bench = trusting(&file, replaces_system).unwrap();

            let added = reaches(&bench, complete(&company.office)).await;
            let system = reaches(&bench, bench.authority.identity(&[HOST])).await;

            assert_eq!(added.unwrap(), 200, "{}", file.display());
            let refused = system.err().map(|error| error.code);
            let expected = replaces_system.then_some(Code::NetTlsUnknownIssuer);
            assert_eq!(refused, expected, "{}", file.display());
        }
    }
}

/// Le serveur n'envoie pas son intermédiaire : l'ajouter, seul ou avec la racine, dépanne.
#[tokio::test]
async fn an_added_intermediate_completes_the_chain_of_a_forgetful_server() {
    let company = Company::new();
    let both = block(&company.office) + &block(&company.root);
    for (name, text) in [("bureau.pem", block(&company.office)), ("deux.pem", both)] {
        let file = company.file(name, text);
        for replaces_system in [false, true] {
            let bench = trusting(&file, replaces_system).unwrap();
            let reached = reaches(&bench, company.office.identity(&[HOST])).await;
            assert_eq!(reached.unwrap(), 200, "{name} {replaces_system}");
        }
    }
}

/// Un serveur peut être sa propre autorité (`openssl req -x509 -addext subjectAltName=…`) : ajouter son certificat suffit.
/// Son nom et ses dates comptent toujours.
#[tokio::test]
async fn a_server_that_is_its_own_authority_can_be_added() {
    let company = Company::new();
    let cases: [(&str, fn(&mut _), _); 4] = [
        (HOST, |_| {}, None),
        ("autre.test", |_| {}, Some(Code::NetTlsWrongName)),
        (
            HOST,
            |params: &mut rcgen::CertificateParams| {
                params.not_after = rcgen::date_time_ymd(2020, 2, 1);
            },
            Some(Code::NetTlsExpired),
        ),
        (
            HOST,
            |params: &mut rcgen::CertificateParams| {
                params.not_before = rcgen::date_time_ymd(2090, 2, 1);
            },
            Some(Code::NetTlsNotYetValid),
        ),
    ];
    for (name, change, expected) in cases {
        let own = || {
            pki::self_signed_with(name, |params| {
                params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
                change(params);
            })
        };
        for replaces_system in [false, true] {
            let identity = own();
            let file = company.file("serveur.pem", identity.chain_pem());
            let bench = trusting(&file, replaces_system).unwrap();

            let trusted = reaches(&bench, identity).await;
            let another = reaches(&bench, own()).await;

            assert_eq!(trusted.err().map(|error| error.code), expected, "{name}");
            // Même nom, autre clé : ce n'est pas lui.
            assert!(another.is_err());
        }
    }
}

/// Montrer le certificat ajouté, ou une chaîne qui y mène, ne suffit pas : seule la signature de la négociation prouve que
/// le serveur en a la clé, et chaque version de TLS a la sienne.
#[tokio::test]
async fn an_added_authority_does_not_excuse_a_missing_key() {
    let company = Company::new();
    let own = pki::self_signed_with(HOST, |params| {
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    });
    let file = company.file("deux.pem", own.chain_pem() + &block(&company.root));
    for replaces_system in [false, true] {
        let bench = trusting(&file, replaces_system).unwrap();
        for chain in [own.chain.clone(), complete(&company.office).chain] {
            for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
                let chain = chain.clone();
                let thief = Identity {
                    chain,
                    ..self_signed(HOST)
                };
                let tls = accepting(thief, &["http/1.1"], None, &[version]);
                let (port, _received) = secure_with(tls).await;

                let error = bench.failure(&get(format!("https://{HOST}:{port}/"))).await;

                assert_eq!(error.code, Code::NetTlsCertificate, "{version:?}");
            }
        }
    }
}

/// `openssl req -x509` tout court n'écrit que le nom du titulaire, que TLS ne lit plus. Le dire d'emblée : ajouter ce
/// certificat n'y changerait rien.
#[tokio::test]
async fn a_certificate_that_names_no_server_says_so() {
    let company = Company::new();
    let own = || {
        pki::self_signed_with(HOST, |params| {
            params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
            params.subject_alt_names.clear();
        })
    };
    let added = own();
    let text = added.chain_pem() + &block(&company.root);
    let file = company.file("deux.pem", text);
    let alone = trusting(&file, true).unwrap();
    let signed = |names| {
        let change = |params: &mut rcgen::CertificateParams| params.subject_alt_names = names;
        company.root.identity_with(&[HOST], change)
    };
    let mail = rcgen::SanType::Rfc822Name("a@serveur.test".try_into().unwrap());
    for (bench, identity) in [
        (&Bench::new(), own()),
        (&alone, added),
        (&alone, signed(vec![])),
        (&alone, signed(vec![mail])),
    ] {
        let error = reaches(bench, identity).await.err().unwrap();

        assert_eq!(error.code.as_str(), "net.tls_no_name");
        assert_eq!(error.params["subject"], "CN=serveur.test");
        assert_eq!(error.params["host"], HOST);
    }
    // Windows, quand il juge lui-même, se contente encore du nom du titulaire.
    let with_system = trusting(&file, false).unwrap();
    let judged = reaches(&with_system, signed(vec![])).await;
    let refused = judged.err().map(|error| error.code);
    assert_eq!(refused, (!cfg!(windows)).then_some(Code::NetTlsNoName));
}

/// « Ajoutez-le » n'est dit que d'un certificat dont l'ajout sera accepté.
#[tokio::test]
async fn the_advice_given_for_a_self_signed_certificate_can_be_followed() {
    use rcgen::{BasicConstraints, IsCa, KeyUsagePurpose};
    let (bench, company) = (Bench::new(), Company::new());
    let authority = IsCa::Ca(BasicConstraints::Unconstrained);
    for (is_ca, usage, can_be_added) in [
        (authority, None, true),
        (authority, Some(KeyUsagePurpose::KeyCertSign), true),
        (authority, Some(KeyUsagePurpose::DigitalSignature), false),
        (IsCa::ExplicitNoCa, None, false),
        // Ce que fait `New-SelfSignedCertificate`.
        (IsCa::NoCa, None, false),
    ] {
        let identity = pki::self_signed_with(HOST, |params| {
            params.is_ca = is_ca;
            params.key_usages = usage.into_iter().collect();
        });
        let file = company.file("serveur.pem", identity.chain_pem());

        let refused = reaches(&bench, identity).await.err().unwrap();
        let added = trusting(&file, false).err().map(|error| error.code);

        let (advice, expected) = match can_be_added {
            true => ("net.tls_own_authority", None),
            false => ("net.tls_self_signed", Some(Code::NetNotAuthority)),
        };
        assert_eq!(refused.code.as_str(), advice, "{is_ca:?} {usage:?}");
        assert_eq!(refused.params["subject"], "CN=serveur.test");
        assert_eq!(added, expected, "{is_ca:?} {usage:?}");
    }
}

/// Un défaut reste un défaut, même sous une autorité ajoutée.
#[tokio::test]
async fn an_added_authority_excuses_no_other_defect() {
    let company = Company::new();
    let file = company.file("une.pem", block(&company.root));
    let old = rcgen::date_time_ymd(2020, 2, 1);
    for replaces_system in [false, true] {
        let bench = trusting(&file, replaces_system).unwrap();
        let late = company
            .root
            .identity_with(&[HOST], |params| params.not_after = old);
        for (identity, expected) in [
            (late, Code::NetTlsExpired),
            (
                company.root.identity(&["autre.test"]),
                Code::NetTlsWrongName,
            ),
            (
                pki::Authority::new("Intrus").identity(&[HOST]),
                Code::NetTlsUnknownIssuer,
            ),
            (self_signed(HOST), Code::NetTlsSelfSigned),
        ] {
            let refused = reaches(&bench, identity).await.err().unwrap();
            assert_eq!(refused.code, expected, "{replaces_system}");
        }
    }
}

/// Le proxy HTTPS est jugé comme un serveur.
#[tokio::test]
async fn an_added_authority_counts_for_an_https_proxy_too() {
    let company = Company::new();
    let file = company.file("une.pem", block(&company.root));
    for (replaces_system, is_added, expected) in [
        (false, true, None),
        (true, true, None),
        (true, false, Some("proxy.test")),
    ] {
        let bench = trusting(&file, replaces_system).unwrap();
        let issuer = if is_added {
            &company.root
        } else {
            &bench.authority
        };
        let tls = acceptor(issuer.identity(&["proxy.test"]), &["http/1.1"], None);
        let (server, _received) = secure(company.root.identity(&[HOST])).await;
        let (port, _asked) = http_proxy(server, Some(tls)).await;
        let mut request = get(format!("https://{HOST}/"));
        request.proxy = proxies::proxy(crate::request::ProxyKind::Https, port, None);

        let refused = bench.send(&request).await.err();

        let host = refused.as_ref().map(|error| error.params["host"].as_str());
        assert_eq!(host, expected);
    }
}

/// Autorité que notre lecteur accepte et que webpki refuse : son algorithme de signature, écrit à deux endroits, y devient
/// ecdsa-with-SHA256 au premier.
fn contradictory(root: &[u8]) -> Vec<u8> {
    const SHA384: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
    let at = root.windows(8).position(|bytes| bytes == SHA384).unwrap();
    [&root[..at + 7], &[0x02], &root[at + 8..]].concat()
}

/// Nom, contenu et code attendu.
fn unusable(company: &Company) -> [(&'static str, Vec<u8>, &'static str); 10] {
    let leaf = company.root.identity(&[HOST]);
    let root = company.root.certificate();
    let mixed = block(&company.root) + &leaf.chain_pem();
    let (missing, format) = ("net.certificate_missing", "net.certificate_format");
    [
        ("vide.pem", vec![], missing),
        ("cle.pem", leaf.key_pem().into(), missing),
        ("texte.pem", b"bonjour".to_vec(), format),
        ("serveur.pem", leaf.chain_pem().into(), "net.not_authority"),
        ("serveur.cer", leaf.chain[0].to_vec(), "net.not_authority"),
        ("melange.pem", mixed.into(), "net.not_authority"),
        ("suivi.cer", [&root[..], b"\n"].concat(), format),
        ("deux.cer", [&root[..], &root].concat(), format),
        ("contredit.cer", contradictory(&root), format),
        ("chaine.p7b", pem("PKCS7", b"chaine").into(), format),
    ]
}

/// Refusé en construisant le client, donc avant tout contact.
#[test]
fn an_unusable_authority_is_named() {
    let company = Company::new();
    let refusal = |path: &Path, replaces_system| {
        let refused = trusting(path, replaces_system).err();
        refused.unwrap_or_else(|| panic!("{} accepté", path.display()))
    };
    for (name, content, expected) in unusable(&company) {
        let path = company.file(name, content);
        for replaces_system in [false, true] {
            let error = refusal(&path, replaces_system);
            let mut shown = format!("{expected} path={}", path.display());
            if expected == "net.not_authority" {
                shown.push_str(" subject=CN=serveur.test");
            }
            assert_eq!(error.to_string(), shown);
        }
    }
    for path in [
        company.folder.path().join("absente.pem"),
        company.folder.path().to_owned(),
    ] {
        let error = refusal(&path, false);
        let shown = format!("net.certificate_file path={}", path.display());
        assert_eq!(error.to_string(), shown);
    }
}
