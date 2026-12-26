//! XML remis en forme en deux lectures, sans rien résoudre.
//!
//! Contrôlé : imbrication et noms des balises, guillemets des attributs, un seul élément à la racine, fins de
//! commentaire, de CDATA et de DOCTYPE. Non contrôlé, donc jamais signalé : caractères permis, attributs en double,
//! entités.

use super::input::{Input, is_blank};
use super::{Output, Refusal};
use std::io::{self, Read, Write};

type Result<T> = std::result::Result<T, Refusal>;

/// Octets des noms d'éléments ouverts à la fois, au plus : borne la mémoire d'un texte très imbriqué.
const MAX_OPEN: usize = 1 << 20;

/// Pour chaque élément, dans l'ordre des balises ouvrantes : vrai s'il ne contient que des balises et des blancs,
/// que l'on peut donc changer. Un bit chacun.
#[derive(Default)]
pub(super) struct Layout {
    bits: Vec<u64>,
    count: usize,
}

impl Layout {
    fn push(&mut self) -> usize {
        if self.count.is_multiple_of(64) {
            self.bits.push(0);
        }
        self.count += 1;
        self.count - 1
    }

    fn set(&mut self, rank: usize) {
        self.bits[rank / 64] |= 1 << (rank % 64);
    }

    fn get(&self, rank: usize) -> bool {
        self.bits
            .get(rank / 64)
            .is_some_and(|bits| bits >> (rank % 64) & 1 == 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Cdata,
    Open,
    Close,
    /// Commentaire, instruction, déclaration.
    Comment,
    Instruction,
    Doctype,
    End,
}

struct Open {
    rank: usize,
    /// Début de son nom dans `Tokens::names`.
    name: usize,
    has_child: bool,
    has_text: bool,
}

struct Tag {
    /// `<a/>`.
    is_empty: bool,
    is_preserved: bool,
}

/// Première lecture : contrôle, et relève les éléments dont les blancs peuvent changer.
pub(super) fn survey<R: Read>(input: Input<R>) -> Result<Layout> {
    let mut survey = Survey {
        tokens: Tokens::new(input, unwritten()),
        layout: Layout::default(),
        open: Vec::new(),
        has_root: false,
        end: 0,
    };
    while survey.token()? {}
    Ok(survey.layout)
}

fn unwritten() -> Output<io::Sink> {
    Output {
        inner: io::sink(),
        left: u64::MAX,
    }
}

struct Survey<'v, R> {
    tokens: Tokens<'v, R, io::Sink>,
    layout: Layout,
    open: Vec<Open>,
    has_root: bool,
    /// Fin du dernier élément qui n'est pas un blanc.
    end: u64,
}

impl<R: Read> Survey<'_, R> {
    fn token(&mut self) -> Result<bool> {
        self.tokens.input.blanks(&mut self.tokens.out)?;
        let at = self.tokens.input.offset();
        let kind = self.tokens.kind()?;
        match kind {
            Kind::End if self.end == 0 || self.open.is_empty() && self.has_root => {
                return Ok(false);
            }
            Kind::End => return Refusal::after(self.end, "tag"),
            Kind::Text | Kind::Cdata => self.text(kind, at)?,
            Kind::Open => self.opening(at)?,
            Kind::Close => self.closing(at)?,
            Kind::Comment | Kind::Instruction | Kind::Doctype => {
                self.tokens.other(kind)?;
                self.child();
            }
        }
        self.end = self.tokens.input.offset();
        Ok(true)
    }

    fn child(&mut self) {
        if let Some(parent) = self.open.last_mut() {
            parent.has_child = true;
        }
    }

    fn text(&mut self, kind: Kind, at: u64) -> Result<()> {
        if let Some(parent) = self.open.last_mut() {
            parent.has_text = true;
        } else if kind == Kind::Text && !self.has_root && self.tokens.input.variable().is_some() {
            // `{{enveloppe}}` : le document entier est dans la variable.
            self.has_root = true;
        } else {
            return Refusal::at(at, if self.has_root { "end" } else { "tag" });
        }
        self.tokens.other(kind)
    }

    fn opening(&mut self, at: u64) -> Result<()> {
        if self.open.is_empty() && self.has_root {
            return Refusal::at(at, "end");
        }
        self.has_root = true;
        self.child();
        let name = self.tokens.names.len();
        let tag = self.tokens.opening()?;
        if tag.is_empty {
            self.tokens.names.truncate(name);
            return Ok(());
        }
        self.open.push(Open {
            rank: self.layout.push(),
            name,
            has_child: false,
            has_text: tag.is_preserved,
        });
        Ok(())
    }

    fn closing(&mut self, at: u64) -> Result<()> {
        let Some(open) = self.open.pop() else {
            return Refusal::at(at, if self.has_root { "end" } else { "tag" });
        };
        let name = self.tokens.names.len();
        self.tokens.closing()?;
        if self.tokens.names[open.name..name] != self.tokens.names[name..] {
            return Refusal::at(at, "tag");
        }
        self.tokens.names.truncate(open.name);
        if open.has_child && !open.has_text {
            self.layout.set(open.rank);
        }
        Ok(())
    }
}

/// Seconde lecture : le texte est déjà contrôlé.
pub(super) fn write<R: Read, W: Write>(
    input: Input<R>,
    layout: &Layout,
    out: Output<W>,
) -> Result<()> {
    let mut tokens = Tokens::new(input, out);
    // Pour chaque élément ouvert : ses blancs changent.
    let mut open: Vec<bool> = Vec::new();
    let (mut rank, mut is_first) = (0, true);
    loop {
        let is_laid = open.last().copied().unwrap_or(true);
        if is_laid {
            tokens.input.blanks(&mut tokens.out)?;
        }
        let kind = tokens.kind()?;
        if kind == Kind::End {
            return Ok(());
        }
        if is_laid && !is_first {
            let depth = open.len() - usize::from(kind == Kind::Close);
            tokens.input.line(depth, &mut tokens.out)?;
        }
        is_first = false;
        match kind {
            Kind::Open => {
                if !tokens.opening()?.is_empty {
                    open.push(is_laid && layout.get(rank));
                    rank += 1;
                }
            }
            Kind::Close => {
                tokens.closing()?;
                open.pop();
            }
            _ => tokens.other(kind)?,
        }
        tokens.names.clear();
    }
}

/// Position, depuis le début de `text`, de la balise qui ferme l'élément ouvert à ce début. `None` si elle manque : un
/// secret masqué a pu l'emporter, ou un signe du balisage.
pub(crate) fn closing_tag(text: impl Read) -> io::Result<Option<u64>> {
    match closing(Tokens::new(Input::new(text, &[]), unwritten())) {
        Ok(at) => Ok(at),
        Err(Refusal::Io(error)) => Err(error),
        Err(Refusal::Syntax(_) | Refusal::TooLarge) => Ok(None),
    }
}

fn closing<R: Read>(mut tokens: Tokens<R, io::Sink>) -> Result<Option<u64>> {
    if tokens.kind()? != Kind::Open || tokens.opening()?.is_empty {
        return Ok(None);
    }
    let name = tokens.names.len();
    let mut depth = 1;
    loop {
        let at = tokens.input.offset();
        match tokens.kind()? {
            Kind::End => return Ok(None),
            Kind::Open => depth += usize::from(!tokens.opening()?.is_empty),
            Kind::Close => {
                tokens.closing()?;
                depth -= 1;
                if depth == 0 {
                    let (opened, closed) = tokens.names.split_at(name);
                    return Ok((opened == closed).then_some(at));
                }
            }
            kind => tokens.other(kind)?,
        }
        tokens.names.truncate(name);
    }
}

/// Vrai si `line` n'est qu'une balise ouvrante.
pub(crate) fn is_opening_tag(line: &str) -> bool {
    let line = line.trim_start_matches(' ').as_bytes();
    if line.first() != Some(&b'<') || line.last() != Some(&b'>') {
        return false;
    }
    let mut tokens = Tokens::new(Input::new(line, &[]), unwritten());
    matches!(tokens.kind(), Ok(Kind::Open))
        && tokens.opening().is_ok_and(|tag| !tag.is_empty)
        && matches!(tokens.kind(), Ok(Kind::End))
}

struct Tokens<'v, R, W> {
    input: Input<'v, R>,
    out: Output<W>,
    /// Noms lus, bout à bout. À vider ou à raccourcir par l'appelant.
    names: Vec<u8>,
}

impl<'v, R: Read, W: Write> Tokens<'v, R, W> {
    fn new(input: Input<'v, R>, out: Output<W>) -> Self {
        Self {
            input,
            out,
            names: Vec::new(),
        }
    }

    fn kind(&mut self) -> io::Result<Kind> {
        if self.input.variable().is_some() {
            return Ok(Kind::Text);
        }
        Ok(match self.input.ahead(9)? {
            [] => Kind::End,
            [b'<', b'/', ..] => Kind::Close,
            [b'<', b'?', ..] => Kind::Instruction,
            [b'<', b'!', b'-', b'-', ..] => Kind::Comment,
            ahead if ahead.starts_with(b"<![CDATA[") => Kind::Cdata,
            [b'<', b'!', ..] => Kind::Doctype,
            [b'<', ..] => Kind::Open,
            _ => Kind::Text,
        })
    }

    /// Tout sauf une balise : copié tel quel.
    fn other(&mut self, kind: Kind) -> Result<()> {
        let at = self.input.offset();
        match kind {
            Kind::Text => self.input.pass(&mut self.out, |byte| byte != b'<'),
            Kind::Cdata => self.until(b"]]>", at),
            Kind::Instruction => self.until(b"?>", at),
            Kind::Comment => {
                // `<!-->` n'est pas un commentaire fini.
                self.input.copy(4, &mut self.out)?;
                self.until(b"-->", at)
            }
            _ => self.doctype(at),
        }
    }

    fn until(&mut self, end: &[u8], start: u64) -> Result<()> {
        loop {
            self.input.pass(&mut self.out, |byte| byte != end[0])?;
            let ahead = self.input.ahead(end.len())?;
            if ahead.is_empty() {
                return Refusal::at(start, "tag");
            }
            if ahead.starts_with(end) {
                return self.input.copy(end.len(), &mut self.out);
            }
            self.input.copy(1, &mut self.out)?;
        }
    }

    fn doctype(&mut self, at: u64) -> Result<()> {
        self.input.copy(2, &mut self.out)?;
        let mut is_inside = false;
        loop {
            self.input
                .pass(&mut self.out, |byte| !b"\"'[]<>".contains(&byte))?;
            let ahead = self.input.ahead(4)?;
            if ahead.starts_with(b"<!--") {
                self.other(Kind::Comment)?;
                continue;
            }
            if ahead.starts_with(b"<?") {
                self.other(Kind::Instruction)?;
                continue;
            }
            match ahead.first() {
                None => return Refusal::at(at, "tag"),
                Some(quote @ (b'"' | b'\'')) => {
                    let quote = *quote;
                    let opening = self.input.offset();
                    self.input.copy(1, &mut self.out)?;
                    self.until(&[quote], opening)?;
                    continue;
                }
                Some(b'[') => is_inside = true,
                Some(b']') => is_inside = false,
                Some(b'>') if !is_inside => return self.input.copy(1, &mut self.out),
                Some(_) => {}
            }
            self.input.copy(1, &mut self.out)?;
        }
    }

    fn opening(&mut self) -> Result<Tag> {
        let at = self.input.offset();
        self.input.copy(1, &mut self.out)?;
        self.name(at)?;
        let mut is_preserved = false;
        loop {
            let blanks = self.input.blanks(&mut self.out)?;
            let is_empty = match self.input.ahead(2)? {
                [b'>', ..] => false,
                [b'/', b'>', ..] => true,
                [_, ..] if blanks.any => {
                    self.input.space(&mut self.out)?;
                    is_preserved |= self.attribute(at)?;
                    continue;
                }
                _ => return Refusal::at(at, "tag"),
            };
            self.input.copy(1 + usize::from(is_empty), &mut self.out)?;
            return Ok(Tag {
                is_empty,
                is_preserved,
            });
        }
    }

    fn closing(&mut self) -> Result<()> {
        let at = self.input.offset();
        self.input.copy(2, &mut self.out)?;
        self.name(at)?;
        self.input.blanks(&mut self.out)?;
        if self.input.peek()? != Some(b'>') {
            return Refusal::at(at, "tag");
        }
        self.input.copy(1, &mut self.out)
    }

    /// Nom d'un élément ou d'un attribut, copié et ajouté à `names`. `tag` : début de la balise.
    fn name(&mut self, tag: u64) -> Result<()> {
        let is_variable = self.input.variable().is_some();
        let is_name = |first: u8| {
            first.is_ascii_alphabetic() || matches!(first, b'_' | b':') || !first.is_ascii()
        };
        if !is_variable && !self.input.peek()?.is_some_and(is_name) {
            return Refusal::at(tag, "tag");
        }
        loop {
            let run = self
                .input
                .run(|byte| !is_blank(byte) && !b"/>=<\"'".contains(&byte))?;
            if run.is_empty() {
                return Ok(());
            }
            self.names.extend_from_slice(run);
            self.out.put(run)?;
            if self.names.len() > MAX_OPEN {
                return Err(Refusal::TooLarge);
            }
        }
    }

    /// Rend vrai pour `xml:space="preserve"`.
    fn attribute(&mut self, tag: u64) -> Result<bool> {
        let is_variable = self.input.variable().is_some();
        let start = self.names.len();
        self.name(tag)?;
        let is_space = self.names[start..] == *b"xml:space";
        self.names.truncate(start);
        self.input.blanks(&mut self.out)?;
        if self.input.peek()? != Some(b'=') {
            // Une variable peut valoir des attributs entiers.
            return if is_variable {
                Ok(false)
            } else {
                Refusal::at(tag, "tag")
            };
        }
        self.input.copy(1, &mut self.out)?;
        self.input.blanks(&mut self.out)?;
        let at = self.input.offset();
        if self.input.variable().is_some() {
            return self.input.pass(&mut self.out, |_| false).map(|()| false);
        }
        let ahead = self.input.ahead(10)?;
        let is_preserve = matches!(ahead.get(1..9), Some(b"preserve"));
        match ahead.first() {
            Some(quote @ (b'"' | b'\'')) => {
                let quote = *quote;
                self.input.copy(1, &mut self.out)?;
                self.input
                    .pass(&mut self.out, |byte| byte != quote && byte != b'<')?;
                if self.input.peek()? != Some(quote) {
                    return Refusal::at(at, "quote");
                }
                self.input.copy(1, &mut self.out)?;
                Ok(is_space && is_preserve)
            }
            _ => Refusal::at(at, "quote"),
        }
    }
}
