//! Valeurs simples : typage des textes nus et choix des guillemets, comme le paquet npm `yaml` 2.9.

use super::BOM;
use serde_json::{Number, Value};

/// Sens d'un texte nu dans le schéma « core » de YAML 1.2.
pub(super) enum Plain {
    Text,
    Typed(Value),
    /// `.nan`, `.inf` ou `1e999` : sans équivalent JSON, lus comme du texte et jamais réécrits.
    NonFinite,
}

pub(super) fn resolve(text: &str) -> Plain {
    let typed = match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        ".nan" | ".NaN" | ".NAN" => return Plain::NonFinite,
        _ => return resolve_number(text),
    };
    Plain::Typed(typed)
}

fn resolve_number(text: &str) -> Plain {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
        return Plain::NonFinite;
    }
    let radix = [("0x", 16), ("0o", 8)]
        .into_iter()
        .find_map(|(p, radix)| Some((text.strip_prefix(p)?, radix)));
    if let Some((digits, radix)) = radix {
        let Some(digits) = digits
            .chars()
            .map(|c| c.to_digit(radix))
            .collect::<Option<Vec<_>>>()
        else {
            return Plain::Text;
        };
        if digits.is_empty() {
            return Plain::Text;
        }
        let exact = digits.iter().try_fold(0u64, |n, d| {
            n.checked_mul(radix.into())?.checked_add((*d).into())
        });
        return exact.map_or_else(
            || {
                float(
                    digits
                        .iter()
                        .fold(0.0, |n, d| n * f64::from(radix) + f64::from(*d)),
                )
            },
            |n| Plain::Typed(n.into()),
        );
    }
    if !is_decimal(unsigned) {
        return Plain::Text;
    }
    let integer = text
        .parse::<i64>()
        .map(Number::from)
        .or_else(|_| text.parse::<u64>().map(Number::from));
    match integer {
        Ok(n) => Plain::Typed(Value::Number(n)),
        Err(_) => text.parse().map_or(Plain::Text, float),
    }
}

fn float(n: f64) -> Plain {
    Number::from_f64(n).map_or(Plain::NonFinite, |n| Plain::Typed(Value::Number(n)))
}

/// `12`, `1.5`, `.5`, `5.`, `1e3`, sans signe.
fn is_decimal(text: &str) -> bool {
    let (mantissa, exponent) = text
        .split_once(['e', 'E'])
        .map_or((text, None), |(m, e)| (m, Some(e)));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let exponent_ok = exponent.is_none_or(|e| {
        let e = e.strip_prefix(['+', '-']).unwrap_or(e);
        !e.is_empty() && digits(e)
    });
    digits(whole) && digits(fraction) && !(whole.is_empty() && fraction.is_empty()) && exponent_ok
}

/// Égalité telle que la voit l'interface : JavaScript confond `1` et `1.0`, et l'ordre des clés est libre.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b || a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, a)| b.get(k).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// Caractère de contrôle : npm `yaml` met tout le texte entre guillemets, et nous l'échappons.
pub(super) fn is_control(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0b'..='\x1f' | '\x7f'..='\u{9f}')
}

/// Début de ligne qui, en première colonne, bornerait le document ou en serait retiré.
pub(super) fn is_marker(text: &str) -> bool {
    text.starts_with("---") || text.starts_with("...") || text.starts_with(BOM)
}

/// Peut s'écrire sans guillemets et se relire comme le même texte, si l'on ignore les types.
pub(super) fn is_plain_text(text: &str, in_flow: bool) -> bool {
    let bytes = text.as_bytes();
    let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    let lone_dash =
        matches!(first, b'-' | b'?') && matches!(bytes.get(1), None | Some(b' ' | b'\t'));
    !b" \t,[]{}#&*!|>'\"%@`".contains(first)
        && !matches!(last, b' ' | b'\t' | b':')
        && !lone_dash
        && !bytes
            .windows(2)
            .any(|w| matches!(w, [b':', b' ' | b'\t'] | [b' ' | b'\t', b'#']))
        && !(in_flow && (*first == b':' || text.contains([',', '[', ']', '{', '}'])))
        && !text.contains(|c| c == '\n' || is_control(c))
}

pub(super) fn is_plain(text: &str, in_flow: bool) -> bool {
    is_plain_text(text, in_flow) && matches!(resolve(text), Plain::Text)
}

/// Un bloc `|` le rend fidèlement. Une dernière ligne faite de blancs, invisible, reste entre guillemets.
pub(super) fn fits_block(text: &str) -> bool {
    let last_line = text.rsplit('\n').next().unwrap_or_default();
    let is_visible = |s: &str| !s.trim_matches([' ', '\t', '\n']).is_empty();
    is_visible(text)
        && (last_line.is_empty() || is_visible(last_line))
        && !text.contains(is_control)
}

/// Entre guillemets, npm `yaml` donne une ligne du fichier à chaque ligne d'un texte de cette taille.
pub(super) fn is_spread(text: &str) -> bool {
    const MIN_JSON_LENGTH: usize = 40;
    text.contains('\n') && Value::from(text).to_string().encode_utf16().count() >= MIN_JSON_LENGTH
}

pub(super) fn single_quoted(text: &str) -> Option<String> {
    let simple = !text.contains(|c| c == '\n' || is_control(c));
    simple.then(|| format!("'{}'", text.replace('\'', "''")))
}

pub(super) fn double_quoted(text: &str) -> String {
    format!("\"{}\"", escaped(text))
}

/// Texte à placer entre guillemets doubles.
pub(super) fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\0' => out.push_str("\\0"),
            '\x07' => out.push_str("\\a"),
            '\x0b' => out.push_str("\\v"),
            '\x1b' => out.push_str("\\e"),
            c if is_control(c) => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// Guillemets choisis par Bruno : doubles, sauf si le texte n'en contient que de cette sorte.
pub(super) fn quoted(text: &str) -> String {
    let prefers_single = text.contains('"') && !text.contains('\'');
    prefers_single
        .then(|| single_quoted(text))
        .flatten()
        .unwrap_or_else(|| double_quoted(text))
}

/// Valeur simple sur une ligne, dans le style de Bruno. Les listes et objets n'arrivent jamais ici.
pub(super) fn inline(value: &Value, in_flow: bool) -> String {
    match value {
        Value::String(text) if is_plain(text, in_flow) => text.clone(),
        Value::String(text) => quoted(text),
        other => other.to_string(),
    }
}

/// Clé d'objet.
pub(super) fn key(text: &str, in_flow: bool) -> String {
    if is_plain(text, in_flow) && !is_marker(text) {
        text.to_owned()
    } else {
        quoted(text)
    }
}
