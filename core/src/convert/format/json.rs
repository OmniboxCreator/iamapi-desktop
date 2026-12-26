//! JSON (RFC 8259), contrôlé et remis en forme en une passe.

use super::input::{Input, is_blank};
use super::{Output, Refusal};
use std::io::{Read, Write};

type Result<T> = std::result::Result<T, Refusal>;

/// `\u00e9`.
pub(super) const LONGEST_ESCAPE: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expected {
    Value,
    Name,
    Colon,
    /// Après une variable à la place d'un nom : elle peut valoir un nom, ou des champs entiers.
    AfterVariable,
    Comma,
    End,
}

impl Expected {
    fn code(self) -> &'static str {
        match self {
            Self::Value => "value",
            Self::Name => "name",
            Self::Colon | Self::AfterVariable => "colon",
            Self::Comma => "comma",
            Self::End => "end",
        }
    }
}

fn closer_code(closer: u8) -> &'static str {
    if closer == b'}' { "brace" } else { "bracket" }
}

pub(super) fn write<R: Read, W: Write>(input: &mut Input<R>, out: Output<W>) -> Result<()> {
    let mut json = Json {
        input,
        out,
        open: Vec::new(),
        expected: Expected::Value,
        is_empty: false,
        end: 0,
    };
    while json.element()? {}
    Ok(())
}

struct Json<'i, 'v, R, W> {
    input: &'i mut Input<'v, R>,
    out: Output<W>,
    /// Fermetures attendues. La sortie plafonnée en limite le nombre : chaque niveau allonge les lignes.
    open: Vec<u8>,
    expected: Expected,
    /// Rien encore dans le dernier objet ou la dernière liste.
    is_empty: bool,
    /// Fin du dernier élément.
    end: u64,
}

impl<R: Read, W: Write> Json<'_, '_, R, W> {
    /// Lit un élément et l'écrit à sa place ; `false` à la fin du texte.
    fn element(&mut self) -> Result<bool> {
        let blanks = self.input.blanks(&mut self.out)?;
        let at = self.input.offset();
        let Some(byte) = self.input.peek()? else {
            return match self.open.last() {
                Some(closer) => Refusal::after(self.end, closer_code(*closer)),
                None => Ok(false),
            };
        };
        let is_variable = self.input.variable().is_some();
        match byte {
            // Une virgule oubliée se voit au bout de la ligne, pas au début de la suivante.
            _ if self.expected == Expected::Comma
                && blanks.has_line_end
                && !matches!(byte, b',' | b'}' | b']') =>
            {
                return Refusal::after(self.end, "comma");
            }
            b'}' | b']' => self.close(byte, at)?,
            b',' if matches!(self.expected, Expected::Comma | Expected::AfterVariable) => {
                self.input.copy(1, &mut self.out)?;
                self.expected = self.first();
            }
            b':' if matches!(self.expected, Expected::Colon | Expected::AfterVariable) => {
                self.input.copy(1, &mut self.out)?;
                self.input.space(&mut self.out)?;
                self.expected = Expected::Value;
            }
            _ if self.expected == Expected::Name && (byte == b'"' || is_variable) => {
                self.start()?;
                self.expected = if is_variable {
                    self.scalar(at)?;
                    Expected::AfterVariable
                } else {
                    self.string(at)?;
                    Expected::Colon
                };
            }
            b',' | b':' => return Refusal::at(at, self.expected.code()),
            _ if self.expected != Expected::Value => {
                return Refusal::at(at, self.expected.code());
            }
            _ => self.value(byte, is_variable, at)?,
        }
        self.end = self.input.offset();
        Ok(true)
    }

    fn value(&mut self, byte: u8, is_variable: bool, at: u64) -> Result<()> {
        self.start()?;
        match byte {
            b'{' | b'[' if !is_variable => {
                self.input.copy(1, &mut self.out)?;
                self.open.push(if byte == b'{' { b'}' } else { b']' });
                self.expected = self.first();
                self.is_empty = true;
                return Ok(());
            }
            b'"' => self.string(at)?,
            _ => self.scalar(at)?,
        }
        self.expected = self.next();
        Ok(())
    }

    /// Ce qui suit une ouverture ou une virgule.
    fn first(&self) -> Expected {
        match self.open.last() {
            Some(b'}') => Expected::Name,
            _ => Expected::Value,
        }
    }

    /// Ce qui suit une valeur.
    fn next(&self) -> Expected {
        if self.open.is_empty() {
            Expected::End
        } else {
            Expected::Comma
        }
    }

    /// Juste après une ouverture ou une virgule : le prochain élément commence une ligne.
    fn starts_line(&self) -> bool {
        self.expected == Expected::Name
            || self.expected == Expected::Value && self.open.last() == Some(&b']')
    }

    fn start(&mut self) -> Result<()> {
        self.is_empty = false;
        if self.starts_line() {
            self.input.line(self.open.len(), &mut self.out)
        } else {
            Ok(())
        }
    }

    fn close(&mut self, byte: u8, at: u64) -> Result<()> {
        match self.open.last() {
            None => return Refusal::at(at, self.expected.code()),
            Some(closer) if *closer != byte => return Refusal::at(at, closer_code(*closer)),
            Some(_) => {}
        }
        let is_whole = matches!(self.expected, Expected::Comma | Expected::AfterVariable);
        if !is_whole && !self.is_empty {
            return if self.starts_line() {
                Refusal::at(self.end - 1, "no_comma")
            } else {
                Refusal::at(at, self.expected.code())
            };
        }
        self.open.pop();
        if !self.is_empty {
            self.input.line(self.open.len(), &mut self.out)?;
        }
        self.is_empty = false;
        self.expected = self.next();
        self.input.copy(1, &mut self.out)
    }

    /// Un défaut est rapporté à son guillemet ouvrant : rien ne dit où le texte devait finir.
    fn string(&mut self, at: u64) -> Result<()> {
        self.input.copy(1, &mut self.out)?;
        loop {
            let is_plain = |byte| byte >= b' ' && byte != b'"' && byte != b'\\';
            self.input.pass(&mut self.out, is_plain)?;
            match self.input.peek()? {
                Some(b'"') => return self.input.copy(1, &mut self.out),
                Some(b'\\') => {
                    let Some(size) = escape(self.input.ahead(LONGEST_ESCAPE)?) else {
                        return Refusal::at(at, "quote");
                    };
                    self.input.copy(size, &mut self.out)?;
                }
                _ => return Refusal::at(at, "quote"),
            }
        }
    }

    /// Nombre ou mot. Rien n'y est contrôlé si une variable en fait partie.
    fn scalar(&mut self, at: u64) -> Result<()> {
        let mut scalar = Scalar::Start;
        let mut has_variable = false;
        loop {
            if self.input.variable().is_some() {
                has_variable = true;
                let variable = self.input.run(|_| false)?;
                self.out.put(variable)?;
                continue;
            }
            match self.input.peek()? {
                Some(byte) if !is_blank(byte) && !b",:[]{}\"".contains(&byte) => {
                    scalar = scalar.then(byte);
                    self.input.copy(1, &mut self.out)?;
                }
                _ if has_variable || scalar.is_whole() => return Ok(()),
                _ => return Refusal::at(at, "value"),
            }
        }
    }
}

/// Longueur de l'échappement qui ouvre `text`.
fn escape(text: &[u8]) -> Option<usize> {
    match text.get(1)? {
        b'u' => {
            let digits = text.get(2..LONGEST_ESCAPE)?;
            digits
                .iter()
                .all(u8::is_ascii_hexdigit)
                .then_some(LONGEST_ESCAPE)
        }
        b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => Some(2),
        _ => None,
    }
}

/// Où en est la lecture d'un nombre ou d'un mot. Un nombre peut avoir des millions de chiffres : il n'est pas gardé.
#[derive(Clone, Copy)]
enum Scalar {
    Start,
    /// Ce qui manque à `true`, `false` ou `null`.
    Word(&'static [u8]),
    Minus,
    Zero,
    Integer,
    Point,
    Fraction,
    Exponent,
    Sign,
    Power,
    Invalid,
}

impl Scalar {
    fn then(self, byte: u8) -> Self {
        match (self, byte) {
            (Self::Start, b't') => Self::Word(b"rue"),
            (Self::Start, b'f') => Self::Word(b"alse"),
            (Self::Start, b'n') => Self::Word(b"ull"),
            (Self::Word([first, rest @ ..]), _) if *first == byte => Self::Word(rest),
            (Self::Start, b'-') => Self::Minus,
            (Self::Start | Self::Minus, b'0') => Self::Zero,
            (Self::Start | Self::Minus, b'1'..=b'9') | (Self::Integer, b'0'..=b'9') => {
                Self::Integer
            }
            (Self::Zero | Self::Integer, b'.') => Self::Point,
            (Self::Point | Self::Fraction, b'0'..=b'9') => Self::Fraction,
            (Self::Zero | Self::Integer | Self::Fraction, b'e' | b'E') => Self::Exponent,
            (Self::Exponent, b'+' | b'-') => Self::Sign,
            (Self::Exponent | Self::Sign | Self::Power, b'0'..=b'9') => Self::Power,
            _ => Self::Invalid,
        }
    }

    fn is_whole(self) -> bool {
        matches!(
            self,
            Self::Word([]) | Self::Zero | Self::Integer | Self::Fraction | Self::Power
        )
    }
}
