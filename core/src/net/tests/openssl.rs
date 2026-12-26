//! Fichiers faits par OpenSSL, d'hier et d'aujourd'hui, et serveurs `openssl s_server` : ni les uns ni les autres ne
//! viennent de nos bibliothèques.

use super::*;
use crate::net::Authority;
use crate::request::CertificateFiles;
use std::io::{BufRead, BufReader, Lines, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

const HOST: &str = "serveur.test";
const PHRASE: &str = "clé à accents";
/// Hors du plan de base d'Unicode : deux unités UTF-16, que la norme des PFX ne prévoit pas et qu'OpenSSL écrit.
const PICTURE: &str = "phrase \u{1f511} clé";

/// Une autorité de version 1, comme en font encore les recettes d'OpenSSL ; un serveur ; des clients, dont chaque clé
/// est écrite de plusieurs façons.
const RECIPE: &str = r#"
set -eu
key() { openssl genpkey -algorithm "$2" -pkeyopt "$3" -out "$1.p8"; }
sign() { openssl x509 -req -in "$1.csr" -CA ca.crt -CAkey ca.p8 -set_serial "$2" -days 2 -out "$1.crt" "${@:3}"; }
key ca RSA rsa_keygen_bits:2048
# OpenSSL 3.5 n'en fait plus en version 1 que sur demande, par une option que la 3.0 ne connaît pas.
if openssl req -help 2>&1 | grep -q x509v1; then
  printf '[req]\ndistinguished_name = nom\n[nom]\n' > vide
  openssl req -x509 -x509v1 -config vide -key ca.p8 -subj /CN=Entreprise -days 2 -out ca.crt
else
  openssl req -new -key ca.p8 -subj /CN=Entreprise -out ca.csr
  openssl x509 -req -in ca.csr -signkey ca.p8 -days 2 -out ca.crt
fi
key serveur EC ec_paramgen_curve:P-256
openssl req -new -key serveur.p8 -subj /CN=serveur.test -out serveur.csr
printf subjectAltName=DNS:serveur.test > noms
sign serveur 1 -extfile noms
key rsa RSA rsa_keygen_bits:2048
key ec EC ec_paramgen_curve:P-256
key p521 EC ec_paramgen_curve:P-521
openssl genpkey -algorithm ED25519 -out ed25519.p8
for nom in rsa ec p521 ed25519; do
  openssl req -new -key $nom.p8 -subj "/CN=$nom" -out $nom.csr
  sign $nom 2
done
openssl rsa -in rsa.p8 -traditional -out rsa.pkcs1
openssl ec -in ec.p8 -out ec.sec1
openssl ec -in p521.p8 -out p521.sec1
openssl pkcs8 -topk8 -in rsa.p8 -passout "pass:$PHRASE" -out rsa.aes
openssl pkcs8 -topk8 -in rsa.p8 -passout "pass:$PHRASE" -v2 des3 -out rsa.3des
openssl pkcs8 -topk8 -in rsa.p8 -passout "pass:$PHRASE" -v2 aes256 -v2prf hmacWithSHA1 -out rsa.sha1
openssl pkcs8 -topk8 -in rsa.p8 -passout "pass:$PHRASE" -scrypt -out rsa.scrypt
openssl pkcs8 -topk8 -in rsa.p8 -passout "pass:$PHRASE" -v1 PBE-SHA1-3DES -out rsa.v1
openssl rsa -in rsa.p8 -traditional -aes128 -passout "pass:$PHRASE" -out rsa.ancienne
pfx() { openssl pkcs12 -export -inkey rsa.p8 -in rsa.crt -certfile ca.crt -passout "pass:$PHRASE" -out "$1" "${@:2}"; }
pfx moderne.pfx
pfx ancien.pfx -legacy
pfx 3des.pfx -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1
pfx cle-libre.pfx -keypbe NONE -certpbe NONE
pfx sans-controle.pfx -nomac
pfx camellia.pfx -keypbe CAMELLIA-256-CBC -certpbe CAMELLIA-256-CBC
openssl pkcs12 -export -inkey rsa.p8 -in rsa.crt -passout pass: -out sans-phrase.pfx
openssl pkcs12 -export -inkey rsa.p8 -in rsa.crt -passout "pass:$PICTURE" -out image.pfx
openssl pkcs12 -export -inkey rsa.p8 -in rsa.crt -passout "pass:$PICTURE" -legacy -out image-ancien.pfx
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:1024 -out rsa1024.p8
openssl genpkey -algorithm ED448 -out ed448.p8
openssl crl2pkcs7 -nocrl -certfile ca.crt -out chaine.p7b
openssl pkcs12 -in moderne.pfx -passin "pass:$PHRASE" -noenc -out sorti-du-pfx.pem
"#;

/// Échoue si `openssl` manque : sauté, cet essai ne prouverait rien.
fn made() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let mut bash = Command::new("bash");
    let made = bash
        .args(["-c", RECIPE])
        .envs([("PHRASE", PHRASE), ("PICTURE", PICTURE)]);
    let made = made.current_dir(folder.path()).output().unwrap();
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    folder
}

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Rend aussi ce que le serveur dit une fois son port connu. Le lire toujours : un tuyau plein ou fermé l'arrêterait.
fn listening(
    folder: &Path,
    version: &str,
    options: &[&str],
) -> (Server, Lines<BufReader<ChildStdout>>) {
    let own = ["-cert", "serveur.crt", "-key", "serveur.p8"];
    let mut child = Command::new("openssl")
        .args(["s_server", "-accept", "127.0.0.1:0", version])
        .args(own)
        .args(["-CAfile", "ca.crt"])
        .args(options)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let port = lines.find_map(|line| {
        let line = line.unwrap();
        line.strip_prefix("ACCEPT 127.0.0.1:")?.parse().ok()
    });
    let port = port.expect("s_server ne dit pas son port");
    (Server(child, port), lines)
}

/// Exige un certificat de cette autorité, et le décrit dans sa page.
fn s_server(folder: &Path, version: &str) -> Server {
    let options = ["-www", "-Verify", "3", "-verify_return_error"];
    let (server, said) = listening(folder, version, &options);
    std::thread::spawn(move || said.for_each(drop));
    server
}

/// Ne réclame un certificat qu'une fois la requête lue, en renégociant (commande `R`), comme IIS et Apache pour une
/// partie seulement d'un site.
fn renegotiating(folder: &Path) -> Server {
    let (mut server, said) = listening(folder, "-tls1_2", &[]);
    let mut commands = server.0.stdin.take().unwrap();
    std::thread::spawn(move || {
        for line in said {
            // Une ligne qui n'est pas du texte n'est pas une requête.
            if line.is_ok_and(|line| line.starts_with("GET ")) {
                commands.write_all(b"R\n").unwrap();
            }
        }
    });
    server
}

fn trusting(folder: &Path) -> Bench {
    let authority = Authority {
        file: folder.join("ca.crt"),
        replaces_system: true,
    };
    Bench::with(|options| options.authority = Some(authority)).unwrap()
}

fn request(port: u16, files: CertificateFiles, phrase: &str) -> Resolved {
    let certificate = ClientCertificate {
        domain: HOST.to_owned(),
        files: Ok(files),
        passphrase: Secret::new(phrase),
    };
    Resolved {
        certificates: vec![certificate],
        ..get(format!("https://{HOST}:{port}/"))
    }
}

fn pem(certificate: PathBuf, key: PathBuf) -> CertificateFiles {
    CertificateFiles::Pem { certificate, key }
}

/// Titulaire, fichiers et phrase de passe de tout ce qui doit s'ouvrir.
fn usable(folder: &Path) -> Vec<(&'static str, CertificateFiles, &'static str)> {
    let at = |name: &str| folder.join(name);
    let keys = [
        "rsa.p8",
        "rsa.pkcs1",
        "rsa.aes",
        "rsa.3des",
        "rsa.sha1",
        "rsa.scrypt",
        "ec.p8",
        "ec.sec1",
        "p521.p8",
        "p521.sec1",
        "ed25519.p8",
    ];
    let pairs = keys.map(|key| {
        let (name, _) = key.split_once('.').unwrap();
        (name, pem(at(&format!("{name}.crt")), at(key)), PHRASE)
    });
    let stores = [
        ("moderne", PHRASE),
        ("ancien", PHRASE),
        ("3des", PHRASE),
        ("cle-libre", PHRASE),
        ("sans-controle", PHRASE),
        ("sans-phrase", ""),
        ("image", PICTURE),
        ("image-ancien", PICTURE),
    ];
    let stores = stores.map(|(name, phrase)| {
        let file = at(&format!("{name}.pfx"));
        ("rsa", CertificateFiles::Pkcs12(file), phrase)
    });
    let text = at("sorti-du-pfx.pem");
    let text = ("rsa", pem(text.clone(), text), "");
    pairs.into_iter().chain(stores).chain([text]).collect()
}

#[tokio::test]
async fn every_file_openssl_writes_opens_a_session_with_openssl() {
    let folder = made();
    let bench = trusting(folder.path());
    let cases = usable(folder.path());
    for version in ["-tls1_2", "-tls1_3"] {
        let server = s_server(folder.path(), version);
        for (name, files, phrase) in &cases {
            let sent = bench.send(&request(server.1, files.clone(), phrase)).await;
            // En TLS 1.2, OpenSSL veut que la courbe du certificat serve aussi à l'échange de clés.
            if (version, *name) == ("-tls1_2", "p521") {
                let refused = sent.err().unwrap();
                assert_eq!(refused.code, Code::NetTlsClientRefused);
                assert_eq!(refused.params["reason"], "IllegalParameter");
                continue;
            }

            let exchange = sent.unwrap_or_else(|error| panic!("{version} {files:?} : {error}"));
            let page = String::from_utf8(content(&exchange)).unwrap();
            let mut lines = page.lines().map(|line| line.replace(' ', ""));
            let subject = format!("Subject:CN={name}");
            assert!(lines.any(|line| line == subject), "{version} {page}");
            let client = &exchange.hops[0].tls.as_ref().unwrap().client;
            let expected = format!("CN={name}");
            assert!(matches!(client, ClientAuth::Sent(one) if one.subject == expected));
        }
    }
}

#[tokio::test]
async fn what_openssl_locks_otherwise_is_refused_with_its_reason() {
    let folder = made();
    let at = |name: &str| folder.path().join(name);
    let bench = trusting(folder.path());
    let port = servers::closed_port();
    for (name, phrase, expected) in [
        ("rsa.aes", "devinette", Code::NetPassphraseWrong),
        ("rsa.aes", "", Code::NetPassphraseMissing),
        ("rsa.3des", "devinette", Code::NetPassphraseWrong),
        ("rsa.scrypt", "devinette", Code::NetPassphraseWrong),
        ("rsa.v1", PHRASE, Code::NetKeyFormat),
        ("rsa.ancienne", PHRASE, Code::NetKeyFormat),
        ("rsa1024.p8", "", Code::NetKeyType),
        ("ed448.p8", "", Code::NetKeyType),
        ("moderne.pfx", "devinette", Code::NetPassphraseWrong),
        ("ancien.pfx", "devinette", Code::NetPassphraseWrong),
        ("ancien.pfx", "", Code::NetPassphraseMissing),
        ("sans-controle.pfx", "devinette", Code::NetPassphraseWrong),
        ("camellia.pfx", PHRASE, Code::NetCertificateFormat),
    ] {
        let files = match name.ends_with(".pfx") {
            true => CertificateFiles::Pkcs12(at(name)),
            false => pem(at("rsa.crt"), at(name)),
        };
        let error = bench.failure(&request(port, files, phrase)).await;
        assert_eq!(error.code, expected, "{name}");
        assert_eq!(error.params["path"], at(name).to_str().unwrap());
    }
}

#[test]
fn a_pkcs7_chain_is_named_as_an_unsupported_format() {
    let folder = made();
    let authority = Authority {
        file: folder.path().join("chaine.p7b"),
        replaces_system: true,
    };
    let refused = Bench::with(|options| options.authority = Some(authority));
    assert_eq!(refused.err().unwrap().code, Code::NetCertificateFormat);
}

/// OpenSSL ne dit pas toujours la même chose que rustls : ses alertes doivent se lire aussi.
#[tokio::test]
async fn openssl_refusals_are_explained() {
    let (folder, foreign) = (made(), made());
    let bench = trusting(folder.path());
    let intruder = |name: &str| foreign.path().join(name);
    for version in ["-tls1_2", "-tls1_3"] {
        let server = s_server(folder.path(), version);
        let files = pem(intruder("ec.crt"), intruder("ec.p8"));
        for _ in 0..10 {
            let url = format!("https://{HOST}:{}/", server.1);
            let missing = bench.failure(&get(url)).await;
            let refused = bench.failure(&request(server.1, files.clone(), "")).await;

            assert_eq!(missing.code, Code::NetTlsClientCertificate, "{version}");
            assert_eq!(refused.code, Code::NetTlsClientRefused, "{version}");
        }
    }
}

/// La négociation avait réussi : ni « aucun chiffrement en commun », ni « nom inconnu ».
#[tokio::test]
async fn a_certificate_asked_for_after_the_request_is_explained() {
    let folder = made();
    let bench = trusting(folder.path());
    let server = renegotiating(folder.path());
    let own = |name: &str| folder.path().join(name);
    let planned = request(server.1, pem(own("rsa.crt"), own("rsa.p8")), "");
    let none = get(&planned.url);
    for request in [planned, none] {
        let error = bench.failure(&request).await;

        let expected = format!("net.tls_client_unasked host={HOST}");
        assert_eq!(error.to_string(), expected);
    }
}
