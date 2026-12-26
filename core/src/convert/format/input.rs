//! Texte lu octet par octet, avec de quoi regarder devant soi.

use super::{KEPT, Output, Refusal};
use memchr::memchr2;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::ops::Range;

const BUFFER: usize = 64 * 1024;

pub(super) struct Input<'v, R> {
    reader: R,
    buffer: Vec<u8>,
    /// Ce qui reste à lire est `buffer[at..end]`.
    at: usize,
    end: usize,
    /// Octets du texte qui précèdent `buffer`.
    before: u64,
    is_over: bool,
    /// Passages à copier sans les lire, dans l'ordre, à partir du prochain.
    variables: &'v [Range<u64>],
    /// Passages entre deux marques [`KEPT`], à partir de celui en cours. Le dernier peut n'avoir pas encore de fin.
    kept: VecDeque<Range<u64>>,
}

/// Blancs passés entre deux éléments.
#[derive(Clone, Copy, Default)]
pub(super) struct Blanks {
    pub any: bool,
    pub has_line_end: bool,
}

pub(super) const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

impl<'v, R: Read> Input<'v, R> {
    pub fn new(reader: R, variables: &'v [Range<u64>]) -> Self {
        Self {
            reader,
            buffer: vec![0; BUFFER],
            at: 0,
            end: 0,
            before: 0,
            is_over: false,
            variables,
            kept: VecDeque::new(),
        }
    }

    /// Rang du prochain octet.
    pub fn offset(&self) -> u64 {
        self.before + self.at as u64
    }

    /// Suite du texte : `count` octets au moins, sauf à la fin.
    pub fn ahead(&mut self, count: usize) -> io::Result<&[u8]> {
        while self.end - self.at < count && !self.is_over {
            self.fill(count)?;
        }
        Ok(&self.buffer[self.at..self.end])
    }

    pub fn peek(&mut self) -> io::Result<Option<u8>> {
        Ok(self.ahead(1)?.first().copied())
    }

    fn fill(&mut self, count: usize) -> io::Result<()> {
        self.buffer.copy_within(self.at..self.end, 0);
        self.before += self.at as u64;
        self.end -= self.at;
        self.at = 0;
        if self.buffer.len() < count {
            self.buffer.resize(count, 0);
        }
        let read = loop {
            match self.reader.read(&mut self.buffer[self.end..]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        self.is_over = read == 0;
        let from = self.end;
        self.end += read;
        self.take_marks(from);
        Ok(())
    }

    /// Retire les marques de `buffer[from..end]` et retient où elles étaient.
    fn take_marks(&mut self, from: usize) {
        let (mut read, mut to) = (from, from);
        while let Some(skipped) = memchr2(KEPT[0], KEPT[1], &self.buffer[read..self.end]) {
            let mark = read + skipped;
            self.buffer.copy_within(read..mark, to);
            to += skipped;
            read = mark + 1;
            let place = self.before + to as u64;
            if self.buffer[mark] == KEPT[0] {
                self.kept.push_back(place..u64::MAX);
            } else if let Some(last) = self.kept.back_mut() {
                last.end = place;
            }
        }
        if read > to {
            self.buffer.copy_within(read..self.end, to);
            self.end -= read - to;
        }
    }

    /// Vrai entre deux octets d'un même passage marqué : aucun blanc ne doit s'y ajouter ni en partir.
    pub fn is_kept(&mut self) -> io::Result<bool> {
        // La marque de fin n'est peut-être pas encore lue.
        self.peek()?;
        let offset = self.offset();
        while self.kept.front().is_some_and(|kept| kept.end <= offset) {
            self.kept.pop_front();
        }
        Ok(self.kept.front().is_some_and(|kept| kept.start < offset))
    }

    /// Longueur de la variable placée ici.
    pub fn variable(&mut self) -> Option<usize> {
        let offset = self.offset();
        while let [first, rest @ ..] = self.variables
            && first.start < offset
        {
            self.variables = rest;
        }
        let next = self.variables.first().filter(|next| next.start == offset)?;
        usize::try_from(next.end - next.start).ok()
    }

    /// Passe `count` octets, déjà vus par [`Self::ahead`].
    pub fn skip(&mut self, count: usize) {
        self.at = self.end.min(self.at + count);
    }

    /// Même chose, en les copiant.
    pub fn copy<W: Write>(&mut self, count: usize, out: &mut Output<W>) -> Result<(), Refusal> {
        let from = self.at;
        self.skip(count);
        out.put(&self.buffer[from..self.at])
    }

    /// Passe les blancs, ou les copie dans un passage marqué.
    pub fn blanks<W: Write>(&mut self, out: &mut Output<W>) -> Result<Blanks, Refusal> {
        let is_kept = self.is_kept()?;
        let mut blanks = Blanks::default();
        while let Some(byte) = self.peek()?.filter(|byte| is_blank(*byte)) {
            blanks.any = true;
            blanks.has_line_end |= byte == b'\n';
            self.at += 1;
            if is_kept {
                out.put(&[byte])?;
            }
        }
        Ok(blanks)
    }

    /// Passe à la ligne, sauf dans un passage marqué.
    pub fn line<W: Write>(&mut self, depth: usize, out: &mut Output<W>) -> Result<(), Refusal> {
        if self.is_kept()? {
            return Ok(());
        }
        out.line(depth)
    }

    /// Ajoute une espace, sauf dans un passage marqué.
    pub fn space<W: Write>(&mut self, out: &mut Output<W>) -> Result<(), Refusal> {
        if self.is_kept()? {
            return Ok(());
        }
        out.put(b" ")
    }

    /// Passe et rend une suite d'octets acceptés par `is_in`, ou une variable entière. À rappeler jusqu'à ce qu'elle
    /// soit vide.
    pub fn run(&mut self, is_in: impl Fn(u8) -> bool) -> io::Result<&[u8]> {
        let count = if let Some(variable) = self.variable() {
            self.ahead(variable)?.len().min(variable)
        } else {
            let next = self.variables.first().map_or(u64::MAX, |next| next.start);
            let room = usize::try_from(next - self.offset()).unwrap_or(usize::MAX);
            let ahead = self.ahead(1)?;
            let ahead = &ahead[..ahead.len().min(room)];
            let end = ahead.iter().position(|byte| !is_in(*byte));
            end.unwrap_or(ahead.len())
        };
        let from = self.at;
        self.at += count;
        Ok(&self.buffer[from..self.at])
    }

    /// Copie tout ce que [`Self::run`] accepte.
    pub fn pass<W: Write>(
        &mut self,
        out: &mut Output<W>,
        is_in: impl Fn(u8) -> bool,
    ) -> Result<(), Refusal> {
        loop {
            let run = self.run(&is_in)?;
            if run.is_empty() {
                return Ok(());
            }
            out.put(run)?;
        }
    }
}
