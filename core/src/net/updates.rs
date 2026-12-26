//! Lecture sur demande du seul numéro publié. Connexion distincte sans cookies,
//! proxy de collection, identité client, redirection ni enregistrement sur disque.
use super::{Endpoint, Tls};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use std::time::Duration;
use tokio::net::TcpStream;

const URL: &str = "https://omniboxcreator.github.io/iamapi-desktop/version.txt";

/// Erreur réseau ou réponse invalide : aucune information de version disponible.
pub async fn published_version() -> Option<String> {
    tokio::time::timeout(Duration::from_secs(10), fetch())
        .await
        .ok()?
}

async fn fetch() -> Option<String> {
    let (endpoint, path) = Endpoint::parse(URL).ok()?;
    let host = endpoint.host_header();
    let socket = TcpStream::connect((host.as_str(), endpoint.port))
        .await
        .ok()?;
    let ip = socket.peer_addr().ok()?.ip();
    let tls = tokio::task::spawn_blocking(|| Tls::new(None, vec![]))
        .await
        .ok()?
        .ok()?;
    let (stream, _) = tls
        .handshake(Box::new(socket), &endpoint, &[b"http/1.1"], true, ip, None)
        .await
        .ok()?;
    let request = http::Request::get(path)
        .header("Host", host)
        .header("User-Agent", "IamApi")
        .body(Empty::<Bytes>::new())
        .ok()?;
    let (mut client, connection) = http1::handshake(TokioIo::new(stream)).await.ok()?;
    // Toute fin d'attente, délai compris, ferme aussi la connexion.
    let read = async {
        let response = client.send_request(request).await.ok()?;
        if response.status() != http::StatusCode::OK {
            return None;
        }
        let bytes = Limited::new(response.into_body(), 64)
            .collect()
            .await
            .ok()?
            .to_bytes();
        Some(std::str::from_utf8(&bytes).ok()?.trim().to_owned())
    };
    tokio::pin!(read);
    tokio::select! {
        result = &mut read => result,
        _ = connection => read.await,
    }
}
