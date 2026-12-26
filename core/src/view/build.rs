//! Construction d'une vue : octets reçus → texte → mise en forme → masquage → fichier privé, le tout par blocs.
//!
//! La mise en forme sait déjà où sont les secrets du texte reçu : elle n'y met aucun blanc, et le masquage, qui passe
//! en dernier et sur tout le texte, les y retrouve.

use super::decode::{Decoded, HEAD, Stop, charset, check};
use super::{BodyKind, ResponseFormat, WHOLE_BODY, WHOLE_VIEW, Wanted, unreadable};
use crate::convert::{self, Refusal, Syntax};
use crate::error::{Code, Error, Result};
use crate::vault::Redactor;
use encoding_rs::Encoding;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, Write};
use tempfile::NamedTempFile;

const BLOCK: usize = 64 * 1024;
/// Longueur du nom tiré au hasard.
const NAME_LENGTH: usize = 24;

pub(super) struct Built {
    /// Privé (0600), effacé à sa libération.
    pub file: NamedTempFile,
    pub size: u64,
    /// `None` : vue brute.
    pub syntax: Option<Syntax>,
    pub failure: Option<Error>,
    pub is_whole: bool,
    pub is_masked: bool,
}

pub(super) fn build(wanted: &Wanted, stop: Stop) -> Result<Built> {
    let failed = |error| failed(error, stop);
    let source = Source::new(wanted, stop).map_err(failed)?;
    let mut built = match (wanted.format, wanted.kind) {
        (ResponseFormat::Pretty, BodyKind::Json) => source.written(Some(Syntax::Json)),
        (ResponseFormat::Pretty, BodyKind::Xml) => source.written(Some(Syntax::Xml)),
        _ => source.written(None),
    };
    if let Err(refusal) = &built
        && let Some(failure) = source.failure(refusal).map_err(failed)?
    {
        built = source.written(None).map(|built| Built {
            failure: Some(failure),
            ..built
        });
    }
    match built {
        Ok(built) => Ok(built),
        Err(Refusal::Io(error)) => Err(failed(error)),
        // Déjà traités : une vue brute n'est jamais refusée.
        Err(Refusal::Syntax(_) | Refusal::TooLarge) => Err(Error::new(Code::ViewFile, [])),
    }
}

/// `view.cancelled` si `stop` le dit : l'erreur de lecture en vient.
pub(super) fn failed(error: io::Error, stop: Stop) -> Error {
    if stop() {
        return Error::new(Code::ViewCancelled, []);
    }
    unreadable(error)
}

struct Source<'w> {
    wanted: &'w Wanted<'w>,
    size: u64,
    charset: &'static Encoding,
    /// Remplace celui de `wanted` quand `charset` demande de chercher plus.
    redactor: Option<Redactor>,
    stop: Stop<'w>,
}

impl<'w> Source<'w> {
    fn new(wanted: &'w Wanted<'w>, stop: Stop<'w>) -> io::Result<Self> {
        let body = File::open(wanted.body)?;
        let size = body.metadata()?.len();
        let mut start = Vec::new();
        body.take(HEAD as u64).read_to_end(&mut start)?;
        let charset = charset(wanted.content_type, &start);
        Ok(Self {
            wanted,
            size,
            charset,
            redactor: wanted
                .redactor
                .and_then(|redactor| redactor.for_charset(charset)),
            stop,
        })
    }

    fn text(&self) -> io::Result<Decoded<'w, File>> {
        let body = File::open(self.wanted.body)?;
        Ok(Decoded::new(body, self.charset, self.stop))
    }

    fn written(&self, syntax: Option<Syntax>) -> std::result::Result<Built, Refusal> {
        let nothing = Redactor::new([]);
        let redactor = self.redactor.as_ref().or(self.wanted.redactor);
        let redactor = redactor.unwrap_or(&nothing);
        let file = tempfile::Builder::new()
            .prefix("")
            .rand_bytes(NAME_LENGTH)
            .tempfile_in(self.wanted.folder)?;
        let stop = self.stop;
        let out = BufWriter::with_capacity(BLOCK, Stoppable { inner: file, stop });
        let mut masking = redactor.redact_to(out);
        match syntax {
            Some(syntax) => {
                let max = convert::max_size(self.size);
                let marked = || Ok(redactor.mark(self.text()?, convert::KEPT));
                convert::write(syntax, marked, &[], max, &mut masking)?;
            }
            None => {
                io::copy(&mut self.text()?, &mut masking)?;
            }
        }
        let (out, is_masked) = masking.finish()?;
        let out = out.into_inner().map_err(io::IntoInnerError::into_error)?;
        let file = out.inner;
        let size = file.as_file().metadata()?.len();
        let mut built = Built {
            file,
            size,
            syntax,
            failure: None,
            is_whole: false,
            is_masked,
        };
        built.is_whole =
            self.size <= WHOLE_BODY && size <= WHOLE_VIEW && built.has_short_lines()?;
        Ok(built)
    }

    /// Ce qu'il faut dire à l'utilisateur, si c'est le texte qui ne convient pas.
    fn failure(&self, refusal: &Refusal) -> io::Result<Option<Error>> {
        Ok(match refusal {
            Refusal::Syntax(fault) => {
                let place = convert::place(self.text()?, fault.at)?;
                Some(convert::syntax_error(place, fault.expected))
            }
            Refusal::TooLarge => Some(convert::too_large(convert::max_size(self.size))),
            Refusal::Io(_) => None,
        })
    }
}

impl Built {
    /// Pour une petite vue seulement : la lit en entier.
    fn has_short_lines(&mut self) -> io::Result<bool> {
        let mut text = Vec::new();
        self.file.rewind()?;
        self.file.read_to_end(&mut text)?;
        let mut lines = text.split(|byte| *byte == b'\n');
        Ok(lines.all(|line| line.len() as u64 <= WHOLE_BODY))
    }
}

/// Fichier dont `stop` interrompt l'emploi. À l'écriture aussi : 64 Kio lus peuvent en faire écrire des centaines de Mo.
pub(super) struct Stoppable<'s, F> {
    pub inner: F,
    pub stop: Stop<'s>,
}

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        check(self.stop)?;
        self.inner.read(bytes)
    }
}

impl<W: Write> Write for Stoppable<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        check(self.stop)?;
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
