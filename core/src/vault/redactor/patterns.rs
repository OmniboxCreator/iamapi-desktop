//! Écritures d'un secret à chercher dans un texte.

use super::{Form, SHORT};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use encoding_rs::{Encoding, GB18030, GBK, UTF_8, WINDOWS_1252};
use std::ops::Range;
use zeroize::Zeroizing;

/// Signes qu'un encodeur d'URL laisse tels quels, avec les lettres et les chiffres : RFC 3986 (Go,
/// Python), formulaire (Java, navigateurs), `encodeURIComponent`.
const URL_KEPT: [&[u8]; 3] = [b"-._~", b"-._*", b"-._~!*'()"];

/// Octets d'un secret cherchés d'un seul tenant, à trois près : au-delà, il est cherché par morceaux. Aucune clé ni
/// aucun jeton courant n'en a autant.
const LONGEST: usize = 16 * 1024;

/// Octets cherchés, effacés de la mémoire une fois l'automate construit.
pub(super) type Pattern = (Zeroizing<Vec<u8>>, Form);

/// `secret` sans ses blancs de bord : il est trouvé avec ou sans eux. S'il tient sur plusieurs lignes, une fois avec
/// chaque fin de ligne : un formulaire web ou un serveur Windows les change.
pub(super) fn line_ends(secret: &str) -> Vec<Zeroizing<String>> {
    let secret = secret.trim();
    if !secret.contains(['\n', '\r']) {
        return vec![Zeroizing::new(secret.to_owned())];
    }
    let lines = secret.split('\n');
    let lines = lines.map(|line| line.strip_suffix('\r').unwrap_or(line));
    let lines: Vec<&str> = lines.flat_map(|line| line.split('\r')).collect();
    let ends = ["\n", "\r\n", "\r"].into_iter();
    ends.map(|end| Zeroizing::new(lines.join(end))).collect()
}

/// Le secret lui-même, et ce qu'il devient lu dans l'un des `charsets`. Le texte est décodé avant d'y être comparé.
///
/// Un secret très long est coupé en morceaux qui se suivent : le masquage retient ce qui peut être le début d'un motif,
/// et un serveur peut le répéter sans fin. Il n'est alors cherché que tel quel : lu dans les autres jeux, un jeton d'un
/// Mo prendrait des centaines de Mo.
pub(super) fn written(secret: &str, charsets: &[&'static Encoding]) -> Vec<Pattern> {
    let form = match secret.chars().count() {
        0 => return Vec::new(),
        1..SHORT => Form::Isolated,
        _ => Form::Whole,
    };
    let count = secret.len().div_ceil(LONGEST);
    let cut = |rank| secret.floor_char_boundary(secret.len() * rank / count);
    let pieces = (0..count).map(|rank| &secret.as_bytes()[cut(rank)..cut(rank + 1)]);
    let mut patterns: Vec<_> = pieces.map(|piece| (piece.to_vec().into(), form)).collect();
    if form == Form::Whole && count == 1 {
        let changes = |charset: &&&'static Encoding| !(secret.is_ascii() && keeps_ascii(charset));
        let charsets = charsets.iter().filter(changes);
        patterns.extend(charsets.flat_map(|charset| misread(secret, charset)));
    }
    patterns
}

/// Vrai si un octet ASCII y vaut toujours lui-même, quel que soit celui qui le précède.
pub(super) fn keeps_ascii(charset: &'static Encoding) -> bool {
    charset == UTF_8 || charset.is_single_byte()
}

/// Secret que le serveur écrit en windows-1252 (ou ISO-8859-1) ou en UTF-8, et annonce en `charset` : `Ã©` pour `é`,
/// ou `U+FFFD`.
fn misread(secret: &str, charset: &'static Encoding) -> Vec<Pattern> {
    let (western, _, _) = WINDOWS_1252.encode(secret);
    let western = Zeroizing::new(western.into_owned());
    // Écrit et lu en UTF-8, il ne change pas.
    let utf8 = (charset != UTF_8).then_some(secret.as_bytes());
    // Un signe qu'aucun jeu ne lit avec ce qui le précède : en fin de texte, gbk perdrait le chiffre de `é9`.
    let close = if charset.is_ascii_compatible() {
        &b"\n"[..]
    } else {
        b""
    };
    let mut patterns: Vec<Pattern> = Vec::new();
    for bytes in [Some(&western[..]), utf8].into_iter().flatten() {
        for own in own_parts(bytes, charset) {
            // Rien que des accents : `U+FFFD` répété ne dit plus rien du secret. Rogné, il peut devenir trop court.
            let (form, least) = match (own.start > 0, own.end < bytes.len()) {
                (false, false) => (Form::Whole, SHORT - 1),
                (first, last) => (Form::Misread(first, last), SHORT),
            };
            let own = Zeroizing::new([&bytes[own], close].concat());
            let (text, _) = charset.decode_without_bom_handling(&own);
            let length = text.len() - close.len();
            let mut text = Zeroizing::new(text.into_owned());
            text.truncate(length);
            if text.chars().filter(|c| *c != '\u{fffd}').count() >= least {
                patterns.push((std::mem::take(&mut *text).into_bytes().into(), form));
            }
        }
    }
    patterns
}

/// Ce qui se lit toujours pareil dans un secret écrit `bytes`, selon le nombre d'octets de chaque bord que `charset`
/// lit avec leurs voisins : trois au plus, un caractère en a quatre.
fn own_parts(bytes: &[u8], charset: &'static Encoding) -> Vec<Range<usize>> {
    let shared = if charset.is_single_byte() { 0 } else { 3 };
    // En UTF-8, un caractère est un premier octet, puis des octets de suite.
    let follows = |byte: &u8| byte & 0xC0 == 0x80;
    // En gb18030, au-delà de deux octets, il alterne : un octet qui n'est pas de l'ASCII, un chiffre.
    let is_gb = [GBK, GB18030].contains(&charset);
    let alternates = |pair: &[u8]| pair[0].is_ascii_digit() != pair[1].is_ascii_digit();
    let is_shared = |edge: &[u8]| !is_gb || edge.windows(2).all(alternates);
    let is_start = |start: &usize| {
        let edge = &bytes[..*start];
        is_shared(edge) && (charset != UTF_8 || edge.iter().all(follows))
    };
    let is_end = |end: &usize| {
        let edge = &bytes[*end..];
        let Some((first, rest)) = edge.split_first() else {
            return true;
        };
        if charset == UTF_8 {
            return first & 0xC0 == 0xC0 && rest.iter().all(follows);
        }
        is_shared(edge) && !(first.is_ascii() && charset.is_ascii_compatible())
    };
    let starts = (0..=shared.min(bytes.len())).filter(is_start);
    let ends = bytes.len().saturating_sub(shared)..=bytes.len();
    let ends: Vec<_> = ends.filter(is_end).collect();
    let parts = starts.flat_map(|start| ends.iter().map(move |end| start..*end));
    parts.filter(|part| part.start < part.end).collect()
}

/// Formes base64 des secrets qui ne sont pas courts. `None` si elles dépassent `max` octets en tout.
pub(super) fn base64(secrets: &[Zeroizing<String>], max: usize) -> Option<Vec<Pattern>> {
    let mut patterns = Vec::new();
    let mut size = 0;
    for secret in secrets.iter().filter(|s| s.chars().count() >= SHORT) {
        // Trois alignements au moins : inutile de les écrire pour s'apercevoir qu'ils sont trop longs.
        if size + 4 * secret.len() > max {
            return None;
        }
        for source in sources(secret) {
            for pattern in base64_forms(&source) {
                size += pattern.0.len();
                patterns.push(pattern);
            }
            if size > max {
                return None;
            }
        }
    }
    Some(patterns)
}

/// Écritures de `secret` qu'un outil met en base64 : brute, contenu d'une chaîne JSON, encodées en URL.
fn sources(secret: &str) -> Vec<Zeroizing<Vec<u8>>> {
    let mut sources = vec![Zeroizing::new(secret.as_bytes().to_vec())];
    // Assez grand pour ne pas être agrandi : l'ancien tampon ne serait pas effacé.
    let mut json = Zeroizing::new(Vec::with_capacity(6 * secret.len() + 2));
    if serde_json::to_writer(&mut *json, secret).is_ok() {
        json.pop();
        json.remove(0);
        sources.push(json);
    }
    for kept in URL_KEPT {
        for space in ["%20", "+"] {
            sources.push(url_encoded(secret, kept, space));
        }
    }
    sources.sort_unstable_by(|a, b| a.as_slice().cmp(b.as_slice()));
    sources.dedup();
    sources
}

fn url_encoded(secret: &str, kept: &[u8], space: &str) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(3 * secret.len()));
    let digit = |half: u8| b"0123456789ABCDEF"[usize::from(half)];
    for byte in secret.bytes() {
        match byte {
            b' ' => out.extend(space.bytes()),
            _ if byte.is_ascii_alphanumeric() || kept.contains(&byte) => out.push(byte),
            _ => out.extend([b'%', digit(byte >> 4), digit(byte & 15)]),
        }
    }
    out
}

/// Caractères base64 entièrement fixés par `secret`, selon le nombre d'octets qui le précèdent, dans les deux
/// alphabets s'ils diffèrent.
fn base64_forms(secret: &[u8]) -> Vec<Pattern> {
    let mut patterns = Vec::new();
    for shift in 0..3 {
        let padded = Zeroizing::new([&[0; 3][..shift], secret].concat());
        let digits = Zeroizing::new(STANDARD_NO_PAD.encode(&*padded));
        let fixed = (shift * 8).div_ceil(6)..padded.len() * 8 / 6;
        let form = Form::Base64(shift > 0, fixed.end < digits.len());
        let standard = &digits.as_bytes()[fixed];
        if standard.iter().any(|digit| b"+/".contains(digit)) {
            let url_safe = |digit: &u8| match digit {
                b'+' => b'-',
                b'/' => b'_',
                same => *same,
            };
            let url_safe: Vec<u8> = standard.iter().map(url_safe).collect();
            patterns.push((url_safe.into(), form));
        }
        patterns.push((standard.to_vec().into(), form));
    }
    patterns
}
