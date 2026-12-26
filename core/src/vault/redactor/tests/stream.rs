//! `redact_to` rend ce que `redact` rend sur le texte entier, quelles que soient les coupes.

use super::super::patterns::{self, Pattern};
use super::super::reading::Reading;
use super::super::track::{ENCODED, READINGS};
use super::*;
use encoding_rs::GBK;
use proptest::prelude::*;

/// `text` donné par morceaux de `piece` octets, lu par blocs de `block`.
pub fn by_blocks(redactor: &Redactor, text: &[u8], block: usize, piece: usize) -> String {
    let mut masking = redactor.redact_to(Vec::new());
    masking.block = block;
    for piece in text.chunks(piece) {
        masking.write_all(piece).unwrap();
    }
    let (out, has_masked) = masking.finish().unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(has_masked, out.as_bytes() != text);
    out
}

/// Chaque écriture coupée partout : le bloc avance d'un octet à chaque décalage.
#[test]
fn a_cut_changes_nothing_wherever_it_falls() {
    let secret = "pé/𝄞+S 3";
    let encoded = STANDARD.encode(format!("moi:{secret}!"));
    for form in [
        secret,
        "p\\u00e9\\/\\ud834\\uDD1e+S 3",
        "%70%C3%A9%2F%f0%9d%84%9e%2B%53+3",
        "p%E9%2f%F0%9D%84%9E%2BS%203",
        &encoded,
        &encoded.replace('/', "%2F").replace('+', "%2b"),
    ] {
        for before in 0..200 {
            let start = "\\".repeat(before % 3) + &"-".repeat(before);
            let text = format!("{start}{form} fin %zz \\u12 \\ud834 %C3");
            let shown = redacted(&[secret], &text);
            assert!(shown.starts_with(&start) && shown.ends_with(" fin %zz \\u12 \\ud834 %C3"));
            assert!(shown.contains(MASK), "{form}, {before} : {shown}");
        }
    }
}

#[test]
fn a_short_secret_is_judged_by_a_neighbour_from_another_block() {
    for before in 0..200 {
        let start = "-".repeat(before);
        for (near, is_masked) in [
            ("42", true),
            ("é42", false),
            ("\\u00e942", false),
            ("42é", false),
            ("42%E2%82%AC", true),
        ] {
            let text = format!("{start}{near}{start}");
            assert_eq!(
                redacted(&["42"], &text).contains(MASK),
                is_masked,
                "{near}, {before}"
            );
        }
    }
}

/// Une suite de barres obliques inverses ne se lit que depuis son début : paires, puis `\\u0061` ou non.
#[test]
fn a_cut_in_a_run_of_backslashes_keeps_its_parity() {
    for count in 0..200 {
        let text = format!("{}u0061bcd", "\\".repeat(count));
        let is_escape = count % 2 == 1;
        let shown = redacted(&["abcd"], &text);
        assert_eq!(shown.contains(MASK), is_escape, "{count}");
        // De même dans un base64, quand c'est le texte qui est décodé.
        let redactor = within(0, &["abcd"]);
        let encoded = STANDARD_NO_PAD.encode(&text);
        let shown = redactor.redact(&encoded);
        assert_eq!(shown.contains(MASK), is_escape, "{count}");
        assert_eq!(by_blocks(&redactor, encoded.as_bytes(), 16, 7), shown);
    }
}

/// Assez de secrets pour que le base64 du texte soit décodé, avec les vrais réglages et de part et d'autre d'un bloc.
#[test]
fn an_escape_inside_a_base64_is_read_from_the_start_of_its_backslashes() {
    let mut secrets: Vec<_> = (0..1200)
        .map(|rank| Secret::new(format!("{:040x}", rank * 7919 + 1)))
        .collect();
    secrets.push(Secret::new("motdepasse-S3cret"));
    let redactor = Redactor::new(&secrets);
    let clear = "\\".repeat(40) + "\\u006dotdepasse-S3cret";
    let encoded = STANDARD.encode(clear);
    for before in (65_400..65_540).step_by(3) {
        let text = " ".repeat(before) + &encoded + &" ".repeat(20_000);
        let shown = redactor.redact(&text);
        assert!(
            shown.contains(MASK) && !shown.contains("ZGVwYXNzZS1TM2NyZXQ"),
            "{before}"
        );
        assert_eq!(
            by_blocks(&redactor, text.as_bytes(), 256 * 1024, 5_000),
            shown
        );
    }
}

/// Même écrit six fois plus long que lui, puis six fois encore.
#[test]
fn a_long_secret_is_found_in_its_longest_forms() {
    let secret = "a".repeat(39) + "z";
    let units = |text: &str| -> String { text.bytes().map(|b| format!("\\u{b:04x}")).collect() };
    for max_forms in [0, usize::MAX] {
        let redactor = within(max_forms, &[&secret]);
        let mut forms = vec![units(&secret), units(&STANDARD.encode(&secret))];
        if max_forms == 0 {
            // Échappé, mis en base64, puis échappé : seul le décodage du texte le trouve.
            forms.push(units(&STANDARD.encode(units(&secret))));
        }
        for form in forms {
            for before in (0..form.len() + 50).step_by(7) {
                let text = format!("{}{form};", "-".repeat(before));
                let expected = redactor.redact(&text);
                assert!(expected.contains(MASK) && expected.ends_with(';'));
                assert_eq!(by_blocks(&redactor, text.as_bytes(), 16, 500), expected);
            }
        }
    }
}

/// Plus long qu'un bloc, répété, ou les deux : un seul masque.
#[test]
fn a_secret_longer_than_a_block_and_its_repetition_give_one_mask() {
    let long: String = (0..700)
        .map(|i| char::from(b'a' + (i * i % 23) as u8))
        .collect();
    assert_eq!(redacted(&[&long], &format!("x{long}y")), "x•••y");
    assert_eq!(redacted(&[&long], &long.repeat(5)), MASK);
    assert_eq!(redacted(&["ab0ab0"], &"ab0".repeat(1000)), MASK);
    assert_eq!(redacted(&["\\\\\\\\"], &"\\".repeat(1001)), MASK);
}

/// La mémoire ne suit ni la taille du texte, ni celle d'un secret, même si le texte en répète le début.
#[test]
fn only_a_block_is_kept() {
    let long: String = (0..300_000_u32)
        .map(|i| char::from(b'%' + (i.wrapping_mul(i) % 83) as u8))
        .collect();
    for (secret, text) in [
        (long, "%".repeat(50_000) + "\\\\\\&amp;+YWFh"),
        ("a".repeat(1_000_000), "%61".repeat(30_000)),
        ("a".repeat(1_000_000), "YWFh".repeat(30_000)),
    ] {
        let redactor = redactor(&["s3cr3t-un-peu-long", &secret]);
        let mut masking = redactor.redact_to(std::io::sink());
        for _ in 0..30 {
            masking.write_all(text.as_bytes()).unwrap();
            let kept = masking.layer.text.capacity();
            assert!(kept < 300_000, "{} : {kept}", &text[..9]);
        }
    }
}

/// Cherché par morceaux, un très long secret ne laisse rien entre eux. Coupé, il n'en montre que la fin.
#[test]
fn a_very_long_secret_gives_one_mask_in_every_form() {
    // Sans période : un morceau ne doit pas en remplacer un autre.
    let signs = std::iter::successors(Some(1_u64), |sign| Some(sign * 48_271 % 0x7fff_ffff));
    let sign = |rank: u64| ['a', 'é', '€', '/', '𝄞', '7', '"'][rank as usize % 7];
    let secret: String = signs.take(50_000).map(sign).collect();
    let redactor = redactor(&[&secret]);
    let json = serde_json::to_string(&secret).unwrap();
    for form in [
        &secret,
        json.trim_matches('"'),
        &units(&secret),
        &hexed(&secret),
        &STANDARD_NO_PAD.encode(&secret),
        &STANDARD_NO_PAD.encode(hexed(&secret)),
    ] {
        let text = format!("x {form} y");
        let shown = by_blocks(&redactor, text.as_bytes(), 65_536, 5_000);
        assert!(shown == "x ••• y", "{}", &form[..20]);
    }
    let cut = &secret[..secret.floor_char_boundary(60_000)];
    let shown = redactor.redact(cut);
    assert!(shown.starts_with(MASK) && shown.len() < 17_000);
    assert!(cut.ends_with(&shown[MASK.len()..]));
}

/// La mise en forme doit savoir où est chaque passage, dans un texte resté tel quel.
#[test]
fn marks_surround_what_would_be_masked() {
    let text = format!("é{}s3cr3t,s3cr3ts3cr3t%73%33cr3t é", "-".repeat(70_000));
    for (secrets, expected) in [
        (
            &["s3cr3t"][..],
            text.replace(
                "s3cr3t,s3cr3ts3cr3t%73%33cr3t",
                "<s3cr3t>,<s3cr3ts3cr3t%73%33cr3t>",
            ),
        ),
        (&["3t é"], text.replace("3t é", "<3t é>")),
        (&["absent"], text.clone()),
        (&[], text.clone()),
    ] {
        let mut marked = String::new();
        let redactor = redactor(secrets);
        let mut reader = redactor.mark(text.as_bytes(), *b"<>");
        reader.read_to_string(&mut marked).unwrap();
        assert!(marked == expected, "{secrets:?}");
    }
}

fn hexed(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn units(text: &str) -> String {
    text.encode_utf16().map(|u| format!("\\u{u:04x}")).collect()
}

/// Morceau de texte autour de `secret` : écrit d'une façon ou d'une autre, ou presque.
fn piece(kind: u8, secret: &str, near: u8) -> String {
    let some = usize::from(near);
    let around = &"ab%\\é"[..[0, 1, 2, 3, 4, 6][some % 6]];
    match kind {
        0 | 1 => secret.to_owned(),
        2 => hexed(secret),
        3 => units(secret),
        4 => secret
            .chars()
            .map(|c| {
                if c as u32 > 127 && (c as u32) < 256 {
                    format!("%{:02x}", c as u32)
                } else {
                    c.to_string()
                }
            })
            .collect(),
        5 => secret.replace(' ', "+").replace('/', "%2f"),
        6 => STANDARD.encode(format!("{around}{secret}{near}")),
        7 => hexed(&URL_SAFE.encode(format!("{around}{secret}"))),
        8 => STANDARD_NO_PAD.encode(format!("{around}{}", hexed(secret))),
        9 => STANDARD_NO_PAD.encode(format!("{around}{}", units(secret))),
        // Une suite de barres se lit depuis son début, dans un base64 aussi.
        10 => STANDARD_NO_PAD.encode("\\".repeat(some) + &units(secret)),
        11 => secret.chars().map(|c| format!("&#{};", c as u32)).collect(),
        12 => secret.replace('&', "&amp;").replace('é', "&eacute;"),
        13 => secret.replace('\n', "\r\n"),
        22.. => {
            let text = format!("{around}{secret}{}", ["é", "a", "é»"][some % 3]);
            let written = WINDOWS_1252.encode(&text).0.into_owned();
            let charset = if kind == 22 { UTF_8 } else { GBK };
            charset.decode_without_bom_handling(&written).0.into_owned()
        }
        _ => scrap(kind, secret, some),
    }
}

/// Bout de secret, d'échappement ou de rien.
fn scrap(kind: u8, secret: &str, some: usize) -> String {
    match kind {
        14 => secret.chars().take(some % 5).collect(),
        15 => secret.chars().skip(some % 3).collect(),
        16 => "-".repeat(some),
        17 => "\\".repeat(some),
        18 => ["%", "%4", "%C3", "%E9", "%F0%9D", "%C3%A9", "+"][some % 7].to_owned(),
        19 => ["\\", "\\u", "\\u00", "\\ud834", "\\ud834\\u0041", "\\n"][some % 6].to_owned(),
        20 => ["&", "&am", "&amp;", "&#x", "&#x0001D11E;", "&eacute;"][some % 6].to_owned(),
        _ => "ab%\\é"[..[0, 1, 2, 3, 4, 6][some % 6]].to_owned(),
    }
}

/// Octets lus dans `text`, chacun avec le passage d'où il vient.
fn decoded(reading: Reading, text: &[u8]) -> (Vec<u8>, Vec<Range<usize>>) {
    let (mut bytes, mut places, mut at) = (Vec::new(), Vec::new(), 0);
    while at < text.len() {
        let mut read = None;
        if reading.next_escape(&text[at..]) == Some(0) {
            read = reading.decode(&text[at..], &mut bytes);
        }
        if read.is_none() {
            bytes.push(text[at]);
        }
        let end = at + read.unwrap_or(1);
        places.resize(bytes.len(), at..end);
        at = end;
    }
    (bytes, places)
}

/// Chaque motif à chaque place.
fn occurrences(bytes: &[u8], patterns: &[Pattern]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for (pattern, form) in patterns {
        for at in 0..bytes.len() {
            if bytes[at..].starts_with(pattern) {
                found.extend(form.span(bytes, at..at + pattern.len()));
            }
        }
    }
    found
}

/// Ce qu'un base64 de `bytes` contient, lu depuis chacun de ses bits pairs.
fn encoded_occurrences(bytes: &[u8], patterns: &[Pattern]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0;
    for run in bytes.chunk_by(|a, b| sextet(*a).is_some() == sextet(*b).is_some()) {
        let digits = run.iter().filter_map(|digit| sextet(*digit));
        let bits: Vec<u8> = digits
            .flat_map(|digit| (0..6).rev().map(move |rank| digit >> rank & 1))
            .collect();
        for skipped in [0, 2, 4, 6] {
            let (bits, _) = bits.get(skipped..).unwrap_or_default().as_chunks::<8>();
            let byte = |bits: &[u8; 8]| bits.iter().fold(0, |byte, bit| byte << 1 | bit);
            let clear: Vec<u8> = bits.iter().map(byte).collect();
            for reading in ENCODED {
                let (inner, places) = decoded(reading, &clear);
                found.extend(occurrences(&inner, patterns).into_iter().map(|span| {
                    let (first, last) = (places[span.start].start, places[span.end - 1].end);
                    let end = (skipped + 8 * last).div_ceil(6);
                    start + (skipped + 8 * first) / 6..start + end
                }));
            }
        }
        start += run.len();
    }
    found
}

/// Ce que dit l'en-tête du module, sans rien d'habile : l'arbitre.
fn naive(max_forms: usize, charsets: &[&'static Encoding], secrets: &[&str], text: &str) -> String {
    let texts: Vec<_> = secrets
        .iter()
        .flat_map(|secret| patterns::line_ends(secret))
        .collect();
    let written = texts
        .iter()
        .flat_map(|text| patterns::written(text, charsets));
    let mut known: Vec<Pattern> = written.collect();
    let long: Vec<Pattern> = known
        .iter()
        .filter(|(_, form)| *form != Form::Isolated)
        .cloned()
        .collect();
    let encoded = patterns::base64(&texts, max_forms);
    let reads_base64 = encoded.is_none();
    known.extend(encoded.unwrap_or_default());
    let mut hidden = vec![false; text.len()];
    for reading in READINGS {
        let (bytes, places) = decoded(reading, text.as_bytes());
        let mut found = occurrences(&bytes, &known);
        if reads_base64 {
            found.append(&mut encoded_occurrences(&bytes, &long));
        }
        for span in found {
            hidden[places[span.start].start..places[span.end - 1].end].fill(true);
        }
    }
    let mut out = String::new();
    for (at, c) in text.char_indices() {
        if !hidden[at] {
            out.push(c);
        } else if at == 0 || !hidden[at - 1] {
            out.push_str(MASK);
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn any_cut_gives_what_the_definition_says(
        secrets in prop::collection::vec("[ab0é/+ \"%𝄞~\\\\&\n]{1,9}|[ab]{20,40}|a{4,9}", 1..5),
        pieces in prop::collection::vec((0..25_u8, any::<prop::sample::Index>(), any::<u8>()), 0..16),
        block in 1..400_usize,
        cut in 1..50_usize,
        max_forms in prop::sample::select(vec![0, usize::MAX]),
        charset in prop::sample::select(vec![UTF_8, GBK]),
    ) {
        let text: String = pieces.iter().map(|(kind, which, near)| piece(*kind, which.get(&secrets), *near)).collect();
        let secrets: Vec<_> = secrets.iter().map(String::as_str).collect();
        let charsets = [UTF_8, WINDOWS_1252, charset];
        let redactor = Redactor::within(max_forms, hidden(&secrets), &charsets);
        let shown = redactor.redact(&text);
        prop_assert_eq!(&by_blocks(&redactor, text.as_bytes(), block, cut), &shown);
        prop_assert_eq!(naive(max_forms, &charsets, &secrets, &text), shown);
    }
}
