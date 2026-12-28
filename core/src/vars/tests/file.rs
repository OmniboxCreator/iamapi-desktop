//! Lecture du modèle : `from_model`.

use super::*;
use crate::model::{Variable, VariableValue, Variant};

fn typed(name: &str, kind: Option<ValueType>, data: &str) -> Variable {
    let data = data.into();
    let value = model::Selectable::One(VariableValue { kind, data });
    variable(name, VariableContent::Value(value))
}

fn variable(name: &str, content: VariableContent) -> Variable {
    Variable {
        name: name.into(),
        content,
        description: None,
        disabled: false,
    }
}

fn no_secret(_: &str) -> Option<Secret> {
    None
}

/// La même valeur, publique puis secrète : cocher « secret » ne change pas ce qui part.
fn public_and_secret(name: &str, kind: Option<ValueType>, data: &str) -> [Vec<Var>; 2] {
    let vault = |_: &str| Some(Secret::new(data.to_owned()));
    [
        from_model(&[typed(name, kind, data)], no_secret),
        from_model(&[variable(name, VariableContent::Secret(kind))], vault),
    ]
}

#[test]
fn values_of_the_file_are_shown_as_written() {
    use ValueType::*;
    let huge = "123456789012345678901234567890";
    let cases = [
        (None, "texte", "texte"),
        (Some(String), "007", "007"),
        (Some(Number), "1.0", "1.0"),
        (Some(Number), huge, huge),
        (Some(Number), "{{autre}}", "42"),
        (Some(Boolean), "true", "true"),
        (Some(Null), "null", "null"),
        (Some(Object), "{ \"a\": [1, 1.0] }", r#"{"a":[1,1.0]}"#),
        (Some(Object), "[ 1 ]", "[1]"),
        (
            Some(Object),
            r#"{ "n": [1.10, 1e3, -0, 1E-7, 1e999, 123456789012345678901234567890], "t": "\u00e9 \"2.0" }"#,
            r#"{"n":[1.10,1e3,-0,1E-7,1e999,123456789012345678901234567890],"t":"é \"2.0"}"#,
        ),
    ];
    for (kind, data, expected) in cases {
        let vars = [typed("v", kind, data), typed("autre", None, "42")];
        assert_eq!(text(from_model(&vars, no_secret), "{{v}}"), expected);
    }
}

#[test]
fn a_number_inside_an_object_keeps_its_writing() {
    let object = r#"{"a": [1.10, {"b": 12345678901234567890123}]}"#;
    let cases = [
        ("{{v.a[0]}}", "1.10"),
        ("{{v.a[1].b}}", "12345678901234567890123"),
        ("{{v.a[1]}}", r#"{"b":12345678901234567890123}"#),
        ("{{v}}", r#"{"a":[1.10,{"b":12345678901234567890123}]}"#),
    ];
    for (gabarit, expected) in cases {
        for vars in public_and_secret("v", Some(ValueType::Object), object) {
            assert_eq!(text(vars, gabarit), expected);
        }
    }
}

#[test]
fn only_a_valid_object_can_be_read_by_path() {
    let data = r#"{"a": {"b": "ok"}}"#;
    for (kind, expected) in [
        (Some(ValueType::Object), "ok"),
        (None, "{{v.a.b}}"),
        (Some(ValueType::String), "{{v.a.b}}"),
    ] {
        for vars in public_and_secret("v", kind, data) {
            assert_eq!(text(vars, "{{v.a.b}}"), expected);
        }
    }
}

/// `{{port[0]}}` vaut un chiffre si `port` est un texte, rien si c'est un nombre.
#[test]
fn only_a_text_can_be_read_letter_by_letter() {
    use ValueType::*;
    for (kind, data, expected) in [
        (None, "8080", "8"),
        (Some(String), "8080", "8"),
        (Some(Number), "8080", "{{v[0]}}"),
        (Some(Boolean), "true", "{{v[0]}}"),
        (Some(Null), "null", "{{v[0]}}"),
    ] {
        let vars = from_model(&[typed("v", kind, data)], no_secret);
        assert_eq!(text(vars, "{{v[0]}}"), expected);
    }
}

/// Une lettre seule ne se masque pas : écrites bout à bout, elles montreraient le secret partout.
#[test]
fn a_secret_is_never_read_letter_by_letter() {
    use ValueType::*;
    let object = r#"{"a": "mot", "b": [["un"]]}"#;
    for (kind, data, placeholder) in [
        (None, "8080", "{{v[0]}}"),
        (Some(String), "8080", "{{v[0]}}"),
        // Déclaré objet, lu comme un texte.
        (Some(Object), "8080", "{{v[0]}}"),
        (Some(Object), object, "{{v.a[0]}}"),
        (Some(Object), object, "{{v.b[0][0][1]}}"),
    ] {
        let [_, vars] = public_and_secret("v", kind, data);
        let rendered = scope(vars).render(placeholder).unwrap();
        assert_eq!(rendered.text, placeholder);
        let name = &placeholder[2..placeholder.len() - 2];
        assert_eq!(missing_names(&rendered), [(name, false)]);
        assert!(rendered.secrets.is_empty(), "{placeholder}");
    }
    let [_, vars] = public_and_secret("v", Some(Object), object);
    assert_eq!(text(vars, "{{v.a}} {{v.b[0][0]}}"), "mot un");
}

/// `{"id": {{id}}}` n'est du JSON qu'une fois substitué.
#[test]
fn an_object_with_invalid_json_keeps_its_text() {
    let vars = [
        typed("v", Some(ValueType::Object), r#"{ "id": {{id}} }"#),
        typed("id", Some(ValueType::Number), "7"),
        typed("mot", Some(ValueType::Object), " 12 "),
        typed("faute", Some(ValueType::Object), "[1, 02]"),
    ];

    let vars = from_model(&vars, no_secret);

    assert_eq!(
        text(vars, "{{v}}{{mot}}{{faute}}"),
        r#"{ "id": 7 } 12 [1, 02]"#
    );
}

#[test]
fn disabled_lines_are_ignored() {
    let disabled = Variable {
        disabled: true,
        ..typed("v", None, "non")
    };

    let vars = from_model(&[typed("v", None, "oui"), disabled], no_secret);

    assert_eq!(text(vars, "{{v}}"), "oui");
}

#[test]
fn the_selected_variant_is_used() {
    let variant = |data: &str, selected| Variant {
        title: data.into(),
        selected,
        content: Some(VariableValue {
            kind: None,
            data: data.into(),
        }),
    };
    let variants = |list| {
        variable(
            "v",
            VariableContent::Value(model::Selectable::Variants(list)),
        )
    };

    let chosen = variants(vec![variant("a", false), variant("b", true)]);
    let empty = variants(vec![]);

    assert_eq!(text(from_model(&[chosen], no_secret), "{{v}}"), "b");
    assert_eq!(text(from_model(&[empty], no_secret), "[{{v}}]"), "[]");
}

#[test]
fn secrets_come_from_the_given_function_or_are_missing() {
    let secret_of = |name: &str, kind| variable(name, VariableContent::Secret(kind));
    let vars = [
        secret_of("jeton", None),
        secret_of("compte", Some(ValueType::Object)),
        secret_of("absent", None),
    ];
    let vault = |name: &str| match name {
        "jeton" => Some(Secret::new("{{x}}".to_owned())),
        "compte" => Some(Secret::new("{ \"mdp\": \"p\" }".to_owned())),
        _ => None,
    };

    let rendered = scope(from_model(&vars, vault))
        .render("{{jeton}} {{compte}} {{compte.mdp}} {{absent}}")
        .unwrap();

    assert_eq!(rendered.text, "{{x}} {\"mdp\":\"p\"} p {{absent}}");
    assert_eq!(
        secret_texts(&rendered),
        ["p", r#"{"mdp":"p"}"#, r#"{\"mdp\":\"p\"}"#, "{{x}}"]
    );
    assert_eq!(missing_names(&rendered), [("absent", true)]);
}

#[test]
fn raw_value_key_preserves_object_fields_and_number_spelling() {
    let source = r#"{"nested":{"$serde_json::private::RawValue":"null","amount":1.10}}"#;
    for vars in public_and_secret("v", Some(ValueType::Object), source) {
        assert_eq!(text(vars, "{{v.nested.amount}}"), "1.10");
    }
}
