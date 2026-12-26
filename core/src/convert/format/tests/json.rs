use super::*;
use proptest::prelude::*;
use serde_json::Value;

fn pretty(text: &str) -> String {
    format(text, Syntax::Json).unwrap_or_else(|error| panic!("{text} : {error}"))
}

#[test]
fn only_blanks_change() {
    let text = r#"{"a":[],"b" : { } ,"c":[1,{"d":"x,{\"y\\"}],"n":1.50e+3,"n":12345678901234567890, "e":[ 1.0,1e400,-0,-0.0E-1 ,true,false,null],"é":"\/\u00E9 }"}"#;
    let expected = r#"{
  "a": [],
  "b": {},
  "c": [
    1,
    {
      "d": "x,{\"y\\"
    }
  ],
  "n": 1.50e+3,
  "n": 12345678901234567890,
  "e": [
    1.0,
    1e400,
    -0,
    -0.0E-1,
    true,
    false,
    null
  ],
  "é": "\/\u00E9 }"
}"#;
    assert_eq!(pretty(text), expected);
    assert_eq!(pretty(expected), expected);
    for scalar in ["1", "\"a\"", "null", "", " \n"] {
        assert_eq!(pretty(scalar), scalar.trim());
    }
}

#[test]
fn variables_are_copied_as_written() {
    for (text, expected) in [
        (
            r#"{"a":{{remise}},"b":"{{magasin}}"}"#,
            "{\n  \"a\": {{remise}},\n  \"b\": \"{{magasin}}\"\n}",
        ),
        (
            r#"[{{a}},{{b c}} ,-{{n}},{{n}}.5,{{x}}{{y}}]"#,
            "[\n  {{a}},\n  {{b c}},\n  -{{n}},\n  {{n}}.5,\n  {{x}}{{y}}\n]",
        ),
        (
            r#"{ {{cle}}:1,{{champs}},{{autres}}}"#,
            "{\n  {{cle}}: 1,\n  {{champs}},\n  {{autres}}\n}",
        ),
        // Un nom peut contenir des guillemets, dans une chaîne ou non.
        (
            r#"["{{o["a"]}}",{{o["b"]}}]"#,
            "[\n  \"{{o[\"a\"]}}\",\n  {{o[\"b\"]}}\n]",
        ),
        ("{{tout}}", "{{tout}}"),
    ] {
        assert_eq!(pretty(text), expected);
    }
    // Ni fermée, ni nommée : ce n'est pas une variable.
    for text in ["{\"a\":{{b}", "[{{}}]"] {
        fault(format(text, Syntax::Json));
    }
}

/// Mêmes cas que le faux cœur (`fake/json.test.ts`), puis les autres.
#[test]
fn a_fault_says_where_and_what_is_expected() {
    for (text, expected) in [
        ("{\n  \"a\": 12.5\n  \"b\": 1\n}", "2:11 comma"),
        ("{\"a\": 1,}", "1:8 no_comma"),
        ("{\"a\" 1}", "1:6 colon"),
        ("{a: 1}", "1:2 name"),
        ("{\"a\": \"x}", "1:7 quote"),
        ("[1, 2", "1:5 bracket"),
        ("{\"é\": [1}", "1:9 bracket"),
        ("{\"a\": tru}", "1:7 value"),
        ("{} x", "1:4 end"),
        ("[1 2]", "1:4 comma"),
        ("[1,\n2,\n]", "2:2 no_comma"),
        ("[1,,2]", "1:4 value"),
        ("[,1]", "1:2 value"),
        ("{,}", "1:2 name"),
        ("{\"a\":}", "1:6 value"),
        ("{\"a\"}", "1:5 colon"),
        ("{\"a\":1", "1:6 brace"),
        ("{\"a\":", "1:5 brace"),
        ("[{\"a\":1]", "1:8 brace"),
        ("]", "1:1 value"),
        ("{}}", "1:3 end"),
        ("01", "1:1 value"),
        ("[-]", "1:2 value"),
        ("[1.]", "1:2 value"),
        ("[1e]", "1:2 value"),
        ("[+1]", "1:2 value"),
        ("[NaN]", "1:2 value"),
        ("[nulle]", "1:2 value"),
        ("[\"a\tb\"]", "1:2 quote"),
        ("[\"a\nb\"]", "1:2 quote"),
        ("[\"\\x\"]", "1:2 quote"),
        ("[\"\\u12g4\"]", "1:2 quote"),
        ("// a\n1", "1:1 value"),
        ("{'a': 1}", "1:2 name"),
    ] {
        assert_eq!(fault(format(text, Syntax::Json)), expected, "{text}");
    }
}

proptest! {
    /// Même contenu que `serde_json`, mêmes textes refusés, quelle que soit la façon de le lire. L'exposant est négatif :
    /// `serde_json` refuse un nombre trop grand, `1e310`, que nous gardons tel quel.
    #[test]
    fn agrees_with_serde_json(
        text in prop::collection::vec(prop::sample::select(vec![
            "{", "}", "[", "]", ",", ":", "\"a\"", "\"é\\n\"", "\"b\":", "1", "-0.5e-3", "true", "null", " ", "\n", "\"", "0", "x", "[1,2]", "{\"k\":[]}",
        ]), 0..12),
        piece in 1..9_usize,
    ) {
        let text = text.concat();
        let expected = serde_json::from_str::<Value>(&text);
        match streamed(&text, Syntax::Json, piece) {
            Ok(out) if text.trim().is_empty() => prop_assert_eq!(out, ""),
            Ok(out) => {
                let expected = expected.map_err(|error| TestCaseError::fail(format!("{text} accepté : {error}")))?;
                prop_assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), expected.clone());
                let bare = |text: &str| text.replace([' ', '\n'], "");
                prop_assert_eq!(bare(&out), bare(&text));
                // `serde_json` écrit la même mise en page.
                if !text.contains("\"\"") {
                    let theirs = serde_json::to_string_pretty(&expected).unwrap();
                    prop_assert!(expected_differs(&text) || out == theirs, "{} / {}", out, theirs);
                }
            }
            Err(Refusal::Syntax(fault)) => {
                prop_assert!(expected.is_err(), "{} refusé : {:?}", text, fault);
                prop_assert!(fault.at < text.len() as u64);
            }
            Err(other) => prop_assert!(false, "{:?}", other),
        }
    }
}

/// `serde_json` réunit les clés en double et récrit les nombres et les échappements.
fn expected_differs(text: &str) -> bool {
    ["-0.5e-3", "\"a\"", "\"b\":", "\"k\""]
        .iter()
        .any(|part| text.contains(part))
}
