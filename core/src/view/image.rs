//! Dimensions et nombre d'images d'un fichier, lus dans ses en-têtes, sans rien décoder.

/// Type d'une image que l'interface sait montrer, d'après ses premiers octets et jamais d'après ce qu'on en dit.
pub fn image_type(start: &[u8]) -> Option<&'static str> {
    match start {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// Points à décoder, toutes images comprises. `None` si le fichier est coupé avant de le dire, ou abîmé.
pub(super) fn points(image: &[u8]) -> Option<u64> {
    let (width, height, count) = match image_type(image)? {
        "image/png" => png(image)?,
        "image/jpeg" => jpeg(image)?,
        "image/gif" => gif(image)?,
        _ => webp(image)?,
    };
    width.checked_mul(height)?.checked_mul(count.max(1))
}

type Size = (u64, u64, u64);

fn big(bytes: &[u8], at: usize, count: usize) -> Option<u64> {
    let bytes = bytes.get(at..at.checked_add(count)?)?;
    Some(
        bytes
            .iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

fn little(bytes: &[u8], at: usize, count: usize) -> Option<u64> {
    let bytes = bytes.get(at..at.checked_add(count)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

/// `at`, puis `size` octets et `more`.
fn after(at: usize, size: u64, more: usize) -> Option<usize> {
    at.checked_add(usize::try_from(size).ok()?)?
        .checked_add(more)
}

fn png(image: &[u8]) -> Option<Size> {
    if image.get(12..16)? != b"IHDR" {
        return None;
    }
    let mut count = 1;
    let mut at = 8;
    // Une animation s'annonce avant la première image.
    while let Some(kind) = image.get(at + 4..at + 8).filter(|kind| *kind != b"IDAT") {
        if kind == b"acTL" {
            count = big(image, at + 8, 4)?;
        }
        at = after(at, big(image, at, 4)?, 12)?;
    }
    Some((big(image, 16, 4)?, big(image, 20, 4)?, count))
}

fn jpeg(image: &[u8]) -> Option<Size> {
    let mut at = 2;
    loop {
        if *image.get(at)? != 0xff {
            return None;
        }
        match *image.get(at + 1)? {
            // Bourrage, puis marques sans contenu.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            // Fin, ou données, avant toute dimension.
            0xd9 | 0xda => return None,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Some((big(image, at + 7, 2)?, big(image, at + 5, 2)?, 1));
            }
            _ => at = after(at, big(image, at + 2, 2)?, 2)?,
        }
    }
}

fn gif(image: &[u8]) -> Option<Size> {
    // Octets d'une table de couleurs, d'après les réglages qui l'annoncent.
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    };
    let (mut width, mut height, mut count) = (little(image, 6, 2)?, little(image, 8, 2)?, 0);
    let mut at = 13 + table(*image.get(10)?);
    while let Some(block) = image.get(at) {
        at = match block {
            0x21 => at + 2,
            0x2c => {
                // Une image peut déborder du cadre annoncé, que certains décodeurs agrandissent alors.
                let edge = |at| Some(little(image, at, 2)? + little(image, at + 4, 2)?);
                let (Some(right), Some(bottom), Some(flags)) =
                    (edge(at + 1), edge(at + 3), image.get(at + 9))
                else {
                    break;
                };
                (width, height, count) = (width.max(right), height.max(bottom), count + 1);
                at + 11 + table(*flags)
            }
            _ => break,
        };
        while let Some(size) = image.get(at) {
            at += 1 + usize::from(*size);
            if *size == 0 {
                break;
            }
        }
    }
    Some((width, height, count))
}

fn webp(image: &[u8]) -> Option<Size> {
    let mut canvas = None;
    let mut count = 0;
    let mut at = 12;
    while let Some(kind) = image.get(at..at + 4) {
        let data = at + 8;
        let dimension = |at| little(image, at, 2).map(|value| value & 0x3fff);
        match kind {
            b"VP8X" => {
                canvas = Some((
                    little(image, data + 4, 3)? + 1,
                    little(image, data + 7, 3)? + 1,
                ));
            }
            b"ANMF" => count += 1,
            b"VP8 " if canvas.is_none() => {
                return Some((dimension(data + 6)?, dimension(data + 8)?, 1));
            }
            b"VP8L" if canvas.is_none() => {
                let bits = little(image, data + 1, 4)?;
                return Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1, 1));
            }
            _ => {}
        }
        let size = little(image, at + 4, 4)?;
        at = after(data, size + size % 2, 0)?;
    }
    canvas.map(|(width, height)| (width, height, count))
}
