//! Négociation avec un proxy SOCKS, et identifiants d'un proxy HTTP.
//!
//! SOCKS est écrit ici : la bibliothèque courante refuse un compte sans mot de passe, que des proxys
//! acceptent.

use super::endpoint::Endpoint;
use super::wire::BoxedIo;
use crate::error::{Code, Error, Result};
use crate::request::{Header, HeaderOrigin, ManualProxy, ProxyKind, ProxyMethod};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Host;

/// Le nom est toujours résolu par le proxy (SOCKS4a, SOCKS5) : le DNS du poste ne connaît pas
/// forcément le serveur (D-NET-02).
pub(super) async fn socks(
    proxy: &ManualProxy,
    io: &mut BoxedIo,
    endpoint: &Endpoint,
) -> Result<()> {
    let account = proxy.credentials.as_ref();
    let account = account.map(|(user, password)| (user.as_str(), password.expose()));
    if proxy.kind == ProxyKind::Socks4 {
        socks4(io, endpoint, account.map_or("", |(user, _)| user)).await
    } else {
        if let Some(account) = greet(io, account).await? {
            log_in(io, account).await?;
        }
        connect(io, endpoint).await
    }
}

/// SOCKS4 ne connaît qu'un nom de compte, sans mot de passe, et les adresses IPv4. SOCKS4a y ajoute le
/// nom d'hôte, annoncé par une adresse impossible.
async fn socks4(io: &mut BoxedIo, endpoint: &Endpoint, user: &str) -> Result<()> {
    let (address, name) = match &endpoint.host {
        Host::Ipv4(ip) => (ip.octets(), None),
        Host::Domain(name) => ([0, 0, 0, 1], Some(name.as_str())),
        Host::Ipv6(_) => return Err(target(Code::NetProxyTarget, endpoint)),
    };
    if user.contains('\0') {
        return Err(Error::new(Code::NetProxyAuth, []));
    }
    let mut request = vec![4, 1];
    request.extend(endpoint.port.to_be_bytes());
    request.extend(address);
    for text in [Some(user), name].into_iter().flatten() {
        request.extend(text.as_bytes());
        request.push(0);
    }
    let [_, status, ..] = ask::<8>(io, &request).await?;
    match status {
        90 => Ok(()),
        91 => Err(target(Code::NetProxyTarget, endpoint)),
        92 | 93 => Err(Error::new(Code::NetProxyAuth, [])),
        _ => Err(Error::new(Code::NetProxyProtocol, [])),
    }
}

/// SOCKS5 (RFC 1928), choix de la méthode. Rend le compte si le proxy le demande.
async fn greet<'a>(
    io: &mut BoxedIo,
    account: Option<(&'a str, &'a str)>,
) -> Result<Option<(&'a str, &'a str)>> {
    let methods: &[u8] = match account {
        Some(_) => &[5, 2, 0, 2],
        None => &[5, 1, 0],
    };
    match ask(io, methods).await? {
        [5, 0] => Ok(None),
        [5, 2] if account.is_some() => Ok(account),
        [5, _] => Err(Error::new(Code::NetProxyAuth, [])),
        _ => Err(Error::new(Code::NetProxyProtocol, [])),
    }
}

/// RFC 1929. Elle demande un mot de passe d'au moins un octet ; vide, il est envoyé quand même.
async fn log_in(io: &mut BoxedIo, (user, password): (&str, &str)) -> Result<()> {
    let refused = || Error::new(Code::NetProxyAuth, []);
    let mut request = vec![1];
    for text in [user, password] {
        let length = u8::try_from(text.len()).map_err(|cause| refused().caused_by(cause))?;
        request.push(length);
        request.extend(text.as_bytes());
    }
    match ask(io, &request).await? {
        [_, 0] => Ok(()),
        _ => Err(refused()),
    }
}

/// SOCKS5, demande de connexion.
async fn connect(io: &mut BoxedIo, endpoint: &Endpoint) -> Result<()> {
    let mut request = vec![5, 1, 0];
    match &endpoint.host {
        Host::Ipv4(ip) => {
            request.push(1);
            request.extend(ip.octets());
        }
        Host::Domain(name) => {
            let length = u8::try_from(name.len());
            request.extend([3, length.map_err(protocol)?]);
            request.extend(name.as_bytes());
        }
        Host::Ipv6(ip) => {
            request.push(4);
            request.extend(ip.octets());
        }
    }
    request.extend(endpoint.port.to_be_bytes());
    let kind = match ask(io, &request).await? {
        [5, 0, _, kind] => kind,
        [5, 2, ..] => return Err(target(Code::NetProxyDenied, endpoint)),
        [5, 1 | 3..=6 | 8, ..] => return Err(target(Code::NetProxyTarget, endpoint)),
        _ => return Err(Error::new(Code::NetProxyProtocol, [])),
    };
    // Adresse et port de sortie du proxy : à lire, sinon ils passeraient pour le début de la réponse.
    let length = match kind {
        1 => 4,
        3 => io.read_u8().await.map_err(protocol)?,
        4 => 16,
        _ => return Err(Error::new(Code::NetProxyProtocol, [])),
    };
    let mut address = vec![0; usize::from(length) + 2];
    io.read_exact(&mut address).await.map_err(protocol)?;
    Ok(())
}

/// Envoie une demande et lit les `N` premiers octets de la réponse.
async fn ask<const N: usize>(io: &mut BoxedIo, request: &[u8]) -> Result<[u8; N]> {
    let mut answer = [0; N];
    let exchanged = async {
        io.write_all(request).await?;
        io.flush().await?;
        io.read_exact(&mut answer).await
    };
    exchanged.await.map_err(protocol)?;
    Ok(answer)
}

fn protocol(cause: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::new(Code::NetProxyProtocol, []).caused_by(cause)
}

fn target(code: Code, endpoint: &Endpoint) -> Error {
    let host = ("host", endpoint.host.to_string());
    Error::new(code, [host, ("port", endpoint.port.to_string())])
}

/// `Proxy-Authorization`, destiné au seul proxy HTTP. `None` aussi pour une méthode qui répond à un défi.
pub(super) fn authorization(proxy: &ManualProxy) -> Option<Header> {
    let account = proxy.credentials.as_ref();
    let (user, password) = account.filter(|_| proxy.method == ProxyMethod::Basic)?;
    let account = format!("{user}:{}", password.expose());
    Some(Header {
        name: "Proxy-Authorization".to_owned(),
        value: format!("Basic {}", BASE64_STANDARD.encode(account)),
        origin: HeaderOrigin::Automatic,
        sensitive: true,
    })
}
