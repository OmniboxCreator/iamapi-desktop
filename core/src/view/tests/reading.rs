//! Du fichier reçu aux rangées.

use super::*;
use proptest::prelude::*;

#[test]
fn the_charset_is_the_announced_one_then_the_marked_one_then_utf_8() {
    let utf16 = |bytes: fn(u16) -> [u8; 2]| -> Vec<u8> {
        "\u{feff}é€".encode_utf16().flat_map(bytes).collect()
    };
    let (le, be) = (utf16(u16::to_le_bytes), utf16(u16::to_be_bytes));
    for (body, content_type, expected) in [
        (
            &b"\xe9\x80"[..],
            Some("text/plain; charset=ISO-8859-1"),
            "é€",
        ),
        (
            b"\xe9\x80",
            Some("text/plain;Charset = \"windows-1252\" ; x=y"),
            "é€",
        ),
        (b"\xa4", Some("text/plain; charset=iso-8859-15"), "€"),
        (b"\xe9", Some("text/plain; charset=inconnu"), "\u{fffd}"),
        (b"\xe9", None, "\u{fffd}"),
        ("é€".as_bytes(), Some("application/json"), "é€"),
        ("\u{feff}é€".as_bytes(), None, "é€"),
        (&le, None, "é€"),
        (&be, None, "é€"),
        (&be, Some("text/plain; charset=utf-16"), "é€"),
        (&le[2..], Some("text/plain; charset=utf-16le"), "é€"),
        (b"a\xff\xc3b\xe2\x82", None, "a\u{fffd}\u{fffd}b\u{fffd}"),
    ] {
        let mut shown = show_as(body, content_type, RAW, None);
        assert_eq!(shown.text(), expected, "{content_type:?} {body:x?}");
    }
}

/// Un vieux service SOAP annonce `text/xml` sans jeu de caractères, et l'écrit dans le prologue.
#[test]
fn the_charset_of_an_xml_prolog_is_read_when_nothing_else_gives_one() {
    let prolog = |start: &str, end: &[u8]| [start.as_bytes(), b"<a>\xa4</a>", end].concat();
    let latin9 = r#"<?xml version="1.0" encoding="ISO-8859-15"?>"#;
    let marked = "\u{feff}<?xml version=\"1.0\" encoding=\"ISO-8859-15\"?><a>é</a>";
    let filler = format!(
        "<?xml version='1.0'{}encoding='iso-8859-15'?>",
        " ".repeat(2000)
    );
    for (body, content_type, expected) in [
        (prolog(latin9, b""), None, "€"),
        (prolog(latin9, b""), Some("text/xml"), "€"),
        (
            prolog(
                "\r\n<?xml version='1.0' encoding = 'iso-8859-15' standalone='yes'?>",
                b"",
            ),
            None,
            "€",
        ),
        // Le serveur, puis la marque d'ordre, l'emportent.
        (
            prolog(latin9, b""),
            Some("text/xml; charset=iso-8859-1"),
            "¤",
        ),
        (marked.as_bytes().to_vec(), None, "é"),
        // Lu en ASCII, ce prologue n'est pas en UTF-16. Un nom inconnu, ou hors du prologue, ne dit rien.
        (
            prolog("<?xml version='1.0' encoding='utf-16'?>", b""),
            None,
            "\u{fffd}",
        ),
        (
            prolog("<?xml version='1.0' encoding='inconnu'?>", b""),
            None,
            "\u{fffd}",
        ),
        (
            prolog("<?xml version='1.0'?>", b"<b encoding='iso-8859-15'/>"),
            None,
            "\u{fffd}",
        ),
        (prolog("<b encoding='iso-8859-15'/>", b""), None, "\u{fffd}"),
        (prolog(&filler, b""), None, "\u{fffd}"),
    ] {
        let mut shown = show_as(&body, content_type, XML, None);
        assert!(
            shown.text().contains(&format!("<a>{expected}</a>")),
            "{content_type:?} {}",
            shown.text()
        );
    }
}

/// Le masquage suit le jeu de caractères du prologue comme celui que le serveur annonce.
#[test]
fn a_secret_is_masked_in_the_charset_of_the_xml_prolog() {
    let secret = "пароль-S3cret-2026";
    for (label, charset) in [
        ("windows-1251", encoding_rs::WINDOWS_1251),
        ("koi8-r", encoding_rs::KOI8_R),
    ] {
        let text = format!("<?xml version=\"1.0\" encoding=\"{label}\"?><r><k>{secret}</k></r>");
        let body = charset.encode(&text).0;
        for how in [XML, RAW] {
            let mut shown = show_as(&body, Some("text/xml"), how, Some(&redactor(&[secret])));
            let masked = shown.text();
            assert!(
                shown.summary().masked && masked.contains("<k>•••</k>"),
                "{label} : {masked}"
            );
            let mut revealed = show_as(&body, Some("text/xml"), how, None);
            assert!(revealed.text().contains(secret), "{label}");
        }
    }
}

/// Un caractère, un secret ou une fin de ligne à cheval sur deux blocs de lecture.
#[test]
fn a_block_boundary_changes_nothing() {
    for before in 65_530..65_540 {
        let start = "a".repeat(before);
        let mut shown = masked(
            format!("{start}é€𝄞\r\nmot%64epasse\rfin"),
            RAW,
            &["motdepasse"],
        );
        assert_eq!(shown.text(), format!("{start}é€𝄞\n•••\nfin"));
        // Sans secret, chaque bloc décodé est écrit tel quel.
        let mut shown = show(format!("{start}\r\nb\r\r\nc"), RAW);
        assert_eq!(shown.text(), format!("{start}\nb\n\nc"), "{before}");
    }
}

#[test]
fn a_pretty_view_has_one_row_per_line() {
    let mut shown = show(r#"{"a":[1.0,{}],"b":"é"}"#, JSON);
    let rows = shown.all();
    let texts: Vec<_> = rows
        .iter()
        .map(|row| (row.line, row.text.as_str(), row.fold))
        .collect();
    let open = Some(Fold::Open);
    assert_eq!(
        texts,
        [
            (1, "{", open),
            (2, "  \"a\": [", open),
            (3, "    1.0,", None),
            (4, "    {}", None),
            (5, "  ],", None),
            (6, "  \"b\": \"é\"", None),
            (7, "}", None)
        ]
    );
    let summary = shown.summary();
    assert_eq!(
        (summary.format, summary.rows, summary.whole, summary.masked),
        (ResponseFormat::Pretty, 7, true, false)
    );
    assert!(summary.failure.is_none());
}

#[test]
fn a_refused_format_gives_the_raw_view_and_the_reason() {
    let body = "{\"é\": 1,\n \"clé-s3cr3t\": 2,}";
    let mut shown = masked(body, JSON, &["clé-s3cr3t"]);
    let summary = shown.summary();
    assert_eq!(
        (summary.format, summary.masked),
        (ResponseFormat::Raw, true)
    );
    let failure = summary.failure.unwrap();
    assert_eq!(
        failure.to_string(),
        "convert.syntax column=17 expected=no_comma line=2"
    );
    assert_eq!(shown.texts(), ["{\"é\": 1,", " \"•••\": 2,}"]);

    let mut shown = show("[".repeat(3_000) + &"]".repeat(3_000), JSON);
    assert_eq!(shown.summary().failure.unwrap().code, Code::ConvertTooLarge);
    assert_eq!(shown.text().len(), 6_000);

    // Rien à mettre en forme : ce n'est pas un refus.
    let summary = show("<p>a", (BodyKind::Html, ResponseFormat::Pretty)).summary();
    assert!(summary.format == ResponseFormat::Raw && summary.failure.is_none());
}

/// D-SEC-04 : la sentinelle n'est ni dans une rangée, ni dans la copie, ni dans le fichier, et ne se cherche pas.
#[test]
fn a_masked_view_never_holds_the_secret() {
    let secret = "motdepassé-S3cret";
    let latin: Vec<u8> = secret.chars().map(|c| u8::try_from(c).unwrap()).collect();
    let bodies = [
        (
            format!("{{\"a\":[\"{secret}\",\"motdepass\\u00e9-S3cret\"]}}").into_bytes(),
            None,
        ),
        (
            [b"{\"a\":\"", &latin[..], b"\"}"].concat(),
            Some("application/json; charset=iso-8859-1"),
        ),
        // Jeu de caractères pas annoncé, ou mal.
        ([b"{\"a\":\"", &latin[..], b"\"}"].concat(), None),
        (
            format!("{{\"a\":\"{secret}\"}}").into_bytes(),
            Some("application/json; charset=iso-8859-1"),
        ),
    ];
    for (body, content_type) in bodies {
        for how in [JSON, RAW] {
            let mut shown = show_as(&body, content_type, how, Some(&redactor(&[secret])));
            assert!(shown.summary().masked);
            let file = std::fs::read_to_string(shown.path()).unwrap();
            assert_eq!(shown.text(), file);
            assert!(file.contains("•••") && !file.contains("S3cret"), "{file}");
            assert_eq!(shown.search("s3cret", 0).unwrap(), None);
            let mut revealed = show_as(&body, content_type, how, None);
            assert!(!revealed.summary().masked && revealed.text().contains("S3cret"));
        }
    }
}

/// Ramener toutes les fins de ligne à une seule ne doit pas refaire un secret que le masquage n'avait pas reconnu.
#[test]
fn a_secret_of_several_lines_does_not_reappear() {
    let lines = [
        "-----BEGIN KEY-----",
        "MIIEvQIBADANBgkqhkiG9w0B",
        "-----END KEY-----",
    ];
    let ends = ["\n", "\r\n", "\r"];
    for secret in ends.map(|end| lines.join(end)) {
        // Fins mélangées comprises.
        let texts = ends.map(|end| lines.join(end)).into_iter();
        for text in texts.chain([lines.join("\r\n").replacen("\r\n", "\n", 1)]) {
            for (body, how) in [
                (format!("x {text} y"), RAW),
                (format!("<r><k>{text}</k><n/></r>"), XML),
            ] {
                let mut shown = masked(body, how, &[&secret]);
                let (is_masked, text) = (shown.summary().masked, shown.text());
                assert!(is_masked && text.contains("•••"), "{secret:?} : {text}");
                assert!(!text.contains("MIIEvQ") && !text.contains("KEY"), "{text}");
                assert_eq!(shown.search("miievq", 0).unwrap(), None);
            }
        }
        for text in ends.map(|end| lines.join(end)) {
            let mut shown = masked(
                serde_json::json!({ "k": text }).to_string(),
                JSON,
                &[&secret],
            );
            assert_eq!(shown.text(), "{\n  \"k\": \"•••\"\n}");
        }
    }
}

/// Un secret fait de JSON ou de XML : la mise en forme ne doit pas l'éclater avant le masquage.
#[test]
fn a_secret_made_of_markup_stays_masked_once_laid_out() {
    for (body, how, secret, expected) in [
        (
            r#"{"echo":{"user":"svc","password":"hunter2-prod"},"n":1}"#,
            JSON,
            r#"{"user":"svc","password":"hunter2-prod"}"#,
            "{\n  \"echo\": •••,\n  \"n\": 1\n}",
        ),
        (
            "[[174,47,154,16,202],2]",
            JSON,
            "[174,47,154,16,202]",
            "[\n  •••,\n  2\n]",
        ),
        (
            "[174, 47, 154, 16]",
            JSON,
            "47, 154",
            "[\n  174,\n  •••,\n  16\n]",
        ),
        // Sans être une valeur entière : la syntaxe reste celle du texte reçu.
        (
            "{\"a\":\"abc\",\"d\" : 1}",
            JSON,
            "abc\",\"d\" :",
            "{\n  \"a\": \"••• 1\n}",
        ),
        ("[ [ ] ,{ }]", JSON, "[ ] ,{ }", "[\n  •••\n]"),
        (
            "<r><user>svc</user><password>hunter2-prod</password><b/></r>",
            XML,
            "<user>svc</user><password>hunter2-prod</password>",
            "<r>\n  •••\n  <b/>\n</r>",
        ),
        (
            "<r><a  x = \"1\"   y=\"2\" ><b/></a ></r>",
            XML,
            "x = \"1\"   y=\"2\" ><b/></a >",
            "<r>\n  <a •••\n</r>",
        ),
    ] {
        let mut shown = masked(body, how, &[secret]);
        assert_eq!(shown.text(), expected);
        assert!(shown.summary().masked && shown.summary().failure.is_none());
    }
    // Compact dans la réponse, sur plusieurs lignes au coffre : c'est la vue mise en forme qui le montrerait.
    let mut shown = masked("{\"a\":[1,2]}", JSON, &["[\n    1,\n    2\n  ]"]);
    assert_eq!(shown.text(), "{\n  \"a\": •••\n}");
}

/// En XML, `&` et `<` d'un secret sont toujours des entités.
#[test]
fn a_secret_written_with_entities_is_masked_in_markup() {
    for (secret, written) in [
        ("P&ssw0rd-2026", "P&amp;ssw0rd-2026"),
        ("Tr0ub4dor<3&co", "Tr0ub4dor&lt;3&amp;co"),
        ("l'\"ete\"-2026", "l&#39;&quot;ete&quot;-2026"),
        ("été-Prod-2026", "&#233;t&#xE9;-Prod-2026"),
        ("été-Prod-2026", "&eacute;t&eacute;-Prod-2026"),
    ] {
        let body = format!("<r><p a=\"{written}\">{written}</p></r>");
        let html = (BodyKind::Html, ResponseFormat::Pretty);
        for (how, expected) in [
            (XML, "<r>\n  <p a=\"•••\">•••</p>\n</r>"),
            (html, "<r><p a=\"•••\">•••</p></r>"),
        ] {
            assert_eq!(masked(&body, how, &[secret]).text(), expected, "{written}");
        }
    }
}

/// Le serveur écrit en UTF-8 et annonce autre chose.
#[test]
fn a_secret_read_in_a_wrongly_announced_charset_is_masked() {
    let secret = "mère€-S3cret-2026";
    let redactor = redactor(&[secret]);
    let body = format!("{{\"a\":\"{secret}\"}}");
    for charset in [
        "iso-8859-1",
        "iso-8859-15",
        "iso-8859-2",
        "macintosh",
        "gbk",
    ] {
        let content_type = format!("application/json; charset={charset}");
        for how in [JSON, RAW] {
            let mut shown = show_as(&body, Some(&content_type), how, Some(&redactor));
            let text = shown.text();
            assert!(
                shown.summary().masked && !text.contains("S3cret"),
                "{charset} : {text}"
            );
        }
        let mut revealed = show_as(&body, Some(&content_type), RAW, None);
        assert!(revealed.text().contains("S3cret"), "{charset}");
    }
}

/// Le dernier accent du secret forme un seul caractère avec ce qui le suit, même sans jeu de caractères annoncé.
#[test]
fn a_secret_whose_edge_is_read_with_its_neighbour_is_masked() {
    let western = |text: &str| encoding_rs::WINDOWS_1252.encode(text).0.into_owned();
    for (charset, secret, body, revealed, expected) in [
        (
            "; charset=shift_jis",
            "ça-S3cret-ôÉ",
            "x ça-S3cret-ôÉ}".as_bytes().to_vec(),
            "x ﾃｧa-S3cret-ﾃｴﾃ厭",
            "x •••",
        ),
        (
            "; charset=gbk",
            "S3cret-2026-é",
            western("x éS3cret-2026-é}"),
            "x 镾3cret-2026-閩",
            "x •••",
        ),
        (
            "",
            "S3cret-2026-é",
            western("«\u{a0}S3cret-2026-é\u{a0}»."),
            "\u{fffd}\u{fffd}S3cret-2026-頻.",
            "\u{fffd}\u{fffd}•••.",
        ),
    ] {
        let content_type = format!("text/plain{charset}");
        let show = |redactor| show_as(&body, Some(&content_type), RAW, redactor).text();
        assert_eq!(show(None), revealed);
        assert_eq!(show(Some(&redactor(&[secret]))), expected);
    }
}

#[test]
fn every_line_ending_counts_once() {
    let mut shown = show("a\r\nb\rc\n\r\n\rd\n", RAW);
    let rows = shown.all();
    let lines: Vec<_> = rows
        .iter()
        .map(|row| (row.line, row.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (1, "a"),
            (2, "b"),
            (3, "c"),
            (4, ""),
            (5, ""),
            (6, "d"),
            (7, "")
        ]
    );
    assert_eq!(show("", RAW).texts(), [""]);
    // La ligne d'un défaut est celle que montre la vue brute.
    let mut shown = show("{\r  \"a\": 1,\r\n  \"b\": 2,\r}", JSON);
    let failure = shown.summary().failure.unwrap();
    assert_eq!(
        failure.to_string(),
        "convert.syntax column=9 expected=no_comma line=3"
    );
    assert_eq!(shown.texts()[2], "  \"b\": 2,");
}

/// Au-delà de 100 Ko, l'interface n'a plus qu'une portion : une longue ligne est coupée.
#[test]
fn a_view_is_whole_up_to_the_thresholds() {
    let line = "é𝄞a".repeat(200);
    let small = format!("{line}\ncourt");
    assert_eq!(show(&small, RAW).texts(), [line.as_str(), "court"]);

    let text = |size: usize| "a\n".repeat(size / 2);
    assert!(show(text(100_000), RAW).summary().whole);
    assert!(!show(text(100_002), RAW).summary().whole);
    assert!(show("a".repeat(100_000), RAW).summary().whole);
    // Une ligne permise dans les octets reçus peut doubler une fois décodée.
    for (size, is_whole) in [(50_000, true), (50_001, false)] {
        let body = vec![0xe9; size];
        let shown = show_as(body, Some("text/plain; charset=iso-8859-1"), RAW, None);
        assert_eq!(shown.summary().whole, is_whole, "{size}");
    }
    // Une petite réponse peut devenir énorme une fois mise en forme.
    let nested = format!("{}{}", "[".repeat(400), "]".repeat(400));
    assert!(!show(nested, JSON).summary().whole);

    let mut shown = show(format!("{small}\n{}", text(100_000)), RAW);
    let rows = shown.rows(0, 17).unwrap();
    assert!(rows[..15].iter().all(|row| row.text.chars().count() == 40));
    assert_eq!(
        rows[..15]
            .iter()
            .map(|row| row.text.as_str())
            .collect::<String>(),
        line
    );
    let lines: Vec<_> = rows.iter().map(|row| row.line).collect();
    assert_eq!(
        (lines[0], &lines[1..15], lines[15], lines[16]),
        (1, &[0; 14][..], 2, 3)
    );
}

/// Largeur demandée, ramenée entre 40 et 400 caractères, jusqu'à quatre octets chacun.
#[test]
fn a_long_line_is_cut_at_the_width_of_the_pane() {
    let folder = tempfile::tempdir().unwrap();
    let body = folder.path().join("corps");
    let line = "𝄞".repeat(50_000);
    std::fs::write(&body, &line).unwrap();
    for (columns, expected) in [(1, 40), (123, 123), (9000, 400)] {
        let wanted = Wanted {
            body: &body,
            content_type: None,
            kind: BodyKind::Text,
            format: ResponseFormat::Raw,
            columns,
            redactor: None,
            folder: folder.path(),
        };
        let mut view = View::build(&wanted, &AtomicBool::new(false)).unwrap();
        let rows = view.rows(0, usize::MAX).unwrap();
        let (last, full) = rows.split_last().unwrap();
        assert!(
            full.iter().all(|row| row.text.chars().count() == expected),
            "{columns}"
        );
        assert!(last.text.chars().count() <= expected);
        assert_eq!(
            rows.iter().map(|row| row.text.as_str()).collect::<String>(),
            line
        );
    }
}

#[test]
fn a_call_gives_one_mebibyte_at_most() {
    let body = format!("{}\n", "é".repeat(200)).repeat(10_000);
    let mut shown = show(&body, RAW);
    let first = shown.rows(0, 10_000).unwrap();
    assert!(
        first.len() < 10_000
            && first.iter().map(|row| row.text.len()).sum::<usize>() <= (1 << 20) + 500
    );
    assert_eq!(shown.all().len(), first.len());
    assert_eq!(shown.rows(10_000, 5).unwrap().len(), 1);
    assert_eq!(shown.rows(10_001, 5).unwrap(), []);
    // Une ligne vide pèse aussi dans le message.
    assert!(show("\n".repeat(200_000), RAW).all().len() < 40_000);
}

#[test]
fn an_abandoned_view_removes_its_file() {
    let Shown { view, folder } = show("a", RAW);
    let path = view.path().to_owned();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(path.exists() && path.starts_with(folder.path()));
    drop(view);
    assert!(!path.exists());
}

#[test]
fn a_stopped_or_failed_construction_leaves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let body = folder.path().join("corps");
    let build = |stop: bool| {
        let wanted = Wanted {
            body: &body,
            content_type: None,
            kind: BodyKind::Json,
            format: ResponseFormat::Pretty,
            columns: 0,
            redactor: None,
            folder: folder.path(),
        };
        View::build(&wanted, &AtomicBool::new(stop))
            .err()
            .map(|error| error.code)
    };
    assert_eq!(build(false), Some(Code::ViewFile), "corps absent");
    std::fs::write(&body, "[1]").unwrap();
    assert_eq!(build(true), Some(Code::ViewCancelled));
    assert_eq!(build(false), None);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

/// À chaque bloc lu, écrit, puis relu pour y placer les repères : 64 Kio lus peuvent en faire écrire des centaines de Mo.
#[test]
fn a_construction_stops_at_any_block() {
    use std::cell::Cell;
    let folder = tempfile::tempdir().unwrap();
    let body = folder.path().join("corps");
    let wanted = Wanted {
        body: &body,
        content_type: None,
        kind: BodyKind::Json,
        format: ResponseFormat::Pretty,
        columns: 40,
        redactor: None,
        folder: folder.path(),
    };
    let asked = Cell::new(0);
    let build = |last: usize| {
        asked.set(0);
        View::build_until(&wanted, &|| asked.replace(asked.get() + 1) >= last)
    };
    for (text, blocks) in [
        // 32 blocs à lire, presque rien à écrire.
        (" ".repeat(32 * 65_536) + "1", 32),
        // Un seul à lire, 15 à écrire avant d'apprendre qu'il manque un crochet.
        ("[".repeat(1000), 1 + 15),
        // Un seul à lire, 15 à écrire, et des milliers de rangées à relire.
        ("[".repeat(700) + &"]".repeat(700), 1 + 15 + 15),
    ] {
        std::fs::write(&body, text).unwrap();
        build(usize::MAX).unwrap();
        let total = asked.get();
        assert!(total >= blocks, "{total} contrôles, {blocks} blocs");
        for last in 0..total {
            let failure = build(last).err().unwrap();
            assert_eq!(failure.code, Code::ViewCancelled, "{last}");
            // Une fois de plus pour le dire, une autre en abandonnant l'écriture.
            assert!(asked.get() <= last + 3, "{last} : {}", asked.get());
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        }
    }
}

/// Ce que devrait être chaque rangée, d'après la définition.
fn expected(text: &str, is_whole: bool) -> Vec<(u32, String)> {
    let mut rows = Vec::new();
    for (line, number) in text.split('\n').zip(1..) {
        if is_whole || line.len() <= LONG_LINE {
            rows.push((number, line.to_owned()));
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        rows.extend(
            chars
                .chunks(40)
                .enumerate()
                .map(|(rank, part)| (if rank == 0 { number } else { 0 }, part.iter().collect())),
        );
    }
    rows
}

proptest! {
    /// La mise en forme ne montre rien que la vue brute cache, et ne cache rien de plus, où que tombe le secret.
    #[test]
    fn a_pretty_view_masks_what_the_raw_view_masks(
        parts in prop::collection::vec((0..8_usize, any::<bool>()), 1..12),
        (from, to) in (any::<prop::sample::Index>(), any::<prop::sample::Index>()),
        is_json in any::<bool>(),
    ) {
        let mut body = String::from(if is_json { "7" } else { "<z/>" });
        for (kind, is_first) in parts {
            let item = if is_json {
                ["1", "-2.5e3", "\"a,b\"", "\"é\\n]\"", "null", "[1,2]", "{\"k\":[]}", "\"%41\""][kind]
            } else {
                ["<a/>", "<b c=\"1 2\"/>", "<d>é &amp; x</d>", "<!-- > -->", "<e></e>", "<f g='>'><h/></f>", "<?i j?>", "<k>1</k>"][kind]
            };
            body = match (is_json, is_first) {
                (true, true) => format!("[{item},{body}]"),
                (true, false) => format!("{{\"n\":{body},\"m\":{item}}}"),
                (false, true) => format!("<o p=\"q\">{item}{body}</o>"),
                (false, false) => format!("<r>{body}{item}</r>"),
            };
        }
        let places: Vec<_> = body.char_indices().map(|(at, _)| at).chain([body.len()]).collect();
        let (from, to) = (from.index(places.len()), to.index(places.len()));
        let secret = &body[places[from.min(to)]..places[from.max(to)]];
        // Un secret court se juge à ses voisins, que la mise en forme éloigne : elle peut en masquer plus.
        prop_assume!(secret.chars().count() >= 4);
        let (pretty, raw) = if is_json { (JSON, (BodyKind::Json, ResponseFormat::Raw)) } else { (XML, (BodyKind::Xml, ResponseFormat::Raw)) };
        let bare = |how| masked(&body, how, &[secret]).text().replace([' ', '\n'], "");
        prop_assert_eq!(bare(pretty), bare(raw), "{} dans {}", secret, body);
        prop_assert!(masked(&body, pretty, &[secret]).summary().failure.is_none());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(60))]

    /// Les rangées lues n'importe où sont celles d'une lecture depuis le début ; positions et copie s'accordent.
    #[test]
    fn any_row_can_be_read_alone(
        lines in prop::collection::vec((prop::sample::select(vec!["a", "é", "𝄞x", "€ "]), 0..700_usize), 1..40),
        repeats in 1..20_usize,
        picks in prop::collection::vec((any::<prop::sample::Index>(), 0..60_usize), 1..12),
    ) {
        let text: Vec<_> = lines.iter().map(|(part, count)| part.repeat(*count)).collect();
        let text = vec![text.join("\n"); repeats].join("\n");
        let mut shown = show(&text, RAW);
        let expected = expected(&text, shown.summary().whole);
        prop_assert_eq!(shown.summary().rows, expected.len());
        let mut places = Vec::new();
        for (pick, count) in picks {
            let from = pick.index(expected.len());
            let rows = shown.rows(from, count).unwrap();
            let rows: Vec<_> = rows.into_iter().map(|row| (row.line, row.text)).collect();
            prop_assert_eq!(&rows[..], &expected[from..expected.len().min(from + count)]);
            places.push(place(from, count));
        }
        // Copier de l'une à l'autre : les rangées d'une même ligne se rejoignent sans saut.
        places.sort_unstable_by_key(|place| (place.row, place.start));
        for pair in places.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let mut copied = String::new();
            for (rank, (line, part)) in expected[from.row..=to.row].iter().enumerate() {
                if rank > 0 && *line > 0 {
                    copied.push('\n');
                }
                let units: Vec<u16> = part.encode_utf16().collect();
                // Au milieu d'un caractère de deux unités, celui-ci est écarté.
                let clamp = |at: usize| {
                    let at = at.min(units.len());
                    at - usize::from(units.get(at).is_some_and(|unit| (0xdc00..0xe000).contains(unit)))
                };
                let end = if from.row + rank == to.row { clamp(to.start) } else { units.len() };
                let start = if rank == 0 { clamp(from.start).min(end) } else { 0 };
                copied.push_str(&String::from_utf16(&units[start..end]).unwrap());
            }
            prop_assert_eq!(shown.copy(Some((from, to))).unwrap().unwrap(), copied);
        }
    }
}
