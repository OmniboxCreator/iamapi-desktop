//! URL envoyée.
//!
//! **Rien n'est normalisé** : `/a/../b`, `//`, `%2F`, `+`, `:` et `&&` ressortent à l'octet près
//! (D-NET-03). Bruno, lui, réduit `/a/../b` à `/b`.
//!
//! **Règle d'encodage**, la même pour le chemin et la requête :
//! - `encodeUrl` actif, ou absent à tous les niveaux : les caractères qu'une URL admet (RFC 3986,
//!   réservés compris) et les `%XX` déjà écrits ne changent pas ; tout le reste (espace, accents,
//!   `"<>\^{|}`, « % » isolé, `#` venu d'une valeur) devient `%XX`, en UTF-8 ;
//! - `encodeUrl` à `false` : l'URL part telle quelle. Une espace, un caractère de contrôle ou un `#`
//!   venu d'une valeur couperait la ligne de requête : c'est une erreur.
//!
//! **Paramètres de requête** : comme dans Bruno 4.4.0 (`prepare-request.js`, puis octets reçus de
//! `bru`), `url` fait foi. Les `params` de type `query` ne sont que son reflet dans l'éditeur et ne
//! sont pas lus à l'envoi : un paramètre désactivé est absent de `url`, un doublon y figure deux
//! fois, une ligne présente seulement dans `params` ne part pas.

use super::values::Values;
use super::{Header, HeaderOrigin};
use crate::error::{Code, Error, Result};
use crate::model::{Http, Param, ParamKind};
use crate::vars::{Missing, keys, next_placeholder};
use crate::vault::Secret;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;
use url::{Host, form_urlencoded, quirks};

pub(super) struct Address {
    /// `schéma://hôte:port`, comme écrits. Vide : rien n'est encore écrit.
    server: String,
    /// Chemin et requête.
    target: String,
    pub host: Header,
}

impl Address {
    /// À appeler avant toute autre substitution : les secrets déjà retenus sont alors ceux de l'URL.
    pub fn resolve(http: &Http, is_encoded: bool, values: &mut Values) -> Result<Self> {
        if super::text(&http.url).trim().is_empty() {
            return Ok(Self {
                server: String::new(),
                target: String::new(),
                host: Header::automatic("Host", String::new(), HeaderOrigin::Automatic),
            });
        }
        let (url, host_secrets) = fill(super::text(&http.url), &http.params, values)?;
        let mask = mask_missing(&url, &values.missing);
        // Le découpage se fait sur le masque : le nom d'une variable absente peut contenir « / ».
        let (scheme, host_mask, target_mask) = split(&mask);
        let written = &url[url.len() - host_mask.len() - target_mask.len()..];
        let (authority, target) = written.split_at(host_mask.len());
        let is_tls = scheme.eq_ignore_ascii_case("https");
        if !is_tls && !scheme.eq_ignore_ascii_case("http") {
            return Err(Error::new(Code::RequestUrlScheme, []));
        }
        let host = host(authority, host_mask, is_tls, host_secrets, values)?;
        let server = format!("{scheme}://{authority}");
        if !is_encoded {
            if let Some(at) = cut(target, target_mask) {
                let position = (server.chars().count() + at + 1).to_string();
                let params = [("position", position)];
                return Err(Error::new(Code::RequestUrlCharacter, params));
            }
            return Ok(Self {
                server,
                target: target.to_owned(),
                host,
            });
        }
        // Cette règle est propre à ce fichier : personne d'autre ne retrouverait la forme envoyée.
        for secret in values.secrets.clone() {
            values.hide_text(&encoded(secret.expose()));
        }
        Ok(Self {
            server,
            target: encoded(target),
            host,
        })
    }

    pub fn set_query(&mut self, name: &str, value: &str) {
        self.target = with_query(&self.target, name, value);
    }

    /// Vide si l'adresse l'est, même avec une clé d'API à y mettre.
    pub fn into_url(self) -> String {
        if self.server.is_empty() {
            return String::new();
        }
        self.server + &self.target
    }
}

/// Ajoute cette paire à une adresse sans ancre et retire celles du même nom, comme Bruno, mais sans
/// réécrire les autres.
pub(crate) fn with_query(address: &str, name: &str, value: &str) -> String {
    let kept = without_pairs(address, |found, _| found == name);
    let mark = match kept.split_once('?') {
        None => "?",
        Some((_, "")) => "",
        Some(_) => "&",
    };
    let pair = form_urlencoded::Serializer::new(String::new())
        .append_pair(name, value)
        .finish();
    format!("{kept}{mark}{pair}")
}

/// Retire d'une adresse sans ancre les paires, lues décodées, que désigne `is_dropped`. Les autres ne sont pas réécrites.
pub(crate) fn without_pairs(address: &str, is_dropped: impl Fn(&str, &str) -> bool) -> String {
    let Some((path, query)) = address.split_once('?') else {
        return address.to_owned();
    };
    let is_kept = |pair: &&str| {
        let mut parsed = form_urlencoded::parse(pair.as_bytes());
        parsed
            .next()
            .is_none_or(|(name, value)| !is_dropped(&name, &value))
    };
    let kept: Vec<_> = query.split('&').filter(is_kept).collect();
    match kept.is_empty() {
        true => path.to_owned(),
        false => format!("{path}?{}", kept.join("&")),
    }
}

/// Retire l'ancre, remplit les paramètres de chemin et substitue les variables. Le découpage se fait
/// sur le gabarit : la ponctuation d'une valeur n'y crée ni paramètre, ni ancre. Écart voulu : Bruno
/// cherche les `:id` dans l'URL substituée, donc aussi dans une valeur reçue d'un serveur.
///
/// Rend aussi le nombre de secrets, les premiers retenus, employés par le gabarit jusqu'à l'hôte.
///
/// shortcut: une valeur écrite en clair, très longue et reprise par des milliers de `:id` n'est pas
/// comptée dans la limite ; à lever si `store` ne borne pas la taille d'un fichier de requête.
fn fill(template: &str, params: &[Param], values: &mut Values) -> Result<(String, usize)> {
    let mask = masked(template, |_| true);
    let end = mask.find('#').unwrap_or(mask.len());
    let path_end = mask[..end].find('?').unwrap_or(end);
    let host_end = host_end(&mask[..path_end]);
    values.render(&template[..host_end])?;
    let host_secrets = values.secrets.len();
    let mut paths: HashMap<&str, &Param> = HashMap::new();
    for param in params
        .iter()
        .filter(|param| param.kind == Some(ParamKind::Path))
    {
        // Comme dans Bruno, la première ligne d'un nom compte seule, même désactivée.
        paths.entry(&param.name).or_insert(param);
    }
    let mut url = String::new();
    let mut from = 0;
    for slot in slots(&mask[..path_end], host_end) {
        url += &values.render(&template[from..slot.start])?.text;
        let written = &template[slot.clone()];
        let param = paths.get(&written[1..]).filter(|param| !param.disabled);
        let mut value = values.render(param.map_or(written, |param| &param.value))?;
        // Comme dans Bruno, un paramètre vide laisse `:id` dans l'URL.
        if value.text.trim().is_empty() {
            value = values.render(written)?;
        }
        url += &value.text;
        from = slot.end;
    }
    url += &values.render(&template[from..end])?.text;
    Ok((url, host_secrets))
}

/// Même longueur que `text`, chaque `{{…}}` dont le nom est retenu remplacé par des octets nuls.
fn masked(text: &str, is_kept: impl Fn(&str) -> bool) -> String {
    let mut mask = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, name, after)) = next_placeholder(rest) {
        let end = rest.len() - after.len();
        if is_kept(name) {
            mask.push_str(before);
            mask.extend(std::iter::repeat_n('\0', end - before.len()));
        } else {
            mask.push_str(&rest[..end]);
        }
        rest = after;
    }
    mask + rest
}

/// Efface les variables absentes : leur nom, encore écrit dans l'URL, n'est pas ce qui partira. Le
/// `{{…}}` venu d'une valeur, lui, reste.
fn mask_missing(url: &str, missing: &[Missing]) -> String {
    let names: HashSet<_> = missing.iter().map(|one| &*one.name).collect();
    // Un secret absent peut être cité par un chemin : `{{cle.hote}}`.
    let has_root = |name: &str| {
        keys(name)
            .first()
            .is_some_and(|root| names.contains(&**root))
    };
    masked(url, |name| names.contains(name) || has_root(name))
}

/// Fin de `schéma://hôte` dans le gabarit.
fn host_end(path: &str) -> usize {
    let start = match path.split_once("://") {
        Some((scheme, _)) if !scheme.contains('/') => scheme.len() + "://".len(),
        _ => 0,
    };
    path[start..].find('/').map_or(path.len(), |at| start + at)
}

/// Emplacements des `:nom` après l'hôte, deux-points compris. Comme dans Bruno : un segment entier, ou
/// une clé entre les parenthèses d'un segment OData, `Produits(:id)`.
fn slots(path: &str, host_end: usize) -> Vec<Range<usize>> {
    let mut slots = Vec::new();
    let mut start = host_end;
    for segment in path[host_end..].split('/') {
        if segment.starts_with(':') {
            slots.push(start..start + segment.len());
        }
        let keys = odata_keys(segment).unwrap_or(segment.len());
        for (at, _) in segment[keys..].match_indices(':') {
            let at = keys + at;
            let name = &segment[at + 1..];
            let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let len = name.find(|c| !is_word(c)).unwrap_or(name.len());
            slots.push(start + at..start + at + 1 + len);
        }
        start += segment.len() + 1;
    }
    slots.retain(|slot| {
        let name = &path[slot.start + 1..slot.end];
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
    });
    slots
}

/// Position des clés de `Entité(clés)`. L'entité peut venir d'une variable, dont le masque est nul.
fn odata_keys(segment: &str) -> Option<usize> {
    let (entity, keys) = segment.strip_suffix(')')?.split_once('(')?;
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"_.-\0".contains(&byte);
    let is_entity = !entity.is_empty() && entity.bytes().all(allowed);
    (is_entity && !keys.contains(')')).then_some(entity.len())
}

/// Schéma, `http` s'il manque, puis hôte et port, puis chemin et requête.
pub(crate) fn split(url: &str) -> (&str, &str, &str) {
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) if is_scheme(scheme) => (scheme, rest),
        _ => ("http", url),
    };
    let (authority, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    (scheme, authority, target)
}

fn is_scheme(text: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte);
    text.starts_with(|c: char| c.is_ascii_alphabetic()) && text.bytes().all(allowed)
}

fn host(
    authority: &str,
    mask: &str,
    is_tls: bool,
    host_secrets: usize,
    values: &mut Values,
) -> Result<Header> {
    // Une valeur `@autre.hote` enverrait la requête ailleurs que là où l'URL semble aller.
    if mask.contains('@') {
        return Err(Error::new(Code::RequestUrlCredentials, []));
    }
    let value = match host_header(authority, is_tls).map(|(_, header)| header) {
        Some(host) => host,
        // Il manque une variable : l'hôte n'a pas encore sa forme.
        None if mask.contains('\0') && cut(authority, mask).is_none() => authority.to_owned(),
        None => return Err(Error::new(Code::RequestUrlHost, [])),
    };
    let mut host = Header::automatic("Host", value, HeaderOrigin::Automatic);
    // Un secret peut porter une adresse entière.
    let parts = values.secrets[..host_secrets].iter();
    let parts = parts.map(|secret| split(secret.expose()).1);
    let parts = parts.filter(|part| !part.is_empty() && authority.contains(part));
    // `Host` porte le nom en minuscules, ou en punycode.
    let parts: Vec<_> = parts.collect();
    let sent: Vec<_> = parts.iter().map(|part| host_header(part, is_tls)).collect();
    host.sensitive = !sent.is_empty();
    // Joint à du texte, un secret accentué change tout le punycode : son écriture seule ne s'y retrouve plus.
    if !parts.iter().all(|part| part.is_ascii()) {
        let labels = host.value.split(['.', ':']);
        for label in labels.filter(|label| label.starts_with("xn--")) {
            values.hide_text(label);
        }
    }
    // Sans le port aussi : c'est ainsi que `net` le cite dans une erreur.
    let forms = sent
        .iter()
        .flatten()
        .flat_map(|(name, header)| [name, header]);
    for form in forms.filter(|form| host.value.contains(*form)) {
        values.hide_text(form);
    }
    Ok(host)
}

/// Hôte tel que `net` le lira dans l'URL, seul puis avec le port s'il n'est pas celui du schéma : l'en-tête
/// `Host` et l'hôte joint ne peuvent pas différer.
fn host_header(authority: &str, is_tls: bool) -> Option<(String, String)> {
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, "")) if !host.ends_with(':') => (host, None),
        Some((host, port)) if !port.contains(']') => (host, Some(port.parse::<u16>().ok()?)),
        _ => (authority, None),
    };
    let name = Host::parse(host).ok()?.to_string();
    let default = if is_tls { 443 } else { 80 };
    let header = match port.filter(|&port| port != default) {
        Some(port) => format!("{name}:{port}"),
        None => name.clone(),
    };
    Some((name, header))
}

/// Ce que ce secret devient dans l'adresse d'un serveur : tel quel, en minuscules, réduit à l'hôte s'il porte une adresse entière, et,
/// accentué, chaque nom en punycode de `server` où un de ses morceaux est joint à du texte.
pub(crate) fn host_forms(secret: &str, server: &str) -> Vec<Secret> {
    // L'en-tête `Host` et `Url::parse` ôtent ces blancs.
    let is_kept = |c: &char| !"\t\n\r".contains(*c);
    let secret: String = secret.trim().chars().filter(is_kept).collect();
    let (_, authority, _) = split(&secret);
    let written = [false, true].map(|is_tls| host_header(authority, is_tls));
    let mut forms: Vec<_> = written
        .into_iter()
        .flatten()
        .flat_map(|(name, header)| [name, header])
        .collect();
    if !authority.is_ascii() {
        let labels = split(server).1.split(['.', ':']);
        let labels = labels.filter(|label| label.starts_with("xn--"));
        for piece in authority.split(['.', ':']).map(quirks::domain_to_unicode) {
            let joined = labels.clone();
            let joined = joined.filter(|label| quirks::domain_to_unicode(label).contains(&piece));
            forms.extend(joined.filter(|_| !piece.is_empty()).map(str::to_owned));
            forms.push(piece);
        }
    }
    forms.extend([authority.to_lowercase(), secret.to_lowercase(), secret]);
    forms.into_iter().map(Secret::new).collect()
}

/// Hôte auquel s'adresse une requête prête à partir : l'en-tête `Host` envoyé, sans le port du schéma.
pub(crate) fn host_of(url: &str, headers: &[Header]) -> String {
    let (scheme, authority, _) = split(url);
    let written = headers.iter().find(|header| header.is("Host"));
    let written = written.map_or(authority, |header| &header.value);
    let sent = host_header(written, scheme.eq_ignore_ascii_case("https"));
    sent.map_or_else(|| written.to_ascii_lowercase(), |(_, header)| header)
}

/// Rang du premier caractère qui couperait la ligne de requête. Le nom d'une variable absente, masqué,
/// peut contenir une espace ou un « # », mais pas une ligne de plus.
fn cut(text: &str, mask: &str) -> Option<usize> {
    let mask = mask.as_bytes();
    let forbidden = |(at, c): (usize, char)| c.is_ascii_control() || b" #".contains(&mask[at]);
    text.char_indices().position(forbidden)
}

fn encoded(target: &str) -> String {
    let bytes = target.as_bytes();
    let mut url = String::with_capacity(bytes.len());
    for (at, &byte) in bytes.iter().enumerate() {
        let is_escape = byte == b'%'
            && bytes
                .get(at + 1..at + 3)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));
        let is_valid = byte.is_ascii_alphanumeric() || b"-._~:/?[]@!$&'()*+,;=".contains(&byte);
        if is_escape || is_valid {
            url.push(byte.into());
        } else {
            // Écrire dans une chaîne n'échoue jamais.
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}
