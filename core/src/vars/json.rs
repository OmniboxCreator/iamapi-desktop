//! Valeur écrite dans un fichier : un texte, ou du JSON dont les nombres gardent leur écriture.

use super::path;
use serde::de::IgnoredAny;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::Arc;

/// `Value` récrirait les nombres : `1.10` en `1.1`, `1e3` en `1000.0`, les derniers chiffres d'un
/// entier de plus de 64 bits en zéros. L'arbre ne porte donc que leur rang dans `numbers`.
///
/// `arbitrary_precision` de `serde_json` ne suffirait pas : elle récrit `1e3` en `1e+3`, et elle
/// changerait tous les modules.
#[derive(Clone)]
pub struct Json {
    tree: Value,
    numbers: Arc<[String]>,
}

impl From<&str> for Json {
    /// Simple texte, jamais lu comme du JSON.
    fn from(text: &str) -> Self {
        Self {
            tree: text.into(),
            numbers: Arc::new([]),
        }
    }
}

impl Json {
    /// Nombre, booléen ou `null` : son écriture, sans partie à lire.
    pub(super) fn scalar(text: &str) -> Self {
        Self {
            tree: 0.into(),
            numbers: Arc::new([text.to_owned()]),
        }
    }

    /// Objet ou liste ; `None` pour tout autre texte.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        // Avant de remplacer les nombres : `02` deviendrait valide.
        serde_json::from_str::<IgnoredAny>(text).ok()?;
        let mut ranked = String::new();
        let mut numbers = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find(|c: char| c == '"' || c == '-' || c.is_ascii_digit()) {
            let (before, token) = rest.split_at(start);
            let (token, after) = token.split_at(token_len(token));
            ranked.push_str(before);
            if token.starts_with('"') {
                ranked.push_str(token);
            } else {
                ranked.push_str(&numbers.len().to_string());
                numbers.push(token.to_owned());
            }
            rest = after;
        }
        ranked.push_str(rest);
        let tree: Value = serde_json::from_str(&ranked).ok()?;
        let numbers = numbers.into();
        (tree.is_object() || tree.is_array()).then_some(Self { tree, numbers })
    }

    pub(crate) fn at(&self, keys: &[Cow<'_, str>], read: &mut usize) -> Option<Self> {
        let tree = path::read(&self.tree, keys, read)?;
        let numbers = Arc::clone(&self.numbers);
        Some(Self { tree, numbers })
    }

    /// Texte tel quel, objet en JSON compact.
    pub(crate) fn text(&self) -> String {
        if let Value::String(text) = &self.tree {
            return text.clone();
        }
        let mut out = String::new();
        self.write(&self.tree, &mut out);
        out
    }

    fn write(&self, value: &Value, out: &mut String) {
        match value {
            Value::Number(rank) => out.push_str(self.number(rank)),
            Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    out.push_str(if index == 0 { "" } else { "," });
                    self.write(item, out);
                }
                out.push(']');
            }
            Value::Object(fields) => {
                out.push('{');
                for (index, (name, field)) in fields.iter().enumerate() {
                    out.push_str(if index == 0 { "" } else { "," });
                    out.push_str(&quoted(name));
                    out.push(':');
                    self.write(field, out);
                }
                out.push('}');
            }
            other => out.push_str(&other.to_string()),
        }
    }

    fn number(&self, rank: &serde_json::Number) -> &str {
        rank.as_u64()
            .and_then(|rank| self.numbers.get(usize::try_from(rank).ok()?))
            .map_or("", String::as_str)
    }

    pub(crate) fn is_text(&self) -> bool {
        self.tree.is_string()
    }

    pub(crate) fn is_object(&self) -> bool {
        self.tree.is_object()
    }

    pub(crate) fn is_list(&self) -> bool {
        self.tree.is_array()
    }

    pub(super) fn boolean_or_null(&self) -> Option<Value> {
        matches!(self.tree, Value::Bool(_) | Value::Null).then(|| self.tree.clone())
    }

    /// Textes et nombres contenus.
    pub(crate) fn leaves(&self) -> Vec<String> {
        let mut leaves = Vec::new();
        let mut pending = vec![&self.tree];
        while let Some(value) = pending.pop() {
            match value {
                Value::Array(items) => pending.extend(items),
                Value::Object(fields) => pending.extend(fields.values()),
                Value::Number(rank) => leaves.push(self.number(rank).to_owned()),
                Value::String(text) => leaves.push(text.clone()),
                Value::Bool(_) | Value::Null => {}
            }
        }
        leaves
    }
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

/// Texte tel qu'il s'écrit entre les guillemets d'un JSON.
pub(super) fn escaped(text: &str) -> String {
    let quoted = quoted(text);
    quoted[1..quoted.len() - 1].to_owned()
}

/// Longueur de la chaîne ou du nombre qui ouvre `json`, déjà reconnu valide.
fn token_len(json: &str) -> usize {
    let Some(inside) = json.strip_prefix('"') else {
        let in_number = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
        return json.find(|c| !in_number(c)).unwrap_or(json.len());
    };
    let mut escaped = false;
    let close = inside.find(|c| {
        let closes = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        closes
    });
    close.map_or(json.len(), |close| close + 2)
}
