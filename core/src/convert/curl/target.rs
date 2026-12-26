//! Adresse et proxy d'une commande.

use super::CurlProxy;
use crate::convert::import::Notes;
use crate::convert::postman::{after_scheme, cut, note_protocol, take_account, without_names};
use crate::error::Code;
use crate::model::Credentials;
use crate::vars::next_placeholder;
use crate::vault::Secret;
use percent_encoding::{CONTROLS, percent_decode_str, utf8_percent_encode};
use serde_json::json;

pub(super) struct Target {
    pub url: String,
    /// Identifiants écrits dans l'adresse.
    pub account: Option<Credentials>,
    /// Elle porte des `{{…}}`.
    pub is_template: bool,
}

/// `has_no_pattern` : `-g`. `is_as_is` : `--path-as-is`.
pub(super) fn read(
    address: &str,
    has_no_pattern: bool,
    is_as_is: bool,
    notes: &mut Notes,
) -> Target {
    let is_template = !has_no_pattern && next_placeholder(address).is_some();
    let mut url = address.trim().to_owned();
    if !has_no_pattern {
        if has_pattern(&url) {
            notes.add(Code::ImportCurlPattern, []);
        }
        for c in ['{', '}', '[', ']'] {
            url = url.replace(&format!("\\{c}"), &c.to_string());
        }
    }
    note_protocol(&url, notes);
    let account = take_account(&url).map(|(account, rest)| {
        url = rest;
        account
    });
    let mut target = Target {
        url,
        account,
        is_template,
    };
    let (path, query, hash) = target.parts();
    let (host, path) = path.split_at(path_start(path));
    let plain = match is_as_is {
        true => path.to_owned(),
        false => without_dots(path),
    };
    let plain = match is_template {
        true => plain,
        false => encoded(&plain),
    };
    target.url = rebuilt(&(host.to_owned() + &plain), query, hash);
    target
}

/// curl développe `{a,b}` et `[1-3]` en plusieurs adresses. Une adresse IPv6 et un `{{…}}` n'en sont pas.
fn has_pattern(url: &str) -> bool {
    let text = without_names(url);
    let start = after_scheme(&text);
    let host = text[start..].split(['/', '?']).next().unwrap_or_default();
    let is_ipv6 = host.starts_with('[') || host.contains("@[");
    let from = if is_ipv6 { start + host.len() } else { 0 };
    let mut before = None;
    text[from..].chars().any(|c| {
        let is_escaped = before == Some('\\');
        before = Some(c);
        matches!(c, '{' | '[') && !is_escaped
    })
}

/// Début du chemin, après l'hôte.
fn path_start(url: &str) -> usize {
    let host = after_scheme(url);
    let path = without_names(url)[host..].find('/');
    path.map_or(url.len(), |at| host + at)
}

/// Hors de l'ASCII, curl encode le chemin, en minuscules. Il garde les `%XX` déjà écrits, et laisse les paramètres.
fn encoded(path: &str) -> String {
    let mut encoded = String::new();
    for c in path.chars() {
        if c.is_ascii() {
            encoded.push(c);
        } else {
            let escapes = utf8_percent_encode(c.encode_utf8(&mut [0; 4]), CONTROLS).to_string();
            encoded.push_str(&escapes.to_ascii_lowercase());
        }
    }
    encoded
}

fn rebuilt(path: &str, query: &str, hash: &str) -> String {
    let query = if query.is_empty() {
        String::new()
    } else {
        format!("?{query}")
    };
    let hash = if hash.is_empty() {
        String::new()
    } else {
        format!("#{hash}")
    };
    format!("{path}{query}{hash}")
}

/// Retire `.` et `..` comme la RFC 3986, section 5.2.4, même écrits `%2e`.
fn without_dots(path: &str) -> String {
    let segments: Vec<_> = path.split('/').collect();
    let last = segments.len().saturating_sub(1);
    let mut kept: Vec<&str> = Vec::new();
    for (rank, segment) in segments.iter().enumerate() {
        let dots = segment.to_ascii_lowercase().replace("%2e", ".");
        if rank == 0 || !matches!(dots.as_str(), "." | "..") {
            kept.push(segment);
            continue;
        }
        if dots == ".." && kept.len() > 1 {
            kept.pop();
        }
        if rank == last {
            kept.push("");
        }
    }
    kept.join("/")
}

impl Target {
    /// Chemin, paramètres et ancre.
    pub fn parts(&self) -> (&str, &str, &str) {
        cut(&self.url)
    }

    /// Ajoute les paramètres de `-G` et de `--url-query`. curl en écrit les `%XX` en minuscules.
    pub fn add_query(&mut self, added: &[String]) {
        let (path, query, hash) = self.parts();
        let added = added.iter().map(|part| lower_escapes(part));
        let query = [query.to_owned()].into_iter().chain(added);
        let query: Vec<_> = query.filter(|part| !part.is_empty()).collect();
        self.url = rebuilt(path, &query.join("&"), hash);
    }

    /// Le fichier envoyé vers un dossier y garde son nom, sauf si l'adresse a des paramètres. curl récrit alors le chemin.
    pub fn add_file(&mut self, name: &str) {
        let (path, query, hash) = self.parts();
        let has_path = path_start(path) < path.len();
        let path = match (has_path, path.ends_with('/')) {
            _ if !query.is_empty() => return,
            (true, true) => format!("{path}{name}"),
            (false, _) => format!("{path}/{name}"),
            _ => return,
        };
        self.url = rebuilt(&lower_escapes(&path), "", hash);
    }
}

fn lower_escapes(text: &str) -> String {
    let mut parts = text.split('%');
    let mut lower = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part
            .get(..2)
            .filter(|two| two.bytes().all(|byte| byte.is_ascii_hexdigit()));
        lower.push('%');
        lower.push_str(&digits.unwrap_or_default().to_ascii_lowercase());
        lower.push_str(&part[digits.map_or(0, str::len)..]);
    }
    lower
}

#[derive(Default)]
pub(super) struct Proxy {
    /// Protocole et adresse.
    address: Option<(&'static str, String)>,
    user: Option<String>,
    bypass: Option<String>,
}

impl Proxy {
    /// Faux : ce n'est pas une option de proxy.
    pub fn option(&mut self, name: &str, value: &str) -> bool {
        let protocol = match name {
            "proxy" | "proxy1.0" => "http",
            "socks4" | "socks4a" => "socks4",
            "socks5" | "socks5-hostname" => "socks5",
            "proxy-user" => {
                self.user = Some(value.to_owned());
                return true;
            }
            "noproxy" => {
                self.bypass = Some(value.to_owned());
                return true;
            }
            _ => return false,
        };
        self.address = Some((protocol, value.to_owned()));
        true
    }

    /// Une adresse vide coupe tout proxy.
    pub fn finish(self, notes: &mut Notes) -> Option<CurlProxy> {
        let (protocol, address) = self.address.filter(|(_, address)| !address.is_empty())?;
        let (scheme, rest) = address.split_once("://").unwrap_or((protocol, &address));
        let scheme = scheme.to_ascii_lowercase();
        // Le `h` et le `a` demandent au proxy de résoudre les noms : c'est ce que nous faisons toujours.
        let scheme = scheme.trim_end_matches('h').trim_end_matches('a');
        let (rest, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let (account, server) = rest.rsplit_once('@').unwrap_or(("", rest));
        let account = match account {
            "" => self.user.unwrap_or_default(),
            account => percent_decode_str(account).decode_utf8_lossy().into_owned(),
        };
        // `[::1]:3128` : les deux-points de l'adresse n'annoncent pas le port.
        let (host, port) = match server.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => (host, port),
            _ => (server, "1080"),
        };
        let bypass = self.bypass.unwrap_or_default();
        // Un `/` dans un mot de passe non encodé en fait passer le début pour un hôte et un port. Et pour curl, `{{…}}` n'est
        // pas une variable : le proxy ne doit pas en lire une.
        let is_malformed = path.contains('@')
            || !port.bytes().all(|byte| byte.is_ascii_digit())
            || [server, &account, &bypass]
                .iter()
                .any(|text| next_placeholder(text).is_some());
        if is_malformed {
            notes.name(Code::ImportCurlOption, "option", "--proxy");
            return None;
        }
        notes.name(Code::ImportCurlProxy, "proxy", &format!("{host}:{port}"));
        let (user, password) = account.split_once(':').unwrap_or((&account, ""));
        // Seul, le nom est souvent un jeton.
        let is_alone = password.is_empty() && !user.is_empty();
        let name = "proxy_password";
        let hidden = format!("{{{{{name}}}}}");
        let secret = if is_alone { user } else { password };
        let password = (!secret.is_empty()).then(|| (name.to_owned(), Secret::new(secret)));
        let mut config = json!({ "protocol": scheme, "hostname": host, "port": port });
        if password.is_some() {
            config["auth"] = match is_alone {
                true => json!({ "username": hidden }),
                false => json!({ "username": user, "password": hidden }),
            };
        }
        if !bypass.is_empty() {
            config["bypassProxy"] = bypass.into();
        }
        Some(CurlProxy {
            value: json!({ "inherit": false, "config": config }),
            password,
        })
    }
}
