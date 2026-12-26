//! Serveurs locaux : TCP brut, TLS, HTTP/2, proxys HTTP et SOCKS.

use super::pki::Identity;
use crate::net::tls;
use crate::net::wire::BoxedIo;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::CertificateDer;
use rustls::server::WebPkiClientVerifier;
use rustls::server::danger::ClientCertVerifier;
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{HandshakeKind, ServerConfig, SupportedProtocolVersion};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio_rustls::TlsAcceptor;

pub const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";

/// Bien au-delà du nécessaire : ne sert qu'à faire échouer un test au lieu de le bloquer.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Une tâche par connexion acceptée.
pub async fn serve<F, Fut>(handle: F) -> u16
where
    F: Fn(TcpStream) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(handle(stream));
        }
    });
    port
}

/// Port libre : la connexion y est refusée, et le code essayé peut l'ouvrir. Il est pris hors de ceux que le système
/// donne, à partir de 32768 au plus bas : un essai voisin en recevrait un, relâché, et répondrait à la place du refus.
pub fn closed_port() -> u16 {
    static RANK: AtomicU32 = AtomicU32::new(0);
    loop {
        // `nextest` donne un processus à chaque essai, `cargo test` le même à tous.
        let own = std::process::id().wrapping_mul(4);
        let rank = own.wrapping_add(RANK.fetch_add(1, Ordering::Relaxed));
        let port = 10_000 + u16::try_from(rank % 20_000).unwrap();
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

pub async fn next<T>(received: &mut UnboundedReceiver<T>) -> T {
    let next = tokio::time::timeout(PATIENCE, received.recv()).await;
    next.expect("rien reçu").expect("serveur arrêté")
}

/// Tête d'une requête HTTP/1.1, ligne vide comprise. `None` si la connexion se ferme avant.
pub async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    Some(head)
}

/// Requête entière. Le corps est lu selon la tête, « chunked » sans décodage.
pub async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let mut request = read_head(stream).await?;
    let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
    if head.contains("transfer-encoding: chunked") {
        while !request.ends_with(b"0\r\n\r\n") {
            request.push(stream.read_u8().await.ok()?);
        }
    }
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"));
    let length = length.map_or(0, |value| value.trim().parse().unwrap());
    let start = request.len();
    request.resize(start + length, 0);
    stream.read_exact(&mut request[start..]).await.ok()?;
    Some(request)
}

/// Transmet chaque requête reçue, et répond par `answer(requête)`.
pub async fn answering<A>(answer: A) -> (u16, UnboundedReceiver<Vec<u8>>)
where
    A: Fn(&str) -> Vec<u8> + Send + Sync + 'static,
{
    let (sender, received) = mpsc::unbounded_channel();
    let answer = Arc::new(answer);
    let port = serve(move |mut stream| {
        let (sender, answer) = (sender.clone(), answer.clone());
        async move {
            if let Some(request) = read_request(&mut stream).await {
                let response = answer(&String::from_utf8_lossy(&request));
                let _ = sender.send(request);
                let _ = stream.write_all(&response).await;
            }
        }
    });
    (port.await, received)
}

pub async fn replying(response: impl Into<Vec<u8>>) -> (u16, UnboundedReceiver<Vec<u8>>) {
    let response = response.into();
    answering(move |_| response.clone()).await
}

/// `client_ca` : exige un certificat client signé par cette autorité.
pub fn acceptor(
    identity: Identity,
    alpn: &[&str],
    client_ca: Option<CertificateDer<'static>>,
) -> TlsAcceptor {
    let check = client_ca.map(|ca| check(ca, false));
    accepting(identity, alpn, check, rustls::ALL_VERSIONS)
}

/// Demande un certificat client signé par cette autorité, et s'en passe si `is_optional`.
pub fn check(ca: CertificateDer<'static>, is_optional: bool) -> Arc<dyn ClientCertVerifier> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(ca).unwrap();
    let provider = Arc::new(tls::provider());
    let check = WebPkiClientVerifier::builder_with_provider(roots.into(), provider);
    let check = match is_optional {
        true => check.allow_unauthenticated(),
        false => check,
    };
    check.build().unwrap()
}

pub fn accepting(
    identity: Identity,
    alpn: &[&str],
    client: Option<Arc<dyn ClientCertVerifier>>,
    versions: &[&'static SupportedProtocolVersion],
) -> TlsAcceptor {
    let builder = ServerConfig::builder_with_provider(Arc::new(tls::provider()))
        .with_protocol_versions(versions)
        .unwrap();
    let builder = match client {
        None => builder.with_no_client_auth(),
        Some(check) => builder.with_client_cert_verifier(check),
    };
    let mut config = builder.with_cert_resolver(certified(identity));
    config.alpn_protocols = alpn.iter().map(|name| name.as_bytes().to_vec()).collect();
    TlsAcceptor::from(Arc::new(config))
}

/// Certificats reçus d'un client, et si la négociation a été complète.
pub type Shown = (Vec<CertificateDer<'static>>, HandshakeKind);

/// Serveur HTTP/1.1 qui rend ce que chaque client lui a montré.
pub async fn witnessing(acceptor: TlsAcceptor) -> (u16, UnboundedReceiver<Shown>) {
    let (sender, received) = mpsc::unbounded_channel();
    let port = serve(move |stream| {
        let (acceptor, sender) = (acceptor.clone(), sender.clone());
        async move {
            let mut stream = match acceptor.accept(stream).into_fallible().await {
                Ok(stream) => stream,
                // Voir `negotiating`.
                Err((_, mut stream)) => {
                    let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
                    return;
                }
            };
            let session = stream.get_ref().1;
            let shown = session.peer_certificates().unwrap_or_default();
            let shown = shown.iter().map(|der| der.clone().into_owned()).collect();
            let kind = session.handshake_kind().unwrap();
            if read_request(&mut stream).await.is_some() {
                let _ = sender.send((shown, kind));
                let _ = stream.write_all(OK.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        }
    });
    (port.await, received)
}

/// Sans le contrôle de rustls : un test présente un certificat dont il n'a pas la clé.
pub fn certified(identity: Identity) -> Arc<SingleCertAndKey> {
    let key = tls::provider().key_provider.load_private_key(identity.key);
    let certified = CertifiedKey::new(identity.chain, key.unwrap());
    Arc::new(SingleCertAndKey::from(certified))
}

/// Serveur HTTP/1.1 sous TLS. Un client qui refuse le certificat coupe : cas normal.
pub async fn secure(identity: Identity) -> (u16, UnboundedReceiver<Vec<u8>>) {
    secure_with(acceptor(identity, &["http/1.1"], None)).await
}

pub async fn secure_with(acceptor: TlsAcceptor) -> (u16, UnboundedReceiver<Vec<u8>>) {
    let (sender, received) = mpsc::unbounded_channel();
    let port = serve(move |stream| {
        let (acceptor, sender) = (acceptor.clone(), sender.clone());
        async move {
            let Ok(mut stream) = acceptor.accept(stream).await else {
                return;
            };
            if let Some(request) = read_request(&mut stream).await {
                let _ = sender.send(request);
                let _ = stream.write_all(OK.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        }
    });
    (port.await, received)
}

pub type Seen = (http::request::Parts, Vec<u8>);

/// Serveur hyper, HTTP/2 si le client l'accepte. Répond `response` à tout.
pub async fn negotiating(
    acceptor: TlsAcceptor,
    response: http::Response<Vec<u8>>,
) -> (u16, UnboundedReceiver<Seen>) {
    let (sender, received) = mpsc::unbounded_channel();
    let port = serve(move |stream| {
        let (acceptor, sender, response) = (acceptor.clone(), sender.clone(), response.clone());
        async move {
            let stream = match acceptor.accept(stream).into_fallible().await {
                Ok(stream) => stream,
                // Lit ce qui est en route : fermer avant pourrait effacer l'alerte chez le client.
                Err((_, mut stream)) => {
                    let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
                    return;
                }
            };
            let service = service_fn(move |request: http::Request<Incoming>| {
                let (sender, response) = (sender.clone(), response.clone());
                async move {
                    let (parts, body) = request.into_parts();
                    let body = body.collect().await?.to_bytes().to_vec();
                    let _ = sender.send((parts, body));
                    Ok::<_, hyper::Error>(response.map(|body| Full::new(Bytes::from(body))))
                }
            });
            let is_http2 = stream.get_ref().1.alpn_protocol() == Some(b"h2");
            let io = TokioIo::new(stream);
            if is_http2 {
                let server = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
                let _ = server.serve_connection(io, service).await;
            } else {
                let server = hyper::server::conn::http1::Builder::new();
                let _ = server.serve_connection(io, service).await;
            }
        }
    });
    (port.await, received)
}

/// Proxy HTTP : transmet la tête reçue, puis relaie vers `target` quel que soit l'hôte demandé.
/// `tls` : le proxy est lui-même joint en TLS.
pub async fn http_proxy(target: u16, tls: Option<TlsAcceptor>) -> (u16, UnboundedReceiver<String>) {
    let (sender, received) = mpsc::unbounded_channel();
    let port = serve(move |stream| {
        let (tls, sender) = (tls.clone(), sender.clone());
        async move {
            let mut client: BoxedIo = match tls {
                Some(tls) => match tls.accept(stream).await {
                    Ok(stream) => Box::new(stream),
                    Err(_) => return,
                },
                None => Box::new(stream),
            };
            let Some(head) = read_head(&mut client).await else {
                return;
            };
            let head = String::from_utf8(head).unwrap();
            let mut server = TcpStream::connect(("127.0.0.1", target)).await.unwrap();
            if head.starts_with("CONNECT ") {
                let opened = b"HTTP/1.1 200 Connection established\r\n\r\n";
                client.write_all(opened).await.unwrap();
            } else {
                server.write_all(head.as_bytes()).await.unwrap();
            }
            let _ = sender.send(head);
            let _ = copy_bidirectional(&mut client, &mut server).await;
        }
    });
    (port.await, received)
}

/// Ce qu'un proxy SOCKS a compris : version, compte et destination.
#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    pub version: u8,
    pub account: String,
    pub destination: String,
}

/// Proxy SOCKS4, 4a et 5. `account` : compte exigé en SOCKS5, `nom:mot de passe`.
/// `reply` : code rendu, 0 en SOCKS5 et 90 en SOCKS4 pour accepter.
pub async fn socks_proxy(
    target: u16,
    account: Option<&'static str>,
    reply: u8,
) -> (u16, UnboundedReceiver<Asked>) {
    let (sender, received) = mpsc::unbounded_channel();
    let port = serve(move |client| {
        let sender = sender.clone();
        async move {
            // Une coupure par le client est un cas normal.
            let _ = relay_socks(client, target, account, reply, sender).await;
        }
    });
    (port.await, received)
}

async fn relay_socks(
    mut client: TcpStream,
    target: u16,
    account: Option<&str>,
    reply: u8,
    sender: UnboundedSender<Asked>,
) -> std::io::Result<()> {
    let version = client.read_u8().await?;
    // Adresse de sortie rendue en SOCKS5, de la même sorte que celle demandée.
    let mut outgoing = vec![1, 0, 0, 0, 0];
    let (given, destination) = if version == 4 {
        read_socks4(&mut client).await?
    } else {
        let given = authenticate(&mut client, account).await?;
        let mut head = [0; 4];
        client.read_exact(&mut head).await?;
        let host = match head[3] {
            1 => std::net::Ipv4Addr::from(client.read_u32().await?).to_string(),
            3 => {
                outgoing = b"\x03\x06sortie".to_vec();
                format!("nom {}", read_text(&mut client).await?)
            }
            _ => {
                outgoing = [&[4][..], &[0; 16]].concat();
                std::net::Ipv6Addr::from(client.read_u128().await?).to_string()
            }
        };
        (given, format!("{host}:{}", client.read_u16().await?))
    };
    let _ = sender.send(Asked {
        version,
        account: given,
        destination,
    });
    let accepted = if version == 4 {
        client.write_all(&[0, reply, 0, 0, 0, 0, 0, 0]).await?;
        reply == 90
    } else {
        let answer = [&[5, reply, 0], &outgoing[..], &[0, 0]].concat();
        client.write_all(&answer).await?;
        reply == 0
    };
    if accepted {
        let mut server = TcpStream::connect(("127.0.0.1", target)).await?;
        copy_bidirectional(&mut client, &mut server).await?;
    }
    Ok(())
}

/// RFC 1928 et 1929 : choix de la méthode, puis compte s'il est exigé.
async fn authenticate(client: &mut TcpStream, account: Option<&str>) -> std::io::Result<String> {
    let mut methods = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut methods).await?;
    let Some(account) = account else {
        client.write_all(&[5, 0]).await?;
        return Ok(String::new());
    };
    if !methods.contains(&2) {
        client.write_all(&[5, 0xff]).await?;
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    client.write_all(&[5, 2]).await?;
    client.read_u8().await?;
    let user = read_text(client).await?;
    let given = format!("{user}:{}", read_text(client).await?);
    client.write_all(&[1, u8::from(given != account)]).await?;
    Ok(given)
}

async fn read_text(client: &mut TcpStream) -> std::io::Result<String> {
    let mut text = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut text).await?;
    Ok(String::from_utf8(text).unwrap())
}

/// SOCKS4, et SOCKS4a quand l'adresse vaut 0.0.0.x : le nom suit alors le compte.
async fn read_socks4(client: &mut TcpStream) -> std::io::Result<(String, String)> {
    client.read_u8().await?;
    let port = client.read_u16().await?;
    let ip = std::net::Ipv4Addr::from(client.read_u32().await?);
    let account = read_until_zero(client).await?;
    let host = if ip.octets()[..3] == [0, 0, 0] {
        format!("nom {}", read_until_zero(client).await?)
    } else {
        ip.to_string()
    };
    Ok((account, format!("{host}:{port}")))
}

async fn read_until_zero(client: &mut TcpStream) -> std::io::Result<String> {
    let mut text = Vec::new();
    loop {
        match client.read_u8().await? {
            0 => return Ok(String::from_utf8(text).unwrap()),
            byte => text.push(byte),
        }
    }
}
