//! Proxy de la collection, sinon celui de l'application.

use super::values::Values;
use super::{Chain, Defaults, ManualProxy, Proxy, ProxyKind, ProxyMethod, login, text};
use crate::error::{Code, Error, Result};
use crate::model::{ProxyAuth, ProxyConfig};
use crate::vault::Secret;
use url::Host;

const PROTOCOLS: [(&str, ProxyKind, u16); 4] = [
    ("http", ProxyKind::Http, 80),
    ("https", ProxyKind::Https, 443),
    ("socks4", ProxyKind::Socks4, 1080),
    ("socks5", ProxyKind::Socks5, 1080),
];

/// Comme dans Bruno (`cert-utils.js`) : `disabled` coupe tout proxy, sinon `inherit`, absent valant
/// `true`, donne celui de l'application.
pub(super) fn resolve(chain: &Chain, defaults: &Defaults, values: &mut Values) -> Result<Proxy> {
    // Ce qui suit n'est plus une partie de la requête.
    values.place = None;
    match &chain.collection.config.proxy {
        Some(proxy) if proxy.disabled => Ok(Proxy::Off),
        Some(proxy) if proxy.inherit == Some(false) => {
            manual(&proxy.config, values).map(Proxy::Manual)
        }
        _ => {
            if let Proxy::Manual(manual) = &defaults.proxy
                && let Some((user, password)) = &manual.credentials
            {
                hide(user, password.expose(), values);
            }
            Ok(defaults.proxy.clone())
        }
    }
}

fn manual(config: &ProxyConfig, values: &mut Values) -> Result<ManualProxy> {
    let (kind, default_port) = protocol(config, values)?;
    let written = values.render(text(&config.hostname))?;
    let mut host = written.text.trim().to_owned();
    let refused = || Error::new(Code::RequestProxyHost, []);
    if host.is_empty() {
        return Err(refused());
    }
    if written.is_complete {
        // Tel que `net` le joint : en minuscules et en punycode. C'est lui que l'utilisateur accepte, et une lettre qui en
        // imite une autre s'y voit. Une adresse IPv6 peut être écrite sans crochets.
        let joined = host.parse().map(Host::Ipv6).or_else(|_| Host::parse(&host));
        host = joined
            .map_err(|cause| refused().caused_by(cause))?
            .to_string();
    }
    if written.is_secret && written.is_complete {
        values.hide_text(&host);
    }
    let port = values.render(text(&config.port))?;
    let port = match port.text.trim() {
        "" => default_port,
        _ if !port.is_complete => default_port,
        port => {
            let parsed = port.parse().ok().filter(|&port| port != 0);
            parsed.ok_or_else(|| Error::new(Code::RequestProxyPort, []))?
        }
    };
    let auth = config.auth.as_ref().filter(|auth| !auth.disabled);
    let account = auth.map(|auth| credentials(kind, auth, values));
    let (method, credentials) = account.transpose()?.unwrap_or_default();
    let bypass = values.render(text(&config.bypass_proxy))?.text;
    let bypass = bypass.split(|c: char| c == ',' || c == ';' || c.is_whitespace());
    Ok(ManualProxy {
        kind,
        host,
        port,
        credentials,
        method,
        is_host_secret: written.is_secret,
        bypass: bypass
            .filter(|host| !host.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

fn protocol(config: &ProxyConfig, values: &mut Values) -> Result<(ProxyKind, u16)> {
    let written = values.render(text(&config.protocol))?;
    let name = match written.text.trim() {
        "" => "http",
        _ if !written.is_complete => "http",
        name => name,
    };
    let mut known = PROTOCOLS.iter();
    match known.find(|(known, ..)| known.eq_ignore_ascii_case(name)) {
        Some((_, kind, port)) => Ok((*kind, *port)),
        None => {
            let choices = PROTOCOLS.map(|(name, ..)| name).join(", ");
            Err(Error::new(
                Code::RequestProxyProtocol,
                [("choices", choices)],
            ))
        }
    }
}

fn credentials(
    kind: ProxyKind,
    auth: &ProxyAuth,
    values: &mut Values,
) -> Result<(ProxyMethod, Option<(String, Secret)>)> {
    let (user, password) = (text(&auth.username), text(&auth.password));
    let user = values.render(user)?;
    if let Some((method, account)) = login::proxy(kind, &user, password, values)? {
        return Ok((ProxyMethod::Login(method), account));
    }
    let password = values.render_sensitive(password)?;
    if !user.is_complete {
        // La méthode manque peut-être avec le nom : envoyée quand même, la requête ne livre pas le mot de passe en Basic.
        return Ok((ProxyMethod::Basic, None));
    }
    if password.is_complete {
        hide(&user.text, &password.text, values);
    }
    let is_empty = user.text.is_empty() && password.text.is_empty();
    let account = (!is_empty).then(|| (user.text, Secret::new(password.text)));
    Ok((ProxyMethod::Basic, account))
}

fn hide(user: &str, password: &str, values: &mut Values) {
    for secret in account_secrets(user, password) {
        values.hide_text(secret.expose());
    }
}

/// Ce qu'il faut masquer d'un compte : le mot de passe, et la paire que l'en-tête porte en base64, où un mot de passe
/// court ne serait pas reconnu. Le nom se montre, comme celui d'une authentification `basic` : masqué partout, il
/// rendrait des adresses et des réponses illisibles. Sans mot de passe, c'est un jeton.
pub(crate) fn account_secrets(user: &str, password: &str) -> Vec<Secret> {
    if password.is_empty() {
        return vec![Secret::new(user)];
    }
    vec![
        Secret::new(password),
        Secret::new(format!("{user}:{password}")),
    ]
}
