//! Dossier jetable, commande et serveurs locaux.

use iamapi_core::convert::Import;
use iamapi_core::error::Result;
use iamapi_core::files::VAULT;
use iamapi_core::store::{Collection, holds};
use iamapi_core::vault::{Attachment, Owner, Redactor, STATION, Secret, Vault};
use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{ServerConfig, ServerConnection, Stream};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use tempfile::TempDir;

pub const PASSPHRASE: &str = "une phrase de passe";

pub struct Bench {
    /// `bin` : la commande et ses données ; `col` : dossier courant ; `tmp` : fichiers temporaires.
    home: Arc<TempDir>,
    folder: String,
}

/// Contenu de chaque fichier de la collection et du dossier de données.
#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub collection: BTreeMap<PathBuf, Vec<u8>>,
    pub data: BTreeMap<PathBuf, Vec<u8>>,
}

pub struct Shown {
    pub code: i32,
    pub output: Vec<u8>,
    pub errors: String,
}

impl Bench {
    /// Dossier sans collection.
    pub fn new() -> Self {
        // À côté de l'exécutable construit, un lien suffit. Une copie serait encore ouverte en écriture dans un autre
        // essai lancé au même instant, et Linux refuserait de l'exécuter. Ce dossier n'existe pas dans la VM.
        let near = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"));
        let home = near.or_else(|_| tempfile::tempdir()).unwrap();
        for folder in ["bin/iamapi-data", "col", "tmp"] {
            fs::create_dir_all(home.path().join(folder)).unwrap();
        }
        let built = std::env::var_os("IAMAPI_BIN");
        let built = built.unwrap_or_else(|| OsString::from(env!("CARGO_BIN_EXE_iamapi")));
        let program = home.path().join("bin").join(program_name());
        if fs::hard_link(&built, &program).is_err() {
            fs::copy(&built, &program).unwrap();
        }
        Self {
            home: Arc::new(home),
            folder: "col".to_owned(),
        }
    }

    pub fn with_collection() -> Self {
        let bench = Self::new();
        bench.write("opencollection.yml", "info:\n  name: Essai\n");
        bench
    }

    /// Collection dont la variable secrète `s` a cette valeur dans le coffre.
    pub fn with_secret(value: &str) -> Self {
        let bench = Self::new();
        bench.write(
            "opencollection.yml",
            "request:\n  variables:\n    - name: s\n      secret: true\n",
        );
        bench.secret("collection", "s", value);
        bench
    }

    /// Collection Postman de `fixtures/`, importée comme par l'application, ses secrets au coffre.
    pub fn imported(name: &str) -> Self {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/postman");
        Self::from_postman(&fixtures.join(name))
    }

    pub fn from_postman(file: &Path) -> Self {
        let bench = Self::new();
        let import = Import::open(file).unwrap();
        let plan = import.plan(import.name(), None).unwrap();
        fs::remove_dir(bench.root()).unwrap();
        Collection::init_with(&bench.root(), &plan.files).unwrap();
        for (place, secret) in plan.secrets {
            bench.secret(&place.scope, &place.name, secret.expose());
        }
        bench
    }

    pub fn root(&self) -> PathBuf {
        self.home.path().join(&self.folder)
    }

    pub fn data_dir(&self) -> PathBuf {
        self.home.path().join("bin/iamapi-data")
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }

    /// Lien `name` vers `target`. Windows distingue les liens de fichier, ici ceux qui ont une extension, des liens
    /// de dossier, et ne suit pas une cible relative écrite avec « / ».
    pub fn link(&self, target: &str, name: &str) {
        let at = self.root().join(name);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, at).unwrap();
        #[cfg(windows)]
        {
            let target = target.replace('/', "\\");
            match at.extension() {
                Some(_) => std::os::windows::fs::symlink_file(target, at).unwrap(),
                None => std::os::windows::fs::symlink_dir(target, at).unwrap(),
            }
        }
    }

    /// `rest` : suite du bloc `http`, en YAML.
    pub fn request(&self, path: &str, method: &str, url: &str, rest: &str) {
        let head = "info:\n  name: r\n  type: http\n\nhttp:\n";
        self.write(
            path,
            &format!("{head}  method: {method}\n  url: \"{url}\"\n{rest}"),
        );
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            collection: contents(&self.root()),
            data: self.data(),
        }
    }

    pub fn data(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        contents(&self.data_dir())
    }

    /// Fichiers et dossiers temporaires de la commande.
    pub fn temporary_files(&self) -> usize {
        let mut count = 0;
        let mut folders = vec![self.home.path().join("tmp")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                count += 1;
                folders.push(entry.path());
            }
        }
        count
    }

    /// Même commande, autre dossier : une copie de la collection.
    pub fn copy(&self, name: &str) -> Self {
        let copy = Self {
            home: Arc::clone(&self.home),
            folder: name.to_owned(),
        };
        for (path, text) in contents(&self.root()) {
            copy.write(path.to_str().unwrap(), std::str::from_utf8(&text).unwrap());
        }
        copy
    }

    pub fn rename(&self, name: &str) -> Self {
        let renamed = Self {
            home: Arc::clone(&self.home),
            folder: name.to_owned(),
        };
        fs::rename(self.root(), renamed.root()).unwrap();
        renamed
    }

    pub fn program(&self) -> PathBuf {
        self.home.path().join("bin").join(program_name())
    }

    /// `iamapi run`, dans le dossier de la collection.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.program());
        let first = (args != ["--help"]).then_some("run");
        command.args(first).args(args).current_dir(self.root());
        for name in ["http_proxy", "https_proxy", "all_proxy"] {
            command.env_remove(name).env_remove(name.to_uppercase());
        }
        for name in ["TMPDIR", "TMP", "TEMP"] {
            command.env(name, self.home.path().join("tmp"));
        }
        for name in [
            "VAULT_ADDR",
            "VAULT_TOKEN",
            "VAULT_NAMESPACE",
            "OP_SERVICE_ACCOUNT_TOKEN",
        ] {
            command.env_remove(name);
        }
        command.env_remove("IAMAPI_PASSPHRASE").stdin(Stdio::null());
        command
    }

    pub fn run(&self, args: &[&str]) -> Shown {
        self.run_with(args, &[])
    }

    pub fn run_with(&self, args: &[&str], variables: &[(&str, &str)]) -> Shown {
        let mut command = self.command(args);
        command.envs(variables.iter().copied());
        Shown::of(command.output().unwrap())
    }

    /// Range un secret comme le ferait l'application.
    pub fn secret(&self, scope: &str, name: &str, value: &str) {
        self.in_vault(|vault, owner| vault.set(owner, scope, name, Secret::new(value)));
    }

    /// L'application y a déjà envoyé ce secret.
    pub fn accept(&self, scope: &str, name: &str, server: &str) {
        let accepted = ((scope.to_owned(), name.to_owned()), server.to_owned());
        self.in_vault(|vault, owner| vault.accept(owner, &[accepted]));
    }

    fn in_vault(&self, change: impl FnOnce(&mut Vault, &Owner) -> Result<()>) {
        let root = self.root();
        let id = Collection::open(&root).unwrap().ensure_id().unwrap();
        let file = self.data_dir().join(VAULT);
        let mut vault = Vault::open_with_passphrase(&file, Secret::new(PASSPHRASE)).unwrap();
        let attached = vault.attach(id, &root, |known| holds(known, id)).unwrap();
        let (Attachment::New(owner) | Attachment::Known(owner)) = attached else {
            panic!("{attached:?}");
        };
        change(&mut vault, &owner).unwrap();
    }

    /// Comme [`Self::secret`], pour un compte de ce poste, qui n'est à aucune collection.
    pub fn station_secret(&self, scope: &str, name: &str, value: &str) {
        let folder = self.data_dir();
        let file = folder.join(VAULT);
        let mut vault = Vault::open_with_passphrase(&file, Secret::new(PASSPHRASE)).unwrap();
        let attached = vault.attach(STATION, &folder, |_| Ok(false)).unwrap();
        let (Attachment::New(owner) | Attachment::Known(owner)) = attached else {
            panic!("{attached:?}");
        };
        vault.set(&owner, scope, name, Secret::new(value)).unwrap();
    }

    pub fn with_passphrase(&self, args: &[&str]) -> Shown {
        self.run_with(args, &[("IAMAPI_PASSPHRASE", PASSPHRASE)])
    }
}

fn program_name() -> String {
    format!("iamapi{}", std::env::consts::EXE_SUFFIX)
}

fn contents(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_owned();
                files.insert(name, fs::read(path).unwrap());
            }
        }
    }
    files
}

impl Shown {
    pub fn of(done: Output) -> Self {
        Self {
            code: done.status.code().expect("arrêtée par un signal"),
            output: done.stdout,
            errors: String::from_utf8(done.stderr).unwrap(),
        }
    }

    /// Ni tel quel, ni dans une autre écriture : [`Redactor`] les cherche toutes, et il ne lui reste rien à faire.
    /// Quelques formes sont cherchées à part, sans lui.
    pub fn hides(&self, secret: &str) {
        let errors = &self.errors;
        let secrets = [Secret::new(secret)];
        assert_eq!(Redactor::new(&secrets).redact(errors), errors.as_str());
        for form in [
            "S3nt",
            // « S3nt » en base64, selon le nombre d'octets qui précèdent.
            "UzNud", "MzbnQ", "TM250",
        ] {
            assert!(!errors.contains(form), "{form} : {errors}");
        }
    }
}

/// Port libre, hors de ceux que le système donne, à partir de 32768 au plus bas : un essai voisin en recevrait un, relâché.
pub fn free_port() -> u16 {
    static RANK: AtomicU32 = AtomicU32::new(0);
    loop {
        // `nextest` donne un processus à chaque essai, `cargo test` le même à tous.
        let own = std::process::id().wrapping_mul(4);
        let rank = own.wrapping_add(RANK.fetch_add(1, Ordering::Relaxed));
        let port = 10_000 + u16::try_from(rank % 20_000).unwrap();
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// Serveur local : rend chaque requête reçue, et répond ce que `answer` en fait.
pub fn serve(answer: impl Fn(&[u8]) -> Vec<u8> + Send + 'static) -> (u16, Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, received) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read_request(&mut stream);
            let response = answer(&request);
            let _ = sender.send(request);
            let _ = stream.write_all(&response);
        }
    });
    (port, received)
}

fn read_request(stream: &mut impl Read) -> Vec<u8> {
    let mut request = Vec::new();
    let mut byte = [0];
    while !request.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
        request.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
    let mut lengths = head
        .lines()
        .filter_map(|line| line.strip_prefix("content-length:"));
    let length = lengths
        .next()
        .map_or(0, |length| length.trim().parse().unwrap());
    let mut body = vec![0; length];
    let _ = stream.read_exact(&mut body);
    [request, body].concat()
}

/// Affiche jusqu'à `text` compris.
pub fn read_until(output: &mut impl Read, text: &str) -> String {
    let mut screen = Vec::new();
    let mut byte = [0];
    while !screen.ends_with(text.as_bytes()) {
        output.read_exact(&mut byte).unwrap();
        screen.extend(byte);
    }
    String::from_utf8(screen).unwrap()
}

pub fn ok(_: &[u8]) -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()
}

pub fn reply(headers: &str, body: &[u8]) -> impl Fn(&[u8]) -> Vec<u8> + Send + 'static {
    let head = format!(
        "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\n\r\n",
        body.len()
    );
    let response = [head.as_bytes(), body].concat();
    move |_| response.clone()
}

/// Le statut demandé par le chemin : `/404`.
pub fn status(request: &[u8]) -> Vec<u8> {
    let status = std::str::from_utf8(&request["GET /".len()..][..3]).unwrap();
    format!("HTTP/1.1 {status} Statut\r\nContent-Length: 3\r\n\r\nnon").into_bytes()
}

/// `/3` renvoie vers `/2`, et ainsi de suite jusqu'à `/0`.
pub fn countdown(request: &[u8]) -> Vec<u8> {
    let rank = usize::from(request["GET /".len()] - b'0');
    match rank.checked_sub(1) {
        Some(next) => {
            format!("HTTP/1.1 302 Found\r\nLocation: /{next}#x\r\nContent-Length: 0\r\n\r\n").into()
        }
        None => ok(request),
    }
}

/// Renvoie chaque ligne de la tête, telle quelle et en base64, puis toute la requête.
pub fn echo(request: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(request);
    let mut headers = "Set-Cookie: s=S3nt-recu\r\n".to_owned();
    for line in text.split("\r\n\r\n").next().unwrap().lines() {
        headers += &format!("X-Recu: {line}\r\nX-Code: {}\r\n", base64(line.as_bytes()));
    }
    reply(&headers, request)(request)
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let groups = bytes.chunks(3).map(|group| {
        let bits = group
            .iter()
            .fold(0, |bits, &byte| bits << 8 | usize::from(byte));
        let bits = bits << (8 * (3 - group.len()));
        let digit = |rank: usize| char::from(DIGITS[bits >> (18 - 6 * rank) & 63]);
        (0..=group.len()).map(digit).collect::<String>()
    });
    groups.collect()
}

/// Certificat auto-signé de ce nom, et sa clé en PKCS#8.
fn self_signed(name: &str) -> (CertificateDer<'static>, Vec<u8>) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    let certificate = params.self_signed(&key).unwrap().der().clone();
    (certificate, key.serialize_der())
}

/// Certificat client de ce nom, et le fichier PEM qui le porte avec sa clé.
pub fn client(name: &str) -> (CertificateDer<'static>, String) {
    let (certificate, key) = self_signed(name);
    let blocks = [("CERTIFICATE", &certificate[..]), ("PRIVATE KEY", &key)];
    let blocks = blocks.map(|(label, der)| {
        let mut text = base64(der);
        text += &"=".repeat(text.len().next_multiple_of(4) - text.len());
        format!("-----BEGIN {label}-----\n{text}\n-----END {label}-----\n")
    });
    (certificate, blocks.concat())
}

/// Serveur TLS au certificat auto-signé, au nom de « Essai ». Il ferme sans l'annoncer.
pub fn secure(response: &'static str) -> u16 {
    secure_for(None, response)
}

/// `client` : certificat à exiger.
pub fn secure_for(client: Option<CertificateDer<'static>>, response: &'static str) -> u16 {
    let (certificate, key) = self_signed("Essai");
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap();
    let builder = match client {
        None => builder.with_no_client_auth(),
        Some(client) => {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(client).unwrap();
            let check = WebPkiClientVerifier::builder_with_provider(roots.into(), provider);
            builder.with_client_cert_verifier(check.build().unwrap())
        }
    };
    let key = PrivateKeyDer::Pkcs8(key.into());
    let config = builder.with_single_cert(vec![certificate], key).unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream: TcpStream = stream.unwrap();
            let mut connection = ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut tls = Stream::new(&mut connection, &mut stream);
            // Un client qui refuse le certificat coupe : cas normal.
            if !read_request(&mut tls).is_empty() {
                tls.write_all(response.as_bytes()).unwrap();
                tls.flush().unwrap();
            }
        }
    });
    port
}
