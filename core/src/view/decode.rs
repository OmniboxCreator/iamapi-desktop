//! Des octets reçus au texte, par blocs.

use encoding_rs::{Decoder, Encoding, UTF_8, UTF_16BE, UTF_16LE};
use memchr::{memchr, memmem};
use std::io::{self, Read};

const BLOCK: usize = 64 * 1024;
/// Octets où se cherchent la marque d'ordre et le prologue XML.
pub(super) const HEAD: usize = 1024;

/// Vrai si la construction doit s'interrompre. Consultée à chaque bloc lu ou écrit : les tests en choisissent un.
pub(super) type Stop<'s> = &'s dyn Fn() -> bool;

/// Jeu de caractères : celui que le serveur annonce, sinon celui que désigne la marque d'ordre, sinon celui du prologue
/// XML, sinon UTF-8. `start` : au moins [`HEAD`] octets, ou tout le corps.
pub(crate) fn charset(content_type: Option<&str>, start: &[u8]) -> &'static Encoding {
    let marked = Encoding::for_bom(start).map(|(encoding, _)| encoding);
    let announced = content_type.and_then(|content_type| {
        content_type.split(';').skip(1).find_map(|param| {
            let (name, value) = param.split_once('=')?;
            let is_charset = name.trim().eq_ignore_ascii_case("charset");
            let label = value.trim().trim_matches(['"', '\'']);
            is_charset.then(|| Encoding::for_label_no_replacement(label.as_bytes()))?
        })
    });
    match (announced, marked) {
        // « utf-16 » ne dit pas l'ordre des octets : la marque le donne.
        (Some(announced), Some(marked)) if announced == UTF_16LE && marked == UTF_16BE => marked,
        (announced, marked) => {
            let known = announced.or(marked).or_else(|| declared(start));
            known.unwrap_or(UTF_8)
        }
    }
}

/// Celui de `<?xml version="1.0" encoding="ISO-8859-1"?>`.
fn declared(start: &[u8]) -> Option<&'static Encoding> {
    let start = &start[..start.len().min(HEAD)];
    let prolog = start.trim_ascii_start().strip_prefix(b"<?xml")?;
    let prolog = std::str::from_utf8(&prolog[..memmem::find(prolog, b"?>")?]).ok()?;
    let value = prolog.split_once("encoding")?.1.trim_start();
    let value = value.strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let label = value[1..].split(quote).next()?;
    let declared = Encoding::for_label_no_replacement(label.as_bytes())?;
    // Ce prologue vient d'être lu en ASCII : le texte n'est pas en UTF-16, quoi qu'il en dise.
    (![UTF_16LE, UTF_16BE].contains(&declared)).then_some(declared)
}

/// Texte en UTF-8, sans marque de début. Un octet invalide devient `U+FFFD`, et toute fin de ligne `\n` : c'est ainsi
/// que l'éditeur compte les lignes, `\r` seul compris. Avant le masquage : après, un secret pourrait reparaître.
pub(super) struct Decoded<'s, R> {
    reader: R,
    decoder: Decoder,
    raw: Vec<u8>,
    raw_at: usize,
    raw_end: usize,
    text: Vec<u8>,
    at: usize,
    end: usize,
    /// Le dernier caractère décodé était un `\r`.
    follows_return: bool,
    is_over: bool,
    stop: Stop<'s>,
}

impl<'s, R: Read> Decoded<'s, R> {
    pub fn new(reader: R, charset: &'static Encoding, stop: Stop<'s>) -> Self {
        Self {
            reader,
            decoder: charset.new_decoder_with_bom_removal(),
            raw: vec![0; BLOCK],
            raw_at: 0,
            raw_end: 0,
            text: vec![0; BLOCK],
            at: 0,
            end: 0,
            follows_return: false,
            is_over: false,
            stop,
        }
    }

    /// Décode un bloc de plus. `end` reste nul à la fin du texte.
    fn fill(&mut self) -> io::Result<()> {
        (self.at, self.end) = (0, 0);
        while self.end == 0 && !self.is_over {
            check(self.stop)?;
            if self.raw_at == self.raw_end {
                self.raw_at = 0;
                self.raw_end = self.reader.read(&mut self.raw)?;
            }
            let is_last = self.raw_end == 0;
            let raw = &self.raw[self.raw_at..self.raw_end];
            let (result, read, written, _) =
                self.decoder.decode_to_utf8(raw, &mut self.text, is_last);
            self.raw_at += read;
            self.end = self.end_lines(written);
            // Un décodeur qui a rendu sa fin ne doit plus être appelé.
            self.is_over = is_last && result == encoding_rs::CoderResult::InputEmpty;
        }
        Ok(())
    }

    /// Ramène à `\n` les fins de ligne de `text[..end]`. Rend la nouvelle fin.
    fn end_lines(&mut self, end: usize) -> usize {
        let (mut read, mut to) = (0, 0);
        while read < end {
            if self.follows_return && self.text[read] == b'\n' {
                read += 1;
            }
            let line = memchr(b'\r', &self.text[read..end]);
            let next = line.map_or(end, |length| read + length);
            self.text.copy_within(read..next, to);
            to += next - read;
            read = next;
            self.follows_return = line.is_some();
            if line.is_some() {
                self.text[to] = b'\n';
                to += 1;
                read += 1;
            }
        }
        to
    }
}

/// Erreur si la construction doit s'interrompre.
pub(super) fn check(stop: Stop) -> io::Result<()> {
    if stop() {
        return Err(io::Error::other("construction interrompue"));
    }
    Ok(())
}

impl<R: Read> Read for Decoded<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at == self.end {
            self.fill()?;
        }
        let read = (&self.text[self.at..self.end]).read(out)?;
        self.at += read;
        Ok(read)
    }
}
