//! Requête : adresse, en-têtes, corps, réglages, exemples.

use super::{UNTITLED, auth, description, is_true, text, text_of};
use crate::convert::import::hide::Mask;
use crate::convert::import::{Notes, short};
use crate::error::Code;
use crate::model::{
    Auth, Body, Credentials, Details, Entry, Example, ExampleBody, ExampleBodyKind, ExampleRequest,
    ExampleResponse, FileEntry, Graphql, GraphqlBody, Http, MultipartField, MultipartKind, Param,
    ParamKind, RawKind, Request, Selectable, Setting, Settings, TextList,
};
use crate::vars::next_placeholder;
use percent_encoding::percent_decode_str;
use serde_json::Value;

/// Méthodes dont Postman n'envoie pas le corps, sauf réglage contraire.
const PRUNED: [&str; 5] = ["GET", "COPY", "HEAD", "PURGE", "UNLOCK"];

/// En-têtes que Postman, Bruno ou nous ajoutons de nous-mêmes. Éteindre un autre n'a pas de sens ici.
const AUTOMATIC: [&str; 9] = [
    "accept",
    "accept-encoding",
    "cache-control",
    "connection",
    "content-length",
    "content-type",
    "host",
    "postman-token",
    "user-agent",
];

/// `protocolProfileBehavior` : ce dont la requête hérite, puis le sien. Chacune en porte une copie : rien n'y suit la taille
/// de la source.
#[derive(Clone, Default)]
pub(super) struct Behavior {
    is_following: Option<bool>,
    max_redirects: Option<u32>,
    is_url_raw: Option<bool>,
    is_forwarding_auth: Option<bool>,
    is_body_kept: Option<bool>,
    omitted: Vec<&'static str>,
}

impl Behavior {
    /// Ajoute les réglages d'un élément. `notes` dit ce qui n'a pas suivi, une fois, là où c'est écrit.
    pub fn with(&self, own: &Value, notes: &mut Notes) -> Self {
        let mut behavior = self.clone();
        if !own.is_object() && !own.is_null() {
            notes.name(Code::ImportUnreadable, "name", "protocolProfileBehavior");
        }
        for (name, value) in own.as_object().into_iter().flatten() {
            let flag = value.as_bool();
            let max = || u32::try_from(value.as_u64()?).ok();
            match name.as_str() {
                "followRedirects" => behavior.is_following = flag,
                "maxRedirects" => behavior.max_redirects = max(),
                "disableUrlEncoding" => behavior.is_url_raw = flag,
                "followAuthorizationHeader" => behavior.is_forwarding_auth = flag,
                "disableBodyPruning" => behavior.is_body_kept = flag,
                "disabledSystemHeaders" => behavior.omitted = omitted(value, notes),
                "strictSSL" if flag == Some(false) => notes.add(Code::ImportInsecure, []),
                // `net` n'ajoute pas de `Referer`.
                "strictSSL" | "removeRefererHeaderOnRedirect" => {}
                // Éteint, il ne change rien.
                _ if value.is_null() || flag == Some(false) => {}
                _ => notes.name(Code::ImportSetting, "name", name),
            }
        }
        behavior
    }

    fn settings(&self) -> Settings {
        let set = |flag: Option<bool>| flag.map(Setting::Value);
        Settings {
            // Absent, il vaut vrai.
            encode_url: set(self.is_url_raw.filter(|is_raw| *is_raw).map(|_| false)),
            follow_redirects: set(self.is_following),
            max_redirects: self.max_redirects.map(Setting::Value),
            // Écrit même à faux : absent, Bruno enverrait l'authentification à l'hôte d'une redirection.
            forward_authorization_header: set(Some(self.is_forwarding_auth == Some(true))),
            omit_headers: self.omitted.iter().map(|name| (*name).into()).collect(),
            ..Settings::default()
        }
    }
}

fn omitted(names: &Value, notes: &mut Notes) -> Vec<&'static str> {
    let mut omitted = Vec::new();
    for (name, is_omitted) in names.as_object().into_iter().flatten() {
        let mut known = AUTOMATIC.into_iter();
        match known.find(|known| name.eq_ignore_ascii_case(known)) {
            _ if !is_true(is_omitted) => {}
            Some(known) if omitted.contains(&known) => {}
            Some(known) => omitted.push(known),
            None => notes.name(Code::ImportSetting, "name", name),
        }
    }
    omitted
}

/// `None` : illisible, et `notes` le dit.
pub(super) fn read(source: &Value, behavior: &Behavior, notes: &mut Notes) -> Option<Request> {
    if !source.is_object() && !source.is_string() {
        notes.name(Code::ImportUnreadable, "name", "request");
        return None;
    }
    // Une requête peut n'être qu'une adresse.
    let written = if source.is_string() {
        source
    } else {
        &source["url"]
    };
    let method = match text(&source["method"]) {
        method if method.trim().is_empty() => "GET".to_owned(),
        method => method,
    };
    unknown(source, notes);
    let address = Address::read(written, notes);
    let auth = own_auth(&source["auth"], address.account, notes);
    let mut headers = entries(&source["header"], "header", notes);
    let settings = behavior.settings();
    let is_sent = !PRUNED.contains(&method.to_ascii_uppercase().as_str())
        || behavior.is_body_kept == Some(true);
    let details = match body(&source["body"], is_sent, &mut headers, notes) {
        Content::Graphql(body) => Details::Graphql(Graphql {
            method: Some(method.into()),
            url: Some(address.url.into()),
            headers,
            params: address.params,
            body: Selectable::One(body),
            auth,
        }),
        Content::Http(body) => Details::Http(Http {
            method: Some(method.into()),
            url: Some(address.url.into()),
            headers,
            params: address.params,
            body: body.map(Selectable::One).unwrap_or_default(),
            auth,
        }),
    };
    Some(Request {
        details,
        settings,
        docs: text_of(&source["description"]).map(description),
        ..Request::default()
    })
}

/// Authentification écrite, sinon celle de l'adresse (`http://nom:mot@…`), sinon héritée.
fn own_auth(source: &Value, account: Option<Credentials>, notes: &mut Notes) -> Option<Auth> {
    let auth = match source {
        Value::Null => Some(Auth::Inherit),
        source => auth::read(source, notes),
    };
    match (auth, account) {
        (None | Some(Auth::Inherit), Some(account)) => Some(Auth::Basic(account)),
        (auth, Some(_)) => {
            notes.add(Code::ImportAddressAccount, []);
            auth
        }
        (auth, None) => auth,
    }
}

/// Champs de la requête qui changent l'envoi, et que nous ne lisons pas.
fn unknown(source: &Value, notes: &mut Notes) {
    let known = [
        "method",
        "url",
        "header",
        "body",
        "auth",
        "description",
        "name",
        "id",
    ];
    for (name, value) in source.as_object().into_iter().flatten() {
        let is_empty = value.is_null() || *value == false || text(value).is_empty();
        // `_postman_…` ne concerne que Postman.
        if !known.contains(&name.as_str()) && !name.starts_with('_') && !is_empty {
            notes.name(Code::ImportSetting, "name", name);
        }
    }
}

/// Adresse sans ses identifiants : `request` refuse d'envoyer `nom:mot@`.
struct Address {
    url: String,
    account: Option<Credentials>,
    params: Vec<Param>,
}

impl Address {
    /// `raw`, ce que Postman montre, fait foi. Il est comparé aux morceaux (`host`, `path`, `query`…), qui peuvent en différer
    /// dans un fichier retouché ou engendré.
    fn read(written: &Value, notes: &mut Notes) -> Self {
        let query = entries(&written["query"], "query", notes);
        let raw = text(if written.is_object() {
            &written["raw"]
        } else {
            written
        });
        let (account, raw) = split_account(raw.trim().to_owned());
        let (apart, pieces) = split_account(pieces(written));
        let apart = apart.or_else(|| account_apart(&written["auth"], notes));
        let active = joined(&written["query"], |entry| !is_true(&entry["disabled"]));
        let (path, raw_query, _) = cut(&raw);
        let has_query = written["query"].is_array();
        let url = if raw.is_empty() {
            with_query(&pieces, &active)
        } else if has_query && is_same(raw_query, &joined(&written["query"], |_| true)) {
            // `raw` cite parfois aussi les paramètres désactivés, que Postman n'envoie pas.
            with_query(path, &active)
        } else {
            raw.clone()
        };
        let (path, url_query, _) = cut(&url);
        let is_same_path = pieces.is_empty() || without_scheme(&pieces) == without_scheme(path);
        let is_same_query = !has_query || is_same(url_query, &active);
        let (account, is_same_account) = match raw.is_empty() {
            true => (apart, true),
            false => {
                let is_same = apart.is_none() || apart == account;
                (account, is_same)
            }
        };
        if !is_same_path || !is_same_query || !is_same_account {
            notes.add(Code::ImportAddress, []);
        }
        note_protocol(&url, notes);
        let mut params = match is_same_query && has_query {
            true => query,
            false => {
                let disabled = query.into_iter().filter(|entry| entry.disabled);
                split_query(url_query).into_iter().chain(disabled).collect()
            }
        }
        .into_iter()
        .map(|entry| param(entry, ParamKind::Query))
        .collect::<Vec<_>>();
        let variables = entries(&written["variable"], "variable", notes).into_iter();
        params.extend(variables.map(|entry| param(entry, ParamKind::Path)));
        Self {
            url,
            account,
            params,
        }
    }
}

fn split_account(url: String) -> (Option<Credentials>, String) {
    match take_account(&url) {
        Some((account, url)) => (Some(account), url),
        None => (None, url),
    }
}

/// `auth` d'une adresse en morceaux : le SDK de Postman y range `nom:mot@`, tel qu'écrit.
fn account_apart(auth: &Value, notes: &mut Notes) -> Option<Credentials> {
    if !auth.is_object() && !auth.is_null() {
        notes.name(Code::ImportUnreadable, "name", "auth");
    }
    let [user, password] = ["user", "password"].map(|name| decoded(&text(&auth[name])));
    let is_empty = user.is_empty() && password.is_empty();
    (!is_empty).then(|| credentials(user, password))
}

fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// `text`, de même longueur, où chaque `{{…}}` n'est plus que des octets nuls : la ponctuation d'un nom de variable n'est pas
/// celle de l'adresse.
pub(in crate::convert) fn without_names(text: &str) -> String {
    let mut mask = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, _, after)) = next_placeholder(rest) {
        mask.push_str(before);
        let length = rest.len() - before.len() - after.len();
        mask.extend(std::iter::repeat_n('\0', length));
        rest = after;
    }
    mask + rest
}

/// Fin de `schéma://`, 0 s'il n'y en a pas : le `://` d'un paramètre n'en annonce pas un. Une variable peut le donner.
pub(in crate::convert) fn after_scheme(url: &str) -> usize {
    let mask = without_names(url);
    let is_scheme = |byte: u8| byte.is_ascii_alphanumeric() || b"+-.\0".contains(&byte);
    let scheme = mask.split_once("://").map(|(scheme, _)| scheme);
    let scheme = scheme.filter(|scheme| scheme.bytes().all(is_scheme));
    scheme.map_or(0, |scheme| scheme.len() + "://".len())
}

/// Signale un protocole que personne n'enverra. Sans schéma, c'est `http`.
pub(in crate::convert) fn note_protocol(url: &str, notes: &mut Notes) {
    let scheme = url[..after_scheme(url)].trim_end_matches("://");
    let known = ["", "http", "https"];
    let is_known = known.iter().any(|known| scheme.eq_ignore_ascii_case(known));
    if !is_known && !scheme.contains("{{") {
        notes.name(Code::ImportProtocol, "type", scheme);
    }
}

/// Identifiants d'une adresse, avec ou sans schéma, et l'adresse sans eux.
pub(in crate::convert) fn take_account(url: &str) -> Option<(Credentials, String)> {
    let start = after_scheme(url);
    let mask = without_names(url);
    let end = mask[start..].find(['/', '?', '#']);
    let end = end.map_or(url.len(), |end| start + end);
    let at = start + mask[start..end].rfind('@')?;
    let colon = mask[start..at].find(':').map(|colon| start + colon);
    let user = &url[start..colon.unwrap_or(at)];
    let password = colon.map_or("", |colon| &url[colon + 1..at]);
    let url = format!("{}{}", &url[..start], &url[at + 1..]);
    Some((credentials(decoded(user), decoded(password)), url))
}

pub(in crate::convert) fn credentials(user: String, password: String) -> Credentials {
    Credentials {
        username: Some(user.into()),
        password: Some(password.into()),
    }
}

/// Adresse sans paramètres, refaite d'après ses morceaux. Vide s'ils manquent.
fn pieces(url: &Value) -> String {
    let join = |value: &Value, separator: &str| match value {
        // Un segment peut être un objet qui porte son type.
        Value::Array(parts) => {
            let part = |part: &Value| match part {
                Value::Object(fields) => text(fields.get("value").unwrap_or(&Value::Null)),
                part => text(part),
            };
            parts.iter().map(part).collect::<Vec<_>>().join(separator)
        }
        other => text(other),
    };
    let host = join(&url["host"], ".");
    if host.is_empty() {
        return String::new();
    }
    let scheme = match text(&url["protocol"]) {
        scheme if scheme.is_empty() => scheme,
        scheme => format!(
            "{}://",
            scheme.trim_end_matches("://").trim_end_matches(':')
        ),
    };
    let port = Some(text(&url["port"])).filter(|port| !port.is_empty());
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    let path = match &url["path"] {
        Value::Null => String::new(),
        path => format!("/{}", join(path, "/").trim_start_matches('/')),
    };
    format!("{scheme}{host}{port}{path}")
}

fn without_scheme(url: &str) -> &str {
    url[after_scheme(url)..].trim_end_matches('/')
}

/// Chemin, paramètres et ancre.
pub(in crate::convert) fn cut(url: &str) -> (&str, &str, &str) {
    let (url, hash) = url.split_once('#').unwrap_or((url, ""));
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    (path, query, hash)
}

fn with_query(path: &str, query: &str) -> String {
    match query {
        "" => path.to_owned(),
        query => format!("{path}?{query}"),
    }
}

/// Paramètres d'une adresse, d'après ses morceaux. Une valeur `null` n'a pas de signe égal.
fn joined(query: &Value, is_kept: impl Fn(&Value) -> bool) -> String {
    let entries = query.as_array().into_iter().flatten();
    let pairs = entries.filter(|entry| is_kept(entry)).map(|entry| {
        let name = text(&entry["key"]);
        match &entry["value"] {
            Value::Null => name,
            value => format!("{name}={}", text(value)),
        }
    });
    let pairs: Vec<_> = pairs
        .filter(|pair| !matches!(pair.as_str(), "" | "="))
        .collect();
    pairs.join("&")
}

/// Mêmes paramètres, `nom` et `nom=` confondus.
fn is_same(one: &str, other: &str) -> bool {
    let pairs = |query: &str| {
        let pairs = query.split('&').filter(|pair| !pair.is_empty());
        let pairs = pairs.map(|pair| pair.strip_suffix('=').unwrap_or(pair).to_owned());
        pairs.collect::<Vec<_>>()
    };
    pairs(one) == pairs(other)
}

/// Paramètres écrits dans une adresse, tels quels.
pub(in crate::convert) fn split_query(query: &str) -> Vec<Entry> {
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    let entries = pairs.map(|pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        entry(name, value)
    });
    entries.collect()
}

pub(in crate::convert) fn entry(name: &str, value: &str) -> Entry {
    Entry {
        name: name.into(),
        value: value.into(),
        ..Entry::default()
    }
}

pub(in crate::convert) fn param(entry: Entry, kind: ParamKind) -> Param {
    Param {
        name: entry.name,
        value: entry.value,
        kind: Some(kind),
        description: entry.description,
        disabled: entry.disabled,
    }
}

/// Lignes nom et valeur. Une liste d'en-têtes ou de champs peut aussi n'être qu'un texte.
fn entries(list: &Value, what: &str, notes: &mut Notes) -> Vec<Entry> {
    if let Value::String(text) = list {
        let (lines, colon) = if what == "header" {
            ('\n', ':')
        } else {
            ('&', '=')
        };
        let lines = text.split(lines).filter(|line| !line.trim().is_empty());
        let pairs = lines.map(|line| line.split_once(colon).unwrap_or((line, "")));
        return pairs
            .map(|(name, value)| entry(name.trim(), value.trim()))
            .collect();
    }
    if !list.is_array() && !list.is_null() {
        notes.name(Code::ImportUnreadable, "name", what);
    }
    let mut read = Vec::new();
    for line in list.as_array().into_iter().flatten() {
        if !line.is_object() {
            notes.name(Code::ImportUnreadable, "name", what);
            continue;
        }
        let (mut name, value) = (text(&line["key"]), text(&line["value"]));
        if what == "variable" && name.is_empty() {
            // Les anciennes collections la nomment ainsi.
            name = text(&line["id"]);
        }
        match (name.as_str(), value.as_str()) {
            // La dernière ligne d'un tableau de Postman est vide.
            ("", "") => continue,
            // Aucun `:nom` de l'adresse ne la prendrait.
            ("", _) if what == "variable" => {
                notes.name(Code::ImportUnreadable, "name", what);
                continue;
            }
            _ => {}
        }
        read.push(Entry {
            description: text_of(&line["description"]).map(description),
            disabled: is_true(&line["disabled"]),
            ..entry(&name, &value)
        });
    }
    read
}

enum Content {
    Http(Option<Body>),
    Graphql(GraphqlBody),
}

fn body(source: &Value, is_sent: bool, headers: &mut Vec<Entry>, notes: &mut Notes) -> Content {
    let mode = text(&source["mode"]);
    let content = if mode.is_empty() {
        source
    } else {
        &source[mode.as_str()]
    };
    let is_blank = match content {
        Value::Array(fields) => fields.is_empty(),
        Value::Object(fields) => fields.values().all(|field| text(field).is_empty()),
        other => text(other).is_empty(),
    };
    if source.is_null() || is_blank && matches!(mode.as_str(), "" | "raw" | "file" | "graphql") {
        return Content::Http(None);
    }
    if is_true(&source["disabled"]) || !is_sent {
        if !is_blank {
            notes.add(Code::ImportBodyUnsent, []);
        }
        return Content::Http(None);
    }
    Content::Http(match mode.as_str() {
        "raw" => Some(raw(source, headers)),
        "urlencoded" => Some(Body::Form(entries(content, "urlencoded", notes))),
        "formdata" => Some(Body::Multipart(fields(content, notes))),
        "file" => file(content, notes),
        "graphql" => {
            notes.name(Code::ImportProtocol, "type", "GraphQL");
            if !text(&content["operationName"]).is_empty() {
                notes.name(Code::ImportSetting, "name", "operationName");
            }
            return Content::Graphql(graphql(content));
        }
        _ => {
            notes.name(Code::ImportUnreadable, "name", "body");
            None
        }
    })
}

fn graphql(content: &Value) -> GraphqlBody {
    let field = |name: &str| Some(text(&content[name])).filter(|text| !text.is_empty());
    GraphqlBody {
        query: match content {
            Value::String(query) => Some(query.as_str().into()),
            _ => field("query").map(Into::into),
        },
        variables: field("variables").map(Into::into),
    }
}

/// Type écrit dans un en-tête actif.
fn content_type(headers: &[Entry]) -> Option<&str> {
    let is_type =
        |entry: &&Entry| !entry.disabled && entry.name.trim().eq_ignore_ascii_case("Content-Type");
    headers.iter().find(is_type).map(|entry| &*entry.value)
}

/// Le langage choisi dans Postman décide du type annoncé, sauf en-tête écrit.
fn raw(source: &Value, headers: &mut Vec<Entry>) -> Body {
    let language = text(&source["options"]["raw"]["language"]);
    let written = content_type(headers).map(str::to_ascii_lowercase);
    let kind = match (language.as_str(), &written) {
        ("json", _) => RawKind::Json,
        ("xml", _) => RawKind::Xml,
        ("", Some(written)) if written.contains("json") => RawKind::Json,
        ("", Some(written)) if written.contains("xml") => RawKind::Xml,
        _ => RawKind::Text,
    };
    let announced = match language.as_str() {
        "html" => Some("text/html"),
        "javascript" => Some("application/javascript"),
        _ => None,
    };
    if let (Some(announced), None) = (announced, written) {
        headers.push(entry("Content-Type", announced));
    }
    Body::Raw {
        kind,
        data: text(&source["raw"]).into(),
    }
}

fn file(content: &Value, notes: &mut Notes) -> Option<Body> {
    let path = match content {
        Value::Object(fields) => text(fields.get("src").unwrap_or(&Value::Null)),
        other => text(other),
    };
    // Le contenu écrit sur place n'existe que dans des collections engendrées.
    if path.is_empty() {
        notes.name(Code::ImportUnreadable, "name", "file");
        return None;
    }
    notes.name(Code::ImportFile, "path", &path);
    Some(Body::File(vec![FileEntry {
        file_path: path.into(),
        selected: true,
        ..FileEntry::default()
    }]))
}

fn fields(content: &Value, notes: &mut Notes) -> Vec<MultipartField> {
    let mut fields = Vec::new();
    if !content.is_array() {
        notes.name(Code::ImportUnreadable, "name", "formdata");
    }
    for field in content.as_array().into_iter().flatten() {
        let is_file = field["type"] == "file" || field["type"].is_null() && !field["src"].is_null();
        let name = text(&field["key"]);
        let value = match (&field["src"], is_file) {
            (_, false) => vec![text(&field["value"])],
            (Value::Array(paths), true) => paths.iter().map(text).collect(),
            (path, true) => vec![text(path)],
        };
        let value: Vec<_> = value
            .into_iter()
            .filter(|value| !is_file || !value.is_empty())
            .collect();
        if !field.is_object() {
            notes.name(Code::ImportUnreadable, "name", "formdata");
            continue;
        }
        if name.is_empty() && value.concat().is_empty() {
            continue;
        }
        if is_file {
            value
                .iter()
                .for_each(|path| notes.name(Code::ImportFile, "path", path));
        }
        if !text(&field["fileName"]).is_empty() {
            notes.name(Code::ImportSetting, "name", "fileName");
        }
        let content_type = Some(text(&field["contentType"])).filter(|kind| !kind.is_empty());
        let kind = if is_file {
            MultipartKind::File
        } else {
            MultipartKind::Text
        };
        fields.push(MultipartField {
            name: name.into(),
            kind: Some(kind),
            value: TextList(value.into_iter().map(Into::into).collect()),
            content_type: content_type.map(Into::into),
            description: text_of(&field["description"]).map(description),
            disabled: is_true(&field["disabled"]),
        });
    }
    fields
}

/// Réponse enregistrée. `None` : illisible, ou d'une requête que le format ne sait pas y ranger.
pub(super) fn example(source: &Value) -> Option<Example> {
    if !source.is_object() {
        return None;
    }
    // La requête dit déjà ce qui n'a pas suivi.
    let mut notes = Notes::default();
    let original = &source["originalRequest"];
    let request = match original {
        Value::Null => None,
        original => match read(original, &kept_body(), &mut notes)?.details {
            Details::Http(http) => Some(ExampleRequest {
                url: http.url,
                method: http.method,
                headers: http.headers,
                params: http.params,
                body: http.body.selected().cloned(),
            }),
            _ => return None,
        },
    };
    let kind = match source["_postman_previewlanguage"].as_str() {
        Some("json") => ExampleBodyKind::Json,
        Some("xml") => ExampleBodyKind::Xml,
        Some("html") => ExampleBodyKind::Html,
        _ => ExampleBodyKind::Text,
    };
    let body = text(&source["body"]);
    let name = text(&source["name"]);
    let name = if name.trim().is_empty() {
        UNTITLED
    } else {
        &name
    };
    let status = source["code"]
        .as_u64()
        .and_then(|code| u16::try_from(code).ok());
    let reason = Some(text(&source["status"])).filter(|reason| !reason.is_empty());
    Some(Example {
        name: Some(Mask::default().apply(&short(name)).into()),
        request,
        response: Some(ExampleResponse {
            status,
            status_text: reason.map(Into::into),
            headers: entries(&source["header"], "header", &mut notes),
            body: (!body.is_empty()).then(|| ExampleBody {
                kind: Some(kind),
                data: body.into(),
            }),
        }),
        ..Example::default()
    })
}

/// Un exemple montre le corps, même celui d'un GET.
fn kept_body() -> Behavior {
    Behavior {
        is_body_kept: Some(true),
        ..Behavior::default()
    }
}
