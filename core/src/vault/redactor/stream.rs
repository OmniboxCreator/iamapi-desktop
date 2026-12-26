//! Masquage au fil de l'eau : un passage est écrit dès que plus rien de ce qui peut suivre ne le change.

use super::track::Layer;
use super::{MASK, Redactor, union};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::ops::Range;

/// Octets cherchés à la fois.
const BLOCK: usize = 64 * 1024;

/// Texte en cours de masquage, voir [`Redactor::redact_to`]. Abandonné sans [`Self::finish`], il lui manque la fin.
pub struct Redacting<'r, W> {
    redactor: &'r Redactor,
    out: W,
    pub(super) layer: Layer,
    /// Octets reçus depuis la dernière recherche.
    fresh: usize,
    /// Passages trouvés dont le début n'est pas encore écrit : triés, disjoints, même bout à bout.
    spans: Vec<Range<usize>>,
    /// Place jusqu'où le texte est écrit.
    written: usize,
    /// Fin du passage en cours d'écriture. Le suivant peut encore le prolonger.
    passage: Option<usize>,
    /// Écrits de part et d'autre d'un passage, au lieu de le remplacer.
    marks: Option<[u8; 2]>,
    pub(super) block: usize,
    has_masked: bool,
}

impl<'r, W: Write> Redacting<'r, W> {
    pub(super) fn new(redactor: &'r Redactor, out: W, marks: Option<[u8; 2]>) -> Self {
        Self {
            redactor,
            out,
            layer: Layer::new(redactor.reads_base64),
            fresh: 0,
            spans: Vec::new(),
            written: 0,
            passage: None,
            marks,
            block: BLOCK,
            has_masked: false,
        }
    }

    /// Écrit la fin du texte. Rend la destination, et si au moins un passage a été masqué.
    pub fn finish(mut self) -> io::Result<(W, bool)> {
        self.end()?;
        Ok((self.out, self.has_masked))
    }

    fn end(&mut self) -> io::Result<()> {
        self.advance(true)?;
        match (self.marks, self.passage) {
            (Some([_, end]), Some(_)) => self.out.write_all(&[end]),
            _ => Ok(()),
        }
    }

    fn advance(&mut self, is_last: bool) -> io::Result<()> {
        self.fresh = 0;
        let mut found = self.layer.read(&self.redactor.matcher, is_last);
        self.spans.append(&mut found);
        let mut spans = union(std::mem::take(&mut self.spans));
        let settled = if is_last {
            self.layer.end()
        } else {
            self.layer.settled()
        };
        self.spans = spans.split_off(spans.partition_point(|span| span.start < settled));
        for span in spans {
            // Un passage qui touche le précédent le prolonge.
            let end = match self.passage.filter(|end| *end >= span.start) {
                Some(end) => end.max(span.end),
                None => {
                    self.write_to(span.start)?;
                    match self.marks {
                        Some([start, _]) => self.out.write_all(&[start])?,
                        None => self.out.write_all(MASK.as_bytes())?,
                    }
                    self.has_masked = true;
                    span.end
                }
            };
            self.passage = Some(end);
        }
        self.write_to(settled)?;
        self.layer.forget(settled);
        Ok(())
    }

    /// Écrit le texte jusqu'à `to`, passages masqués ou marqués.
    fn write_to(&mut self, to: usize) -> io::Result<()> {
        if let Some(end) = self.passage {
            let hidden = end.min(to);
            if self.marks.is_some() {
                let secret = self.layer.slice(self.written, hidden);
                self.out.write_all(secret)?;
            }
            self.written = hidden;
            if end >= to {
                return Ok(());
            }
            if let Some([_, end]) = self.marks {
                self.out.write_all(&[end])?;
            }
            self.passage = None;
        }
        self.out.write_all(self.layer.slice(self.written, to))?;
        self.written = to;
        Ok(())
    }
}

/// Peut n'accepter qu'une partie des octets, comme le permet [`Write`].
impl<W: Write> Write for Redacting<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.redactor.matcher.is_empty() {
            return self.out.write(bytes);
        }
        let taken = bytes.len().min(self.block - self.fresh);
        self.layer.text.extend_from_slice(&bytes[..taken]);
        self.fresh += taken;
        if self.fresh == self.block {
            self.advance(false)?;
        }
        Ok(taken)
    }

    /// Sans effet sur le texte retenu : la suite peut encore changer ce qu'il faut y masquer.
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Voir [`Redactor::mark`].
pub(crate) struct Marked<'r, R> {
    text: R,
    marking: Redacting<'r, VecDeque<u8>>,
    block: Vec<u8>,
    is_over: bool,
}

impl<'r, R: Read> Marked<'r, R> {
    pub(super) fn new(redactor: &'r Redactor, text: R, marks: [u8; 2]) -> Self {
        Self {
            text,
            marking: Redacting::new(redactor, VecDeque::new(), Some(marks)),
            block: vec![0; BLOCK],
            is_over: false,
        }
    }
}

impl<R: Read> Read for Marked<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.marking.out.is_empty() && !self.is_over {
            let read = self.text.read(&mut self.block)?;
            self.is_over = read == 0;
            if self.is_over {
                self.marking.end()?;
            } else {
                self.marking.write_all(&self.block[..read])?;
            }
        }
        self.marking.out.read(out)
    }
}
