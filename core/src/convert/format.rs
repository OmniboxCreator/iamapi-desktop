//! Mise en forme du JSON et du XML par un parcours des octets : seuls les blancs entre les éléments changent.
//!
//! - **Rien n'est relu.** Nombres, textes, ordre des clés et doublons sortent tels quels (`1.0`, `1e400`, un entier
//!   de 30 chiffres). En XML, aucune entité ni DTD n'est résolue ; un élément qui mêle texte et balises, ou qui porte
//!   `xml:space="preserve"`, garde tous ses blancs. Dans une balise, les attributs sont séparés par une espace.
//! - **À mémoire bornée**, quelle que soit la taille du texte, et sans récursion. Un XML se lit deux fois : seule la
//!   fin d'un élément dit s'il contient du texte. Il en reste un bit par élément entre les deux lectures.
//! - **La sortie est plafonnée**, voir [`max_size`] : 200 Ko très imbriqués en donneraient 20 Go.
//! - Dans le corps d'une requête, `{{variable}}` se copie tel quel, où qu'il soit.
//! - **Un secret reste d'un seul tenant.** Un blanc ajouté au milieu le cacherait au masquage, qui vient ensuite :
//!   entre deux marques [`KEPT`], tout est lu, et aucun blanc ne change.

mod input;
mod json;
#[cfg(test)]
mod tests;
mod xml;

use crate::error::{Code, Error, Result};
use crate::vars::next_placeholder;
use input::Input;
use serde::Deserialize;
use std::io::{self, Read, Write};
use std::ops::Range;

pub(crate) use xml::{closing_tag, is_opening_tag};

const MIB: u64 = 1 << 20;
/// Début et fin d'un passage dont aucun blanc ne doit changer. Ces octets n'existent pas en UTF-8. Ils ne comptent dans
/// aucune position et ne sont pas écrits.
pub(crate) const KEPT: [u8; 2] = [0xfe, 0xff];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Syntax {
    Json,
    Xml,
}

/// Pourquoi un texte n'est pas mis en forme.
#[derive(Debug)]
pub(crate) enum Refusal {
    Syntax(Fault),
    /// La sortie dépasserait sa limite, ou trop d'éléments sont ouverts à la fois.
    TooLarge,
    Io(io::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    /// Rang, dans le texte lu, de l'octet fautif, ou du dernier de l'élément après lequel il manque quelque chose.
    pub at: u64,
    pub is_after: bool,
    /// Voir `convert.syntax` dans [`Code`].
    pub expected: &'static str,
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Refusal {
    fn at<T>(at: u64, expected: &'static str) -> std::result::Result<T, Self> {
        Err(Self::Syntax(Fault {
            at,
            is_after: false,
            expected,
        }))
    }

    /// Il manque quelque chose après l'élément qui finit juste avant `end`.
    fn after<T>(end: u64, expected: &'static str) -> std::result::Result<T, Self> {
        Err(Self::Syntax(Fault {
            at: end.saturating_sub(1),
            is_after: true,
            expected,
        }))
    }
}

/// Met en forme le corps d'une requête. Un texte vide n'a pas de défaut.
pub fn format(text: &str, syntax: Syntax) -> Result<String> {
    let max = max_size(text.len() as u64);
    let mut out = Vec::new();
    match write(
        syntax,
        || Ok(text.as_bytes()),
        &placeholders(text),
        max,
        &mut out,
    ) {
        Ok(()) => Ok(String::from_utf8_lossy(&out).into_owned()),
        Err(refusal) => Err(refused(refusal, max, |fault| {
            place(text.as_bytes(), fault.at)
        })),
    }
}

/// Contrôle un corps dont les variables sont remplacées. `value` reçoit chaque `{{variable}}`, accolades comprises,
/// et rend le texte qui partirait ; `None` si elle est sans valeur : elle vaut alors n'importe quel élément.
///
/// La position de l'erreur est celle du texte **écrit** : un défaut né dans une valeur désigne la variable.
pub fn check(written: &str, syntax: Syntax, value: impl Fn(&str) -> Option<String>) -> Result<()> {
    let sent = Sent::new(written, value);
    let text = sent.text.as_bytes();
    let max = max_size(text.len() as u64);
    match write(syntax, || Ok(text), &sent.missing, max, io::sink()) {
        // Trop imbriqué pour être mis en forme : rien ne dit qu'il soit faux.
        Ok(()) | Err(Refusal::TooLarge) => Ok(()),
        Err(refusal) => Err(refused(refusal, max, |fault| {
            place(written.as_bytes(), sent.origin(fault))
        })),
    }
}

/// Octets écrits, au plus, pour un texte de `size` octets.
pub(crate) fn max_size(size: u64) -> u64 {
    size.saturating_mul(8).saturating_add(MIB)
}

/// Écrit dans `out` ce que `open` donne à lire, une fois ou deux. `variables` : passages à copier sans les lire.
pub(crate) fn write<R: Read>(
    syntax: Syntax,
    open: impl Fn() -> io::Result<R>,
    variables: &[Range<u64>],
    max: u64,
    out: impl Write,
) -> std::result::Result<(), Refusal> {
    let input = || Ok::<_, io::Error>(Input::new(open()?, variables));
    let out = Output {
        inner: out,
        left: max,
    };
    match syntax {
        Syntax::Json => json::write(&mut input()?, out),
        Syntax::Xml => {
            let layout = xml::survey(input()?)?;
            xml::write(input()?, &layout, out)
        }
    }
}

/// Vrai si `start`, début d'un texte peut-être coupé, est un objet ou une liste JSON sans défaut jusque-là.
pub(crate) fn starts_like_json(start: &[u8]) -> bool {
    if !matches!(start.trim_ascii_start().first(), Some(b'{' | b'[')) {
        return false;
    }
    let mut input = Input::new(start, &[]);
    let out = Output {
        inner: io::sink(),
        left: max_size(start.len() as u64),
    };
    let read = json::write(&mut input, out);
    // Un échappement coupé reste devant.
    let is_cut = input
        .ahead(json::LONGEST_ESCAPE)
        .is_ok_and(|rest| rest.is_empty() || rest[0] == b'\\' && rest.len() < json::LONGEST_ESCAPE);
    !matches!(read, Err(Refusal::Syntax(_))) || is_cut
}

/// Ligne et colonne de l'octet `at`, à partir de 1. La colonne compte des caractères. Comme dans un éditeur, une ligne
/// finit par `\n`, `\r\n` ou `\r`.
pub(crate) fn place(mut text: impl Read, at: u64) -> io::Result<(u64, u64)> {
    let (mut line, mut column, mut left) = (1, 0, at.saturating_add(1));
    let mut block = [0; 8192];
    let mut previous = 0;
    while left > 0 {
        let wanted = usize::try_from(left).unwrap_or(usize::MAX).min(block.len());
        let read = text.read(&mut block[..wanted])?;
        if read == 0 {
            break;
        }
        for byte in &block[..read] {
            if previous == b'\n' || previous == b'\r' && *byte != b'\n' {
                (line, column) = (line + 1, 0);
            }
            previous = *byte;
            // Les octets de suite d'un caractère ne comptent pas.
            column += u64::from(*byte & 0xC0 != 0x80);
        }
        left -= read as u64;
    }
    Ok((line, column.max(1)))
}

pub(crate) fn syntax_error((line, column): (u64, u64), expected: &str) -> Error {
    let params = [
        ("line", line.to_string()),
        ("column", column.to_string()),
        ("expected", expected.to_owned()),
    ];
    Error::new(Code::ConvertSyntax, params)
}

fn refused(refusal: Refusal, max: u64, place: impl Fn(Fault) -> io::Result<(u64, u64)>) -> Error {
    match refusal {
        // Le texte est en mémoire : le relire n'échoue pas.
        Refusal::Syntax(fault) => syntax_error(place(fault).unwrap_or((1, 1)), fault.expected),
        Refusal::TooLarge | Refusal::Io(_) => too_large(max),
    }
}

pub(crate) fn too_large(max: u64) -> Error {
    Error::new(Code::ConvertTooLarge, [("mib", (max / MIB).to_string())])
}

fn placeholders(text: &str) -> Vec<Range<u64>> {
    Sent::new(text, |_| None).missing
}

/// Texte où les variables sont remplacées, avec de quoi retrouver une position dans le texte écrit.
struct Sent {
    text: String,
    /// Variables sans valeur, laissées telles quelles : leur place dans `text`.
    missing: Vec<Range<u64>>,
    /// Dans l'ordre, début de chaque morceau dans `text`, et sa place dans le texte écrit.
    pieces: Vec<(u64, Piece)>,
}

#[derive(Clone)]
enum Piece {
    Literal(usize),
    Variable(Range<usize>),
}

impl Sent {
    fn new(written: &str, value: impl Fn(&str) -> Option<String>) -> Self {
        let mut sent = Self {
            text: String::with_capacity(written.len()),
            missing: Vec::new(),
            pieces: Vec::new(),
        };
        let mut rest = written;
        while let Some((before, _, after)) = next_placeholder(rest) {
            let at = written.len() - rest.len();
            let variable = at + before.len()..written.len() - after.len();
            sent.push(Piece::Literal(at), before);
            let text = &written[variable.clone()];
            if let Some(value) = value(text) {
                sent.push(Piece::Variable(variable), &value);
            } else {
                let start = sent.text.len() as u64;
                sent.missing.push(start..start + text.len() as u64);
                sent.push(Piece::Literal(variable.start), text);
            }
            rest = after;
        }
        sent.push(Piece::Literal(written.len() - rest.len()), rest);
        sent
    }

    fn push(&mut self, piece: Piece, text: &str) {
        self.pieces.push((self.text.len() as u64, piece));
        self.text.push_str(text);
    }

    fn origin(&self, fault: Fault) -> u64 {
        let next = self.pieces.partition_point(|(start, _)| *start <= fault.at);
        let Some((start, piece)) = next.checked_sub(1).map(|at| &self.pieces[at]) else {
            return fault.at;
        };
        match piece {
            Piece::Literal(written) => *written as u64 + (fault.at - start),
            Piece::Variable(written) if fault.is_after => written.end as u64 - 1,
            Piece::Variable(written) => written.start as u64,
        }
    }
}

/// Sortie plafonnée.
struct Output<W> {
    inner: W,
    left: u64,
}

impl<W: Write> Output<W> {
    fn put(&mut self, bytes: &[u8]) -> std::result::Result<(), Refusal> {
        let size = bytes.len() as u64;
        self.left = self.left.checked_sub(size).ok_or(Refusal::TooLarge)?;
        Ok(self.inner.write_all(bytes)?)
    }

    /// Nouvelle ligne, deux espaces par niveau.
    fn line(&mut self, depth: usize) -> std::result::Result<(), Refusal> {
        const BLANKS: [u8; 64] = [b' '; 64];
        self.put(b"\n")?;
        let mut left = 2 * depth;
        if left as u64 > self.left {
            return Err(Refusal::TooLarge);
        }
        while left > 0 {
            let some = left.min(BLANKS.len());
            self.put(&BLANKS[..some])?;
            left -= some;
        }
        Ok(())
    }
}
