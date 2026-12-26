//! Ce qu'est une réponse, d'après le type annoncé et ses premiers octets.

use super::decode::{Decoded, charset};
use super::{image, unreadable};
use crate::convert::starts_like_json;
use crate::error::Result;
use serde::Serialize;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Octets lus pour reconnaître un type.
const START: u64 = 64 * 1024;
/// Une image plus lourde, en octets, n'est pas affichée.
const MAX_IMAGE: u64 = 10 << 20;
/// Ni une image de plus de points, toutes ses images réunies : 51 Ko peuvent en demander plus de 1 Go.
const MAX_POINTS: u64 = 16_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BodyKind {
    Empty,
    Json,
    Xml,
    Html,
    Text,
    /// PNG, JPEG, GIF ou WebP que l'interface peut décoder sans risque, voir [`super::image_type`].
    Image,
    Binary,
}

/// `body` : corps reçu, déjà décompressé.
pub fn body_kind(body: &Path, content_type: Option<&str>) -> Result<BodyKind> {
    let read = || {
        let size = std::fs::metadata(body)?.len();
        let mut start = Vec::new();
        File::open(body)?.take(START).read_to_end(&mut start)?;
        if size == 0 {
            return Ok(BodyKind::Empty);
        }
        if image::image_type(&start).is_none() {
            return text_kind(&start, content_type);
        }
        let is_shown = size <= MAX_IMAGE
            && image::points(&std::fs::read(body)?).is_some_and(|points| points <= MAX_POINTS);
        Ok(if is_shown {
            BodyKind::Image
        } else {
            BodyKind::Binary
        })
    };
    read().map_err(unreadable)
}

fn text_kind(start: &[u8], content_type: Option<&str>) -> io::Result<BodyKind> {
    let announced = content_type.unwrap_or_default();
    let essence = announced.split(';').next().unwrap_or_default();
    let essence = essence.trim().to_ascii_lowercase();
    let mut text = Vec::new();
    Decoded::new(start, charset(content_type, start), &|| false).read_to_end(&mut text)?;
    let is_html = matches!(&*essence, "text/html" | "application/xhtml+xml");
    let is_json = essence.ends_with("/json") || essence.ends_with("+json");
    let is_xml = essence.ends_with("/xml") || essence.ends_with("+xml");
    let is_text = is_html || is_json || is_xml || essence.starts_with("text/");
    // Un type annoncé comme du texte garde le bénéfice du doute, sauf avec un octet nul.
    let is_binary =
        |byte: &u8| *byte == 0 || !is_text && *byte < 32 && !b"\t\n\r\x0c\x1b".contains(byte);
    let start = text.trim_ascii_start();
    let starts_with = |mark: &str| {
        let start = start.get(..mark.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(mark.as_bytes()))
    };
    Ok(if text.iter().any(is_binary) {
        BodyKind::Binary
    } else if is_json || !is_xml && starts_like_json(&text) {
        // Bien des serveurs annoncent leur JSON en `text/html` ou en `text/plain`.
        BodyKind::Json
    } else if is_html {
        BodyKind::Html
    } else if is_xml || starts_with("<?xml") {
        BodyKind::Xml
    } else if starts_with("<!doctype html") || starts_with("<html") {
        BodyKind::Html
    } else {
        BodyKind::Text
    })
}
