use self::stream::by_blocks;
use super::*;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

fn redactor(secrets: &[&str]) -> Redactor {
    Redactor::new(&hidden(secrets))
}

fn hidden(secrets: &[&str]) -> Vec<Secret> {
    secrets.iter().map(|text| Secret::new(*text)).collect()
}

/// `max_forms` : 0 pour décoder le base64 du texte, `usize::MAX` pour chercher les formes des secrets.
fn within(max_forms: usize, secrets: &[&str]) -> Redactor {
    Redactor::within(max_forms, hidden(secrets), &[UTF_8, WINDOWS_1252])
}

/// Les deux façons de chercher le base64 et le masquage par blocs doivent s'accorder dans chaque test.
fn redacted(secrets: &[&str], text: &str) -> String {
    let expected = redactor(secrets).redact(text).into_owned();
    for max_forms in [0, usize::MAX] {
        let redactor = within(max_forms, secrets);
        assert_eq!(redactor.redact(text), expected, "formes : {max_forms}");
        for block in [1, 16, 61] {
            let by_blocks = by_blocks(&redactor, text.as_bytes(), block, 7);
            assert_eq!(
                by_blocks, expected,
                "blocs de {block}, formes : {max_forms}"
            );
        }
    }
    expected
}

#[test]
fn a_text_without_secret_is_returned_as_is() {
    let text = "100 % \\ aucun+secret %zz \\u12 \\";
    for secrets in [&["s3cr3t"][..], &[], &[""], &["  \n"]] {
        assert!(matches!(redactor(secrets).redact(text), Cow::Borrowed(same) if same == text));
    }
}

/// Chaque écriture courante d'un même secret, telle que les outils la produisent.
#[test]
fn every_written_form_is_masked() {
    let secret = "pa/ss \"é\\+𝄞";
    for form in [
        "pa/ss \"é\\+𝄞",
        // JSON : minimal, puis tout échappé, en minuscules et en majuscules.
        r#"pa/ss \"é\\+𝄞"#,
        r#"pa\/ss \"\u00e9\\+\ud834\udd1e"#,
        r#"pa\/ss \u0022\u00E9\u005C\u002B\uD834\uDD1E"#,
        // URL : composant, minuscules, formulaire, et encodages partiels des chemins.
        "pa%2Fss%20%22%C3%A9%5C%2B%F0%9D%84%9E",
        "pa%2fss%20%22%c3%a9%5c%2b%f0%9d%84%9e",
        "pa%2Fss+%22%C3%A9%5C%2B%F0%9D%84%9E",
        "pa/ss%20%22%C3%A9%5C+%F0%9D%84%9E",
        "%70a/ss%20\"é\\+𝄞",
    ] {
        let text = format!("avant é[{form}]é après");
        assert_eq!(redacted(&[secret], &text), "avant é[•••]é après", "{form}");
    }
}

/// Un serveur en ISO-8859-1 encode ainsi l'accent qu'il renvoie dans une adresse.
#[test]
fn a_secret_encoded_from_latin_1_is_masked() {
    let secret = "motdepassé-S3cret";
    for form in ["motdepass%E9-S3cret", "%6Dotdepass%e9%2DS3cret"] {
        let text = format!("http://h/%E9%C3?q={form}&r=%C3%A9%F0%9D");
        let expected = "http://h/%E9%C3?q=•••&r=%C3%A9%F0%9D";
        assert_eq!(redacted(&[secret], &text), expected, "{form}");
    }
    assert_eq!(redacted(&["Ãé-S3cret"], "a=%C3%E9-S3cret"), "a=•••");
}

/// Un secret est souvent au milieu d'un base64 (`utilisateur:motdepasse`). La sortie ne doit rien
/// dire de lui : elle est la même pour deux secrets de même longueur, dont aucun groupe de deux bits
/// n'est commun.
#[test]
fn base64_is_masked_at_every_alignment_without_a_leftover() {
    let secret = "Zq9~s3cr3t";
    let other: String = secret.bytes().map(|b| char::from(b ^ 0x55)).collect();
    let secrets = [secret, &other];
    let engines = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD];
    for (engine, before, after) in engines
        .iter()
        .flat_map(|e| (0..7).map(move |b| (e, b)))
        .flat_map(|(e, b)| (0..4).map(move |a| (e, b, a)))
    {
        for len in 4..=10 {
            let outputs = secrets.map(|secret| {
                let secret = &secret[..len];
                let clear = format!("{}{secret}{}", &"admin1:"[..before], &"@xy"[..after]);
                redacted(&[secret], &format!("Basic {};", engine.encode(clear)))
            });
            let case = format!("{before} octets avant, {len}, {after} après");
            assert_eq!(outputs[0], outputs[1], "{case}");
            assert!(outputs[0].contains(MASK), "{case} : {}", outputs[0]);
        }
    }
}

#[test]
fn base64_is_masked_inside_an_url() {
    let secret = "??>>é~~";
    let encoded = STANDARD.encode(format!("moi:{secret}"));
    let escaped = encoded.replace('+', "%2B").replace('/', "%2F");
    assert!(escaped.contains('%'), "exemple mal choisi : {escaped}");
    let text = redacted(&[secret], &format!("/?auth={escaped}&x=1"));
    // Le « O » ne code que le « : » qui précède le secret.
    assert_eq!(text, "/?auth=bW9pO•••&x=1");
}

/// Un signe étranger coupe le base64 : ce qui l'entoure n'est plus le secret.
#[test]
fn a_foreign_sign_is_not_read_as_base64() {
    assert_eq!(STANDARD.encode("a@@d"), "YUBAZA==");
    assert_eq!(redacted(&["a@@d"], "x YUBAZA== y"), "x •••== y");
    for text in ["YUB.ZA==", "YUB ZA==", "YUBA\nZA"] {
        assert_eq!(redacted(&["a@@d"], text), text);
    }
}

#[test]
fn overlapping_and_nested_secrets_leave_nothing() {
    assert_eq!(redacted(&["abcdef", "defghi"], "xabcdefghix"), "x•••x");
    assert_eq!(redacted(&["motdepasse", "passe"], "motdepasse"), "•••");
    assert_eq!(redacted(&["passe", "motdepasse"], "motdepasse"), "•••");
    assert_eq!(redacted(&["aaaa"], "baaaaaaab"), "b•••b");
}

/// Un secret collé avec un saut de ligne part sans lui dans un en-tête.
#[test]
fn surrounding_blanks_of_a_secret_do_not_matter() {
    assert_eq!(redacted(&[" jeton42\r\n"], "Bearer jeton42"), "Bearer •••");
}

/// Un code court est masqué quand il est seul, pas au milieu d'un mot : masquer chaque « 4 » d'un
/// texte le rendrait illisible, et désignerait le secret.
#[test]
fn a_short_secret_is_masked_only_when_it_stands_alone() {
    let text = "pin=42&n=1420 é42 \"42\" 42";
    assert_eq!(redacted(&["42"], text), "pin=•••&n=1420 é42 \"•••\" •••");
    assert_eq!(redacted(&["a b"], "x=a%20b&y=a+b"), "x=•••&y=•••");
    // Refusé, il n'en cache pas un plus court qui finit au même endroit.
    assert_eq!(redacted(&["x/1", "1"], "ax/1 x/1"), "ax/••• •••");
    assert_eq!(redacted(&["1234"], "x12345"), "x•••5");
}

/// La ponctuation française et l'espace insécable ne sont pas des lettres.
#[test]
fn a_short_secret_between_typographic_signs_is_masked() {
    for text in [
        "«42»",
        "«\u{a0}42\u{a0}»",
        "“42”",
        "‘42’",
        "→42€",
        "…42—",
        "\u{202f}42 𝄞",
        "%E2%80%9C42%E2%80%9D",
        r"\u201c42\u201d",
    ] {
        let expected = text.replacen("42", MASK, 1);
        assert_eq!(redacted(&["42"], text), expected);
    }
    for text in ["é42", "42é", "\u{10400}42", "42号", r"\u00e942", "%C3%A942"] {
        assert_eq!(redacted(&["42"], text), text);
    }
    assert_eq!(
        redacted(&["42"], "%FF42%FF"),
        "%FF•••%FF",
        "octets qui ne sont pas de l'UTF-8"
    );
}

/// OAuth2 encode l'identifiant et le secret avant le base64 (RFC 6749, § 2.3.1) ; un JWT met du JSON en
/// base64.
#[test]
fn a_secret_escaped_then_put_in_base64_is_masked() {
    let secret = "p a+ss/w%r~d!\"é\\";
    for escaped in [
        // Formulaire selon Java et WHATWG, selon Go et Python, puis `encodeURIComponent` et RFC 3986.
        "p+a%2Bss%2Fw%25r%7Ed%21%22%C3%A9%5C",
        "p+a%2Bss%2Fw%25r~d%21%22%C3%A9%5C",
        "p%20a%2Bss%2Fw%25r~d!%22%C3%A9%5C",
        "p%20a%2Bss%2Fw%25r~d%21%22%C3%A9%5C",
        r#"p a+ss/w%r~d!\"é\\"#,
    ] {
        for before in ["", "a", "id"] {
            let clear = format!("{before}:{escaped}");
            let text = redacted(&[secret], &STANDARD.encode(&clear));
            let shown = text.split(MASK).next().unwrap_or_default();
            let known = STANDARD_NO_PAD.encode(format!("{before}:"));
            assert!(text.contains(MASK), "{clear} : {text}");
            assert!(known.starts_with(shown), "{clear} : {text}");
            let rest = text.rsplit(MASK).next().unwrap_or_default();
            assert!(rest.trim_end_matches('=').is_empty(), "{clear} : {text}");
        }
    }
}

#[test]
fn a_long_multiline_secret_is_masked_in_json() {
    let line = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7\n";
    let key = format!(
        "-----BEGIN KEY-----\n{}-----END KEY-----\n",
        line.repeat(80)
    );
    let text = serde_json::json!({ "key": key.as_str(), "n": 1 }).to_string();
    assert_eq!(redacted(&[&key], &text), r#"{"key":"•••\n","n":1}"#);
}

/// Le cas courant doit rester rapide : une clé RSA de 2048 bits ne fait pas décoder tout le base64 du texte.
#[test]
fn a_private_key_does_not_need_the_slow_search() {
    let bytes: Vec<u8> = (0..1218_u32).map(|i| (i * i * 31 + i * 7) as u8).collect();
    let digits = STANDARD.encode(bytes);
    let lines: Vec<_> = digits
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    let key = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        lines.join("\n")
    );
    assert!(!redactor(&[&key]).reads_base64);
}

#[test]
fn many_secrets_are_all_masked_in_one_text() {
    let secrets: Vec<_> = (0..50).map(|i| format!("jeton-{i:02}-xyz")).collect();
    let text = secrets.join("&") + "%41+\\n";
    let secrets: Vec<_> = secrets.iter().map(String::as_str).collect();
    let expected = vec![MASK; 50].join("&") + "%41+\\n";
    assert_eq!(redacted(&secrets, &text), expected);
}

/// Un serveur annonce mal son jeu de caractères, ou pas du tout : le reste du secret ne doit pas apparaître.
#[test]
fn an_accented_secret_read_in_the_wrong_charset_is_masked() {
    let secret = "motdepassé-S3cret";
    for text in [
        "a=motdepass\u{fffd}-S3cret;",
        "a=motdepassÃ©-S3cret;",
        "a=motdepass%EF%BF%BD-S3cret;",
    ] {
        assert_eq!(redacted(&[secret], text), "a=•••;", "{text}");
    }
    assert_eq!(redacted(&["prix 5€"], "x prix 5\u{fffd} y"), "x ••• y");
    // Des accents seuls ne disent plus rien : masquer `U+FFFD` partout cacherait un contenu binaire.
    let binary = "\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}";
    assert_eq!(redacted(&["éèàùç"], binary), binary);
}

/// Autre jeu de caractères : celui que le serveur annonce, alors qu'il écrit en UTF-8 ou en windows-1252.
#[test]
fn an_accented_secret_read_in_an_announced_charset_is_masked() {
    let secret = "mère€-S3cret-2026";
    for label in [
        "iso-8859-2",
        "iso-8859-15",
        "windows-1250",
        "macintosh",
        "shift_jis",
        "gbk",
        "iso-2022-jp",
        "x-user-defined",
    ] {
        let charset = Encoding::for_label(label.as_bytes()).unwrap();
        let written = [
            format!("a=\"{secret}\";").into_bytes(),
            WINDOWS_1252
                .encode(&format!("a=\"{secret}\";"))
                .0
                .into_owned(),
        ];
        let redactor = redactor(&["autre", secret]).for_charset(charset).unwrap();
        for bytes in written {
            let (text, _) = charset.decode_without_bom_handling(&bytes);
            assert!(text.contains("-S3cret-2026"), "{label} : {text}");
            assert_eq!(redactor.redact(&text), "a=\"•••\";", "{label}");
        }
        assert_eq!(redactor.redact("autre"), MASK, "{label}");
    }
    let known = [UTF_8, WINDOWS_1252].map(|charset| redactor(&[secret]).for_charset(charset));
    assert!(known.iter().all(Option::is_none));
    let plain = redactor(&["s3cr3t"]);
    assert!(plain.for_charset(encoding_rs::ISO_8859_15).is_none());
    assert!(plain.for_charset(encoding_rs::GBK).is_some());
}

/// Dans un jeu à plusieurs octets, ceux du bord d'un secret se lisent avec leurs voisins : le caractère qui en naît est
/// masqué lui aussi. Vaut pour un secret sans accent, dont un voisin prend le premier octet.
#[test]
fn a_secret_read_together_with_its_neighbours_is_masked() {
    let labels = "utf-8 gbk gb18030 big5 shift_jis euc-jp euc-kr iso-2022-jp utf-16le utf-16be \
        iso-8859-15 x-user-defined";
    let secrets = "S3cret-2026 S3cret-2026-é ça-S3cret-ôÉ €S3cret-é9é é9é-S3cret-é9";
    let befores = ["", "\"", "7", "\\", "é", "é9é", "€", "«\u{a0}"];
    let afters = [
        "",
        "\".",
        "}.",
        "a.",
        "7.",
        "\\.",
        " .",
        "é.",
        "é9é.",
        "€.",
        "\u{a0}».",
    ];
    let writers: [fn(&str) -> Vec<u8>; 2] = [
        |text| text.as_bytes().to_vec(),
        |text| WINDOWS_1252.encode(text).0.into_owned(),
    ];
    let cases = labels
        .split(' ')
        .flat_map(|label| secrets.split(' ').map(move |secret| (label, secret)));
    for (label, secret) in cases {
        let charset = Encoding::for_label(label.as_bytes()).unwrap();
        let usual = redactor(&[secret]);
        let redactor = usual.for_charset(charset).unwrap_or(usual);
        for (before, after) in befores.iter().flat_map(|b| afters.map(|a| (*b, a))) {
            for write in writers {
                let (text, near) = misread(charset, &[before, secret, after].map(write));
                let shown = redactor.redact(&text);
                assert!(is_masked(&shown, &near), "{label} : {text} : {shown}");
            }
        }
    }
}

/// Vrai si `shown` ne garde du texte que ce qui entoure le secret. Un accent vaut deux ou trois octets en UTF-8 : autant
/// de voisins illisibles peuvent être masqués de trop.
fn is_masked(shown: &str, near: &[String; 2]) -> bool {
    let (start, end) = shown.split_once(MASK).unwrap_or((shown, ""));
    let extra = [near[0].strip_prefix(start), near[1].strip_suffix(end)];
    let is_garbled = |extra: &str| extra.chars().count() < 4 && extra.chars().all(|c| c > '~');
    shown.contains(MASK) && extra.iter().all(|extra| extra.is_some_and(is_garbled))
}

/// Ce que `charset` lit dans `[avant, secret, après]`, et ce qui y entoure les caractères nés du secret.
fn misread(charset: &'static Encoding, parts: &[Vec<u8>; 3]) -> (String, [String; 2]) {
    let bytes = parts.concat();
    let read = |bytes: &[u8]| charset.decode_without_bom_handling(bytes).0.into_owned();
    let text = read(&bytes);
    // Une fin de ligne ne se lit avec rien, sauf en UTF-16.
    let end_line = if charset.is_ascii_compatible() {
        "\n"
    } else {
        ""
    };
    let read_until = |at: usize| {
        let mut before = read(&[&bytes[..at], end_line.as_bytes()].concat());
        before.truncate(before.len() - end_line.len());
        before
    };
    // Aucun caractère n'est à cheval sur cette place.
    let is_cut = |at: &usize| *at == bytes.len() || read_until(*at) + &read(&bytes[*at..]) == text;
    let (start, end) = (parts[0].len(), parts[0].len() + parts[1].len());
    let start = (0..=start).rev().find(is_cut).unwrap();
    let end = (end..=bytes.len()).find(is_cut).unwrap();
    let near = [read_until(start), read(&bytes[end..])];
    (text, near)
}

/// Un secret qui a perdu un bord ne vaut qu'à côté du caractère qui l'a pris. Le plus long est ici écarté pour cela : il
/// ne doit pas en cacher un autre.
#[test]
fn a_refused_secret_does_not_hide_a_shorter_one() {
    let secrets = redactor(&["monéS3cret-2026", "S3cret-2026"]);
    let redactor = secrets.for_charset(encoding_rs::GBK).unwrap();
    let written = WINDOWS_1252.encode("zonéS3cret-2026").0.into_owned();
    let (text, _) = encoding_rs::GBK.decode_without_bom_handling(&written);
    assert_eq!(text, "zon镾3cret-2026");
    assert_eq!(redactor.redact(&text), "zon•••");
    let text = "a3cret-2026 é镾3cret-2027 S3cret-202é";
    assert_eq!(redactor.redact(text), text);
    // Un octet échappé n'emporte pas le caractère d'avant.
    assert_eq!(redactor.redact("𝄞%e93cret-2026"), "𝄞•••");
    // Moins de quatre caractères : ce serait trouer un texte bien lu.
    let year = self::redactor(&["2026"]).for_charset(encoding_rs::GBK);
    assert_eq!(year.unwrap().redact("第026号 第2026号"), "第026号 第•••号");
    // En UTF-8, un voisin ne prend ni la première lettre, ni deux accents de suite.
    assert_eq!(redacted(&["élève2026"], "trêve2026"), "trêve2026");
    assert_eq!(redacted(&["S3cret-éé"], "S3cret-è"), "S3cret-è");
}

/// Un formulaire web envoie `\r\n` là où le coffre garde `\n`, et l'inverse.
#[test]
fn a_secret_of_several_lines_is_masked_with_any_line_ending() {
    let line = "MIIEvQIBADANBgkqhkiG9w0B";
    for secret in ["\n", "\r\n", "\r"].map(|end| [line; 3].join(end) + end) {
        for end in ["\n", "\r\n", "\r"] {
            let text = [line; 3].join(end);
            let json = serde_json::to_string(&text).unwrap();
            let url = text.replace('\r', "%0D").replace('\n', "%0a");
            for form in [
                &text,
                json.trim_matches('"'),
                &url,
                &text.replace('\r', "&#13;"),
            ] {
                let shown = redacted(&[&secret], &format!("a {form} b"));
                assert_eq!(shown, "a ••• b", "{secret:?} dans {form:?}");
            }
            assert_eq!(redacted(&[&secret], &STANDARD_NO_PAD.encode(&text)), MASK);
        }
    }
}

/// En XML, `&` et `<` ne peuvent pas s'écrire autrement. Un accent est souvent une entité en HTML.
#[test]
fn a_secret_written_with_entities_is_masked() {
    for (secret, forms) in [
        (
            "P&ssw0rd-2026",
            &["P&amp;ssw0rd-2026", "P&#38;ssw0rd&#x2d;2026"][..],
        ),
        ("Tr0ub4dor<3&co>", &["Tr0ub4dor&lt;3&amp;co&gt;"]),
        (
            "l'\"ete\"",
            &[
                "l&#39;&quot;ete&quot;",
                "l&apos;&#34;ete&#x22;",
                "l&#039;&#x0022;ete&#X22;",
            ],
        ),
        (
            "été-Œuf-5€ ÿ𝄞",
            &[
                "&eacute;t&eacute;-&OElig;uf-5&euro;&nbsp;&yuml;&#x0001D11E;",
                "&#233;t&#xE9;-&#338;uf-5&#8364; &#255;&#119070;",
            ],
        ),
        // `htmlentities()` de PHP, puis la même avec ses noms de HTML 5.
        (
            "L’été–2026…α{ok}!",
            &[
                "L&rsquo;&eacute;t&eacute;&ndash;2026&hellip;&alpha;{ok}!",
                "L&rsquo;&eacute;t&eacute;&ndash;2026&hellip;&alpha;&lbrace;ok&rcub;&excl;",
            ],
        ),
    ] {
        for form in forms {
            let secret = secret.replace(' ', if form.contains("nbsp") { "\u{a0}" } else { " " });
            let shown = redacted(
                &[&secret],
                &format!("<b c='{form}'>&eacute;{form}&amp;</b>"),
            );
            assert_eq!(shown, "<b c='•••'>&eacute;•••&amp;</b>", "{form}");
        }
    }
    // Rien de tout cela n'est une entité.
    let text = "&; &#; &#x; &#xZZ; &#x110000; &#99999999; &inconnue; &amp a&b;c";
    assert_eq!(redacted(&["a&b;c;", "&amp;"], text), text);
}

#[test]
fn every_entity_has_its_name() {
    let decoded = |text: &str| {
        let mut out = Vec::new();
        reading::Reading::Entity.decode(text.as_bytes(), &mut out)?;
        String::from_utf8(out).ok()
    };
    for (name, expected) in [
        ("nbsp", "\u{a0}"),
        ("iquest", "¿"),
        ("Agrave", "À"),
        ("szlig", "ß"),
        ("divide", "÷"),
        ("yuml", "ÿ"),
        // Hors de l'ISO-8859-1, le premier, le dernier, le plus long et deux que rien ne montre.
        ("amp", "&"),
        ("diams", "♦"),
        ("thetasym", "ϑ"),
        ("Tab", "\t"),
        ("zwj", "\u{200d}"),
    ] {
        assert_eq!(decoded(&format!("&{name};")).as_deref(), Some(expected));
    }
}

/// `len` signes par cookie, de 22 sortes.
fn a_hostile_set(signs: &str, len: usize) -> Vec<Secret> {
    let signs: Vec<char> = signs.chars().collect();
    let odd = |rank: usize| signs[rank * 31 % 22];
    let texts = (0..65536 / len).map(|i| {
        let rank = |at: usize| {
            if at < 4 {
                i / 22_usize.pow(at as u32)
            } else {
                i * at + at * at
            }
        };
        Secret::new((0..len).map(|at| odd(rank(at))).collect::<String>())
    });
    texts.collect()
}

/// `aaaa`, `aaaaa`… : chacun est la fin du suivant.
fn nested_secrets(count: usize) -> Vec<Secret> {
    let texts = (0..count).map(|more| Secret::new("a".repeat(4 + more)));
    texts.collect()
}

/// 64 Kio de cookies choisis par un serveur, dans les formes qui coûtaient le plus.
#[test]
fn hostile_secrets_stay_cheap() {
    let ascii = |len| a_hostile_set("\"~*!'()/+ %\\$&,:@=?#[]", len);
    let mut sets: Vec<_> = [4, 5, 8, 32, 1024, 65536].map(ascii).into();
    // Un octet chacun dans l'en-tête, qui finirait un caractère en UTF-8 ; cherchés dans plusieurs jeux.
    let accents = |len| a_hostile_set("°»±²³a´µ¶·¸1¹º¼½¾¿¡¢£¤", len);
    sets.extend([4, 32, 1024, 8000].map(accents));
    // Jeton d'un Mo : il n'est cherché que tel qu'il est écrit.
    let long = accents(65_536)[0].expose().repeat(8);
    sets.push(vec![Secret::new(long)]);
    sets.push(nested_secrets(355));
    // Chaque état du plus long finit aussi comme les 200 autres.
    let mut mixed = nested_secrets(200);
    mixed.push(Secret::new("a".repeat(44_000)));
    sets.push(mixed);
    for (rank, secrets) in sets.iter().enumerate() {
        let usual = Redactor::new(secrets);
        let size = usual.matcher.memory();
        assert!(size < 20_000_000, "{rank} : {size} octets");
        let other = usual.for_charset(encoding_rs::GBK).unwrap();
        let size = other.matcher.memory();
        assert!(size < 20_000_000, "{rank}, gbk : {size} octets");
    }
}

/// Le temps suit la taille du texte : une occurrence par octet, pas une par secret.
#[test]
fn nested_secrets_are_found_once_per_place() {
    let redactor = Redactor::new(&nested_secrets(355));
    let text = "a".repeat(100_000);
    let mut found = 0;
    let count = |_, _, _| found += 1;
    redactor.matcher.search(0, text.as_bytes(), count);
    assert!(found <= text.len(), "{found}");
    assert_eq!(redactor.redact(&text), MASK);
}

mod stream;
