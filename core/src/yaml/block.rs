//! Textes sur plusieurs lignes : ne réécrit que les lignes touchées, et vérifie le résultat aussitôt.

use super::scalar;
use super::tree::{Kind, Tree};
use serde_json::Value;

/// Forme d'un bloc `|` ou `>`.
pub(super) struct Shape {
    pub eol: &'static str,
    pub indent: usize,
    pub folded: bool,
}

impl Shape {
    /// Lignes du bloc pour `new`, à partir des lignes actuelles `raw` qui valent `old`.
    /// `old` et `new` sont sans leur dernier saut de ligne ; `whole` est la valeur finale complète.
    pub fn rewrite(
        &self,
        header: &str,
        raw: &str,
        old: &str,
        new: &str,
        whole: &str,
        col: usize,
    ) -> Option<String> {
        let content = |line: &str| {
            let extra = line
                .bytes()
                .take(self.indent)
                .take_while(|b| *b == b' ')
                .count();
            Some(line[extra..].to_owned())
        };
        let write = |text: &str, _: &str, _: &str| self.lines(text);
        let candidates = [splice(raw, old, new, content, write), Some(self.lines(new))];
        candidates
            .into_iter()
            .flatten()
            .find(|lines| reads_as(&format!("{header}{}{lines}", self.eol), col, whole))
    }

    fn lines(&self, text: &str) -> String {
        let pad = " ".repeat(self.indent);
        if self.folded {
            padded(&fold(text, true), &pad, self.eol)
        } else {
            padded(text, &pad, self.eol)
        }
    }
}

/// Met `pad` devant chaque ligne non vide.
pub(super) fn padded(text: &str, pad: &str, eol: &str) -> String {
    let lines: Vec<_> = text
        .split('\n')
        .map(|l| {
            if l.is_empty() {
                String::new()
            } else {
                format!("{pad}{l}")
            }
        })
        .collect();
    lines.join(eol)
}

/// Même chose que [`Shape::rewrite`] pour un texte nu ou entre guillemets étalé sur plusieurs lignes.
/// `quote` est le guillemet, vide pour un texte nu.
pub(super) fn respread(
    raw: &str,
    quote: &str,
    old: &str,
    new: &str,
    eol: &str,
    col: usize,
) -> Option<String> {
    let inner = raw.strip_prefix(quote)?.strip_suffix(quote)?;
    // Retrait de la première ligne qui a du contenu, à défaut celui du guillemet fermant.
    let mut lines = inner.split('\n').skip(1);
    let last = inner.rsplit('\n').next().unwrap_or_default();
    let next = lines.find(|l| !is_blank(l)).unwrap_or(last);
    let pad = &next[..margin(next)];
    let write = |text: &str, first: &str, last: &str| {
        let joins_next = quote == "\"" && ends_with_escape(last);
        let text = match quote {
            "\"" => escape_lines(text, true, !joins_next),
            "'" => text.replace('\'', "''"),
            _ => text.to_owned(),
        };
        let lines = padded(&fold(&text, false), pad, eol);
        format!(
            "{}{}{}",
            &first[..margin(first)],
            lines.trim_start_matches([' ', '\t']),
            if joins_next { "\\" } else { "" }
        )
    };
    let spliced = splice(inner, old, new, |line| decoded(line, quote), write);
    let spliced = spliced.filter(|text| quote != "\"" || !has_misread_break(text));
    let candidates = [
        spliced.map(|text| format!("{quote}{text}{quote}")),
        (quote == "\"").then(|| spread(new, pad, eol)),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|text| reads_as(text, col, new))
}

/// Texte entre guillemets doubles, une ligne du fichier par ligne du texte, comme l'écrit npm `yaml`.
pub(super) fn spread(text: &str, pad: &str, eol: &str) -> String {
    let (body, last_break) = match text.strip_suffix('\n') {
        Some(body) => (body, "\\n"),
        None => (text, ""),
    };
    // Entre guillemets, le premier d'une suite de sauts de ligne ne compte pas.
    let lead = if body.starts_with('\n') { eol } else { "" };
    let lines = escape_lines(body, false, !last_break.is_empty()) + last_break;
    let lines = padded(&fold(&lines, false), pad, eol);
    format!("\"{lead}{}\"", lines.strip_prefix(pad).unwrap_or(&lines))
}

/// Échappe un texte pour des guillemets doubles, et les espaces qu'une fin de ligne ferait disparaître.
/// `after_break`, `before_break` : un saut de ligne précède le texte, le suit.
fn escape_lines(text: &str, after_break: bool, before_break: bool) -> String {
    let last = text.matches('\n').count();
    let escape = |(index, line): (usize, &str)| {
        let mut line = scalar::escaped(line);
        if line.ends_with(' ') && (before_break || index < last) {
            line.insert(line.len() - 1, '\\');
        }
        if line.starts_with(' ') && (after_break || index > 0) {
            line.insert(0, '\\');
        }
        line
    };
    let lines: Vec<_> = text.split('\n').enumerate().map(escape).collect();
    lines.join("\n")
}

/// Ligne vide pour YAML. Une espace insécable, elle, est un caractère comme un autre.
pub(super) fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

fn margin(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// Finit par une barre oblique inverse qui échappe ce qui la suit.
fn ends_with_escape(line: &str) -> bool {
    (line.len() - line.trim_end_matches('\\').len()) % 2 == 1
}

/// Saut de ligne échappé puis ligne vide : npm `yaml` y lit un espace, et la norme un saut de ligne.
fn has_misread_break(text: &str) -> bool {
    let next_lines = text.split('\n').skip(1);
    let mut pairs = text.split('\n').map(trim_eol).zip(next_lines);
    pairs.any(|(line, next)| ends_with_escape(line) && is_blank(next))
}

/// Ce que vaut une ligne d'un texte nu ou entre guillemets, sans les blancs qui l'entourent.
fn decoded(line: &str, quote: &str) -> Option<String> {
    let start = margin(line);
    let mut end = line.trim_end_matches([' ', '\t']).len().max(start);
    if quote == "\"" && ends_with_escape(&line[start..end]) {
        // Un blanc échappé compte ; un saut de ligne échappé ne vaut rien.
        end = if end < line.len() { end + 1 } else { end - 1 };
    }
    let useful = &line[start..end];
    let has_escape = match quote {
        "\"" => useful.contains('\\'),
        "'" => useful.contains('\''),
        _ => false,
    };
    if !has_escape {
        return Some(useful.to_owned());
    }
    match Tree::parse(&format!("{quote}{useful}{quote}"))
        .ok()?
        .to_value()
    {
        Value::String(text) => Some(text),
        _ => None,
    }
}

/// Remplace les lignes de `raw` qui portent la différence entre `old` et `new`.
///
/// `content` donne ce que vaut une ligne, qui doit figurer tel quel dans `old`. `None` si ce n'est pas le cas.
fn splice(
    raw: &str,
    old: &str,
    new: &str,
    content: impl Fn(&str) -> Option<String>,
    write: impl Fn(&str, &str, &str) -> String,
) -> Option<String> {
    let lines: Vec<&str> = raw.split_inclusive('\n').collect();
    let mut at = 0;
    let mut places = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let useful = content(trim_eol(line))?;
        if !useful.is_empty() {
            let start = at + old.get(at..)?.find(&useful)?;
            at = start + useful.len();
            places.push((index, start, at));
        }
    }
    let head: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let ends = old[head..].chars().rev().zip(new[head..].chars().rev());
    let tail: usize = ends
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let first = places.iter().rposition(|(_, start, _)| *start <= head)?;
    let last = places
        .iter()
        .position(|(_, _, end)| *end >= old.len() - tail)?;
    let (from, start, _) = places[first.min(last)];
    let (to, _, end) = places[first.max(last)];
    let middle = new.get(start..(new.len() + end).checked_sub(old.len())?)?;
    let eol = &lines[to][trim_eol(lines[to]).len()..];
    Some(format!(
        "{}{}{eol}{}",
        lines[..from].concat(),
        write(middle, lines[from], trim_eol(lines[to])),
        lines[to + 1..].concat()
    ))
}

pub(super) fn trim_eol(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// Double les sauts de ligne qu'un texte replié transformerait en espace.
/// `in_block` : dans un bloc `>`, les lignes commençant par un espace ne sont pas repliées.
fn fold(text: &str, in_block: bool) -> String {
    let keeps_breaks = |line: &str| in_block && line.starts_with([' ', '\t']);
    let mut out = String::new();
    let mut previous: Option<&str> = None;
    let mut blanks = 0;
    for line in text.split('\n') {
        if line.is_empty() {
            blanks += 1;
            continue;
        }
        let extra = previous.is_some_and(|p| !keeps_breaks(p) && !keeps_breaks(line));
        let breaks = blanks + usize::from(previous.is_some()) + usize::from(extra);
        out.push_str(&"\n".repeat(breaks));
        out.push_str(line);
        previous = Some(line);
        blanks = 0;
    }
    out + &"\n".repeat(blanks)
}

/// `written`, placé derrière une clé en colonne `col`, se lit-il comme `expected` ?
pub(super) fn reads_as(written: &str, col: usize, expected: &str) -> bool {
    let text = format!("{}k: {written}\n", " ".repeat(col));
    let Ok(tree) = Tree::parse(&text) else {
        return false;
    };
    let Some(Kind::Collection(root)) = tree.root.map(|r| r.kind) else {
        return false;
    };
    let value = Value::String(expected.to_owned());
    root.entries.len() == 1
        && root
            .entries
            .first()
            .is_some_and(|e| scalar::same(&e.node.to_value(), &value))
}
