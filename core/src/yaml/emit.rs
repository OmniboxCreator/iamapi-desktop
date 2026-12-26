//! Texte neuf : fichier entier, ou élément ajouté à un fichier existant dont il reprend les habitudes.

use super::BOM;
use super::block::{padded, spread};
use super::scalar;
use super::tree::{Chomp, Kind, Node, Tree, line_end};
use serde_json::{Map, Value};

/// Clés de premier niveau que Bruno fait précéder d'une ligne vide.
const BLOCK_KEYS: [&str; 12] = [
    "info",
    "http",
    "graphql",
    "grpc",
    "websocket",
    "routes",
    "runtime",
    "settings",
    "examples",
    "docs",
    "items",
    "request",
];

pub(super) fn is_block_key(key: &str) -> bool {
    BLOCK_KEYS.contains(&key)
}

/// Mise en page du fichier.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub eol: &'static str,
    /// Décalage d'un objet dans un objet.
    pub step: usize,
    /// Décalage d'une liste sous sa clé : souvent `step`, parfois 0.
    pub list_step: usize,
    /// `{ a: 1 }` plutôt que `{a: 1}`.
    pub padded: bool,
    /// Colonne minimale d'un bloc neuf, voir [`Layout::before`].
    pub min_indent: usize,
}

/// Bloc `|` ou `>` qui termine un texte.
#[derive(Clone, Copy)]
pub(super) struct OpenBlock {
    pub indent: usize,
    /// `|+` : une ligne vide placée ensuite entrerait dans sa valeur.
    pub keeps: bool,
}

impl Layout {
    /// Celle de Bruno.
    pub fn new(eol: &'static str) -> Self {
        Self {
            eol,
            step: 2,
            list_step: 2,
            padded: true,
            min_indent: 0,
        }
    }

    /// Fichier neuf.
    pub fn document(&self, value: &Value) -> String {
        let body = match value {
            Value::Object(map) if !map.is_empty() => self.entries(value, 0, true),
            Value::Array(items) if !items.is_empty() => self.entries(value, 0, false),
            // À la racine, `---` ou `%` en tête auraient un autre sens.
            Value::String(text) => scalar::double_quoted(text),
            other => self.flow(other),
        };
        body + self.eol
    }

    pub fn of(tree: &Tree) -> Self {
        let eol = match tree.text.find('\n') {
            Some(at) if tree.text[..at].ends_with('\r') => "\r\n",
            _ => "\n",
        };
        let mut found = Self {
            step: 0,
            list_step: usize::MAX,
            ..Self::new(eol)
        };
        if let Some(root) = &tree.root {
            found.observe(tree.text, root);
        }
        let step = if found.step == 0 { 2 } else { found.step };
        let list_step = if found.list_step == usize::MAX {
            step
        } else {
            found.list_step
        };
        Self {
            step,
            list_step,
            ..found
        }
    }

    /// Retient le premier décalage rencontré de chaque sorte.
    fn observe(&mut self, text: &str, node: &Node) {
        let Kind::Collection(collection) = &node.kind else {
            return;
        };
        if collection.flow {
            if collection.is_map && !collection.entries.is_empty() {
                self.padded = text[node.start..].starts_with("{ ");
            }
            return;
        }
        for entry in &collection.entries {
            if let (true, Kind::Collection(child)) = (
                collection.is_map && entry.node.is_block_collection(),
                &entry.node.kind,
            ) {
                let shift =
                    column(text, entry.node.start).saturating_sub(column(text, entry.start));
                if child.is_map && self.step == 0 {
                    self.step = shift.clamp(1, 9);
                } else if !child.is_map && self.list_step == usize::MAX {
                    self.list_step = shift;
                }
            }
            self.observe(text, &entry.node);
        }
    }

    /// Même mise en page pour une valeur suivie de `next` : ses blocs commencent plus à droite que les
    /// commentaires, qui sinon y entreraient.
    pub fn before(self, next: &str) -> Self {
        let comment = |line: &str| {
            let content = line.trim_start_matches([' ', '\t']);
            content
                .starts_with('#')
                .then(|| line.len() - content.len() + 1)
        };
        let min_indent = next.lines().filter_map(comment).max().unwrap_or(0);
        Self { min_indent, ..self }
    }

    /// Colonne d'un bloc neuf sous une clé en colonne `col`.
    pub fn block_indent(&self, col: usize) -> usize {
        let steps = self.min_indent.saturating_sub(col).div_ceil(self.step);
        col + self.step * steps.max(1)
    }

    /// Colonne d'une collection neuve, voir [`Layout::after`].
    fn child(&self, value: &Value, col: usize, dash: Option<usize>) -> usize {
        match (dash, value) {
            (Some(width), _) => col + width,
            (None, Value::Array(_)) => col + self.list_step,
            _ => col + self.step,
        }
    }

    /// Un chiffre d'en-tête ne peut annoncer que neuf colonnes.
    fn is_block(&self, text: &str, col: usize) -> bool {
        text.contains('\n')
            && scalar::fits_block(text)
            && (!needs_digit(text) || self.block_indent(col) - col < 10)
    }

    /// Bloc qui termine le texte rendu par [`Layout::after`].
    pub fn last_block(&self, value: &Value, col: usize, dash: Option<usize>) -> Option<OpenBlock> {
        match value {
            Value::String(text) => self.is_block(text, col).then(|| OpenBlock {
                indent: self.block_indent(col),
                keeps: Chomp::Strip.fitting(text) == Chomp::Keep,
            }),
            _ => self.last_block_of_entries(value, self.child(value, col, dash)),
        }
    }

    /// Même chose pour une collection dont les éléments sont en colonne `col`.
    pub fn last_block_of_entries(&self, value: &Value, col: usize) -> Option<OpenBlock> {
        match value {
            Value::Object(map) => self.last_block(map.values().next_back()?, col, None),
            Value::Array(items) => self.last_block(items.last()?, col, Some(2)),
            _ => None,
        }
    }

    /// Ce qui suit le `:` d'une clé ou le `-` d'un élément placés en colonne `col`.
    /// `dash` : distance du tiret à son contenu. `note` : commentaire à garder sur la première ligne.
    pub fn after(&self, value: &Value, col: usize, dash: Option<usize>, note: &str) -> String {
        match value {
            Value::Object(map) if !map.is_empty() => {}
            Value::Array(items) if !items.is_empty() => {}
            Value::String(text) if self.is_block(text, col) => {
                return format!(" {}", self.block(text, col, note));
            }
            Value::String(text) if scalar::is_spread(text) => {
                return format!(" {}{note}", self.quoted(text, col));
            }
            Value::Object(_) | Value::Array(_) => return format!(" {}{note}", self.flow(value)),
            _ => return format!(" {}{note}", scalar::inline(value, false)),
        }
        let child = self.child(value, col, dash);
        let entries = self.entries(value, child, false);
        match dash {
            Some(width) if note.is_empty() => format!("{}{entries}", " ".repeat(width - 1)),
            _ => format!("{note}{}{}{entries}", self.eol, " ".repeat(child)),
        }
    }

    /// Texte entre guillemets, sur plusieurs lignes s'il est long.
    pub fn quoted(&self, text: &str, col: usize) -> String {
        if scalar::is_spread(text) {
            spread(text, &" ".repeat(col + self.step), self.eol)
        } else {
            scalar::quoted(text)
        }
    }

    /// Éléments d'une collection non vide, sans retrait avant le premier ni saut de ligne final.
    fn entries(&self, value: &Value, col: usize, is_root: bool) -> String {
        let separator = format!("{}{}", self.eol, " ".repeat(col));
        match value {
            Value::Array(items) => {
                let lines: Vec<_> = items
                    .iter()
                    .map(|v| format!("-{}", self.after(v, col, Some(2), "")))
                    .collect();
                lines.join(&separator)
            }
            Value::Object(map) => self.keys(map, col, is_root, &separator),
            _ => String::new(),
        }
    }

    fn keys(&self, map: &Map<String, Value>, col: usize, is_root: bool, separator: &str) -> String {
        let mut out = String::new();
        let mut previous: Option<&Value> = None;
        for (key, value) in map {
            if let Some(previous) = previous {
                let block = self.last_block(previous, col, None);
                if is_root && is_block_key(key) && !block.is_some_and(|b| b.keeps) {
                    out.push_str(self.eol);
                }
                out.push_str(separator);
            }
            out.push_str(&format!(
                "{}:{}",
                scalar::key(key, false),
                self.after(value, col, None, "")
            ));
            previous = Some(value);
        }
        out
    }

    /// Bloc `|` : en-tête, commentaire, puis lignes du texte. Sans saut de ligne final.
    fn block(&self, text: &str, col: usize, note: &str) -> String {
        let indent = self.block_indent(col);
        let digit = if needs_digit(text) {
            (indent - col).to_string()
        } else {
            String::new()
        };
        let chomp = Chomp::Strip.fitting(text);
        let pad = " ".repeat(indent);
        let lines = padded(chomp.core(text), &pad, self.eol);
        // npm `yaml` met la première ligne en retrait même si elle est vide.
        let first = if text.starts_with('\n') { &pad } else { "" };
        format!("|{digit}{}{note}{}{first}{lines}", chomp.sign(), self.eol)
    }

    pub fn flow(&self, value: &Value) -> String {
        match value {
            Value::Object(map) if !map.is_empty() => {
                let pad = if self.padded { " " } else { "" };
                let pairs: Vec<_> = map.iter().map(|(k, v)| self.flow_pair(k, v)).collect();
                format!("{{{pad}{}{pad}}}", pairs.join(", "))
            }
            Value::Object(_) => "{}".into(),
            Value::Array(items) => format!(
                "[{}]",
                items
                    .iter()
                    .map(|v| self.flow(v))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            other => scalar::inline(other, true),
        }
    }

    pub fn flow_pair(&self, key: &str, value: &Value) -> String {
        format!("{}: {}", scalar::key(key, true), self.flow(value))
    }
}

/// La première ligne non vide commence par un espace : son retrait doit être annoncé par un chiffre.
pub(super) fn needs_digit(text: &str) -> bool {
    text.trim_start_matches('\n').starts_with(' ')
}

impl Chomp {
    /// Garde le réglage actuel s'il convient à la fin de `text`, sinon prend celui de Bruno, qui écrit
    /// aussi `|+` quand la dernière ligne est faite de blancs : il ignorerait celle d'un `|2`.
    pub fn fitting(self, text: &str) -> Self {
        let body = text.trim_end_matches('\n');
        let last_line = body.rsplit('\n').next().unwrap_or_default();
        let ends_blank = last_line.trim_matches([' ', '\t']).is_empty();
        match (self, text.len() - body.len()) {
            (_, 0) => Self::Strip,
            (Self::Keep, 1) => Self::Keep,
            (_, 1) if ends_blank && (self == Self::Strip || needs_digit(text)) => Self::Keep,
            (_, 1) => Self::Clip,
            _ => Self::Keep,
        }
    }

    /// Partie de `text` portée par les lignes du bloc, dernier saut de ligne exclu.
    pub fn core(self, text: &str) -> &str {
        if self == Self::Strip {
            text
        } else {
            text.strip_suffix('\n').unwrap_or(text)
        }
    }

    pub fn sign(self) -> &'static str {
        match self {
            Self::Strip => "-",
            Self::Clip => "",
            Self::Keep => "+",
        }
    }
}

/// Colonne de `at`, en caractères, sans compter la marque d'ordre des octets du fichier.
pub(super) fn column(text: &str, at: usize) -> usize {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let mark = usize::from(line == 0 && text.starts_with(BOM));
    text[line..at].chars().count().saturating_sub(mark)
}

/// Commentaire qui termine la ligne de `at`, espaces compris. Vide s'il n'y en a pas.
pub(super) fn note_after(text: &str, at: usize) -> &str {
    let rest = &text[at..line_end(text, at)];
    if rest.trim_start().starts_with('#') {
        rest
    } else {
        ""
    }
}
