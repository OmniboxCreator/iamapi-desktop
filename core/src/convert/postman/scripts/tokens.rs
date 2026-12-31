//! Découpage lexical du JavaScript : juste ce qu'il faut pour reconnaître un appel sans se tromper de chaîne, de commentaire ou
//! d'expression régulière. Rien n'est exécuté. Tout doute rend `None` : le script est alors gardé en commentaire.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    /// Entre `'` ou `"`, guillemets compris.
    Text,
    /// Morceau d'un gabarit : `` `abc` ``, `` `abc${ ``, `}abc${` ou `` }abc` ``.
    Template,
    Number,
    Regex,
    Mark,
}

pub(super) struct Token<'s> {
    pub kind: Kind,
    pub text: &'s str,
    pub start: usize,
    /// Un saut de ligne le précède.
    pub is_first: bool,
    /// Rang de la parenthèse, du crochet, de l'accolade ou du morceau de gabarit qui lui répond.
    pub pair: Option<usize>,
}

impl Token<'_> {
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    pub fn is(&self, text: &str) -> bool {
        self.text == text && matches!(self.kind, Kind::Mark | Kind::Word)
    }

    /// Contenu d'une chaîne sans échappement.
    pub fn plain(&self) -> Option<&str> {
        let inner = self.text.get(1..self.text.len().checked_sub(1)?)?;
        (self.kind == Kind::Text && !inner.contains('\\')).then_some(inner)
    }
}

pub(super) struct Source<'s> {
    pub tokens: Vec<Token<'s>>,
    pub comments: Vec<Range<usize>>,
}

/// Les plus longs d'abord.
const MARKS: [&str; 34] = [
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "<<", ">>", "**", "=",
];

/// Après eux, `/` commence une expression régulière.
const BEFORE_VALUE: [&str; 14] = [
    "return",
    "typeof",
    "case",
    "in",
    "of",
    "delete",
    "void",
    "throw",
    "new",
    "else",
    "do",
    "await",
    "yield",
    "instanceof",
];

struct Lexer<'s> {
    code: &'s str,
    at: usize,
    is_first: bool,
    open: Vec<usize>,
    source: Source<'s>,
}

pub(super) fn read(code: &str) -> Option<Source<'_>> {
    let mut lexer = Lexer {
        code,
        at: 0,
        is_first: true,
        open: Vec::new(),
        source: Source {
            tokens: Vec::new(),
            comments: Vec::new(),
        },
    };
    while lexer.skip()? {
        lexer.token()?;
    }
    lexer.open.is_empty().then_some(lexer.source)
}

pub(super) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

impl<'s> Lexer<'s> {
    fn rest(&self) -> &'s str {
        &self.code[self.at..]
    }

    /// Blancs et commentaires. Faux : plus rien.
    fn skip(&mut self) -> Option<bool> {
        loop {
            let rest = self.rest();
            let blank = rest.len()
                - rest
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                    .len();
            self.is_first |= rest[..blank].contains(['\n', '\r', '\u{2028}', '\u{2029}']);
            self.at += blank;
            let rest = self.rest();
            let length = if rest.starts_with("//") {
                rest.find(['\n', '\r', '\u{2028}', '\u{2029}'])
                    .unwrap_or(rest.len())
            } else if let Some(inner) = rest.strip_prefix("/*") {
                let length = inner.find("*/")?;
                self.is_first |= inner[..length].contains('\n');
                length + 4
            } else {
                return Some(!rest.is_empty());
            };
            self.source.comments.push(self.at..self.at + length);
            self.at += length;
        }
    }

    fn token(&mut self) -> Option<()> {
        let rest = self.rest();
        let first = rest.chars().next()?;
        let (kind, length) = match first {
            '\'' | '"' => (Kind::Text, text(rest, first)?),
            '`' => return self.template(),
            '}' if self.closes_template() => return self.template(),
            '/' if self.expects_value() => (Kind::Regex, regex(rest)?),
            '.' if rest[1..].starts_with(|c: char| c.is_ascii_digit()) => {
                (Kind::Number, number(rest))
            }
            c if c.is_ascii_digit() => (Kind::Number, number(rest)),
            c if is_word(c) => (Kind::Word, rest.find(|c| !is_word(c)).unwrap_or(rest.len())),
            // `\u0070m` serait `pm`.
            '\\' => return None,
            _ => (Kind::Mark, mark(rest, first)),
        };
        self.push(kind, length);
        match first {
            '(' | '[' | '{' if kind == Kind::Mark => self.open.push(self.source.tokens.len() - 1),
            ')' | ']' | '}' if kind == Kind::Mark => self.close(first)?,
            _ => {}
        }
        Some(())
    }

    fn push(&mut self, kind: Kind, length: usize) {
        self.source.tokens.push(Token {
            kind,
            text: &self.code[self.at..self.at + length],
            start: self.at,
            is_first: std::mem::take(&mut self.is_first),
            pair: None,
        });
        self.at += length;
    }

    fn close(&mut self, by: char) -> Option<()> {
        let open = self.open.pop()?;
        let tokens = &mut self.source.tokens;
        let expected = match by {
            ')' => "(",
            ']' => "[",
            '}' if tokens[open].kind == Kind::Template => "${",
            _ => "{",
        };
        if !tokens[open].text.ends_with(expected) {
            return None;
        }
        let last = tokens.len() - 1;
        tokens[open].pair = Some(last);
        tokens[last].pair = Some(open);
        Some(())
    }

    fn closes_template(&self) -> bool {
        self.open
            .last()
            .is_some_and(|open| self.source.tokens[*open].kind == Kind::Template)
    }

    fn template(&mut self) -> Option<()> {
        let rest = self.rest();
        let is_next = rest.starts_with('}');
        let mut chars = rest.char_indices().skip(1).peekable();
        let length = loop {
            match chars.next()? {
                (_, '\\') => drop(chars.next()?),
                (at, '`') => break at + 1,
                (at, '$') if chars.peek().is_some_and(|(_, c)| *c == '{') => break at + 2,
                _ => {}
            }
        };
        self.push(Kind::Template, length);
        if is_next {
            self.close('}')?;
        }
        if rest[..length].ends_with("${") {
            self.open.push(self.source.tokens.len() - 1);
        }
        Some(())
    }

    /// Une valeur est-elle attendue ici ? Sinon, `/` divise.
    fn expects_value(&self) -> bool {
        let tokens = &self.source.tokens;
        let Some(last) = tokens.last() else {
            return true;
        };
        match last.kind {
            Kind::Word => BEFORE_VALUE.contains(&last.text),
            Kind::Template => last.text.ends_with("${"),
            Kind::Text | Kind::Number | Kind::Regex => false,
            Kind::Mark => match last.text {
                "]" | "++" | "--" => false,
                // `if (x) /a/.test(y)`, mais `(a + b) / c`.
                ")" => last
                    .pair
                    .and_then(|open| tokens.get(open.checked_sub(1)?))
                    .is_some_and(|one| {
                        ["if", "while", "for", "with"]
                            .iter()
                            .any(|word| one.is(word))
                    }),
                _ => true,
            },
        }
    }
}

fn text(rest: &str, quote: char) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    loop {
        match chars.next()? {
            (at, c) if c == quote => return Some(at + 1),
            (_, '\\') => drop(chars.next()?),
            (_, '\n' | '\r') => return None,
            _ => {}
        }
    }
}

fn regex(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    let mut is_class = false;
    let end = loop {
        match chars.next()? {
            (_, '\\') => drop(chars.next().filter(|(_, c)| *c != '\n')?),
            (_, '\n' | '\r') => return None,
            (_, '[') => is_class = true,
            (_, ']') => is_class = false,
            (at, '/') if !is_class => break at + 1,
            _ => {}
        }
    };
    let flags = &rest[end..];
    Some(end + flags.find(|c| !is_word(c)).unwrap_or(flags.len()))
}

fn number(rest: &str) -> usize {
    let mut before = ' ';
    rest.find(|c: char| {
        let is_exponent =
            matches!(c, '+' | '-') && matches!(before, 'e' | 'E') && !rest.starts_with("0x");
        before = c;
        !(is_word(c) || c == '.' || is_exponent)
    })
    .unwrap_or(rest.len())
}

fn mark(rest: &str, first: char) -> usize {
    let known = MARKS.iter().find(|one| rest.starts_with(**one));
    match known {
        // `a?.5:b` est un choix.
        Some(&"?.") if rest[2..].starts_with(|c: char| c.is_ascii_digit()) => 1,
        Some(one) => one.len(),
        None => first.len_utf8(),
    }
}
