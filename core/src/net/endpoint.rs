//! Découpage de l'URL, sans jamais la normaliser.

use crate::error::{Code, Error, Result};
use crate::request::{ManualProxy, ProxyKind};
use std::net::Ipv6Addr;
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
