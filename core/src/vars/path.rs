//! Chemins `objet.champ[0]['a.b']`, lus comme `get` de lodash, dont Bruno se sert. Restent
//! introuvables ici : `liste.length`, une lettre d'une lettre (`nom[0][0]`), une moitié de caractère, une lettre d'un
//! secret.

use serde_json::Value;
use std::borrow::Cow;

/// Clés d'un chemin, racine comprise ; une seule si `name` n'est pas un chemin, aucune pour `[.]`.
///
/// Points et crochets ne font que séparer : `a.[b]`, `[a].b` et `a[b]` valent `a.b`. Seuls des
/// guillemets ou un nombre à virgule entre crochets protègent un point.
pub(crate) fn keys(name: &str) -> Vec<Cow<'_, str>> {
    let closed = |(_, inside): (&str, &str)| inside.contains(']');
    if !name.contains('.') && !name.split_once('[').is_some_and(closed) {
        return vec![name.into()];
    }
    let mut keys = Vec::new();
    if name.starts_with('.') {
        keys.push("".into());
    }
    let mut rest = name;
    while !rest.is_empty() {
        let plain = rest.find(['.', '[', ']']).unwrap_or(rest.len());
        if plain > 0 {
            keys.push(rest[..plain].into());
            rest = &rest[plain..];
        } else if let Some((key, after)) = rest.strip_prefix('[').and_then(protected) {
            keys.push(key);
            rest = after;
        } else {
            // Clé vide : `a..b`, `a.`, `a[]`.
            let after = rest.strip_prefix('.').or_else(|| rest.strip_prefix("[]"));
            let ends =
                |after: &str| after.is_empty() || after.starts_with('.') || after.starts_with("[]");
            if after.is_some_and(ends) {
                keys.push("".into());
            }
            rest = &rest[1..];
        }
    }
    keys
}

/// Clé entre guillemets ou nombre, après `[`, et ce qui suit `]`. Ne lit pas au-delà de la clé, pour
/// qu'un nom de plusieurs Mio reste lu en une passe.
fn protected(inside: &str) -> Option<(Cow<'_, str>, &str)> {
    let Some(quote) = inside.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        let (number, after) =
            inside.split_at(inside.find(|c: char| !(c.is_ascii_digit() || "-.".contains(c)))?);
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let mut parts = number.strip_prefix('-').unwrap_or(number).splitn(2, '.');
        let after = after.strip_prefix(']').filter(|_| parts.all(digits))?;
        return Some((number.into(), after));
    };
    let mut key = String::new();
    let mut chars = inside[1..].chars();
    loop {
        match chars.next()? {
            '\\' => key.push(chars.next()?),
            c if c == quote => break,
            c => key.push(c),
        }
    }
    Some((key.into(), chars.as_str().strip_prefix(']')?))
}

/// Valeur au bout du chemin. Ajoute à `read` le texte parcouru.
pub(super) fn read(value: &Value, keys: &[Cow<'_, str>], read: &mut usize) -> Option<Value> {
    let mut value = value;
    for (at, key) in keys.iter().enumerate() {
        value = match value {
            Value::Array(items) => items.get(index(key)?)?,
            Value::String(text) => {
                // Comme en JavaScript, l'indice compte des unités UTF-16. Une moitié de caractère est
                // introuvable, là où Bruno envoie un texte abîmé.
                let index = index(key)?;
                *read += index.min(text.len());
                let unit = text.encode_utf16().nth(index)?;
                let letter = char::from_u32(unit.into())?;
                return (at + 1 == keys.len()).then(|| letter.to_string().into());
            }
            _ => value.get(key.as_ref())?,
        };
    }
    Some(value.clone())
}

/// `0` ou `12`, mais ni `00` ni `+0`.
fn index(key: &str) -> Option<usize> {
    let index: usize = key.parse().ok()?;
    (index.to_string() == key).then_some(index)
}
