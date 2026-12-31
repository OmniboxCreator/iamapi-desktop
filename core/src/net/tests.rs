//! Tests contre des serveurs locaux écrits pour eux. Aucun n'accède à Internet.

mod authorities;
mod bodies;
mod cancellation;
mod certificates;
mod cookies;
mod environment;
mod exact_bytes;
mod expectations;
mod failures;
mod guards;
mod http2;
mod identities;
mod late;
#[cfg(target_os = "linux")]
mod linux;
mod logins;
mod ntlm;
#[cfg(target_os = "linux")]
mod openssl;
mod pac;
mod pfx;
pub(crate) mod pki;
mod proxies;
mod redirects;
pub(crate) mod servers;
mod signatures;
#[cfg(windows)]
mod windows;

use super::*;
use crate::request::{Body, HeaderOrigin, Proxy, Settings};
use pki::Authority;
use std::io;
use std::sync::Mutex;
use tempfile::TempDir;
use upload::Upload;

/// Valeur sensible glissée dans les requêtes : ni une erreur ni un événement ne doit la citer.
pub(crate) const SENTINEL: &str = "s3cr3t-Sentinelle";

/// Remplace le résolveur du système (voir `dial`) : les tests ne connaissent que `*.test`.
pub(super) async fn lookup(name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    match name.trim_end_matches('.') {
        "absent.test" => Err(io::ErrorKind::NotFound.into()),
        "vide.test" => Ok(Vec::new()),
        "muet.test" => std::future::pending().await,
        // Adresse de groupe : Linux refuse d'y ouvrir une connexion TCP, sans rien émettre.
        "sans-route.test" => Ok(vec![([224, 0, 0, 1], port).into()]),
        name if name.ends_with(".test") => Ok(vec![([127, 0, 0, 1], port).into()]),
        name => panic!("résolution imprévue : {name}"),
    }
}

/// Un client, son dossier de réponses et l'autorité à laquelle il se fie.
pub(crate) struct Bench {
    pub client: Client,
    folder: TempDir,
    pub authority: Authority,
}

impl Bench {
    pub fn new() -> Self {
        Self::with_limit(Some(ClientOptions::MAX_DECOMPRESSED))
    }

    fn with_limit(max_decompressed: Option<u64>) -> Self {
        Self::with(|options| options.max_decompressed = max_decompressed).unwrap()
    }

    /// Son autorité tient lieu de celles du système.
    fn with(change: impl FnOnce(&mut ClientOptions)) -> Result<Self> {
        let folder = tempfile::tempdir().unwrap();
        let authority = Authority::new("Autorite de test");
        let mut options = ClientOptions::new(folder.path());
        change(&mut options);
        let mut client = Client::with_roots(options, vec![authority.certificate()])?;
        client.automatic.detect = std::sync::Arc::new(|| None);
        Ok(Self {
            client,
            folder,
            authority,
        })
    }

    async fn send(&self, request: &Resolved) -> Result<Exchange> {
        self.observe(request).await.0
    }

    async fn observe(&self, request: &Resolved) -> (Result<Exchange>, Vec<Event>) {
        self.observe_with(request, None).await
    }

    /// Rend aussi les événements, après avoir vérifié qu'aucun ne cite la valeur sensible.
    async fn observe_with(
        &self,
        request: &Resolved,
        jar: Option<&Jar>,
    ) -> (Result<Exchange>, Vec<Event>) {
        let events = Mutex::new(Vec::new());
        let note = |event| events.lock().unwrap().push(event);
        // Un serveur de test laissé sans réponse doit faire échouer le test, pas le bloquer.
        let sending =
            tokio::time::timeout(servers::PATIENCE, self.client.send(request, jar, &note));
        let result = sending.await.expect("envoi sans fin");
        let events = events.into_inner().unwrap();
        assert!(!format!("{events:?}").contains(SENTINEL), "{events:?}");
        (result, events)
    }

    /// Envoi qui doit échouer : rend l'erreur, qui ne cite pas la valeur sensible, et vérifie qu'aucun
    /// fichier de réponse ne reste.
    async fn failure(&self, request: &Resolved) -> Error {
        let before = self.stored();
        let error = self.send(request).await.err().expect("devait échouer");
        assert!(!error.to_string().contains(SENTINEL), "{error}");
        assert_eq!(self.stored(), before, "fichier de réponse oublié");
        error
    }

    pub fn stored(&self) -> usize {
        std::fs::read_dir(self.folder.path()).unwrap().count()
    }
}

/// Première étape telle qu'elle partirait, signée à cet instant : adresse, en-têtes et corps en mémoire.
pub(crate) async fn signed_at(
    request: &Resolved,
    moment: Moment,
) -> Result<(String, Vec<Header>, Vec<u8>)> {
    let quiet = |_| {};
    let step = Step::first(request);
    let step = step
        .signed(request, &Trace::new(&quiet), || Ok(moment))
        .await?;
    let body = step.body(request).chunks().into_iter();
    let body = body.flat_map(|chunk| match chunk {
        crate::request::Chunk::Bytes(bytes) => bytes,
        crate::request::Chunk::File(_) => panic!("fichier"),
    });
    let body = body.collect();
    Ok((step.url, step.headers, body))
}

/// GET sans en-tête, sans proxy, sans délai ni redirection, certificats vérifiés.
pub(crate) fn get(url: impl Into<String>) -> Resolved {
    Resolved {
        method: "GET".to_owned(),
        url: url.into(),
        headers: Vec::new(),
        body: Body::Empty,
        auth: None,
        grant: None,
        signing: None,
        login: None,
        proxy: Proxy::Off,
        certificates: Vec::new(),
        settings: Settings {
            timeout: None,
            redirects: None,
            forward_auth: false,
            verify_tls: true,
            insecure: None,
            allowed_sessions: Vec::new(),
        },
        missing: Vec::new(),
        secrets: Vec::new(),
        uses: Vec::new(),
        recipients: Vec::new(),
        body_servers: None,
        header_servers: None,
        has_secret: false,
    }
}

fn header(name: &str, value: &str) -> Header {
    Header {
        name: name.to_owned(),
        value: value.to_owned(),
        origin: HeaderOrigin::Automatic,
        sensitive: false,
    }
}

fn sensitive(name: &str, value: &str) -> Header {
    Header {
        sensitive: true,
        ..header(name, value)
    }
}

fn content(exchange: &Exchange) -> Vec<u8> {
    std::fs::read(&exchange.response.body.path).unwrap()
}
