use super::*;

mod json;
mod xml;

/// `ligne:colonne attendu`, comme l'interface le lit.
fn fault(result: Result<impl std::fmt::Debug>) -> String {
    let error = result.unwrap_err();
    assert_eq!(error.code, Code::ConvertSyntax);
    let param = |name| error.params[name].as_str();
    format!(
        "{}:{} {}",
        param("line"),
        param("column"),
        param("expected")
    )
}

/// Mise en forme d'un texte lu par morceaux de `piece` octets, comme une réponse.
fn streamed(
    text: impl AsRef<[u8]>,
    syntax: Syntax,
    piece: usize,
) -> std::result::Result<String, Refusal> {
    struct Pieces<'t>(&'t [u8], usize);
    impl Read for Pieces<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let size = self.1.min(out.len());
            self.0.read(&mut out[..size])
        }
    }
    let text = text.as_ref();
    let mut out = Vec::new();
    let open = || Ok(Pieces(text, piece));
    write(syntax, open, &[], max_size(text.len() as u64), &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

/// Entre deux marques, tout se lit et rien ne bouge. Juste avant et juste après, la mise en page reprend.
#[test]
fn no_blank_changes_between_two_marks() {
    for (text, syntax, expected) in [
        ("[<1, 2>, 3]", Syntax::Json, "[\n  1, 2,\n  3\n]"),
        // La fin du passage n'est lue qu'avec ce qui la suit.
        (
            "{<\"a\"> : 1, <\"b\":>2}",
            Syntax::Json,
            "{\n  \"a\": 1,\n  \"b\": 2\n}",
        ),
        (
            "<{\"a\":[ ],\"b\" : 1}>",
            Syntax::Json,
            "{\"a\":[ ],\"b\" : 1}",
        ),
        (
            "{\"a\":<1,\"b\">:<2>,\"c\"<:3>}",
            Syntax::Json,
            "{\n  \"a\": 1,\"b\": 2,\n  \"c\":3\n}",
        ),
        (
            "(a)(b/)<(c  d = '1' )(e/) (/c )>(f/)(/a)",
            Syntax::Xml,
            "(a)\n  (b/)\n  (c  d = '1' )(e/) (/c )\n  (f/)\n(/a)",
        ),
        (
            "(a)(c  <d> = <'1'> )(e/)(/c)(/a)",
            Syntax::Xml,
            "(a)\n  (c d='1')\n    (e/)\n  (/c)\n(/a)",
        ),
    ] {
        // Les marques s'écrivent ici `<` et `>`, et les balises entre parenthèses.
        let marked: Vec<u8> = text
            .bytes()
            .map(|byte| match byte {
                b'<' => KEPT[0],
                b'>' => KEPT[1],
                b'(' => b'<',
                b')' => b'>',
                byte => byte,
            })
            .collect();
        let expected = expected.replace('(', "<").replace(')', ">");
        for piece in [1, 2, 3, usize::MAX] {
            let out = streamed(&marked, syntax, piece);
            assert_eq!(out.unwrap(), expected, "{text}, {piece}");
        }
    }
}

#[test]
fn a_position_counts_lines_and_characters() {
    let text = "é\n\nab𝄞c";
    for (at, expected) in [
        (0, (1, 1)),
        (1, (1, 1)),
        (2, (1, 2)),
        (3, (2, 1)),
        (4, (3, 1)),
        (6, (3, 3)),
        (9, (3, 3)),
        (10, (3, 4)),
        (99, (3, 4)),
    ] {
        assert_eq!(place(text.as_bytes(), at).unwrap(), expected, "octet {at}");
    }
    // Les trois fins de ligne d'un éditeur.
    let text = "a\rb\r\nc\r\rd";
    for (at, expected) in [
        (1, (1, 2)),
        (2, (2, 1)),
        (4, (2, 3)),
        (5, (3, 1)),
        (7, (4, 1)),
        (8, (5, 1)),
    ] {
        assert_eq!(place(text.as_bytes(), at).unwrap(), expected, "octet {at}");
    }
    assert_eq!(place(&b""[..], 0).unwrap(), (1, 1));
    let long = format!("{}\n{}x", "a".repeat(20_000), "é".repeat(9000));
    assert_eq!(
        place(long.as_bytes(), long.len() as u64 - 1).unwrap(),
        (2, 9001)
    );
}

/// Position du défaut dans ce que l'utilisateur a écrit, quoi que valent ses variables.
#[test]
fn a_fault_of_the_sent_text_is_placed_in_the_written_text() {
    let value = |name: &str| match name {
        "{{n}}" => Some("12\n".to_owned()),
        "{{vide}}" => Some(String::new()),
        "{{texte}}" => Some("deux mots".to_owned()),
        "{{champs}}" => Some("\"x\": 1, \"y\": 2".to_owned()),
        "{{gabarit}}" => Some("{{n}}".to_owned()),
        _ => None,
    };
    let checked = |written: &str| check(written, Syntax::Json, value);
    for valid in [
        "",
        "{{n}}",
        "{\"a\": {{n}}, \"b\": \"{{texte}}\"}",
        "{ {{champs}} }",
        "{{vide}}[]",
        "[{{absente}}]",
        "{ {{absente}}: 1}",
    ] {
        checked(valid).unwrap_or_else(|error| panic!("{valid} : {error}"));
    }
    for (written, expected) in [
        // Né dans une valeur : la variable elle-même.
        ("{\n \"é\": {{texte}}}", "2:7 value"),
        ("[1, {{gabarit}}]", "1:5 name"),
        ("[{{vide}}, 1]", "1:10 value"),
        // Après une valeur : la fin de la variable.
        ("[{{n}}", "1:6 bracket"),
        // Ailleurs, comme si la variable n'avait pas été remplacée.
        ("{{vide}}[1 2]", "1:12 comma"),
        ("{\"a\": {{n}} \"b\": 1}", "1:11 comma"),
        ("[\"{{texte}}\", \"x]", "1:15 quote"),
    ] {
        assert_eq!(fault(checked(written)), expected, "{written}");
    }
}

#[test]
fn a_text_nested_too_deeply_is_refused_quickly_and_is_not_a_fault() {
    // Sans plafond, 50 Mo : assez pour le voir, trop peu pour gêner la machine.
    let deep = |open: &str, close: &str| open.repeat(5_000) + &close.repeat(5_000);
    for (text, syntax) in [
        (deep("[", "]"), Syntax::Json),
        (deep("<a>", "</a>"), Syntax::Xml),
    ] {
        let refused = format(&text, syntax).unwrap_err();
        assert_eq!(refused.code, Code::ConvertTooLarge, "{syntax:?}");
        check(&text, syntax, |_| None).unwrap();
    }
    // Sans fin, donc sans rien à écrire : c'est la mémoire qui est bornée.
    let unclosed = "<a>".repeat(2_000_000);
    assert_eq!(
        format(&unclosed, Syntax::Xml).unwrap_err().code,
        Code::ConvertTooLarge
    );
}

#[test]
fn a_start_of_text_is_recognised_as_json_even_when_cut() {
    let text = r#" {"a": [1.5, "é\u00e9\n", true], "b": {}}"#;
    for end in 2..=text.len() {
        assert!(starts_like_json(&text.as_bytes()[..end]), "{end}");
    }
    for text in [
        "",
        "12",
        "\"a\"",
        "[2026-12-24 08:00] démarrage",
        "[INFO] prêt",
        "{% extends %}",
        "{a: 1}",
        "[1] note",
    ] {
        assert!(!starts_like_json(text.as_bytes()), "{text}");
    }
}

#[test]
fn a_reading_error_is_not_a_fault() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disque"))
        }
    }
    for syntax in [Syntax::Json, Syntax::Xml] {
        let read = write(syntax, || Ok(Broken), &[], 100, io::sink());
        assert!(matches!(read, Err(Refusal::Io(_))));
    }
}
