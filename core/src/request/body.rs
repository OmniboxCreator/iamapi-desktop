//! Corps envoyé et son type.

use super::files::Purpose;
use super::values::Values;
use super::{
    Body, Defaults, Header, HeaderOrigin, Part, PartContent, files, headers, mime, short_name,
};
use crate::error::{Code, Error, Result};
use crate::model::{
    self, Entry, Http, MultipartField, MultipartKind, RawKind, Selectable, Toggle, active,
};
use std::hash::{BuildHasher, RandomState};
use url::form_urlencoded;

/// Corps et `Content-Type` à ajouter si l'utilisateur n'en a pas écrit. Comme dans Bruno, un corps
/// part quelle que soit la méthode, GET compris.
pub(super) fn resolve(
    http: &Http,
    written: &[Header],
    defaults: &Defaults,
    values: &mut Values,
) -> Result<(Body, Option<Header>)> {
    let Some(body) = http.body.selected() else {
        return Ok((Body::Empty, None));
    };
    let place = place(&http.body);
    let (body, content_type) = match body {
        model::Body::Raw { kind, data } => {
            // Tel quel : Bruno, lui, retire les commentaires d'un corps JSON.
            let text = values.render(data)?.text;
            (Body::Bytes(text.into_bytes()), raw_type(*kind).to_owned())
        }
        model::Body::Form(fields) => (
            Body::Bytes(form(fields, values)?.into_bytes()),
            "application/x-www-form-urlencoded".to_owned(),
        ),
        model::Body::Multipart(fields) => {
            let parts = parts(fields, &place, defaults, values)?;
            let written = headers::content_type(written).and_then(headers::written_boundary);
            let boundary = match written {
                // shortcut: le contenu des fichiers n'est pas lu, à contrôler pendant l'envoi si l'on
                // garde les limites écrites à la main.
                Some(written) if is_free(&parts, &format!("--{written}")) => written.to_owned(),
                Some(_) => return Err(Error::new(Code::RequestBoundary, [])),
                None => boundary(&parts, draw),
            };
            let content_type = format!("multipart/form-data; boundary={boundary}");
            (Body::Multipart { boundary, parts }, content_type)
        }
        model::Body::File(_) => return binary(body, &place, defaults, values),
        model::Body::Unknown(body) => {
            let kind = short_name(body["type"].as_str());
            return Err(Error::new(Code::RequestBodyUnsupported, [("kind", kind)]));
        }
    };
    Ok((body, Some(type_header(content_type))))
}

/// Le corps choisi, en pointeur dans le fichier : une erreur y désigne son champ.
fn place(body: &Selectable<model::Body>) -> String {
    let Selectable::Variants(variants) = body else {
        return "/http/body".to_owned();
    };
    let chosen = variants.iter().position(|variant| variant.selected);
    format!("/http/body/{}/body", chosen.unwrap_or_default())
}

fn type_header(value: String) -> Header {
    Header::automatic("Content-Type", value, HeaderOrigin::Body)
}

pub(crate) fn raw_type(kind: RawKind) -> &'static str {
    match kind {
        RawKind::Json => "application/json",
        RawKind::Text => "text/plain",
        RawKind::Xml => "application/xml",
        RawKind::Sparql => "application/sparql-query",
    }
}

fn form(fields: &[Entry], values: &mut Values) -> Result<String> {
    let others = values.secrets.len();
    let mut form = form_urlencoded::Serializer::new(String::new());
    for field in active(fields) {
        let name = values.render(&field.name)?;
        let value = values.render(&field.value)?;
        form.append_pair(&name.text, &value.text);
    }
    // Formes envoyées : un serveur peut répéter le formulaire en l'encodant une fois de plus.
    let secrets = values.secrets[others..].iter();
    let sent = secrets.map(|one| form_urlencoded::byte_serialize(one.expose().as_bytes()));
    let sent: Vec<String> = sent.map(Iterator::collect).collect();
    sent.iter().for_each(|sent| values.hide_text(sent));
    Ok(form.finish())
}

fn binary(
    body: &model::Body,
    place: &str,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<(Body, Option<Header>)> {
    let model::Body::File(entries) = body else {
        return Ok((Body::Empty, None));
    };
    let chosen = entries.iter().enumerate().find(|(_, entry)| entry.selected);
    let Some((rank, entry)) = chosen else {
        return Ok((Body::Empty, None));
    };
    let opened = files::open(&entry.file_path, Purpose::Sending, defaults, values);
    let (file, _) = opened.map_err(|error| error.on(format!("{place}/data/{rank}/filePath")))?;
    let written = values.render(&entry.content_type)?;
    let content_type = match headers::value(&written.text, "Content-Type")? {
        absent if absent.is_empty() => mime::BINARY.to_owned(),
        content_type => content_type,
    };
    let header = Header {
        sensitive: written.is_secret,
        ..type_header(content_type)
    };
    Ok((Body::File(file), Some(header)))
}

/// Une partie par fichier. Un champ texte n'en donne qu'une : comme Bruno, ses valeurs sont jointes par
/// une virgule. Écart voulu : Bruno n'envoie pas un champ sans `type` et ne le dit pas ; ici, texte.
fn parts(
    fields: &[MultipartField],
    place: &str,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    for (row, field) in fields
        .iter()
        .enumerate()
        .filter(|(_, field)| field.is_active())
    {
        if field.kind == Some(MultipartKind::File) {
            for (rank, path) in field.value.iter().enumerate() {
                let opened = files::open(path, Purpose::Sending, defaults, values);
                let (file, file_name) =
                    opened.map_err(|error| error.on(format!("{place}/data/{row}/value/{rank}")))?;
                let automatic = mime::of(&file_name).to_owned();
                let content = PartContent::File { file, file_name };
                parts.push(part(field, content, Some(automatic), values)?);
            }
            continue;
        }
        let texts = field.value.iter();
        let texts: Result<Vec<_>> = texts.map(|text| Ok(values.render(text)?.text)).collect();
        let content = PartContent::Text(texts?.join(","));
        parts.push(part(field, content, None, values)?);
    }
    Ok(parts)
}

/// Le nom et le type sont substitués à chaque fichier, donc comptés à chaque fois dans la limite.
///
/// shortcut: un nom écrit en clair, très long et repris par des milliers de fichiers n'est pas compté ;
/// à lever si `store` ne borne pas la taille d'un fichier de requête.
fn part(
    field: &MultipartField,
    content: PartContent,
    automatic: Option<String>,
    values: &mut Values,
) -> Result<Part> {
    let written = values.render(super::text(&field.content_type))?.text;
    let written = Some(written).filter(|written| !written.trim().is_empty());
    Ok(Part {
        name: values.render(&field.name)?.text,
        content,
        content_type: written.or(automatic),
    })
}

/// Limite absente des noms et des textes. Le contenu des fichiers n'est pas lu : son tirage au hasard
/// suffit à ce qu'aucun ne puisse la prévoir.
pub(super) fn boundary(parts: &[Part], mut draw: impl FnMut() -> String) -> String {
    loop {
        let boundary = draw();
        if is_free(parts, &boundary) {
            return boundary;
        }
    }
}

/// Vrai si aucun nom ni aucun texte ne contient `limit`.
fn is_free(parts: &[Part], limit: &str) -> bool {
    parts.iter().all(|part| {
        let text = match &part.content {
            PartContent::Text(text) => text,
            PartContent::File { file_name, .. } => file_name,
        };
        !part.name.contains(limit) && !text.contains(limit)
    })
}

/// 128 bits. `RandomState` tire ses clés au hasard auprès du système.
fn draw() -> String {
    let [one, two] = [0, 1].map(|rank| RandomState::new().hash_one(rank));
    format!("----IamApi{one:016x}{two:016x}")
}
