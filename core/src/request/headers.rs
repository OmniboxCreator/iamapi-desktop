//! En-têtes : ceux de l'utilisateur, l'authentification, puis ceux qu'il n'a pas écrits.

use super::values::{Field, Values};
use super::{Body, Chain, Header, HeaderOrigin};
use crate::error::{Code, Error, Result};
use crate::model::{Entry, Http};
use crate::vars::Origin;
use std::collections::HashSet;

const USER_AGENT: &str = concat!("IamApi/", env!("CARGO_PKG_VERSION"));
/// Bruno envoie la même valeur.
const ACCEPT: &str = "application/json, text/plain, */*";
const ACCEPT_ENCODING: &str = "gzip, deflate, br, zstd";

const COOKIE: &str = "Cookie";
const CREDENTIALS: [&str; 3] = ["Authorization", "Proxy-Authorization", COOKIE];

/// Méthodes dont le corps n'a pas de sens défini : sans corps, elles partent sans `Content-Length`,
/// comme dans Bruno. Pour toutes les autres, `0` dit au serveur de ne rien attendre.
const WITHOUT_BODY: [&str; 6] = ["GET", "HEAD", "DELETE", "OPTIONS", "TRACE", "CONNECT"];

struct Row<'a> {
    name: String,
    /// Le nom lui-même vient d'un secret.
    is_secret: bool,
    entry: &'a Entry,
    origin: Origin,
}

/// En-têtes de la collection, des dossiers puis de la requête, suivis de l'authentification.
///
/// À nom égal, le niveau le plus proche l'emporte ; les doublons d'un même niveau restent tous. Une
/// ligne désactivée est ignorée et ne masque pas un niveau plus éloigné, comme dans Bruno
/// (`mergeHeaders`). Comme dans Bruno aussi, l'authentification active remplace l'en-tête écrit.
pub(super) fn written(
    chain: &Chain,
    http: &Http,
    auth: Option<Header>,
    values: &mut Values,
) -> Result<Vec<Header>> {
    let folders = chain.folders.iter();
    let folders = folders.map(|(document, folder)| {
        let headers: &[Entry] = &folder.request.headers;
        (Origin::Folder(document.clone()), headers)
    });
    let collection = (Origin::Collection, &*chain.collection.request.headers);
    let levels = [collection].into_iter().chain(folders);
    let levels = levels.chain([(Origin::Request, &*http.headers)]);
    let levels: Result<Vec<_>> = levels
        .map(|(origin, entries)| level(&origin, entries, values))
        .collect();
    let mut levels = levels?;
    let mut taken: HashSet<_> = auth.iter().map(|auth| key(&auth.name)).collect();
    for level in levels.iter_mut().rev() {
        level.retain(|row| !taken.contains(&key(&row.name)));
        taken.extend(level.iter().map(|row| key(&row.name)));
    }
    let rows = levels.into_iter().flatten();
    let headers: Result<Vec<_>> = rows.map(|row| header(row, values)).collect();
    let mut headers = headers?;
    headers.extend(auth);
    Ok(headers)
}

fn level<'a>(origin: &Origin, entries: &'a [Entry], values: &mut Values) -> Result<Vec<Row<'a>>> {
    let mut rows = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.disabled || entry.name.trim().is_empty() {
            continue;
        }
        let field = values.render(&entry.name)?;
        rows.push(Row {
            name: name(&field).ok_or_else(|| bad_name(origin, index))?,
            is_secret: field.is_secret,
            entry,
            origin: origin.clone(),
        });
    }
    Ok(rows)
}

/// Contrôle un nom. Comme dans Bruno, les blancs des bords n'en font pas partie. S'il manque une
/// variable, il n'a pas encore sa forme ; une ligne de plus reste refusée.
pub(super) fn name(field: &Field) -> Option<String> {
    let name = field.text.trim();
    let is_valid = if field.is_complete {
        is_token(name)
    } else {
        !name.contains(|c: char| c.is_ascii_control())
    };
    is_valid.then(|| name.to_owned())
}

/// Le nom refusé n'est pas cité : une ligne entière a pu être collée à sa place. Le niveau l'est, sauf
/// si c'est la requête elle-même.
fn bad_name(origin: &Origin, index: usize) -> Error {
    let position = ("position", (index + 1).to_string());
    let level = match origin {
        Origin::Folder(folder) => folder.name.clone(),
        Origin::Collection => "opencollection.yml".to_owned(),
        _ => return Error::new(Code::RequestHeaderName, [position]),
    };
    let params = [position, ("level", level)];
    Error::new(Code::RequestHeaderNameInherited, params)
}

fn header(row: Row, values: &mut Values) -> Result<Header> {
    let field = values.render(&row.entry.value)?;
    let value = value(&field.text, &row.entry.name)?;
    let is_credential = is_credential(&row.name);
    if is_credential && field.is_complete {
        hide_credential(&row.name, &value, values);
    }
    Ok(Header {
        name: row.name,
        value,
        origin: HeaderOrigin::Written(row.origin),
        sensitive: is_credential || row.is_secret || field.is_secret,
    })
}

/// Contrôle une valeur. Les blancs des bords ne font pas partie de la valeur (RFC 9110, 5.5) et
/// HTTP/2 les refuse. `name`, cité par l'erreur, est le nom écrit, variables non remplacées.
pub(super) fn value(text: &str, name: &str) -> Result<String> {
    let value = text.trim_matches([' ', '\t']);
    if value.chars().any(|c| c.is_ascii_control() && c != '\t') {
        let name = name.to_owned();
        return Err(Error::new(Code::RequestHeaderValue, [("name", name)]));
    }
    Ok(value.to_owned())
}

/// Valeur reçue d'un serveur : UTF-8, sinon ISO-8859-1, l'ancien usage. Un octet remplacé par `U+FFFD` couperait en deux
/// un secret accentué, que le masquage ne reconnaîtrait plus.
pub fn header_text(value: &[u8]) -> String {
    let mut text = String::new();
    for chunk in value.utf8_chunks() {
        text.push_str(chunk.valid());
        text.extend(chunk.invalid().iter().map(|&byte| char::from(byte)));
    }
    text
}

/// En-tête qui porte des identifiants, d'où que vienne sa valeur.
pub(crate) fn is_credential(name: &str) -> bool {
    CREDENTIALS.iter().any(|known| same(known, name))
}

/// Masque la valeur entière et ce qu'un serveur en renverrait seul : le jeton qui suit le type
/// (`Bearer`, `Basic`…), ou chaque `nom=valeur` d'un cookie. Pas la valeur du cookie seule : masquer
/// partout le « 1 » de `theme=1` rendrait tout illisible.
pub(super) fn hide_credential(name: &str, value: &str, values: &mut Values) {
    values.hide_text(value);
    if same(name, COOKIE) {
        for pair in value.split(';') {
            values.hide_text(pair.trim());
        }
    } else if let Some((_, token)) = value.split_once(' ') {
        values.hide_text(token.trim_start());
    }
}

impl Header {
    pub(crate) fn is(&self, name: &str) -> bool {
        same(&self.name, name)
    }

    /// En-tête que l'utilisateur n'a pas écrit.
    pub(crate) fn automatic(name: &str, value: String, origin: HeaderOrigin) -> Self {
        Self {
            name: name.to_owned(),
            value,
            origin,
            sensitive: false,
        }
    }
}

/// De quoi calculer les en-têtes que l'utilisateur n'a pas écrits.
pub(super) struct Automatic<'a> {
    pub method: &'a str,
    pub host: Header,
    pub body: &'a Body,
    pub content_type: Option<Header>,
    /// Noms de `omitHeaders`. Comme dans Bruno, n'agit que sur ces en-têtes-ci, jamais sur `Host`.
    pub omitted: Vec<&'a str>,
}

pub(super) fn complete(mut headers: Vec<Header>, automatic: Automatic) -> Vec<Header> {
    complete_boundary(&mut headers, automatic.body);
    let is_written = |name: &str| headers.iter().any(|header| same(&header.name, name));
    let is_omitted = |name: &str| automatic.omitted.iter().any(|omitted| same(omitted, name));
    let new =
        |name, value: &str| Header::automatic(name, value.to_owned(), HeaderOrigin::Automatic);
    let mut added = vec![
        new("User-Agent", USER_AGENT),
        new("Accept", ACCEPT),
        new("Accept-Encoding", ACCEPT_ENCODING),
    ];
    added.extend(automatic.content_type);
    added.retain(|header| !is_written(&header.name) && !is_omitted(&header.name));
    if !is_written("Content-Length") && !is_written("Transfer-Encoding") {
        let has_no_length = is_omitted("Content-Length");
        added.extend(framing(
            automatic.method,
            automatic.body.len(),
            has_no_length,
        ));
    }
    // Vide : l'adresse l'est aussi.
    let host = Some(automatic.host).filter(|host| !host.value.is_empty() && !is_written("Host"));
    host.into_iter().chain(headers).chain(added).collect()
}

/// En-tête qui dit où finit le corps.
fn framing(method: &str, len: u64, has_no_length: bool) -> Option<Header> {
    if len == 0 && WITHOUT_BODY.contains(&method) {
        return None;
    }
    let new = |name, value| Some(Header::automatic(name, value, HeaderOrigin::Body));
    match has_no_length {
        false => new("Content-Length", len.to_string()),
        // Sans fin annoncée, le serveur prendrait le corps pour la requête suivante. Bruno fait de
        // même.
        true if len > 0 => new("Transfer-Encoding", "chunked".to_owned()),
        true => None,
    }
}

/// Un type `multipart/…` écrit sans limite rendrait le corps illisible : Bruno l'ajoute aussi.
fn complete_boundary(headers: &mut [Header], body: &Body) {
    let Body::Multipart { boundary, .. } = body else {
        return;
    };
    let mut types = headers.iter_mut().filter(|h| same(&h.name, "Content-Type"));
    if let Some(header) = types.next() {
        let is_multipart = header.value.to_ascii_lowercase().starts_with("multipart/");
        if is_multipart && written_boundary(&header.value).is_none() {
            header.value = format!("{}; boundary={boundary}", header.value);
        }
    }
}

pub(super) fn written_boundary(content_type: &str) -> Option<&str> {
    let mut params = content_type.split(';').skip(1);
    let boundary = params.find_map(|param| {
        let (name, value) = param.split_once('=')?;
        same(name.trim(), "boundary").then(|| value.trim().trim_matches('"'))
    });
    boundary.filter(|boundary| !boundary.is_empty())
}

pub(super) fn content_type(headers: &[Header]) -> Option<&str> {
    let mut named = headers.iter().filter(|h| same(&h.name, "Content-Type"));
    named.next().map(|header| header.value.as_str())
}

pub(super) fn is_token(text: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    !text.is_empty() && text.bytes().all(allowed)
}

/// Forme commune à toutes les écritures d'un nom.
fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}
