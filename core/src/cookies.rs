//! Bocal à cookies d'une collection (RFC 6265bis), en mémoire seulement.
//!
//! - `net` le consulte et le remplit à chaque étape d'une redirection. Une requête lancée par
//!   l'utilisateur vaut une navigation : voir [`SiteContext`].
//! - Une valeur vient d'un serveur : elle repart à l'octet près, jamais relue comme gabarit (D-SAFE-03).
//!
//! shortcut: cookies perdus à la fermeture, les garder quand F-SEC-06 les chiffrera.

mod scripted;
mod set_cookie;
mod site;
#[cfg(test)]
mod tests;

pub(crate) use site::same_site;

use crate::error::{Code, Error, Result};
use crate::request::{self, HeaderOrigin, header_text};
use crate::vault::Secret;
use percent_encoding::percent_decode_str;
use set_cookie::SetCookie;
use std::cmp::Reverse;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;
use url::{Host, Url};
use zeroize::Zeroizing;

pub(crate) const HEADER: &str = "Cookie";

/// Nom et valeur réunis, en octets.
const MAX_SIZE: usize = 4096;
/// La norme demande d'en garder au moins 50 par domaine et 3000 en tout ; Chrome en garde 180. Comme lui,
/// par domaine enregistrable : avec 180 par sous-domaine, un seul site chasserait ceux de tous les autres.
const MAX_PER_DOMAIN: usize = 180;
const MAX_COOKIES: usize = 3000;

/// Un nom qui commence ainsi, casse indifférente, promet ces attributs au serveur.
const HOST_PREFIX: &str = "__Host-";
const SECURE_PREFIX: &str = "__Secure-";

/// Au moins aussi longue, la valeur d'un cookie est masquée où qu'elle soit. Plus courte, seulement avec
/// son nom : masquer partout le « 1 » de `theme=1` rendrait tout illisible.
const LONG: usize = 8;

/// Désigne un cookie et un seul.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CookieKey {
    /// Précédé d'un point si le cookie vaut aussi pour les sous-domaines : `a.fr` et `.a.fr` peuvent
    /// porter chacun un cookie de même nom.
    pub domain: String,
    pub path: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Cookie {
    pub key: CookieKey,
    /// `None` en lecture, sauf pour un script : voir [`Jar::value`]. En écriture, `None` : inchangée.
    pub value: Option<Secret>,
    /// `None` : jusqu'à la fermeture de l'application.
    pub expires_at: Option<SystemTime>,
    /// Envoyé à ce seul hôte, pas à ses sous-domaines. En écriture, décide seul : le point qui précède le
    /// domaine n'est pas lu.
    pub host_only: bool,
    pub secure: bool,
    pub http_only: bool,
    /// `None` : le serveur ne l'a pas dit. Vaut alors `Lax`.
    pub same_site: Option<SameSite>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

/// Qui mène à cette adresse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteContext {
    /// L'utilisateur, ou une redirection restée sur le même site.
    Same,
    /// Une redirection venue d'un autre site : `Strict` ne part pas, et `Lax` seulement avec une méthode
    /// sans effet (`is_safe`).
    Cross { is_safe: bool },
}

impl SiteContext {
    pub fn new(is_same_site: bool, method: &str) -> Self {
        // Méthodes sans effet de la RFC 9110, section 9.2.1.
        let is_safe = matches!(method, "GET" | "HEAD" | "OPTIONS" | "TRACE");
        match is_same_site {
            true => Self::Same,
            false => Self::Cross { is_safe },
        }
    }

    fn allows(self, same_site: Option<SameSite>) -> bool {
        match (self, same_site) {
            (Self::Same, _) | (_, Some(SameSite::None)) => true,
            (Self::Cross { .. }, Some(SameSite::Strict)) => false,
            (Self::Cross { is_safe }, _) => is_safe,
        }
    }
}

/// Un par collection, partagé entre les envois.
#[derive(Default)]
pub struct Jar(Mutex<Shelf>);

#[derive(Default)]
struct Shelf {
    cookies: Vec<Stored>,
    /// Rang du dernier événement : l'horloge du système donnerait la même heure à deux cookies.
    clock: u64,
}

struct Stored {
    key: CookieKey,
    /// Voir [`MAX_PER_DOMAIN`].
    owner: String,
    /// Octets reçus, texte ou non.
    value: Zeroizing<Vec<u8>>,
    expires_at: Option<SystemTime>,
    secure: bool,
    http_only: bool,
    same_site: Option<SameSite>,
    created: u64,
    used: u64,
}

impl Jar {
    /// En-tête `Cookie` pour cette adresse, le même que celui de l'envoi. Il est `sensitive`.
    pub fn header(&self, url: &Url, context: SiteContext) -> Option<request::Header> {
        self.line(url, context).map(|line| header(&line))
    }

    /// Octets exacts de cet en-tête.
    pub(crate) fn line(&self, url: &Url, context: SiteContext) -> Option<Zeroizing<Vec<u8>>> {
        self.line_at(url, context, SystemTime::now())
    }

    fn line_at(
        &self,
        url: &Url,
        context: SiteContext,
        now: SystemTime,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let mut shelf = self.shelf(now);
        shelf.clock += 1;
        let clock = shelf.clock;
        let cookies = shelf.cookies.iter_mut();
        let mut sent: Vec<_> = cookies.filter(|one| one.goes_to(url, context)).collect();
        sent.sort_by_key(|cookie| cookie.rank());
        let mut line = Zeroizing::new(Vec::new());
        for cookie in sent {
            cookie.used = clock;
            if !line.is_empty() {
                line.extend_from_slice(b"; ");
            }
            if !cookie.key.name.is_empty() {
                line.extend_from_slice(cookie.key.name.as_bytes());
                line.push(b'=');
            }
            line.extend_from_slice(&cookie.value);
        }
        (!line.is_empty()).then_some(line)
    }

    /// Range un cookie reçu de cette adresse, ou l'ignore si la norme le refuse. Une redirection venue
    /// d'un autre site peut en poser, comme toute navigation.
    pub fn receive(&self, url: &Url, set_cookie: &[u8]) {
        self.receive_at(url, set_cookie, SystemTime::now());
    }

    fn receive_at(&self, url: &Url, set_cookie: &[u8], now: SystemTime) {
        let received = SetCookie::parse(set_cookie, now);
        let Some(cookie) = received.and_then(|received| received.accept(url)) else {
            return;
        };
        let mut shelf = self.shelf(now);
        // Une réponse en clair, que n'importe qui peut forger, ne masque pas un cookie `Secure`.
        let is_shadowed = |kept: &Stored| {
            kept.secure
                && kept.key.name == cookie.key.name
                && site::overlaps(&kept.key.domain, &cookie.key.domain)
                && site::path_matches(&kept.key.path, &cookie.key.path)
        };
        if !cookie.secure && !site::is_secure(url) && shelf.cookies.iter().any(is_shadowed) {
            return;
        }
        shelf.put(cookie, now);
    }

    /// Tous les cookies, sans leurs valeurs, rangés par domaine, chemin et nom.
    pub fn list(&self) -> Vec<Cookie> {
        let shelf = self.shelf(SystemTime::now());
        let mut cookies: Vec<_> = shelf.cookies.iter().map(Stored::described).collect();
        cookies.sort_unstable_by(|one, other| {
            let own = |key: &CookieKey| key.domain.trim_start_matches('.').to_owned();
            (own(&one.key), &one.key).cmp(&(own(&other.key), &other.key))
        });
        cookies
    }

    /// Valeur d'un cookie, pour l'afficher sur un geste explicite. Hors UTF-8, elle se lit en ISO-8859-1.
    pub fn value(&self, key: &CookieKey) -> Option<Secret> {
        let shelf = self.shelf(SystemTime::now());
        let found = shelf.cookies.iter().find(|cookie| cookie.key == *key)?;
        Some(Secret::new(header_text(&found.value)))
    }

    /// Ajoute ou remplace un cookie saisi par l'utilisateur. `replaces` : son ancienne clé, s'il en a
    /// changé. Rien n'est modifié en cas d'erreur.
    pub fn save(&self, cookie: Cookie, replaces: Option<&CookieKey>) -> Result<()> {
        let now = SystemTime::now();
        let mut shelf = self.shelf(now);
        let written = cookie.value.as_ref().map(|value| value.expose().as_bytes());
        let key = own_key(&cookie)?;
        let old = replaces.unwrap_or(&key);
        let old = shelf.cookies.iter().position(|kept| kept.key == *old);
        let kept = old.map(|at| &shelf.cookies[at]);
        let value = written.or(kept.map(|kept| kept.value.as_slice()));
        let created = kept.map(|kept| kept.created);
        let mut stored = Stored::written(&cookie, key, value)?;
        if let Some(at) = old {
            shelf.cookies.swap_remove(at);
        }
        stored.created = created.unwrap_or_default();
        shelf.put(stored, now);
        Ok(())
    }

    pub fn delete(&self, keys: &[CookieKey]) {
        let mut shelf = self.shelf(SystemTime::now());
        shelf.cookies.retain(|cookie| !keys.contains(&cookie.key));
    }

    pub fn clear(&self) {
        self.shelf(SystemTime::now()).cookies.clear();
    }

    /// Le bocal, débarrassé des cookies expirés.
    fn shelf(&self, now: SystemTime) -> MutexGuard<'_, Shelf> {
        let mut shelf = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        shelf.cookies.retain(|cookie| !cookie.is_expired(now));
        shelf
    }
}

impl Shelf {
    /// Remplace le cookie de même clé, dont la date de création est gardée : elle décide de l'ordre
    /// d'envoi. Un cookie expiré efface seulement l'ancien.
    fn put(&mut self, mut cookie: Stored, now: SystemTime) {
        self.clock += 1;
        cookie.used = self.clock;
        let old = self.cookies.iter().position(|kept| kept.key == cookie.key);
        if let Some(old) = old.map(|at| self.cookies.swap_remove(at)) {
            cookie.created = old.created;
        }
        if cookie.created == 0 {
            cookie.created = self.clock;
        }
        if cookie.is_expired(now) {
            return;
        }
        let owner = cookie.owner.clone();
        self.cookies.push(cookie);
        let own = |kept: &Stored| kept.owner == owner;
        if self.cookies.iter().filter(|kept| own(kept)).count() > MAX_PER_DOMAIN {
            self.evict(own);
        }
        if self.cookies.len() > MAX_COOKIES {
            self.evict(|_| true);
        }
    }

    /// Retire un cookie : le plus longtemps inutilisé, ceux sans `Secure` d'abord.
    fn evict(&mut self, is_candidate: impl Fn(&Stored) -> bool) {
        let ranks = self.cookies.iter().enumerate();
        let candidates = ranks.filter(|(_, cookie)| is_candidate(cookie));
        let oldest = candidates.min_by_key(|(_, cookie)| (cookie.secure, cookie.used));
        if let Some(at) = oldest.map(|(at, _)| at) {
            self.cookies.swap_remove(at);
        }
    }
}

impl Cookie {
    /// Ce que [`Jar::save`] refuserait, sans rien ranger. Un cookie sans valeur en est un.
    pub(crate) fn check(&self) -> Result<()> {
        let value = self.value.as_ref().map(|value| value.expose().as_bytes());
        Stored::written(self, own_key(self)?, value).map(drop)
    }
}

impl Stored {
    fn written(cookie: &Cookie, key: CookieKey, value: Option<&[u8]>) -> Result<Self> {
        let value = value.ok_or_else(|| Error::new(Code::CookiesMissing, []))?;
        let is_text = |text: &[u8]| !text.iter().any(|byte| set_cookie::is_control(*byte));
        if !is_text(value) || value.contains(&b';') || value.trim_ascii() != value {
            return Err(Error::new(Code::CookiesValue, []));
        }
        let stored = Self {
            owner: site::owner(&key.domain),
            key,
            value: Zeroizing::new(value.to_vec()),
            expires_at: cookie.expires_at,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site: cookie.same_site,
            created: 0,
            used: 0,
        };
        stored.check(true)?;
        Ok(stored)
    }

    fn is_expired(&self, now: SystemTime) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }

    /// Part-il vers cette adresse ?
    fn goes_to(&self, url: &Url, context: SiteContext) -> bool {
        let is_there = |host: Host<&str>| site::covers(&self.key.domain, &host);
        url.host().is_some_and(is_there)
            && site::path_matches(&self.key.path, url.path())
            && (site::is_secure(url) || !self.secure)
            && context.allows(self.same_site)
    }

    /// Ordre d'envoi : le chemin le plus précis d'abord, puis le plus ancien.
    fn rank(&self) -> (Reverse<usize>, u64) {
        (Reverse(self.key.path.len()), self.created)
    }

    fn described(&self) -> Cookie {
        Cookie {
            key: self.key.clone(),
            value: None,
            expires_at: self.expires_at,
            host_only: !self.key.domain.starts_with('.'),
            secure: self.secure,
            http_only: self.http_only,
            same_site: self.same_site,
        }
    }

    /// Règles communes aux cookies reçus et saisis. `has_path` : le chemin a été donné, pas déduit.
    fn check(&self, has_path: bool) -> Result<()> {
        if self.key.name.len() + self.value.len() > MAX_SIZE {
            return Err(Error::new(
                Code::CookiesTooLarge,
                [("max", MAX_SIZE.to_string())],
            ));
        }
        if self.same_site == Some(SameSite::None) && !self.secure {
            return Err(Error::new(Code::CookiesSameSite, []));
        }
        let is_nameless = self.key.name.is_empty();
        // Sans nom, c'est la valeur que le serveur lirait comme un nom.
        let start = match is_nameless {
            true => self.value.as_slice(),
            false => self.key.name.as_bytes(),
        };
        let has = |prefix: &str| {
            let start = start.get(..prefix.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
        };
        let is_own = !self.key.domain.starts_with('.') && self.key.path == "/" && has_path;
        for (prefix, is_kept) in [
            (SECURE_PREFIX, self.secure),
            (HOST_PREFIX, self.secure && is_own),
        ] {
            if has(prefix) && (is_nameless || !is_kept) {
                let prefix = ("prefix", prefix.to_owned());
                return Err(Error::new(Code::CookiesPrefix, [prefix]));
            }
        }
        Ok(())
    }
}

/// Clé d'un cookie saisi par l'utilisateur, contrôlée et sous sa forme canonique.
fn own_key(cookie: &Cookie) -> Result<CookieKey> {
    let CookieKey { domain, path, name } = &cookie.key;
    let is_line = |text: &str| !text.contains(';') && !text.bytes().any(set_cookie::is_control);
    let is_empty = name.is_empty() && cookie.value.as_ref().is_some_and(|v| v.expose().is_empty());
    if !is_line(name) || name.contains('=') || name.trim() != name || is_empty {
        return Err(Error::new(Code::CookiesName, []));
    }
    if !path.starts_with('/') || !is_line(path) {
        return Err(Error::new(Code::CookiesPath, []));
    }
    let bad_domain = |_| Error::new(Code::CookiesDomain, []);
    let host = Host::parse(domain.strip_prefix('.').unwrap_or(domain)).map_err(bad_domain)?;
    let is_name = matches!(host, Host::Domain(_));
    let host = host.to_string();
    let is_wide = !cookie.host_only && is_name;
    if is_wide && site::is_public_suffix(&host) {
        return Err(Error::new(Code::CookiesDomain, []));
    }
    Ok(CookieKey {
        domain: if is_wide { format!(".{host}") } else { host },
        path: path.clone(),
        name: name.clone(),
    })
}

/// En-tête à montrer. Hors UTF-8, il se lit en ISO-8859-1 : `net` envoie la ligne elle-même.
pub(crate) fn header(line: &[u8]) -> request::Header {
    request::Header {
        name: HEADER.to_owned(),
        value: header_text(line),
        origin: HeaderOrigin::Automatic,
        sensitive: true,
    }
}

/// Ce qu'il faut masquer d'un `nom=valeur`, avec des répétitions. Un serveur entoure la valeur de guillemets, l'encode
/// comme une adresse ou un formulaire (`+` pour une espace), ou les deux dans un ordre ou dans l'autre, puis la répète
/// telle qu'il la lit. Une partie seulement de la valeur n'est pas cherchée.
pub(crate) fn secrets(pair: &str) -> Vec<Secret> {
    let pair = pair.trim();
    let value = pair.split_once('=').map_or(pair, |(_, value)| value);
    let value = value.trim_start();
    let name = &pair[..pair.len() - value.len()];
    let bare = value.trim_matches('"');
    let decoded = |text: &str| header_text(&percent_decode_str(text).collect::<Vec<_>>());
    let read = [
        value.to_owned(),
        bare.to_owned(),
        decoded(bare),
        decoded(&bare.replace('+', " ")),
    ];
    let content = read.each_ref().map(|text| unquoted(text));
    let forms = read.into_iter().chain(content);
    let hidden = forms.map(|form| match form.len() >= LONG {
        true => form,
        false => format!("{name}{form}"),
    });
    let hidden = hidden.filter(|form| !form.is_empty());
    hidden.map(Secret::new).collect()
}

/// Contenu d'une chaîne entre guillemets : `\"` y vaut `"`, et `\054` l'octet écrit en octal, comme Python l'écrit.
fn unquoted(text: &str) -> String {
    let text = text.strip_prefix('"').unwrap_or(text);
    let mut rest = text.strip_suffix('"').unwrap_or(text).as_bytes();
    let mut content = Vec::new();
    loop {
        let (byte, after) = match rest {
            [
                b'\\',
                a @ b'0'..=b'3',
                b @ b'0'..=b'7',
                c @ b'0'..=b'7',
                after @ ..,
            ] => ((a & 3) << 6 | (b & 7) << 3 | (c & 7), after),
            [b'\\', byte, after @ ..] | [byte, after @ ..] => (*byte, after),
            [] => return header_text(&content),
        };
        content.push(byte);
        rest = after;
    }
}
