//! Un fichier de texte lu rangée par rangée, à partir de n'importe laquelle.

use super::decode::{Stop, check};
use memchr::memchr;
use std::io::{self, Read, Seek, SeekFrom};

const BLOCK: usize = 64 * 1024;
/// Un repère toutes les 256 rangées : 500 Mo de texte en demandent une centaine de Kio.
const STRIDE: usize = 256;

#[derive(Clone, Copy)]
pub(super) struct Cut {
    /// Octets d'une ligne au-delà desquels elle est coupée.
    pub long: usize,
    /// Caractères de chaque morceau.
    pub columns: usize,
}

/// Une rangée : une ligne, ou un morceau d'une ligne trop longue.
pub(super) struct Piece<'b> {
    pub offset: u64,
    /// Numéro de la ligne, à partir de 1.
    pub line: u32,
    pub starts_line: bool,
    pub ends_line: bool,
    /// Sans le saut de ligne.
    pub text: &'b [u8],
}

impl Piece<'_> {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(self.text).into_owned()
    }

    pub fn indent(&self) -> usize {
        let start = self.text.iter().position(|byte| *byte != b' ');
        start.unwrap_or(self.text.len())
    }

    /// Place dans le fichier du caractère à `start` unités UTF-16, ou de la fin de la rangée.
    pub fn at(&self, start: usize) -> u64 {
        let text = self.text();
        let mut left = start;
        let before = text.chars().take_while(|c| {
            let is_before = left >= c.len_utf16();
            left = left.saturating_sub(c.len_utf16());
            is_before
        });
        self.offset + before.map(char::len_utf8).sum::<usize>() as u64
    }
}

pub(super) struct Rows<R> {
    reader: R,
    cut: Cut,
    buffer: Vec<u8>,
    at: usize,
    end: usize,
    is_over: bool,
    next: Option<Mark>,
}

/// Début d'une rangée.
#[derive(Clone, Copy)]
struct Mark {
    offset: u64,
    line: u32,
    starts_line: bool,
}

impl<R: Read> Rows<R> {
    /// `reader` est placé à `start`.
    fn new(reader: R, cut: Cut, start: Mark) -> Self {
        Self {
            reader,
            cut,
            buffer: vec![0; BLOCK.max(cut.reach() + 1)],
            at: 0,
            end: 0,
            is_over: false,
            next: Some(start),
        }
    }

    /// Comme pour un éditeur, un texte qui finit par un saut de ligne a une dernière rangée vide.
    pub fn next(&mut self) -> io::Result<Option<Piece<'_>>> {
        let Some(start) = self.next else {
            return Ok(None);
        };
        self.fill()?;
        let ahead = &self.buffer[self.at..self.end];
        let line = if start.starts_line {
            self.cut.line(ahead)
        } else {
            None
        };
        let length = line.unwrap_or_else(|| self.cut.piece(ahead));
        let has_break = ahead.get(length) == Some(&b'\n');
        let ends_line = line.is_some() || has_break || length == ahead.len();
        let from = self.at;
        self.at += length + usize::from(has_break);
        self.next = (has_break || !ends_line).then(|| Mark {
            offset: start.offset + (self.at - from) as u64,
            line: start.line + u32::from(has_break),
            starts_line: has_break,
        });
        Ok(Some(Piece {
            offset: start.offset,
            line: start.line,
            starts_line: start.starts_line,
            ends_line,
            text: &self.buffer[from..from + length],
        }))
    }

    /// Une rangée entière et l'octet qui la suit, sauf à la fin du texte.
    fn fill(&mut self) -> io::Result<()> {
        if self.is_over || self.end - self.at >= self.cut.reach() {
            return Ok(());
        }
        self.buffer.copy_within(self.at..self.end, 0);
        self.end -= self.at;
        self.at = 0;
        while !self.is_over && self.end < self.buffer.len() {
            let read = self.reader.read(&mut self.buffer[self.end..])?;
            self.is_over = read == 0;
            self.end += read;
        }
        Ok(())
    }
}

impl Cut {
    fn reach(self) -> usize {
        self.long.max(4 * self.columns) + 1
    }

    /// Longueur de la ligne qui ouvre `ahead`, si elle n'est pas trop longue.
    fn line(self, ahead: &[u8]) -> Option<usize> {
        let end = memchr(b'\n', &ahead[..ahead.len().min(self.long + 1)]);
        end.or_else(|| (ahead.len() <= self.long).then_some(ahead.len()))
    }

    /// Longueur d'un morceau, sans couper un caractère.
    fn piece(self, ahead: &[u8]) -> usize {
        let mut left = self.columns;
        let end = ahead.iter().position(|byte| {
            let starts_char = byte & 0xC0 != 0x80;
            let is_end = starts_char && (left == 0 || *byte == b'\n');
            left -= usize::from(starts_char && !is_end);
            is_end
        });
        end.unwrap_or(ahead.len())
    }
}

/// De quoi atteindre une rangée sans lire ce qui la précède.
pub(super) struct Index {
    cut: Cut,
    /// Nombre de rangées, rien n'étant replié.
    pub rows: usize,
    marks: Vec<Mark>,
}

/// Position dans une vue où rien n'est replié.
pub(super) struct Place {
    pub row: usize,
    /// En unités UTF-16.
    pub start: usize,
}

const FIRST: Mark = Mark {
    offset: 0,
    line: 1,
    starts_line: true,
};

impl Index {
    pub fn new(file: &mut (impl Read + Seek), cut: Cut, stop: Stop) -> io::Result<Self> {
        file.rewind()?;
        let mut rows = Rows::new(file, cut, FIRST);
        let mut index = Self {
            cut,
            rows: 0,
            marks: Vec::new(),
        };
        while let Some(start) = rows.next {
            if index.rows.is_multiple_of(STRIDE) {
                check(stop)?;
                index.marks.push(start);
            }
            rows.next()?;
            index.rows += 1;
        }
        Ok(index)
    }

    /// Lit à partir de `row`.
    pub fn rows_from<F: Read + Seek>(&self, file: F, row: usize) -> io::Result<Rows<F>> {
        let mark = (row / STRIDE).min(self.marks.len() - 1);
        let mut rows = self.rows_at(file, mark)?;
        for _ in mark * STRIDE..row {
            rows.next()?;
        }
        Ok(rows)
    }

    fn rows_at<F: Read + Seek>(&self, mut file: F, mark: usize) -> io::Result<Rows<F>> {
        let start = self.marks.get(mark).copied().unwrap_or(FIRST);
        file.seek(SeekFrom::Start(start.offset))?;
        Ok(Rows::new(file, self.cut, start))
    }

    /// Rangée qui contient l'octet `at` du fichier.
    pub fn place(&self, file: impl Read + Seek, at: u64) -> io::Result<Place> {
        let mark = self.marks.partition_point(|mark| mark.offset <= at);
        let mark = mark.saturating_sub(1);
        let mut rows = self.rows_at(file, mark)?;
        let mut row = mark * STRIDE;
        loop {
            let Some(piece) = rows.next()? else {
                return Err(io::ErrorKind::UnexpectedEof.into());
            };
            let end = piece.offset + piece.text.len() as u64;
            if at < end || at == end && piece.ends_line {
                let before = &piece.text[..usize::try_from(at - piece.offset).unwrap_or(0)];
                let start = String::from_utf8_lossy(before).encode_utf16().count();
                return Ok(Place { row, start });
            }
            row += 1;
        }
    }
}

/// Première ligne moins en retrait que celle qui suit : dans un JSON mis en forme, elle ferme le passage. Rend le
/// nombre de rangées à passer pour l'atteindre, et son numéro.
pub(super) fn closing_line(mut rows: Rows<impl Read>) -> io::Result<Option<(usize, u32)>> {
    let mut inside = None;
    let (mut count, mut first, mut indent) = (0, 0, 0);
    let mut is_blank = false;
    while let Some(piece) = rows.next()? {
        count += 1;
        if piece.starts_line {
            (first, indent, is_blank) = (count, 0, true);
        }
        // Le retrait d'une ligne coupée peut occuper plusieurs rangées.
        if is_blank {
            indent += piece.indent();
            is_blank = piece.indent() == piece.text.len() && !piece.ends_line;
        }
        if !is_blank && indent < *inside.get_or_insert(indent) {
            return Ok(Some((first, piece.line)));
        }
    }
    Ok(None)
}

/// Même réponse pour la ligne qui contient l'octet `at` du fichier.
pub(super) fn line_at(mut rows: Rows<impl Read>, at: u64) -> io::Result<Option<(usize, u32)>> {
    let (mut count, mut first) = (0, 0);
    while let Some(piece) = rows.next()? {
        count += 1;
        if piece.starts_line {
            first = count;
        }
        if at <= piece.offset + piece.text.len() as u64 {
            return Ok(Some((first, piece.line)));
        }
    }
    Ok(None)
}
