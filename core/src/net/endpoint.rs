//! Découpage de l'URL, sans jamais la normaliser.

use crate::error::{Code, Error, Result};
use crate::request::{ManualProxy, ProxyKind};
use std::net::{IpAddr, Ipv6Addr};
use url::Host;

/// Longueur maximale d'un nom DNS (RFC 1035).
const MAX_NAME: usize = 253;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub tls: bool,
    pub host: Host,
    pub port: u16,
}

impl Endpoint {
    /// Rend aussi la cible (chemin et requête), à l'octet près. L'ancre n'est jamais envoyée.
    pub fn parse(url: &str) -> Result<(Self, String)> {
        Self::split(url).ok_or_else(|| Error::new(Code::NetUrl, []))
    }

    /// Où joindre ce proxy.
    pub fn of_proxy(proxy: &ManualProxy) -> Result<Self> {
        Ok(Self {
            tls: proxy.kind == ProxyKind::Https,
            // L'hôte refusé n'est pas cité : une URL avec mot de passe a pu être collée à sa place.
            host: parse_setting(&proxy.host).ok_or_else(|| Error::new(Code::NetProxyHost, []))?,
            port: proxy.port,
        })
    }

    fn split(url: &str) -> Option<(Self, String)> {
        let (scheme, rest) = url.split_once("://")?;
        let tls = match scheme.to_ascii_lowercase().as_str() {
            "http" => false,
            "https" => true,
            _ => return None,
        };
        let rest = rest.split('#').next().unwrap_or_default();
        let (authority, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        // Le port suit le dernier « : », sauf si ce « : » appartient à une adresse IPv6.
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, "")) if !host.ends_with(':') => (host, None),
            Some((host, port)) if !port.contains(']') => (host, Some(port.parse().ok()?)),
            _ => (authority, None),
        };
        let endpoint = Self {
            tls,
            host: parse_host(host)?,
            port: port.unwrap_or(if tls { 443 } else { 80 }),
        };
        let slash = if target.starts_with('/') { "" } else { "/" };
        Some((endpoint, format!("{slash}{target}")))
    }

    /// `hôte:port`, forme exigée par CONNECT.
    pub fn authority(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// `https://hôte`, sans le port du schéma.
    pub fn origin(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}", self.host_header())
    }

    /// Valeur de `Host` : le port par défaut est omis.
    pub fn host_header(&self) -> String {
        match (self.tls, self.port) {
            (true, 443) | (false, 80) => self.host.to_string(),
            _ => self.authority(),
        }
    }
}

/// Nom international converti en Punycode (IDNA), adresse IPv4, ou IPv6 entre crochets.
/// Refuse les caractères interdits dans un hôte, dont `@` : pas d'identifiants dans l'URL.
pub(super) fn parse_host(text: &str) -> Option<Host> {
    // shortcut: pas de zone IPv6 (`fe80::1%eth0`), à lever si une adresse de lien local est demandée.
    Host::parse(text)
        .ok()
        .filter(|host| !matches!(host, Host::Domain(name) if name.len() > MAX_NAME))
}

/// Hôte d'un réglage : une adresse IPv6 peut y être écrite sans crochets.
pub(super) fn parse_setting(text: &str) -> Option<Host> {
    match text.parse::<Ipv6Addr>() {
        Ok(address) => Some(Host::Ipv6(address)),
        Err(_) => parse_host(text),
    }
}

/// Ce poste lui-même.
pub(crate) fn is_loopback<S: AsRef<str>>(host: &Host<S>) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.as_ref();
            name == "localhost" || name.ends_with(".localhost")
        }
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    }
}

/// Cette étape a lu ce que personne n'atteint depuis Internet : ce poste, ou une adresse d'un réseau privé. À travers un proxy, l'adresse
/// jointe est la sienne : seule celle qu'écrit la requête le dit alors, et un nom d'intranet y passe pour public.
pub(crate) fn is_private(hop: &super::Hop) -> bool {
    let is_kept = |ip: IpAddr| match ip.to_canonical() {
        IpAddr::V4(ip) => {
            // 100.64.0.0/10 : opérateurs et réseaux privés virtuels.
            let is_shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xC0 == 64;
            is_shared
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                // Une connexion vers 0.0.0.0, ou vers [::], atteint ce poste.
                || ip.is_unspecified()
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_unspecified()
        }
    };
    if hop.proxy.is_none() {
        return is_kept(hop.remote.ip());
    }
    let written = Endpoint::parse(&hop.request.url).map(|(written, _)| written.host);
    written.is_ok_and(|host| match host {
        Host::Ipv4(ip) => is_kept(ip.into()),
        Host::Ipv6(ip) => is_kept(ip.into()),
        Host::Domain(_) => is_loopback(&host),
    })
}
