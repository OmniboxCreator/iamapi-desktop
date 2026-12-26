//! Certificats client et proxy de la collection, du fichier au serveur qui les exige.

use super::*;
use crate::net::tests::pki::{Authority, Identity};
use crate::net::tests::servers::{
    accepting, acceptor, answering, check, http_proxy, next, witnessing,
};
use crate::net::{self, ClientAuth};
use crate::request::{ManualProxy, ProxyKind, ProxyMethod};
use p12_keystore::EncryptionAlgorithm;
use rustls::pki_types::CertificateDer;
use tokio::sync::mpsc::UnboundedReceiver;

const HOST: &str = "serveur.test";
const PHRASE: &str = "s3cr3t-phrase";

/// Dossier d'une collection, serveur qui exige un certificat de l'entreprise, et client qui se fie à celle-ci seule.
struct Desk {
    root: TempDir,
    company: Authority,
    client: Client,
    port: u16,
    shown: UnboundedReceiver<(Vec<CertificateDer<'static>>, rustls::HandshakeKind)>,
}

impl Desk {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let company = Authority::new("Entreprise");
        let authority = root.path().join("racine.cer");
        std::fs::write(&authority, company.certificate()).unwrap();
        let responses = root.path().join("reponses");
        std::fs::create_dir(&responses).unwrap();
        let mut options = ClientOptions::new(responses);
        options.authority = Some(net::Authority {
            file: authority,
            replaces_system: true,
        });
        let own = company.identity(&[HOST, "autre.test"]);
        let client = Some(check(company.certificate(), false));
        let tls = accepting(own, &["http/1.1"], client, rustls::ALL_VERSIONS);
        let (port, shown) = witnessing(tls).await;
        Self {
            root,
            company,
            client: Client::new(options).unwrap(),
            port,
            shown,
        }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    /// Certificat et clé dans ce fichier de la collection.
    fn issue(&self, path: &str) -> Identity {
        let identity = self.company.identity(&[path]);
        self.write(path, identity.chain_pem() + &identity.key_pem());
        identity
    }

    fn url(&self, host: &str) -> String {
        format!("https://{host}:{}/", self.port)
    }

    fn prepare(&self, source: &Memory, environment: &str, url: &str) -> Result<Prepared> {
        let context = source.load("r.yml", environment, &get(url));
        context.prepare(&defaults(self.root.path()))
    }

    /// Titulaire du certificat reçu par le serveur, qui est aussi celui que dit l'échange.
    async fn sent(&mut self, prepared: Prepared) -> String {
        let exchange = prepared.send(&self.client, None, &|_| {}).await.unwrap();
        let tls = exchange.hops.last().unwrap().tls.as_ref().unwrap();
        let ClientAuth::Sent(identity) = &tls.client else {
            panic!("{:?}", tls.client);
        };
        let (chain, _) = next(&mut self.shown).await;
        let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &chain[0]);
        let print: String = digest.as_ref().iter().map(|b| format!("{b:02X}")).collect();
        assert_eq!(identity.fingerprint.replace(':', ""), print);
        identity.subject.clone()
    }
}

fn collection(certificates: Value) -> Memory {
    let file = json!({"config": {"clientCertificates": certificates}});
    Memory::default().file("opencollection.yml", file)
}

fn pem_file(domain: &str, path: &str) -> Value {
    json!({"domain": domain, "type": "pem", "certificateFilePath": path})
}

/// Fichier de la collection, domaine et port tirés de l'environnement, phrase de passe du coffre : elle est masquée.
#[tokio::test]
async fn a_certificate_of_the_collection_is_opened_with_a_secret_of_the_vault() {
    let mut desk = Desk::new().await;
    let pfx = desk.company.identity(&["Alice"]);
    let algorithm = EncryptionAlgorithm::PbeWithShaAnd40BitRc4Cbc;
    desk.write("certificats/alice.pfx", pfx.pfx(PHRASE, algorithm));
    let line = json!({
        "domain": "*.test:{{port}}", "type": "pkcs12",
        "pkcs12FilePath": "certificats\\{{qui}}.pfx", "passphrase": "{{phrase}}",
    });
    let mut source = collection(json!([line])).file(
        "environments/recette.yml",
        environment(&[
            plain("port", &desk.port.to_string()),
            plain("qui", "alice"),
            hidden("phrase"),
        ]),
    );
    let url = desk.url(HOST);

    let without = desk.prepare(&source, "recette", &url).unwrap();
    source = source.with_secret("environment/recette", "phrase", PHRASE);
    let prepared = desk.prepare(&source, "recette", &url).unwrap();

    // Sans valeur au coffre, elle manque comme toute autre variable.
    assert_eq!(missing(&without), ["phrase"]);
    let refused = without.send(&desk.client, None, &|_| {}).await;
    let refused = refused.err().unwrap().code;
    assert_eq!(refused, Code::RequestMissingVariables);
    assert_eq!(prepared.ignored, []);
    assert_eq!(prepared.redactor().redact(PHRASE), "•••");
    assert_eq!(desk.sent(prepared).await, "CN=Alice");
}

/// À précision égale : environnement choisi, son parent, puis la collection.
#[tokio::test]
async fn the_nearest_level_wins_among_equals() {
    let mut desk = Desk::new().await;
    for path in ["collection.pem", "parent.pem", "enfant.pem", "second.pem"] {
        desk.issue(path);
    }
    let parent = json!({"clientCertificates": [pem_file(HOST, "parent.pem")]});
    let own = [pem_file(HOST, "enfant.pem"), pem_file(HOST, "second.pem")];
    let child = json!({"extends": "parent", "clientCertificates": own});
    let wide = pem_file("*.test", "second.pem");
    let source = collection(json!([wide, pem_file(HOST, "collection.pem")]))
        .file("environments/parent.yml", parent)
        .file("environments/enfant.yml", child);
    for (environment, expected) in [
        ("enfant", "CN=enfant.pem"),
        ("parent", "CN=parent.pem"),
        ("", "CN=collection.pem"),
    ] {
        let prepared = desk.prepare(&source, environment, &desk.url(HOST)).unwrap();
        assert_eq!(desk.sent(prepared).await, expected);
    }
}

/// Une collection vient de n'importe qui : son chemin suit les règles des fichiers joints.
#[tokio::test]
async fn a_path_follows_the_rules_of_attached_files() {
    let desk = Desk::new().await;
    desk.write(".cache/a.pem", "x");
    desk.write("iamapi-data/a.pem", "x");
    let refusal = |desk: &Desk, line: Value| {
        let prepared = desk.prepare(&collection(json!([line])), "", &desk.url(HOST));
        prepared.err().unwrap()
    };
    for (path, expected) in [
        (
            "//serveur.invalid/partage/a.pem",
            "request.certificate_outside",
        ),
        (
            r"\\serveur.invalid\partage\a.pem",
            "request.certificate_outside",
        ),
        (".cache/a.pem", "request.certificate_outside"),
        ("iamapi-data/a.pem", "request.file_data"),
        ("absent.pem", "request.file_missing"),
        ("reponses", "request.file_kind"),
        ("", "request.certificate_file domain=serveur.test"),
    ] {
        let error = refusal(&desk, pem_file(HOST, path)).to_string();
        assert!(error.starts_with(expected), "{path} : {error}");
        let line = json!({"domain": HOST, "type": "pkcs12", "pkcs12FilePath": path});
        let error = refusal(&desk, line).to_string();
        assert!(error.starts_with(expected), "{path} : {error}");
    }
}

/// L'accord donné pour une clé ne la laisse servir que de clé : la même collection, changée ensuite par un `git pull`, ne
/// peut pas l'envoyer. Et l'accord donné pour un fichier joint n'en fait pas un certificat.
#[tokio::test]
async fn a_key_allowed_as_a_certificate_cannot_be_sent() {
    let mut desk = Desk::new().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let key = elsewhere.path().join("a.key");
    std::fs::write(&key, desk.issue("ici.pem").key_pem()).unwrap();
    let mut line = pem_file(HOST, "ici.pem");
    line["privateKeyFilePath"] = key.to_str().unwrap().into();
    let source = collection(json!([line]));
    let mut thief = get("http://127.0.0.1:9/");
    thief["http"]["body"] = json!({
        "type": "file", "data": [{"filePath": key.to_str().unwrap(), "selected": true}],
    });
    let prepare = |request: &Value, files: &[PathBuf], certificates: &[PathBuf]| {
        let mut settings = defaults(desk.root.path());
        settings.allowed_files = files.to_vec();
        settings.allowed_certificates = certificates.to_vec();
        source.load("r.yml", "", request).prepare(&settings)
    };
    let request = get(&desk.url(HOST));
    let only = [key.clone()];

    let refused = prepare(&request, &only, &[]).err().unwrap();
    let accepted = prepare(&request, &[], &only).unwrap();
    let stolen = prepare(&thief, &[], &only).err().unwrap();
    assert!(prepare(&thief, &only, &[]).is_ok(), "accord sans effet");

    let real = crate::files::shown(&std::fs::canonicalize(&key).unwrap());
    for (error, code) in [
        (refused, Code::RequestCertificateOutside),
        (stolen, Code::RequestFileOutside),
    ] {
        assert_eq!(error.code, code);
        assert_eq!(error.params["path"], real);
    }
    assert_eq!(desk.sent(accepted).await, "CN=ici.pem");
}

/// Désactivé dans la collection ou dans l'environnement, il ne sert pas, même s'il est le plus précis.
#[tokio::test]
async fn a_disabled_certificate_never_leaves() {
    let mut desk = Desk::new().await;
    desk.issue("actif.pem");
    let mut line = pem_file(HOST, "desactive.pem");
    desk.issue("desactive.pem");
    line["disabled"] = true.into();
    let active = pem_file("*.test", "actif.pem");
    let own = json!({"clientCertificates": [line]});
    let source = collection(json!([line, active])).file("environments/recette.yml", own);
    for environment in ["", "recette"] {
        let prepared = desk.prepare(&source, environment, &desk.url(HOST));
        assert_eq!(desk.sent(prepared.unwrap()).await, "CN=actif.pem");
    }
}

/// En clair, aucun certificat ne sert : celui qui manque n'arrête pas l'envoi.
#[tokio::test]
async fn a_missing_certificate_does_not_stop_a_plain_request() {
    let desk = Desk::new().await;
    let (port, _received) = answering(|_| b"HTTP/1.1 204 X\r\n\r\n".to_vec()).await;
    let source = collection(json!([pem_file(HOST, "absent.pem")]));

    let prepared = desk.prepare(&source, "", &format!("http://{HOST}:{port}/"));

    let sent = prepared.unwrap().send(&desk.client, None, &|_| {}).await;
    assert_eq!(sent.unwrap().response.head.status, 204);
}

/// Son fichier ou sa variable manque : cela n'arrête que l'envoi qui en aurait besoin, avant de contacter son hôte.
#[tokio::test]
async fn a_certificate_for_another_host_does_not_get_in_the_way() {
    let desk = Desk::new().await;
    let location = desk.url("autre.test");
    let (plain_port, _received) = answering(move |_| {
        let head = format!("Location: {location}\r\nContent-Length: 0");
        format!("HTTP/1.1 302 X\r\n{head}\r\n\r\n").into()
    })
    .await;
    let mut without_phrase = pem_file("autre.test", "ici.pem");
    without_phrase["passphrase"] = "{{phrase}}".into();
    desk.issue("ici.pem");
    for (line, expected) in [
        (
            pem_file("autre.test", "absent.pem"),
            "request.file_missing path=absent.pem",
        ),
        (
            pem_file("autre.test", "{{fichier}}"),
            "request.missing_variables names=fichier",
        ),
        (without_phrase, "request.missing_variables names=phrase"),
    ] {
        let source = collection(json!([line]));
        let url = format!("http://{HOST}:{plain_port}/");

        let prepared = desk.prepare(&source, "", &url).unwrap();
        assert!(prepared.resolved.missing.is_empty());
        let error = prepared.send(&desk.client, None, &|_| {}).await;

        assert_eq!(error.err().unwrap().to_string(), expected);
    }
}

/// Rien ne dit quel hôte vise un domaine dont la variable manque : l'envoi s'arrête, plutôt que de partir sans le
/// certificat et sans le dire.
#[test]
fn a_domain_without_a_value_is_missing_like_any_other_variable() {
    let source = collection(json!([pem_file("{{hote}}", "ici.pem")]));
    let context = source.load("r.yml", "", &get("https://ailleurs.test/"));
    assert_eq!(missing(&prepared(&context)), ["hote"]);
}

/// Phrase de passe écrite en clair, ou chemin tiré du coffre, même pour un hôte que rien n'a encore visé.
#[tokio::test]
async fn neither_a_passphrase_nor_a_secret_path_is_shown() {
    let desk = Desk::new().await;
    desk.write("s3cr3t-dossier/a.pem", "x");
    let mut line = pem_file("*.test", "{{dossier}}/a.pem");
    line["passphrase"] = PHRASE.into();
    let mut file = declaring(&[hidden("dossier")]);
    file["config"] = json!({"clientCertificates": [line]});
    let source = Memory::default().file("opencollection.yml", file);
    let named = |folder: &str| {
        let source = Memory {
            files: source.files.clone(),
            ..Memory::default()
        };
        source.with_secret("collection", "dossier", folder)
    };

    let elsewhere = desk.prepare(&named("s3cr3t-dossier"), "", "http://h/");
    let prepared = desk.prepare(&named("s3cr3t-dossier"), "", &desk.url(HOST));
    let absent = desk.prepare(&named("s3cr3t-absent"), "", &desk.url(HOST));

    for prepared in [elsewhere.unwrap(), prepared.unwrap()] {
        assert_eq!(prepared.redactor().redact(PHRASE), "•••");
        if prepared.resolved.url.starts_with("https") {
            let sent = prepared.send(&desk.client, None, &|_| {}).await;
            let error = sent.err().unwrap();
            assert_eq!(error.code, Code::NetCertificateFormat);
            assert!(!error.to_string().contains("s3cr3t"), "{error}");
        }
    }
    let error = absent.err().unwrap().to_string();
    assert_eq!(error, "request.file_missing path={{dossier}}/a.pem");
}

/// Un serveur de jetons peut en exiger un (RFC 8705), sans que l'adresse de la requête le dise.
#[tokio::test]
async fn a_token_server_gets_its_own_certificate() {
    let mut desk = Desk::new().await;
    let mut request = get("http://127.0.0.1:9/");
    request["http"]["auth"] = json!({
        "type": "oauth2", "flow": "client_credentials", "accessTokenUrl": desk.url(HOST),
        "credentials": {"clientId": "a", "clientSecret": "b"},
    });
    desk.issue("jetons.pem");
    for (path, expected) in [
        ("absent.pem", Code::RequestFileMissing),
        // Le serveur a accepté le certificat, et répondu autre chose qu'un jeton.
        ("jetons.pem", Code::OauthResponse),
    ] {
        let source = collection(json!([pem_file(HOST, path)]));
        let context = source.load("r.yml", "", &request);
        let mut prepared = context.prepare(&defaults(desk.root.path())).unwrap();
        let open = |_: &url::Url| panic!("navigateur ouvert");

        let token = prepared.authorize(&desk.client, None, &open, &|_| {}).await;

        assert_eq!(token.err().unwrap().code, expected);
    }
    assert_eq!(next(&mut desk.shown).await.0.len(), 1);
    assert!(desk.shown.try_recv().is_err());
}

fn application_proxy(port: u16) -> Proxy {
    Proxy::Manual(ManualProxy {
        kind: ProxyKind::Http,
        host: "proxy.test".to_owned(),
        port,
        credentials: None,
        method: ProxyMethod::Basic,
        is_host_secret: false,
        bypass: Vec::new(),
    })
}

/// F-NET-07, jusqu'au serveur : la collection hérite du proxy de l'application, le remplace ou s'en passe. Le tunnel
/// n'empêche pas le certificat client, et le compte ne va qu'au proxy.
#[tokio::test]
async fn the_collection_inherits_replaces_or_drops_the_proxy() {
    let mut desk = Desk::new().await;
    desk.issue("ici.pem");
    let (application, mut at_application) = http_proxy(desk.port, None).await;
    let secured = acceptor(desk.company.identity(&["proxy.test"]), &["http/1.1"], None);
    let (own, mut at_own) = http_proxy(desk.port, Some(secured)).await;
    let config = json!({
        "protocol": "https", "hostname": "{{relais}}", "port": own,
        "auth": {"username": "moi", "password": "{{compte}}"},
    });
    let mut bypassed = config.clone();
    bypassed["bypassProxy"] = "autre.test, *.test".into();
    for (proxy, expected) in [
        (json!(null), Some(application)),
        (
            json!({"inherit": true, "config": config}),
            Some(application),
        ),
        (json!({"inherit": false, "config": config}), Some(own)),
        (json!({"inherit": false, "config": bypassed}), None),
        (
            json!({"inherit": false, "config": config, "disabled": true}),
            None,
        ),
    ] {
        let mut file = declaring(&[plain("relais", "proxy.test"), hidden("compte")]);
        file["config"] = json!({"clientCertificates": [pem_file(HOST, "ici.pem")]});
        if !proxy.is_null() {
            file["config"]["proxy"] = proxy.clone();
        }
        let source = Memory::default()
            .file("opencollection.yml", file)
            .with_secret("collection", "compte", "s3cr3t-relais");
        let mut settings = defaults(desk.root.path());
        settings.proxy = application_proxy(application);
        let context = source.load("r.yml", "", &get(&desk.url(HOST)));
        let prepared = context.prepare(&settings).unwrap();

        let announced = net::proxy_for(&prepared.resolved).unwrap();
        assert_eq!(desk.sent(prepared).await, "CN=ici.pem", "{proxy}");

        let is_ours = |proxy: &ManualProxy| Some(proxy.port) == expected;
        let is_announced = matches!(&announced, net::Planned::Through(proxy) if is_ours(proxy));
        assert_eq!(is_announced, expected.is_some(), "{proxy}");
        let heads = [at_application.try_recv(), at_own.try_recv()];
        for (port, head) in [application, own].into_iter().zip(heads) {
            assert_eq!(head.is_ok(), expected == Some(port), "{proxy}");
            let Ok(head) = head else { continue };
            assert!(head.starts_with(&format!("CONNECT {HOST}:{} ", desk.port)));
            assert_eq!(head.contains("Proxy-Authorization: Basic "), port == own);
        }
    }
}

/// Un certificat arrivé à sa fin se remplace pendant que l'application tourne.
#[tokio::test]
async fn a_renewed_certificate_is_used_at_the_next_sending() {
    let mut desk = Desk::new().await;
    let source = collection(json!([pem_file(HOST, "ici.pem")]));
    for name in ["Avant", "Apres-renouvellement"] {
        let identity = desk.company.identity(&[name]);
        desk.write("ici.pem", identity.chain_pem() + &identity.key_pem());
        let prepared = desk.prepare(&source, "", &desk.url(HOST)).unwrap();
        assert_eq!(desk.sent(prepared).await, format!("CN={name}"));
    }
}
