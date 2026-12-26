//! Corps d'une commande : famille de `-d`, `--json`, `-F` et `-T`.

use super::target::Target;
use crate::convert::import::Notes;
use crate::error::Code;
use crate::model::{Body, Entry, FileEntry, MultipartField, MultipartKind, RawKind, TextList};
use serde::de::IgnoredAny;
use std::fmt::Write as _;
use url::form_urlencoded;

const FORM: &str = "application/x-www-form-urlencoded";
pub(super) const JSON: &str = "application/json";

/// Types que curl annonce pour un fichier de `-F`, d'après son nom.
const FILE_TYPES: [(&str, &str); 10] = [
    (".gif", "image/gif"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".png", "image/png"),
    (".svg", "image/svg+xml"),
    (".txt", "text/plain"),
    (".htm", "text/html"),
    (".html", "text/html"),
    (".pdf", "application/pdf"),
    (".xml", "application/xml"),
];
const BINARY: &str = "application/octet-stream";

/// Corps, et le `Content-Type` à écrire s'il manque : celui de curl n'est pas toujours le nôtre.
pub(super) type Sent = (Body, Option<&'static str>);

#[derive(Default)]
pub(super) struct Data {
    /// Morceaux réunis.
    text: Option<String>,
    /// `@fichier`, et si curl en retire les fins de ligne.
    files: Vec<(String, bool)>,
    is_json: bool,
    form: Vec<MultipartField>,
}

impl Data {
    /// Faux : ce n'est pas une option de corps.
    pub fn option(&mut self, name: &str, value: String, notes: &mut Notes) -> bool {
        let file = value.strip_prefix('@').map(str::to_owned);
        match (name, file) {
            ("data" | "data-ascii", Some(path)) => self.files.push((path, true)),
            ("data-binary" | "json", Some(path)) => {
                self.is_json |= name == "json";
                self.files.push((path, false));
            }
            ("data" | "data-ascii" | "data-binary" | "data-raw", _) => self.add(&value, "&"),
            ("json", None) => {
                self.is_json = true;
                self.add(&value, "");
            }
            ("data-urlencode", _) => match url_encoded(&value) {
                Some(text) => self.add(&text, "&"),
                None => notes.name(Code::ImportCurlOption, "option", "--data-urlencode @"),
            },
            ("form", _) => self.form.extend(field(&value, notes)),
            ("form-string", _) => {
                let (name, value) = value.split_once('=').unwrap_or((&value, ""));
                self.form.push(text_field(name, value.to_owned(), None));
            }
            _ => return false,
        }
        true
    }

    fn add(&mut self, text: &str, separator: &str) {
        let known = self.text.get_or_insert_default();
        if !known.is_empty() {
            known.push_str(separator);
        }
        known.push_str(text);
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.files.is_empty() && self.form.is_empty()
    }

    /// `--json` annonce ce type, et demande une réponse du même.
    pub fn is_json(&self) -> bool {
        self.is_json
    }

    /// `-G` : les données vont dans l'adresse.
    pub fn take_query(&mut self, notes: &mut Notes) -> Option<String> {
        if !self.files.is_empty() {
            notes.name(Code::ImportCurlOption, "option", "--data @");
        }
        if !self.form.is_empty() {
            notes.name(Code::ImportCurlOption, "option", "--form");
        }
        self.text.take()
    }

    pub fn body(&mut self, headers: &[Entry], notes: &mut Notes) -> Option<Sent> {
        let written = headers
            .iter()
            .find(|one| super::is(&one.name, "Content-Type"));
        let written = written.map(|one| one.value.to_ascii_lowercase());
        let form = std::mem::take(&mut self.form);
        let files = std::mem::take(&mut self.files);
        if !form.is_empty() {
            // curl refuse les deux ensemble.
            if self.text.is_some() || !files.is_empty() {
                notes.name(Code::ImportCurlOption, "option", "--data");
            }
            return Some((Body::Multipart(form), None));
        }
        let announced = if self.is_json { JSON } else { FORM };
        let text = self.text.take();
        match (files.as_slice(), text) {
            ([], text) => text.map(|text| raw(text, written.as_deref(), announced)),
            ([(path, _)], None) if path == "-" => {
                notes.name(Code::ImportCurlOption, "option", "--data @-");
                None
            }
            ([(path, is_joined)], None) => {
                notes.name(Code::ImportFile, "path", path);
                if *is_joined {
                    notes.name(Code::ImportCurlLines, "path", path);
                }
                Some((file(path, announced), Some(announced)))
            }
            (_, text) => {
                notes.name(Code::ImportCurlOption, "option", "--data @");
                text.map(|text| raw(text, written.as_deref(), announced))
            }
        }
    }

    /// `-T` : le fichier est tout le corps. Vers un dossier, il y prend son nom.
    pub fn upload(&mut self, path: &str, target: &mut Target, notes: &mut Notes) -> Option<Sent> {
        if !self.is_empty() {
            notes.name(Code::ImportCurlOption, "option", "--data");
        }
        if matches!(path, "-" | ".") {
            notes.name(Code::ImportCurlOption, "option", "--upload-file -");
            return None;
        }
        notes.name(Code::ImportFile, "path", path);
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        target.add_file(&encoded(name));
        Some((file(path, ""), None))
    }
}

fn file(path: &str, content_type: &str) -> Body {
    Body::File(vec![FileEntry {
        file_path: path.into(),
        content_type: content_type.into(),
        selected: true,
        ..FileEntry::default()
    }])
}

/// Type de corps le plus parlant, sans changer un octet de ce qui part.
fn raw(text: String, written: Option<&str>, announced: &'static str) -> Sent {
    let kind = written.unwrap_or(announced);
    let is_object = text.trim_start().starts_with(['{', '[']);
    let raw = |kind, text: String, own: &str| {
        let data = text.into();
        (
            Body::Raw { kind, data },
            (own != announced).then_some(announced),
        )
    };
    if is_object && serde_json::from_str::<IgnoredAny>(&text).is_ok() {
        return raw(RawKind::Json, text, JSON);
    }
    if kind.starts_with(FORM) {
        let pairs: Vec<_> = form_urlencoded::parse(text.as_bytes())
            .into_owned()
            .collect();
        let again = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&pairs)
            .finish();
        if again == text {
            let entries = pairs.iter().map(|(name, value)| super::entry(name, value));
            return (Body::Form(entries.collect()), None);
        }
    }
    match kind.contains("xml") {
        true => raw(RawKind::Xml, text, "application/xml"),
        false => raw(RawKind::Text, text, "text/plain"),
    }
}

/// Une valeur de `--data-urlencode` : `texte`, `=texte` ou `nom=texte`. `None` : elle vient d'un fichier, `@` sans aucun `=`.
pub(super) fn url_encoded(option: &str) -> Option<String> {
    let at = option.find('=').or_else(|| option.find('@'));
    let (name, text) = match at {
        Some(at) if option[at..].starts_with('@') => return None,
        Some(at) => (&option[..at], &option[at + 1..]),
        None => ("", option),
    };
    let text = encoded(text).replace("%20", "+");
    Some(match name {
        "" => text,
        name => format!("{name}={text}"),
    })
}

/// Seuls les caractères sans aucun rôle dans une adresse restent tels quels.
fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut encoded, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte.into());
        } else {
            // Écrire dans une chaîne n'échoue jamais.
            let _ = write!(encoded, "%{byte:02X}");
        }
        encoded
    })
}

fn text_field(name: &str, value: String, content_type: Option<String>) -> MultipartField {
    MultipartField {
        name: name.into(),
        kind: Some(MultipartKind::Text),
        value: TextList(vec![value.into()]),
        content_type: content_type.map(Into::into),
        ..MultipartField::default()
    }
}

/// `nom=texte;type=…` ou `nom=@fichier;type=…;filename=…`.
fn field(option: &str, notes: &mut Notes) -> Option<MultipartField> {
    let Some((name, content)) = option.split_once('=') else {
        notes.name(Code::ImportCurlOption, "option", "--form");
        return None;
    };
    // Contenu lu d'un fichier, ou parties imbriquées.
    if content.starts_with(['<', '(']) || name.is_empty() && content.starts_with(')') {
        notes.name(Code::ImportCurlOption, "option", "--form <");
        return None;
    }
    let file = content.strip_prefix('@');
    let (value, rest) = word(file.unwrap_or(content).trim_start());
    let content_type = content_type(rest, notes);
    Some(match file {
        None => text_field(name, value, content_type),
        Some(_) => file_field(name, &value, content_type, notes),
    })
}

fn file_field(
    name: &str,
    paths: &str,
    content_type: Option<String>,
    notes: &mut Notes,
) -> MultipartField {
    let paths: Vec<_> = paths.split(',').collect();
    if paths.len() > 1 {
        notes.name(Code::ImportCurlOption, "option", "--form @,");
    }
    let first = paths.first().map(|path| path.to_lowercase());
    let first = first.unwrap_or_default();
    let known = FILE_TYPES.iter().find(|(end, _)| first.ends_with(end));
    let known = known.map_or(BINARY, |(_, kind)| kind);
    for path in &paths {
        notes.name(Code::ImportFile, "path", path);
    }
    MultipartField {
        name: name.into(),
        kind: Some(MultipartKind::File),
        value: TextList(paths.into_iter().map(Into::into).collect()),
        content_type: Some(content_type.unwrap_or_else(|| known.to_owned()).into()),
        ..MultipartField::default()
    }
}

/// `type=` parmi les attributs `;nom=valeur`. Les autres sont signalés.
fn content_type(mut rest: &str, notes: &mut Notes) -> Option<String> {
    const KNOWN: [&str; 4] = ["type=", "filename=", "headers=", "encoder="];
    let mut content_type = None;
    while let Some(part) = rest.strip_prefix(';') {
        let part = part.trim_start();
        let attribute = |name: &str| {
            let start = part.get(..name.len())?;
            start
                .eq_ignore_ascii_case(name)
                .then(|| &part[name.len()..])
        };
        if let Some(kind) = attribute("type=") {
            // `;charset=utf-8` en fait partie.
            let is_next = |at: &usize| {
                let next = kind[*at + 1..].trim_start().to_ascii_lowercase();
                KNOWN.iter().any(|known| next.starts_with(known))
            };
            let end = kind.match_indices(';').map(|(at, _)| at).find(is_next);
            let (kind, after) = kind.split_at(end.unwrap_or(kind.len()));
            content_type = Some(kind.trim().to_owned());
            rest = after;
            continue;
        }
        let name = attribute("filename=");
        let shown = name.map_or("--form ;", |_| "--form ;filename=");
        notes.name(Code::ImportCurlOption, "option", shown);
        rest = word(name.unwrap_or(part)).1;
    }
    content_type
}

/// Valeur jusqu'au prochain `;`, ou entre guillemets, et ce qui la suit.
fn word(text: &str) -> (String, &str) {
    if let Some(quoted) = text.strip_prefix('"') {
        let mut value = String::new();
        let mut chars = quoted.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => value.extend(chars.next().map(|(_, c)| c)),
                '"' => {
                    let rest = quoted[at + 1..].trim_start();
                    if rest.is_empty() || rest.starts_with(';') {
                        return (value, rest);
                    }
                    break;
                }
                _ => value.push(c),
            }
        }
    }
    let (value, rest) = text.split_at(text.find(';').unwrap_or(text.len()));
    (value.trim_end().to_owned(), rest)
}
