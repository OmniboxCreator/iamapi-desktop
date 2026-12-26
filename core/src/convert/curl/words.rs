//! Mots d'une commande copiée, comme son terminal les aurait lus. Rien n'est remplacé, rien n'est exécuté.
//!
//! Trois écritures, reconnues à leurs signes et valables pour tout le texte :
//! - **POSIX** : bash, zsh, « Copier en tant que cURL (bash) » ;
//! - **cmd** : `^` à la fin des lignes ou devant les guillemets, « Copier en tant que cURL (cmd) » ;
//! - **PowerShell** : `` ` `` à la fin des lignes, ou `curl.exe` et soit des guillemets simples, soit des `` `" ``, soit `$env:`.
//!
//! Écart voulu avec `cmd.exe` : les navigateurs doublent chaque `\` de ce qu'ils copient. Windows ne les réunit que devant un
//! guillemet, et `curl.exe` enverrait `\\n` pour `\n`. Ici, c'est la requête du navigateur qui est reprise.

use std::iter::Peekable;
use std::vec::IntoIter;

/// Une commande, et ce que le terminal y aurait remplacé : `$HOME`, `$(…)`.
#[derive(Default)]
pub(super) struct Command {
    pub words: Vec<String>,
    pub replaced: Vec<String>,
}

pub(super) struct Line {
    /// Mots qui suivent `curl`.
    pub command: Command,
    /// Le texte contient autre chose.
    pub has_rest: bool,
    /// Des octets n'étaient pas de l'UTF-8.
    pub is_lossy: bool,
}

/// Première commande curl du texte.
pub(super) fn read(text: &str) -> Option<Line> {
    // Collé d'une page ou d'un éditeur.
    let text = text.trim_start_matches(['\u{feff}', '\u{200b}']);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut splitter = Splitter {
        chars: text.chars().collect::<Vec<_>>().into_iter().peekable(),
        commands: vec![Command::default()],
        word: None,
        is_lossy: false,
        high: None,
    };
    match dialect(&text) {
        Dialect::Posix => splitter.posix(),
        Dialect::PowerShell => splitter.powershell(),
        Dialect::Cmd { is_copied } => splitter.cmd(&text, is_copied),
    }
    splitter.end_command();
    let mut commands = splitter.commands;
    commands.retain(|command| !command.words.is_empty());
    let count = commands.len();
    let mut found = commands.into_iter().filter_map(|mut command| {
        let at = command.words.iter().position(|word| is_curl(word))?;
        command.words.drain(..=at);
        Some(command)
    });
    Some(Line {
        command: found.next()?,
        has_rest: count > 1,
        is_lossy: splitter.is_lossy,
    })
}

fn is_curl(word: &str) -> bool {
    let word = word.to_lowercase();
    let name = word.rsplit(['/', '\\']).next().unwrap_or_default();
    // Sans guillemets, bash retire les `\` de `C:\Windows\System32\curl.exe`.
    name == "curl" || name == "curl.exe" || name.starts_with("c:") && name.ends_with("curl.exe")
}

#[derive(Clone, Copy)]
enum Dialect {
    Posix,
    /// `is_copied` : par un navigateur, qui écrit `^"`.
    Cmd {
        is_copied: bool,
    },
    PowerShell,
}

fn dialect(text: &str) -> Dialect {
    let ends_with = |mark: char| {
        let mut lines = text.lines();
        lines.any(|line| line.trim_end().ends_with(mark))
    };
    let first = text.split_whitespace().find(|word| is_curl(word));
    let is_exe = first.is_some_and(|word| word.to_lowercase().ends_with(".exe"));
    // Un guillemet qui ferme est suivi d'un blanc : avant lui, un accent grave est du texte, celui de SQL ou de Markdown.
    let is_escaping = |(at, mark): (usize, &str)| {
        let next = text[at + mark.len()..].chars().next();
        next.is_some_and(|c| !c.is_whitespace())
    };
    let has_escapes = text.match_indices("`\"").any(is_escaping);
    let lower = text.to_lowercase();
    let has_environment = lower.contains("$env:") || lower.contains("${env:");
    let is_copied = text.contains("^\"");
    if is_copied || ends_with('^') {
        Dialect::Cmd { is_copied }
    } else if ends_with('`') || is_exe && (text.contains(" '") || has_escapes || has_environment) {
        Dialect::PowerShell
    } else if is_exe {
        Dialect::Cmd { is_copied }
    } else {
        Dialect::Posix
    }
}

struct Splitter {
    chars: Peekable<IntoIter<char>>,
    commands: Vec<Command>,
    /// Mot en cours. En octets : `$'\xc3\xa9'` en écrit un à un. Vide, il existe quand même : `''`.
    word: Option<Vec<u8>>,
    is_lossy: bool,
    /// Première moitié d'un caractère hors du premier plan : les navigateurs écrivent `\ud83d\ude00`.
    high: Option<u32>,
}

/// L'espace insécable d'une page copiée en est une.
fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}')
}

impl Splitter {
    fn push(&mut self, c: char) {
        self.lose_half();
        let word = self.word.get_or_insert_default();
        word.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }

    /// Une moitié sans l'autre n'est pas un caractère.
    fn lose_half(&mut self) {
        if self.high.take().is_some() {
            self.is_lossy = true;
            self.push(char::REPLACEMENT_CHARACTER);
        }
    }

    fn end_word(&mut self) {
        self.lose_half();
        let Some(word) = self.word.take() else {
            return;
        };
        let word = String::from_utf8(word).unwrap_or_else(|error| {
            self.is_lossy = true;
            String::from_utf8_lossy(error.as_bytes()).into_owned()
        });
        if let Some(command) = self.commands.last_mut() {
            command.words.push(word);
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.commands.push(Command::default());
    }

    /// Fin de ligne sans marque de suite. Une option au début de la suivante montre que la marque s'est perdue en route.
    fn end_line(&mut self) {
        self.end_word();
        while self.chars.next_if(|c| is_blank(*c) || *c == '\n').is_some() {}
        if self.chars.peek() != Some(&'-') {
            self.end_command();
        }
    }

    /// Après une marque de suite. Un terminal montre `>` devant chaque ligne qu'il attend.
    fn continue_line(&mut self) {
        while self.chars.next_if(|c| is_blank(*c)).is_some() {
            self.end_word();
        }
        if self.chars.next_if_eq(&'>').is_some() {
            self.end_word();
        }
    }

    fn replaced(&mut self, name: &str) {
        if let Some(command) = self.commands.last_mut() {
            command.replaced.push(name.to_owned());
        }
    }

    fn skip_line(&mut self) {
        while self.chars.next_if(|c| *c != '\n').is_some() {}
    }

    /// `>`, `|`, `;`, `&` : ce qui suit n'est plus la commande.
    fn operator(&mut self, c: char) {
        // `2>/dev/null` : le chiffre va avec le signe.
        let is_number = |word: &Vec<u8>| word.iter().all(u8::is_ascii_digit);
        if c == '>' && self.word.as_ref().is_some_and(is_number) {
            self.word = None;
        }
        self.end_command();
    }

    // ---- POSIX

    fn posix(&mut self) {
        while let Some(c) = self.chars.next() {
            match c {
                '\n' => self.end_line(),
                _ if is_blank(c) => self.end_word(),
                '\\' => match self.chars.next() {
                    Some('\n') => self.continue_line(),
                    Some(c) => self.push(c),
                    None => self.push('\\'),
                },
                '\'' => {
                    self.word.get_or_insert_default();
                    self.until('\'');
                }
                '"' => self.double_quoted(),
                '$' => self.dollar(),
                '`' => self.substitution('`', "`…`"),
                '#' if self.word.is_none() => self.skip_line(),
                ';' | '|' | '&' | '<' | '>' => self.operator(c),
                _ => self.push(c),
            }
        }
    }

    /// Recopie le texte jusqu'à `end`, qu'il retire.
    fn until(&mut self, end: char) {
        while let Some(c) = self.chars.next().filter(|c| *c != end) {
            self.push(c);
        }
    }

    fn double_quoted(&mut self) {
        self.word.get_or_insert_default();
        while let Some(c) = self.chars.next() {
            match c {
                '"' => return,
                '\\' => match self.chars.next() {
                    Some('\n') => {}
                    Some(c @ ('$' | '`' | '"' | '\\')) => self.push(c),
                    next => {
                        self.push('\\');
                        next.into_iter().for_each(|c| self.push(c));
                    }
                },
                '$' => self.expansion(),
                '`' => self.substitution('`', "`…`"),
                _ => self.push(c),
            }
        }
    }

    /// `$` hors des guillemets : `$'…'`, `$"…"`, ou une valeur à remplacer.
    fn dollar(&mut self) {
        match self.chars.peek() {
            Some('\'') => {
                self.chars.next();
                self.ansi_quoted();
            }
            Some('"') => {
                self.chars.next();
                self.double_quoted();
            }
            _ => self.expansion(),
        }
    }

    /// `$nom`, `${…}`, `$(…)` : gardé tel quel, et signalé. Un `$` seul n'est rien d'autre que lui-même.
    fn expansion(&mut self) {
        self.push('$');
        match self.chars.peek().copied() {
            Some('(') => self.balanced('(', ')', "$(…)"),
            Some('{') => self.balanced('{', '}', "${…}"),
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let mut name = String::from("$");
                let is_name = |c: &char, name: &str| {
                    // `$env:NOM`, de PowerShell.
                    let is_scope = *c == ':' && name.eq_ignore_ascii_case("$env");
                    c.is_ascii_alphanumeric() || *c == '_' || is_scope
                };
                while let Some(c) = self.chars.next_if(|c| is_name(c, &name)) {
                    self.push(c);
                    name.push(c);
                }
                self.replaced(&name);
            }
            _ => {}
        }
    }

    fn balanced(&mut self, open: char, close: char, name: &str) {
        self.replaced(name);
        let mut depth = 0;
        while let Some(c) = self.chars.next() {
            self.push(c);
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }

    fn substitution(&mut self, mark: char, name: &str) {
        self.replaced(name);
        self.push(mark);
        self.until(mark);
        self.push(mark);
    }

    /// `$'…'` : échappements du C.
    fn ansi_quoted(&mut self) {
        self.word.get_or_insert_default();
        while let Some(c) = self.chars.next() {
            match c {
                '\'' => return,
                '\\' => self.escape(),
                _ => self.push(c),
            }
        }
    }

    fn escape(&mut self) {
        let Some(c) = self.chars.next() else {
            return self.push('\\');
        };
        let byte = match c {
            'n' => b'\n',
            'r' => b'\r',
            't' => b'\t',
            'a' => 7,
            'b' => 8,
            'e' | 'E' => 27,
            'f' => 12,
            'v' => 11,
            '\\' | '\'' | '"' | '?' => return self.push(c),
            'c' => {
                let control = self.chars.next().filter(char::is_ascii);
                control.map_or(b'c', |c| c.to_ascii_uppercase() as u8 ^ 0x40)
            }
            'x' => match self.number(16, 2) {
                Some(byte) => byte as u8,
                None => return self.unknown_escape(c),
            },
            'u' => return self.unicode(4),
            'U' => return self.unicode(8),
            '0'..='7' => {
                let first = c.to_digit(8).unwrap_or_default();
                let rest = self.digits(8, 2);
                let rest_value = u32::from_str_radix(&rest, 8).unwrap_or_default();
                (first * 8_u32.pow(rest.len() as u32) + rest_value) as u8
            }
            _ => return self.unknown_escape(c),
        };
        self.lose_half();
        self.word.get_or_insert_default().push(byte);
    }

    fn unknown_escape(&mut self, c: char) {
        self.push('\\');
        self.push(c);
    }

    fn digits(&mut self, radix: u32, max: usize) -> String {
        let mut digits = String::new();
        while digits.len() < max
            && let Some(digit) = self.chars.next_if(|c| c.is_digit(radix))
        {
            digits.push(digit);
        }
        digits
    }

    fn number(&mut self, radix: u32, max: usize) -> Option<u32> {
        u32::from_str_radix(&self.digits(radix, max), radix).ok()
    }

    fn unicode(&mut self, max: usize) {
        let Some(code) = self.number(16, max) else {
            return self.unknown_escape(if max == 4 { 'u' } else { 'U' });
        };
        let high = self.high.filter(|_| (0xDC00..0xE000).contains(&code));
        if let Some(high) = high {
            self.high = None;
            let whole = 0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00);
            return self.push(char::from_u32(whole).unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        if (0xD800..0xDC00).contains(&code) {
            self.lose_half();
            self.high = Some(code);
            return;
        }
        self.is_lossy |= char::from_u32(code).is_none();
        self.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
    }

    // ---- PowerShell

    fn powershell(&mut self) {
        while let Some(c) = self.chars.next() {
            match c {
                '\n' => self.end_line(),
                _ if is_blank(c) => self.end_word(),
                '`' => match self.chars.next() {
                    Some('\n') => self.continue_line(),
                    Some(c) => self.push(c),
                    None => {}
                },
                '\'' | '"' => self.powershell_quoted(c),
                '$' => self.expansion(),
                '#' if self.word.is_none() => self.skip_line(),
                ';' | '|' | '&' | '<' | '>' => self.operator(c),
                _ => self.push(c),
            }
        }
    }

    /// Un guillemet doublé vaut lui-même. `\"` aussi : PowerShell 5 le demande pour passer un `"` à un programme.
    fn powershell_quoted(&mut self, quote: char) {
        self.word.get_or_insert_default();
        while let Some(c) = self.chars.next() {
            match c {
                _ if c == quote => {
                    if self.chars.next_if_eq(&quote).is_none() {
                        return;
                    }
                    self.push(quote);
                }
                '\\' if self.chars.next_if_eq(&'"').is_some() => self.push('"'),
                // `` \`" `` : la même chose, entre guillemets doubles.
                '\\' if quote == '"' && self.chars.next_if_eq(&'`').is_some() => {
                    let escaped = self.powershell_escape();
                    if escaped != Some('"') {
                        self.push('\\');
                    }
                    escaped.into_iter().for_each(|c| self.push(c));
                }
                '`' if quote == '"' => {
                    let escaped = self.powershell_escape();
                    escaped.into_iter().for_each(|c| self.push(c));
                }
                '$' if quote == '"' => self.expansion(),
                _ => self.push(c),
            }
        }
    }

    /// Caractère que donne un accent grave.
    fn powershell_escape(&mut self) -> Option<char> {
        self.chars.next().map(|c| match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            c => c,
        })
    }

    // ---- cmd

    /// D'abord `cmd.exe`, qui lit les `^` et les signes, puis le découpage que chaque programme fait lui-même.
    fn cmd(&mut self, text: &str, is_copied: bool) {
        let mut chars = text.chars().peekable();
        let mut is_quoted = false;
        let mut read = Vec::new();
        while let Some(c) = chars.next() {
            match c {
                '^' if !is_quoted => {
                    // La ligne continue, et son premier caractère vaut lui-même : `^` et deux fins de ligne en font une.
                    chars.next_if_eq(&'\n');
                    read.extend(chars.next());
                }
                '\n' => {
                    while chars.next_if(|c| is_blank(*c) || *c == '\n').is_some() {}
                    match chars.peek() {
                        Some('-') => read.push(' '),
                        _ => self.programs(&mut read, is_copied),
                    }
                    is_quoted = false;
                }
                '&' | '|' | '<' | '>' if !is_quoted => self.programs(&mut read, is_copied),
                '%' => {
                    if let Some(name) = percent_name(chars.clone()) {
                        self.replaced(&format!("%{name}%"));
                    }
                    read.push(c);
                }
                _ => {
                    is_quoted ^= c == '"';
                    read.push(c);
                }
            }
        }
        self.programs(&mut read, is_copied);
    }

    /// Arguments d'un programme Windows : guillemets, et `\` devant eux.
    fn programs(&mut self, read: &mut Vec<char>, is_copied: bool) {
        self.chars = std::mem::take(read).into_iter().peekable();
        let mut is_quoted = false;
        while let Some(c) = self.chars.next() {
            match c {
                '"' if is_quoted && self.chars.next_if_eq(&'"').is_some() => self.push('"'),
                '"' => {
                    self.word.get_or_insert_default();
                    is_quoted = !is_quoted;
                }
                '\\' => {
                    let mut count = 1;
                    while self.chars.next_if_eq(&'\\').is_some() {
                        count += 1;
                    }
                    let is_before_quote = self.chars.peek() == Some(&'"');
                    let kept = match is_before_quote || is_copied {
                        true => count / 2,
                        false => count,
                    };
                    (0..kept).for_each(|_| self.push('\\'));
                    if count % 2 == 1 {
                        match is_before_quote {
                            true => self.chars.next().into_iter().for_each(|c| self.push(c)),
                            // Devant `[` ou `{` : pour curl, pas pour Windows.
                            false if is_copied => self.push('\\'),
                            false => {}
                        }
                    }
                }
                _ if is_blank(c) && !is_quoted => self.end_word(),
                _ => self.push(c),
            }
        }
        self.end_command();
    }
}

/// `NOM` de `%NOM%`, s'il a la forme d'une variable d'environnement : `%20` n'en est pas une.
fn percent_name(chars: Peekable<std::str::Chars>) -> Option<String> {
    let start: String = chars.take(64).collect();
    let (name, _) = start.split_once('%')?;
    let is_name = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    is_name.then(|| name.to_owned())
}
