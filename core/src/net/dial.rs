//! Résolution du nom et connexion TCP.

use super::endpoint::is_loopback;
use super::trace::{Event, Phase, Timings, Trace};
use crate::error::{Code, Error, Result};
use std::io;
use std::io::ErrorKind::ConnectionRefused;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use url::Host;

/// Attente avant d'essayer l'adresse suivante en parallèle (RFC 8305, section 5).
const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

pub(super) async fn tcp(
    host: &Host,
    port: u16,
    timings: &mut Timings,
    trace: &Trace<'_>,
) -> Result<(TcpStream, SocketAddr)> {
    let addresses = resolve(host, port, timings, trace).await?;
    trace.begin(Phase::Connect);
    let started = Instant::now();
    let connected = race(alternate(&addresses), trace).await.map_err(|cause| {
        let code = match cause.kind() {
            ConnectionRefused => Code::NetRefused,
            _ => Code::NetUnreachable,
        };
        let params = [("host", host.to_string()), ("port", port.to_string())];
        Error::new(code, params).caused_by(cause)
    })?;
    timings.connect = started.elapsed();
    // Sans effet sur la justesse : un refus ne coûte qu'un peu de latence.
    let _ = connected.0.set_nodelay(true);
    Ok(connected)
}

/// `getaddrinfo` du système, pour respecter hosts, VPN et domaines d'entreprise. Sauf `localhost` et ses
/// sous-domaines, comme dans les navigateurs (RFC 6761, section 6.3) : un DNS les mènerait hors de ce poste.
/// Abandonner le futur rend la main aussitôt, mais le fil du système finit seul.
async fn resolve(
    host: &Host,
    port: u16,
    timings: &mut Timings,
    trace: &Trace<'_>,
) -> Result<Vec<SocketAddr>> {
    let name = match host {
        Host::Ipv4(ip) => return Ok(vec![(*ip, port).into()]),
        Host::Ipv6(ip) => return Ok(vec![(*ip, port).into()]),
        Host::Domain(_) if is_loopback(host) => {
            let (v6, v4) = (Ipv6Addr::LOCALHOST, Ipv4Addr::LOCALHOST);
            return Ok(vec![(v6, port).into(), (v4, port).into()]);
        }
        Host::Domain(name) => name,
    };
    trace.begin(Phase::Dns);
    let started = Instant::now();
    let found = match lookup(name, port).await {
        Ok(found) if found.is_empty() => Err(io::ErrorKind::NotFound.into()),
        found => found,
    };
    timings.dns = Some(started.elapsed());
    found.map_err(|cause| Error::new(Code::NetDns, [("host", name.clone())]).caused_by(cause))
}

#[cfg(not(test))]
pub(super) async fn lookup(name: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let found = tokio::net::lookup_host((name, port)).await?;
    Ok(found.collect())
}

/// Les tests n'interrogent jamais le résolveur du système, qui peut sortir sur Internet.
#[cfg(test)]
pub(super) use super::tests::lookup;

/// Alterne IPv6 et IPv4, en gardant l'ordre du système dans chaque famille (RFC 8305, section 4).
pub(super) fn alternate(addresses: &[SocketAddr]) -> Vec<SocketAddr> {
    let first = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<_>, Vec<_>) = addresses.iter().partition(|a| a.is_ipv6() == first);
    let ranks = 0..first.len().max(second.len());
    ranks
        .flat_map(|rank| [first.get(rank), second.get(rank)])
        .flatten()
        .copied()
        .collect()
}

/// Happy Eyeballs (RFC 8305) : la première adresse qui répond l'emporte, une adresse muette ne
/// retarde les autres que de [`ATTEMPT_DELAY`]. Lâcher le `JoinSet` ferme les autres essais.
///
/// shortcut: IPv4 et IPv6 sont résolues ensemble par le système ; à séparer si une réponse AAAA
/// lente retarde l'envoi.
pub(super) async fn race(
    addresses: Vec<SocketAddr>,
    trace: &Trace<'_>,
) -> io::Result<(TcpStream, SocketAddr)> {
    let mut waiting = addresses.into_iter();
    let mut attempts = JoinSet::new();
    let mut failure: Option<io::Error> = None;
    loop {
        if let Some(address) = waiting.next() {
            attempts.spawn(async move { (address, TcpStream::connect(address).await) });
        }
        let more = waiting.len() > 0;
        // Attend un échec, puis passe à l'adresse suivante ; ou le délai, s'il en reste une.
        tokio::select! {
            ended = attempts.join_next() => match ended {
                None => return Err(failure.unwrap_or(io::ErrorKind::NotFound.into())),
                Some(Err(cause)) => failure = Some(cause.into()),
                Some(Ok((address, Ok(stream)))) => return Ok((stream, address)),
                Some(Ok((address, Err(cause)))) => {
                    trace.emit(Event::AddressFailed(address));
                    // Un refus renseigne mieux qu'une route absente vers l'autre famille.
                    if failure.as_ref().is_none_or(|kept| kept.kind() != ConnectionRefused) {
                        failure = Some(cause);
                    }
                }
            },
            () = tokio::time::sleep(ATTEMPT_DELAY), if more => {}
        }
    }
}
