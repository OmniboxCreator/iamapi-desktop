use super::*;

fn kind(body: impl AsRef<[u8]>, content_type: Option<&str>) -> BodyKind {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("corps");
    std::fs::write(&path, body).unwrap();
    body_kind(&path, content_type).unwrap()
}

#[test]
fn a_text_is_known_by_its_type_then_by_its_start() {
    use BodyKind::*;
    for (body, content_type, expected) in [
        ("", Some("application/json"), Empty),
        ("{\"a\":1}", Some("application/json; charset=utf-8"), Json),
        ("pas du JSON", Some("Application/Problem+JSON"), Json),
        ("{\"a\":1}", None, Json),
        ("\n [1, 2]", Some("application/octet-stream"), Json),
        // Un script PHP qui n'annonce pas son JSON.
        ("{\"a\":1}", Some("text/html; charset=UTF-8"), Json),
        ("{\"a\":1}", Some("text/plain"), Json),
        ("[2026-12-24] démarrage", Some("text/plain"), Text),
        ("{\"a\":1}\n{\"a\":2}", Some("application/x-ndjson"), Text),
        ("<a/>", Some("application/soap+xml"), Xml),
        ("<svg/>", Some("image/svg+xml"), Xml),
        ("\u{feff}<?xml version='1.0'?><a/>", None, Xml),
        ("<p>a", Some("text/html"), Html),
        ("<p>a", Some("application/xhtml+xml"), Html),
        (" <!DOCTYPE HTML><p>a", None, Html),
        ("<html><p>a", Some("text/plain"), Html),
        ("a;b\n1;2", Some("text/csv"), Text),
        ("bonjour", None, Text),
        ("erreur", Some("image/png"), Text),
        ("\u{1b}[31mrouge", None, Text),
        ("a\u{1}b", Some("application/protobuf"), Binary),
        ("a\u{1}b", Some("text/plain"), Text),
        ("a\0b", Some("text/plain"), Binary),
        ("%PDF-1.7\n\0", Some("application/pdf"), Binary),
    ] {
        assert_eq!(
            kind(body, content_type),
            expected,
            "{content_type:?} {body:?}"
        );
    }
    let utf16: Vec<u8> = "\u{feff}{\"é\":1}"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(kind(&utf16, None), Json);
    // Coupé au milieu d'une valeur par la limite de lecture.
    assert_eq!(kind(format!("[\"{}\"]", "é".repeat(100_000)), None), Json);
    assert_eq!(
        kind(b"\x1f\x8b\x08\x00abc", Some("application/json")),
        Binary
    );
}

#[test]
fn an_absent_body_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let error = body_kind(&folder.path().join("absent"), None).unwrap_err();
    assert_eq!(error.code, Code::ViewFile);
}

fn png(width: u32, height: u32, frames: Option<u32>) -> Vec<u8> {
    let chunk = |kind: &[u8], data: &[u8]| {
        [&(data.len() as u32).to_be_bytes(), kind, data, &[0; 4]].concat()
    };
    let header = [
        &width.to_be_bytes()[..],
        &height.to_be_bytes(),
        &[8, 6, 0, 0, 0],
    ]
    .concat();
    let frames = frames.map(|count| chunk(b"acTL", &[&count.to_be_bytes()[..], &[0; 4]].concat()));
    [
        &b"\x89PNG\r\n\x1a\n"[..],
        &chunk(b"IHDR", &header),
        &chunk(b"tEXt", b"abc"),
        &frames.unwrap_or_default(),
        &chunk(b"IDAT", b"xx"),
    ]
    .concat()
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let size = [&[8][..], &height.to_be_bytes(), &width.to_be_bytes(), &[3]].concat();
    [
        &b"\xff\xd8\xff\xe0\x00\x04ab\xff\xff\xc4\x00\x03x\xff\xd0\xff\xc2\x00\x11"[..],
        &size,
        b"suite",
    ]
    .concat()
}

/// `frames` : place, puis taille de chaque image. La première a une table de couleurs.
fn gif(width: u16, height: u16, frames: &[[u16; 4]]) -> Vec<u8> {
    let mut gif = [
        &b"GIF89a"[..],
        &width.to_le_bytes(),
        &height.to_le_bytes(),
        &[0x81, 0, 0],
        &[0; 12],
    ]
    .concat();
    gif.extend(b"\x21\xf9\x04\x00\x00\x00\x00\x00");
    for (rank, frame) in frames.iter().enumerate() {
        gif.push(0x2c);
        frame
            .iter()
            .for_each(|value| gif.extend(value.to_le_bytes()));
        gif.extend(if rank == 0 {
            &[0x80, 0, 0, 0, 0, 0, 0][..]
        } else {
            &[0]
        });
        gif.extend(b"\x02\x03\x2c\x2c\x2c\x01\x2c\x00");
    }
    gif.push(0x3b);
    gif
}

fn webp(chunks: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut webp = b"RIFF\0\0\0\0WEBP".to_vec();
    for (kind, data) in chunks {
        webp.extend(
            [
                kind,
                &(data.len() as u32).to_le_bytes()[..],
                data,
                &[0][..data.len() % 2],
            ]
            .concat(),
        );
    }
    webp
}

/// Nom, contenu, type et points de chaque image.
fn images() -> Vec<(&'static str, Vec<u8>, &'static str, u64)> {
    let canvas = [0, 0, 0, 0, 99, 0, 0, 49, 0, 0];
    let lossy = [0, 0, 0, 0x9d, 1, 0x2a, 100, 0x40, 50, 0];
    let lossless = [0x2f, 0x63, 0x40, 0x0c, 0x00, 0];
    let animated: [(&[u8], &[u8]); 4] = [
        (b"VP8X", &canvas),
        (b"ANIM", b"abc"),
        (b"ANMF", b"a"),
        (b"ANMF", b"b"),
    ];
    let three = [[0, 0, 10, 20], [2, 2, 3, 3], [0, 0, 1, 1]];
    vec![
        ("png", png(100, 50, None), "image/png", 5000),
        ("apng", png(100, 50, Some(3)), "image/png", 15_000),
        ("jpeg", jpeg(300, 200), "image/jpeg", 60_000),
        ("gif", gif(10, 20, &three[..1]), "image/gif", 200),
        ("gif animé", gif(10, 20, &three), "image/gif", 600),
        (
            "gif qui déborde",
            gif(1, 1, &[[5, 0, 95, 20]]),
            "image/gif",
            2000,
        ),
        ("webp", webp(&[(b"VP8 ", &lossy)]), "image/webp", 5000),
        (
            "webp sans perte",
            webp(&[(b"VP8L", &lossless)]),
            "image/webp",
            5000,
        ),
        ("webp animé", webp(&animated), "image/webp", 10_000),
        (
            "webp étendu",
            webp(&[(b"VP8X", &canvas), (b"VP8 ", b"")]),
            "image/webp",
            5000,
        ),
    ]
}

#[test]
fn the_size_of_an_image_is_read_without_decoding_it() {
    for (name, image, mime, expected) in images() {
        assert_eq!(image::points(&image), Some(expected), "{name}");
        assert_eq!(image_type(&image), Some(mime), "{name}");
        assert_eq!(kind(&image, Some("text/plain")), BodyKind::Image, "{name}");
        // Coupée n'importe où : ni panique, ni boucle, ni taille inventée.
        for end in 0..image.len() {
            let points = image::points(&image[..end]);
            assert!(
                points.is_none_or(|points| points <= expected),
                "{name}, {end}"
            );
        }
    }
}

#[test]
fn an_image_too_large_to_decode_is_binary() {
    assert_eq!(kind(png(4000, 4000, None), None), BodyKind::Image);
    assert_eq!(kind(png(4000, 4001, None), None), BodyKind::Binary);
    assert_eq!(kind(png(1000, 1000, Some(256)), None), BodyKind::Binary);
    assert_eq!(
        kind(png(u32::MAX, u32::MAX, Some(u32::MAX)), None),
        BodyKind::Binary
    );
    assert_eq!(kind(gif(1000, 1000, &[[0; 4]; 17]), None), BodyKind::Binary);
    // Lourde, ou sans dimensions lisibles.
    assert_eq!(
        kind([png(1, 1, None), vec![0; 10 << 20]].concat(), None),
        BodyKind::Binary
    );
    assert_eq!(
        kind(b"\xff\xd8\xff\xd9", Some("image/jpeg")),
        BodyKind::Binary
    );
    assert_eq!(kind(b"\x89PNG\r\n\x1a\nabc", None), BodyKind::Binary);
}
