//! En-têtes et corps d'un envoi, pour un rapport qui les demande. Un corps est masqué en entier, puis coupé : à cheval sur la coupe, un
//! secret ne se reconnaîtrait plus.

use crate::console::Console;
use iamapi_core::net::Exchange;
use iamapi_core::request::{Body, Chunk, header_text};
use iamapi_core::series::{Details, report};
use iamapi_core::view::{BodyKind, ResponseFormat, View, Wanted, body_kind};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Octets d'un corps.
const MAX_BODY: usize = 64 << 10;
/// Ce qui est relu d'un corps envoyé : un fichier joint peut peser des gigaoctets.
const MAX_SENT: u64 = 1 << 20;
const MASK: &str = "•••";

/// Place des en-têtes et des corps de toutes les requêtes : au-delà, celles d'après n'ont que leur ligne.
pub struct Room {
    used: AtomicUsize,
    max: usize,
}

impl Room {
    pub fn new(max: usize) -> Self {
        let used = AtomicUsize::new(0);
        Self { used, max }
    }

    pub fn hold(&self, details: impl FnOnce() -> Details) -> Details {
        if self.used.load(Ordering::Relaxed) >= self.max {
            return Details::unkept();
        }
        let details = details();
        self.used.fetch_add(size(&details), Ordering::Relaxed);
        details
    }
}

fn size(details: &Details) -> usize {
    let headers = details.sent_headers.iter().chain(&details.headers);
    let headers = headers.map(|(name, value)| name.len() + value.len());
    let bodies = [&details.sent_body, &details.body];
    headers.sum::<usize>() + bodies.into_iter().flatten().map(String::len).sum::<usize>()
}

pub fn of(body: &Body, exchange: &Exchange, console: &Console) -> Details {
    let head = &exchange.response.head;
    let received = &exchange.response.body;
    let sent = exchange.hops.last();
    let sent = sent.map(|last| &*last.request.headers).unwrap_or_default();
    let sent_headers = sent.iter().map(|header| {
        let value = match header.sensitive {
            true => MASK.to_owned(),
            false => console.masked(&header.value),
        };
        (header.name.clone(), value)
    });
    let headers = head.headers.iter().map(|(name, value)| {
        // Un cookie vaut une authentification.
        let value = match &**name {
            "set-cookie" => MASK.to_owned(),
            _ => console.masked(&header_text(value)),
        };
        (name.clone(), value)
    });
    let is_type = |name: &str| name.eq_ignore_ascii_case("content-type");
    let sent_type = sent.iter().find(|header| is_type(&header.name));
    let sent_type = sent_type.map(|header| &*header.value);
    let folder = received.path.parent().unwrap_or(Path::new("."));
    // Le disque est plein, ou un fichier joint a disparu : à ne pas confondre avec un corps vide ou illisible en texte.
    let unread = |_| (Some(report::unread(console.lang())), false);
    let (sent_body, is_sent_cut) =
        sent_text(body, sent_type, folder, console).unwrap_or_else(unread);
    let received_type = received.content_type.as_deref();
    let read = masked(&received.path, received_type, folder, console);
    let (body, is_cut) = read.unwrap_or_else(unread);
    Details {
        sent_headers: sent_headers.collect(),
        sent_body: sent_body.filter(|text| !text.is_empty()),
        headers: headers.collect(),
        body,
        is_cut: is_cut || is_sent_cut,
    }
}

/// Écrit d'abord dans un fichier : un corps envoyé se lit ensuite comme un corps reçu.
fn sent_text(
    body: &Body,
    content_type: Option<&str>,
    folder: &Path,
    console: &Console,
) -> io::Result<(Option<String>, bool)> {
    let mut copy = tempfile::NamedTempFile::new_in(folder)?;
    let mut left = MAX_SENT;
    for chunk in body.chunks() {
        left -= match chunk {
            Chunk::Bytes(bytes) => io::copy(&mut bytes.take(left), &mut copy)?,
            Chunk::File(file) => io::copy(&mut File::open(file.path)?.take(left), &mut copy)?,
        };
    }
    copy.flush()?;
    let (text, is_cut) = masked(copy.path(), content_type, folder, console)?;
    Ok((text, is_cut || left == 0))
}

/// Le début de ce corps, et s'il en manque. `None` : ce n'est pas du texte.
fn masked(
    body: &Path,
    content_type: Option<&str>,
    folder: &Path,
    console: &Console,
) -> io::Result<(Option<String>, bool)> {
    let kind = body_kind(body, content_type).map_err(io::Error::other)?;
    if matches!(kind, BodyKind::Image | BodyKind::Binary) {
        return Ok((None, false));
    }
    let view = console.masking(|redactor| {
        let wanted = Wanted {
            body,
            content_type,
            kind,
            format: ResponseFormat::Raw,
            columns: 400,
            redactor: Some(redactor),
            folder,
        };
        View::build(&wanted, &AtomicBool::new(false))
    });
    let view = view.map_err(io::Error::other)?;
    let mut start = Vec::new();
    let limit = MAX_BODY as u64;
    File::open(view.path())?
        .take(limit)
        .read_to_end(&mut start)?;
    let is_cut = std::fs::metadata(view.path())?.len() > limit;
    // Un caractère coupé en deux n'est pas gardé.
    let whole = start.utf8_chunks().next().map_or("", |chunk| chunk.valid());
    Ok((Some(whole.to_owned()), is_cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_after_the_room_is_full_is_told_as_missing() {
        let details = || Details {
            sent_headers: vec![("a".into(), "bcd".into())],
            sent_body: Some("ef".into()),
            headers: vec![("g".into(), "h".into())],
            body: None,
            is_cut: false,
        };
        let room = Room::new(9);
        for expected in [details(), details(), Details::unkept()] {
            assert_eq!(room.hold(details), expected);
        }
    }
}
