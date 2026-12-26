//! Choix du proxy : réglage de la requête, variables d'environnement ou réglages de Windows.

use super::endpoint::{Endpoint, is_loopback, parse_setting};
use crate::error::{Code, Error, Result};
use crate::request::{ManualProxy, Proxy, ProxyKind, ProxyMethod, Resolved, account_secrets};
use crate::vault::Secret;
use percent_encoding::percent_decode_str;
use url::{Host, Url};

/// Proxys retenus dans la réponse d'un script. Chacun peut coûter une attente.
const MAX_ANSWERS: usize = 16;

/// Ce qui a désigné le proxy d'une étape, ou décidé de s'en passer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxySource {
    /// Écrit dans la collection, ou saisi dans l'application.
    Chosen,
    Environment,
    /// Réglages Internet de Windows.
    System,
    /// Script que ces réglages désignent, ou l'application.
    Script,
    /// Script que le réseau annonce (WPAD).
    Detected,
}

/// Ce qui recevrait une requête.
#[derive(Clone)]
pub enum Planned {
    Direct,
    Through(ManualProxy),
    /// Un script choisira, à l'envoi : le jouer peut contacter son serveur et le DNS.
    ByScript,
}

/// Où chercher le proxy d'une adresse, dans l'ordre de Windows : chaque source prend le relais si la précédente ne donne rien.
#[derive(Default)]
pub(super) struct Sources {
    /// Script que le réseau annonce.
    pub detects: bool,
    /// Adresse ou chemin d'un script.
    pub script: Option<String>,
    pub fixed: Option<(ManualProxy, ProxySource)>,
}

/// Proxy qui recevrait cette requête, exclusions et réglages du système compris. C'est lui, et non [`Resolved::proxy`], qu'il faut montrer
/// et faire accepter. Ne contacte personne.
///
/// La détection automatique n'y figure pas : Windows l'active partout, et presque aucun réseau n'y répond. Ce qu'elle a donné se lit
/// après l'envoi, dans [`super::Hop::proxy_source`].
pub fn proxy_for(request: &Resolved) -> Result<Planned> {
    let sources = sources(&request.proxy, &Endpoint::parse(&request.url)?.0)?;
    Ok(match (sources.script, sources.fixed) {
        (Some(_), _) => Planned::ByScript,
        (None, Some((proxy, _))) => Planned::Through(proxy),
        (None, None) => Planned::Direct,
    })
}

/// Un proxy saisi à la main ne sert pas, et seulement à cause de la règle de [`sources`] sur ce poste : rien d'autre
/// ne le dirait à l'utilisateur.
pub(super) fn is_set_aside(proxy: &Proxy, endpoint: &Endpoint) -> bool {
    let is_wanted = matches!(proxy, Proxy::Manual(proxy) if !is_bypassed(&proxy.bypass, endpoint));
    is_wanted && is_kept_local(proxy, endpoint)
}

/// Ce poste se joint directement, sauf par un proxy saisi à la main qui s'y trouve aussi.
fn is_kept_local(proxy: &Proxy, endpoint: &Endpoint) -> bool {
    let is_here = |proxy: &ManualProxy| parse_setting(&proxy.host).is_some_and(|h| is_loopback(&h));
    is_loopback(&endpoint.host) && !matches!(proxy, Proxy::Manual(proxy) if is_here(proxy))
}

/// Proxys à employer pour ce serveur. Aucune source : il se joint directement.
///
/// Comme dans les navigateurs et Windows, ce poste est joint directement. Un proxy lointain chercherait ces
/// adresses chez lui, et recevrait en clair les cookies `Secure` que le bocal n'envoie ainsi qu'à ce poste.
/// Un proxy saisi à la main et placé sur ce poste (analyse, tunnel SSH) sert, lui : c'est là qu'on l'attend.
pub(super) fn sources(proxy: &Proxy, endpoint: &Endpoint) -> Result<Sources> {
    let mut sources = Sources::default();
    if is_kept_local(proxy, endpoint) {
        return Ok(sources);
    }
    match proxy {
        Proxy::Off => {}
        Proxy::Manual(manual) => sources.fixed = Some((manual.clone(), ProxySource::Chosen)),
        Proxy::Script(address) => sources.script = Some(address.clone()),
        Proxy::System => sources = system(endpoint)?,
    }
    let is_used = |(proxy, _): &(ManualProxy, _)| !is_bypassed(&proxy.bypass, endpoint);
    sources.fixed = sources.fixed.filter(is_used);
    Ok(sources)
}

fn system(endpoint: &Endpoint) -> Result<Sources> {
    let found = from_environment(&read_variable, endpoint.tls)?;
    #[cfg(windows)]
    if found.is_none() {
        let settings = super::winhttp::settings();
        let failed = |cause| Error::new(Code::NetProxySettings, []).caused_by(cause);
        return from_windows(&settings.map_err(failed)?, endpoint);
    }
    Ok(Sources {
        fixed: found.map(|proxy| (proxy, ProxySource::Environment)),
        ..Sources::default()
    })
}

/// Une valeur qui n'est pas du texte sera refusée à la lecture, plutôt qu'ignorée en silence.
fn read_variable(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// Comptes du proxy du système. Rien d'autre ne les connaît, et un serveur ou un proxy peut les renvoyer.
pub(crate) fn system_secrets() -> Vec<Secret> {
    accounts(&read_variable)
}

pub(super) fn accounts(read: &dyn Fn(&str) -> Option<String>) -> Vec<Secret> {
    let proxies = [false, true].map(|tls| from_environment(read, tls));
    // Une variable illisible ne sert à rien : l'envoi qui en aurait besoin la refuse.
    let proxies = proxies.into_iter().flatten().flatten();
    let accounts = proxies.filter_map(|proxy| proxy.credentials);
    accounts
        .flat_map(|(user, password)| account_secrets(&user, password.expose()))
        .collect()
}

/// Variables habituelles, minuscules d'abord comme curl. Une variable vide vaut absente.
pub(super) fn from_environment(
    read: &dyn Fn(&str) -> Option<String>,
    tls: bool,
) -> Result<Option<ManualProxy>> {
    let first = |names: &[&'static str]| {
        let mut set = names
            .iter()
            .filter_map(|name| read(name).map(|value| (*name, value)));
        set.find(|(_, value)| !value.trim().is_empty())
    };
    let own = if tls {
        ["https_proxy", "HTTPS_PROXY"]
    } else {
        ["http_proxy", "HTTP_PROXY"]
    };
    let Some((name, value)) = first(&own).or_else(|| first(&["all_proxy", "ALL_PROXY"])) else {
        return Ok(None);
    };
    let unreadable = || Error::new(Code::NetProxyVariable, [("name", name.to_owned())]);
    let mut proxy = parse_server(&value, "http").ok_or_else(unreadable)?;
    if let Some((_, list)) = first(&["no_proxy", "NO_PROXY"]) {
        proxy.bypass = split_list(&list);
    }
    Ok(Some(proxy))
}

/// Réglages Internet de l'utilisateur, tels que Windows les donne.
#[cfg(any(windows, test))]
#[derive(Default)]
pub(super) struct WindowsSettings {
    pub detects: bool,
    pub script: String,
    /// `hôte:port`, ou `http=hôte:port;https=hôte:port;socks=hôte:port`.
    pub server: String,
    pub bypass: String,
}

#[cfg(any(windows, test))]
pub(super) fn from_windows(settings: &WindowsSettings, endpoint: &Endpoint) -> Result<Sources> {
    let script = settings.script.trim();
    let fixed = match fixed(settings, endpoint) {
        // Un script passe avant, et peut répondre.
        Err(error) if script.is_empty() => return Err(error),
        fixed => fixed.unwrap_or_default(),
    };
    Ok(Sources {
        detects: settings.detects,
        script: (!script.is_empty()).then(|| script.to_owned()),
        fixed: fixed.map(|proxy| (proxy, ProxySource::System)),
    })
}

#[cfg(any(windows, test))]
fn fixed(settings: &WindowsSettings, endpoint: &Endpoint) -> Result<Option<ManualProxy>> {
    if settings.server.trim().is_empty() {
        return Ok(None);
    }
    let entry = |name: &str| {
        let mut entries = settings.server.split(';').filter_map(|e| e.split_once('='));
        entries.find_map(|(key, value)| key.trim().eq_ignore_ascii_case(name).then_some(value))
    };
    let own = if endpoint.tls { "https" } else { "http" };
    let (server, scheme) = if !settings.server.contains('=') {
        (settings.server.as_str(), "http")
    } else if let Some(server) = entry(own) {
        (server, "http")
    } else if let Some(server) = entry("socks") {
        (server, "socks4")
    } else {
        return Ok(None);
    };
    let unreadable = || Error::new(Code::NetProxySettings, []);
    let mut proxy = parse_server(server, scheme).ok_or_else(unreadable)?;
    proxy.bypass = split_list(&settings.bypass);
    Ok(Some(proxy))
}

/// Réponse d'un script : `PROXY hôte:port; SOCKS hôte:port; DIRECT`, à essayer dans l'ordre. `None` : connexion directe. Comme dans les
/// navigateurs, une réponse vide veut dire la même chose, et une entrée illisible est sautée ; toutes illisibles, il n'y a pas de réponse.
/// Comme Windows, une virgule sépare aussi deux entrées, et une barre finale ne compte pas.
pub(super) fn from_script(answer: &str) -> Option<Vec<Option<ManualProxy>>> {
    if answer.trim().is_empty() {
        return Some(vec![None]);
    }
    let entry = |entry: &str| {
        let (kind, server) = entry.split_once(char::is_whitespace).unwrap_or((entry, ""));
        let (kind, server) = (kind.to_ascii_uppercase(), server.trim());
        let server = server.strip_suffix('/').unwrap_or(server);
        let scheme = match &*kind {
            "DIRECT" => return Some(None),
            "PROXY" | "HTTP" => "http",
            "HTTPS" => "https",
            "SOCKS" | "SOCKS4" => "socks4",
            "SOCKS5" => "socks5",
            _ => return None,
        };
        // Ni adresse entière, ni compte : lue comme une URL, `http://proxy` donnerait le proxy « http ».
        let is_server = !server.contains(['/', '@', '?', '#', '\\']);
        let proxy = parse_server(&format!("{scheme}://{server}"), scheme);
        let is_joinable = |proxy: &ManualProxy| is_server && Endpoint::of_proxy(proxy).is_ok();
        proxy.filter(is_joinable).map(Some)
    };
    let read = answer.split([';', ',']).map(str::trim).filter_map(entry);
    let read: Vec<_> = read.take(MAX_ANSWERS).collect();
    (!read.is_empty()).then_some(read)
}

/// `[schéma://][compte[:mot de passe]@]hôte[:port]`.
fn parse_server(text: &str, default_scheme: &str) -> Option<ManualProxy> {
    let text = text.trim();
    let url = if text.contains("://") {
        Url::parse(text)
    } else {
        Url::parse(&format!("{default_scheme}://{text}"))
    };
    let url = url.ok()?;
    let (kind, default_port) = match url.scheme() {
        "http" => (ProxyKind::Http, 80),
        "https" => (ProxyKind::Https, 443),
        "socks4" | "socks4a" => (ProxyKind::Socks4, 1080),
        "socks" | "socks5" | "socks5h" => (ProxyKind::Socks5, 1080),
        _ => return None,
    };
    let decode = |text| percent_decode_str(text).decode_utf8().ok();
    let user = decode(url.username())?;
    let password = decode(url.password().unwrap_or_default())?;
    let credentials =
        (!user.is_empty()).then(|| (user.into_owned(), Secret::new(password.into_owned())));
    // Le système ne dit pas comment s'authentifier : son compte s'il en donne un, sinon la session ouverte, si le proxy la demande.
    let method = match credentials {
        Some(_) => ProxyMethod::Basic,
        None => ProxyMethod::Session,
    };
    Some(ManualProxy {
        kind,
        host: url.host_str().filter(|host| !host.is_empty())?.to_owned(),
        port: url.port().unwrap_or(default_port),
        credentials,
        method,
        is_host_secret: false,
        bypass: Vec::new(),
    })
}

fn split_list(text: &str) -> Vec<String> {
    let separator = |c: char| c == ',' || c == ';' || c.is_whitespace();
    let items = text.split(separator).filter(|item| !item.is_empty());
    items.map(str::to_owned).collect()
}

pub(super) fn is_bypassed(patterns: &[String], endpoint: &Endpoint) -> bool {
    patterns
        .iter()
        .any(|pattern| matches(pattern.trim(), endpoint))
}

/// `*`, `hôte`, `.domaine`, `*.domaine`, `10.0.*`, `adresse`, chacun suivi au besoin de `:port`, et
/// `<local>` de Windows. Comme curl, `domaine` couvre aussi ses sous-domaines.
fn matches(pattern: &str, endpoint: &Endpoint) -> bool {
    let (pattern, port) = split_port(pattern);
    if pattern.is_empty() || port.is_some_and(|port| port != endpoint.port) {
        return false;
    }
    let host = match &endpoint.host {
        Host::Domain(name) => name.trim_end_matches('.').to_owned(),
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => ip.to_string(),
    };
    let is_name = matches!(endpoint.host, Host::Domain(_));
    if pattern.eq_ignore_ascii_case("<local>") {
        return is_name && !host.contains('.');
    }
    if pattern.contains('*') {
        return matches_wildcard(&pattern.to_lowercase(), &host);
    }
    match parse_setting(pattern.trim_start_matches('.')) {
        Some(Host::Domain(domain)) => {
            let parent = host.strip_suffix(domain.trim_end_matches('.'));
            is_name && parent.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }
        Some(address) => address == endpoint.host,
        None => false,
    }
}

pub(super) fn split_port(pattern: &str) -> (&str, Option<u16>) {
    // Un motif n'est pas une adresse valable : c'est le second `:` qui le dit.
    let is_bare_ipv6 = !pattern.starts_with('[') && pattern.matches(':').count() > 1;
    let split = pattern.rsplit_once(':').filter(|_| !is_bare_ipv6);
    match split.and_then(|(host, port)| Some((host, port.parse().ok()?))) {
        Some((host, port)) => (host, Some(port)),
        None => (pattern, None),
    }
}

pub(super) fn matches_wildcard(pattern: &str, text: &str) -> bool {
    let mut pieces = pattern.split('*');
    let start = pieces.next().unwrap_or_default();
    let end = pieces.next_back().unwrap_or_default();
    let middle = text
        .strip_prefix(start)
        .and_then(|text| text.strip_suffix(end));
    let Some(mut rest) = middle else {
        return false;
    };
    pieces.all(|piece| match rest.split_once(piece) {
        Some((_, after)) => {
            rest = after;
            true
        }
        None => false,
    })
}
