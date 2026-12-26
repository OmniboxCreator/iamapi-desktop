//! Écrit une valeur dans un style tiré au sort : guillemets, blocs, retraits, commentaires, flux.
//! Volontairement indépendant du module testé, pour ne pas partager ses erreurs.

use serde_json::Value;

struct Writer<'c> {
    choices: std::iter::Cycle<std::slice::Iter<'c, u8>>,
    out: String,
    comments: usize,
    /// Retrait du bloc qui vient d'être écrit, et s'il garde les lignes vides.
    block: Option<(usize, bool)>,
}

/// `choices` ne doit pas être vide.
pub(super) fn write(value: &Value, choices: &[u8]) -> String {
    let mut writer = Writer {
        choices: choices.iter().cycle(),
        out: String::new(),
        comments: 0,
        block: None,
    };
    if writer.pick(4) == 0 {
        writer.comment_line(0);
        writer.out.push('\n');
    }
    writer.entries(value, 0);
    let mut text = writer.out;
    let (is_crlf, has_bom, is_open, is_mixed) = {
        let mut c = choices.iter().rev().cycle();
        let mut one_in = |n: u8| c.next().is_some_and(|b| b % n == 0);
        (one_in(4), one_in(5), one_in(5), one_in(5))
    };
    if is_open && !text.ends_with("\n\n") {
        text.pop();
    }
    if is_crlf {
        text = text.replace('\n', "\r\n");
    } else if is_mixed {
        let eol = |choice: &u8| {
            if choice.is_multiple_of(2) {
                "\n"
            } else {
                "\r\n"
            }
        };
        let lines = text.split_inclusive('\n').zip(choices.iter().cycle());
        text = lines.map(|(l, c)| l.replace('\n', eol(c))).collect();
    }
    if has_bom {
        format!("\u{feff}{text}")
    } else {
        text
    }
}

fn is_word(text: &str) -> bool {
    let safe = |c: char| c.is_ascii_lowercase() || "é/._\u{feff}".contains(c);
    !matches!(text, "" | "true" | "false" | "null")
        && text.starts_with(|c: char| c.is_ascii_lowercase() || c == '\u{feff}')
        && text.chars().all(safe)
}

fn is_sentence(text: &str) -> bool {
    text.split(' ').all(is_word)
}

fn is_printable(text: &str) -> bool {
    text.chars().all(
        |c| matches!(c, '\n' | ' '..='~' | '\u{a0}'..='\u{ff}' | '一'..='龥' | '🦀' | '\u{feff}'),
    )
}

impl Writer<'_> {
    fn pick(&mut self, n: u8) -> u8 {
        self.choices.next().map_or(0, |c| c % n)
    }

    fn pad(&mut self, col: usize) {
        self.out.push_str(&" ".repeat(col));
    }

    fn comment(&mut self) {
        self.comments += 1;
        // Un caractère de contrôle ne se lit pas comme les autres, même ici.
        let control = if self.comments.is_multiple_of(5) {
            "\u{80}"
        } else {
            ""
        };
        self.out
            .push_str(&format!("# c{}é{control} 'x\" : -", self.comments));
    }

    fn comment_line(&mut self, col: usize) {
        self.pad(col);
        self.comment();
        self.out.push('\n');
    }

    /// Fin de ligne, parfois précédée d'un commentaire.
    fn end_line(&mut self) {
        match self.pick(6) {
            0 => {
                self.out.push(' ');
                self.comment();
            }
            1 => self.out.push_str("  "),
            _ => {}
        }
        self.out.push('\n');
    }

    /// Lignes vides et commentaires entre deux éléments.
    fn between(&mut self, col: usize) {
        let block = self.block.take();
        let choice = self.pick(10);
        let shift = usize::from(self.pick(8)) + 1;
        if let Some((indent, true)) = block {
            // Un commentaire moins en retrait ferme le bloc `|+`.
            if choice == 4 && col + shift < indent {
                self.comment_line(col + shift);
                self.out.push('\n');
            }
            return;
        }
        let limit = block.map_or(usize::MAX, |(indent, _)| indent);
        match choice {
            0 => self.out.push('\n'),
            1 => self.comment_line(col),
            2 => {
                self.out.push('\n');
                self.comment_line(col);
                self.out.push('\n');
            }
            3 => {
                self.pad((2 * shift).min(limit));
                self.out.push('\n');
            }
            4 if col + shift < limit => self.comment_line(col + shift),
            // Derrière un bloc, npm `yaml` refuse une tabulation en retrait.
            5 if block.is_none() => self.out.push_str([" \t\n", "\t\n"][shift % 2]),
            6 if block.is_none() => {
                self.out.push('\t');
                self.comment_line(shift);
            }
            _ => {}
        }
    }

    fn entries(&mut self, value: &Value, col: usize) {
        match value {
            Value::Object(map) => {
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        self.between(col);
                        self.pad(col);
                    }
                    let key = self.inline_text(key, true);
                    self.out.push_str(&key);
                    self.out.push(':');
                    self.after(value, col, false);
                }
            }
            Value::Array(items) => {
                for (i, value) in items.iter().enumerate() {
                    if i > 0 {
                        self.between(col);
                        self.pad(col);
                    }
                    self.out.push('-');
                    self.after(value, col, true);
                }
            }
            _ => {}
        }
    }

    fn after(&mut self, value: &Value, col: usize, is_item: bool) {
        let is_empty = matches!(value, Value::Object(m) if m.is_empty())
            || matches!(value, Value::Array(a) if a.is_empty());
        let is_nested = !is_empty && (value.is_object() || value.is_array());
        if is_nested && self.pick(5) > 0 {
            return self.nested(value, col, is_item);
        }
        if value.is_null() && self.pick(2) == 0 {
            return self.end_line();
        }
        self.out.push(' ');
        if let Value::String(text) = value
            && self.block(text, col)
        {
            return;
        }
        if is_nested && self.pick(2) == 0 {
            return self.flow_lines(value, col);
        }
        let inline = match value {
            Value::String(text) if text.contains('\n') && self.pick(2) == 0 => {
                self.spread(text, col + 1)
            }
            _ => self.flow(value),
        };
        self.out.push_str(&inline);
        self.end_line();
    }

    /// Collection en ligne étalée, fermée à la colonne de sa clé ou un peu plus loin.
    fn flow_lines(&mut self, value: &Value, col: usize) {
        self.out.push(if value.is_object() { '{' } else { '[' });
        self.end_line();
        let items: Vec<String> = match value {
            Value::Object(map) => map
                .iter()
                .map(|(k, v)| format!("{}: {}", self.inline_text(k, true), self.flow(v)))
                .collect(),
            Value::Array(items) => items.iter().map(|v| self.flow(v)).collect(),
            _ => Vec::new(),
        };
        let has_last_comma = self.pick(4) == 0;
        for (i, item) in items.iter().enumerate() {
            match self.pick(10) {
                0 | 1 => self.comment_line(col + 2),
                2 => self.comment_line(0),
                3 => self.comment_line(col + 4),
                4 => {
                    self.out.push('\n');
                    self.comment_line(col + 2);
                    self.out.push('\n');
                }
                _ => {}
            }
            self.pad(col + 2);
            self.out.push_str(item);
            if i + 1 < items.len() || has_last_comma {
                self.out.push(',');
            }
            self.end_line();
        }
        let shift = usize::from(self.pick(3));
        self.pad(col + shift);
        self.out.push(if value.is_object() { '}' } else { ']' });
        self.end_line();
    }

    /// Texte entre guillemets doubles, une ligne du fichier par ligne du texte.
    fn spread(&mut self, text: &str, pad: usize) -> String {
        let pad = " ".repeat(pad);
        let mut out = String::new();
        let mut previous = '"';
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let is_edge = previous == '\n' || chars.peek() == Some(&'\n');
            if c != '\n' && previous == '\n' {
                out.push_str(&pad);
            }
            out.push_str(&match c {
                '\n' if previous == '\n' => "\n".to_owned(),
                '\n' => "\n\n".to_owned(),
                // Saut de ligne échappé : il ne vaut rien, mais les espaces qui le suivent non plus.
                ' ' if !is_edge
                    && chars.peek().is_some_and(|c| !" \t".contains(*c))
                    && self.pick(6) == 1 =>
                {
                    format!(" \\\n{pad}")
                }
                // Il disparaîtrait au bord d'une ligne.
                ' ' if is_edge => "\\x20".to_owned(),
                '"' => "\\\"".to_owned(),
                '\\' => "\\\\".to_owned(),
                c if is_printable(c.encode_utf8(&mut [0; 4])) => c.to_string(),
                c => format!("\\U{:08X}", u32::from(c)),
            });
            previous = c;
        }
        if previous == '\n' {
            out.push_str(&pad);
        }
        format!("\"{out}\"")
    }

    fn nested(&mut self, value: &Value, col: usize, is_item: bool) {
        let shift = usize::from(self.pick(4)) + 1;
        if is_item && self.pick(3) > 0 {
            self.pad(shift);
            return self.entries(value, col + 1 + shift);
        }
        let child = if value.is_array() && !is_item && self.pick(3) == 0 {
            col
        } else {
            col + shift
        };
        self.end_line();
        if self.pick(6) == 0 {
            self.comment_line(child);
        }
        self.pad(child);
        self.entries(value, child);
    }

    /// Bloc `|` ou `>`. `false` si le texte ne s'y prête pas.
    fn block(&mut self, text: &str, col: usize) -> bool {
        let core = text.trim_end_matches('\n');
        let trailing = text.len() - core.len();
        let first = core.trim_start_matches('\n');
        let is_blank = |line: Option<&str>| line.is_none_or(|l| l.trim().is_empty());
        let ends_blank = is_blank(core.rsplit('\n').next());
        let is_fit = is_printable(text)
            && !is_blank(first.split('\n').next())
            && (trailing > 0 || !ends_blank);
        if !is_fit || self.pick(3) == 0 {
            return false;
        }
        let indent = usize::from(self.pick(4)) + 1;
        let can_fold = trailing < 2 && is_sentence(core);
        let folds = can_fold && self.pick(2) == 0;
        self.out.push(if folds { '>' } else { '|' });
        if first.starts_with(' ') || self.pick(5) == 0 {
            self.out.push_str(&indent.to_string());
        }
        // npm lit mal un `|2` ainsi terminé, voir `keeps_a_last_blank_line_readable_by_npm`.
        let can_clip = self.pick(4) > 0 && !(first.starts_with(' ') && ends_blank);
        self.out.push_str(match trailing {
            0 => "-",
            1 if can_clip => "",
            _ => "+",
        });
        let keeps = self.out.ends_with('+');
        self.block = Some((col + indent, keeps));
        self.end_line();
        let lines: Vec<&str> = if folds {
            core.split(' ').collect()
        } else {
            core.split('\n').collect()
        };
        for line in lines {
            if !line.is_empty() {
                self.pad(col + indent);
            }
            self.out.push_str(line);
            self.out.push('\n');
        }
        for _ in 1..trailing {
            self.out.push('\n');
        }
        if !keeps && self.pick(5) == 0 {
            self.out.push('\n');
        }
        true
    }

    fn flow(&mut self, value: &Value) -> String {
        let pad = if self.pick(2) == 0 { " " } else { "" };
        match value {
            Value::Object(map) => {
                let pairs: Vec<_> = map
                    .iter()
                    .map(|(k, v)| format!("{}: {}", self.inline_text(k, true), self.flow(v)))
                    .collect();
                format!("{{{pad}{}{pad}}}", pairs.join(", "))
            }
            Value::Array(items) => {
                let items: Vec<_> = items.iter().map(|v| self.flow(v)).collect();
                format!(
                    "[{pad}{}{pad}]",
                    items.join(if pad.is_empty() { "," } else { " , " })
                )
            }
            Value::String(text) => self.inline_text(text, false),
            other => other.to_string(),
        }
    }

    fn inline_text(&mut self, text: &str, is_key: bool) -> String {
        let choice = self.pick(3);
        // En tête du fichier, cette marque ne ferait pas partie de la clé.
        if choice == 0 && is_sentence(text) && !(is_key && text.starts_with('\u{feff}')) {
            return text.to_owned();
        }
        if choice == 1 && is_printable(text) && !text.contains('\n') {
            return format!("'{}'", text.replace('\'', "''"));
        }
        let escapes_all = !is_key && self.pick(4) == 0;
        let escape = |c: char| match c {
            '"' => "\\\"".into(),
            '\\' => "\\\\".into(),
            '\n' => "\\n".into(),
            // Ces caractères sont écrits tels quels par npm `yaml`.
            '\x7f'..='\u{9f}' | '\u{fffe}' if !escapes_all => c.to_string(),
            c if escapes_all || !is_printable(c.encode_utf8(&mut [0; 4])) => {
                format!("\\U{:08X}", u32::from(c))
            }
            c => c.to_string(),
        };
        format!("\"{}\"", text.chars().map(escape).collect::<String>())
    }
}
