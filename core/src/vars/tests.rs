use super::*;
use crate::error::Code;
use proptest::prelude::*;
use serde_json::json;

mod file;
mod limits;
mod list;

fn var(name: &str, value: VarValue) -> Var {
    let name = name.to_owned();
    Var { name, value }
}

/// Valeur telle que le fichier l'écrirait.
fn template(name: &str, value: impl Into<Value>) -> Var {
    let json = match value.into() {
        Value::String(text) => text.as_str().into(),
        value => {
            let text = value.to_string();
            Json::parse(&text).unwrap_or_else(|| Json::scalar(&text))
        }
    };
    var(name, VarValue::Template(json))
}

fn literal(name: &str, value: impl Into<Value>) -> Var {
    var(name, VarValue::Literal(value.into()))
}

fn secret(name: &str, text: &str) -> Var {
    var(name, VarValue::Secret(Secret::new(text.to_owned()), None))
}

/// Secret déclaré de type objet, donc lisible par chemin.
fn secret_object(name: &str, object: &Value) -> Var {
    let text = Secret::new(object.to_string());
    var(name, VarValue::Secret(text, Some(ValueType::Object)))
}

/// Texte entre les guillemets d'un JSON.
fn escaped(text: &str) -> String {
    text.replace('\\', r"\\").replace('"', "\\\"")
}

/// Dossier ou environnement de ce nom, déclaré dans un fichier de ce nom.
fn document(name: &str) -> Document {
    Document {
        name: name.to_owned(),
        path: RelPath::new(name).unwrap(),
    }
}

/// Une seule portée.
fn scope(vars: Vec<Var>) -> Scopes {
    let mut scopes = Scopes::default();
    scopes.add(Origin::Collection, vars);
    scopes
}

fn text(vars: Vec<Var>, gabarit: &str) -> String {
    scope(vars).render(gabarit).unwrap().text
}

fn error(vars: Vec<Var>, gabarit: &str) -> crate::error::Error {
    scope(vars).render(gabarit).err().unwrap()
}

fn missing_names(rendered: &Rendered) -> Vec<(&str, bool)> {
    rendered
        .missing
        .iter()
        .map(|missing| (missing.name.as_str(), missing.secret))
        .collect()
}

fn secret_texts(rendered: &Rendered) -> Vec<&str> {
    rendered.secrets.iter().map(Secret::expose).collect()
}

// Priorités.

/// Les portées sont ajoutées dans le désordre, puis retirées de la plus forte à la plus faible.
#[test]
fn the_strongest_scope_wins_whatever_the_order_of_addition() {
    let ranked = [
        Origin::Runtime,
        Origin::Request,
        Origin::Folder(document("proche")),
        Origin::Environment(document("enfant")),
        Origin::Collection,
        Origin::Global,
    ];
    for strongest in 0..ranked.len() {
        let mut scopes = Scopes::default();
        for index in [3, 0, 5, 2, 4, 1] {
            if index >= strongest {
                scopes.add(ranked[index].clone(), vec![literal("v", index)]);
            }
        }

        let rendered = scopes.render("{{v}}").unwrap();

        assert_eq!(rendered.text, strongest.to_string());
        assert_eq!(rendered.uses[0].origin, ranked[strongest]);
    }
}

#[test]
fn at_equal_rank_the_last_added_wins() {
    let mut scopes = Scopes::default();
    for name in ["parent", "enfant"] {
        scopes.add(
            Origin::Environment(document(name)),
            vec![literal("e", name)],
        );
        scopes.add(Origin::Folder(document(name)), vec![literal("d", name)]);
    }

    let rendered = scopes.render("{{e}} {{d}}").unwrap();

    assert_eq!(rendered.text, "enfant enfant");
}

/// Bruno laisse le secret du parent gagner ; ici, l'enfant l'emporte toujours.
#[test]
fn a_child_environment_overrides_a_secret_of_its_parent() {
    let mut scopes = Scopes::default();
    scopes.add(
        Origin::Environment(document("parent")),
        vec![secret("v", "p")],
    );
    scopes.add(
        Origin::Environment(document("enfant")),
        vec![template("v", "e")],
    );

    assert_eq!(scopes.render("{{v}}").unwrap().text, "e");
}

#[test]
fn in_one_list_the_last_duplicate_wins_but_a_secret_always_does() {
    let plain = |value: &str| template("v", value);

    assert_eq!(text(vec![plain("1"), plain("2")], "{{v}}"), "2");
    assert_eq!(text(vec![secret("v", "s"), plain("2")], "{{v}}"), "s");
    assert_eq!(
        text(vec![var("v", VarValue::MissingSecret), plain("2")], "{{v}}"),
        "{{v}}"
    );
}

// Syntaxe.

#[test]
fn placeholders_are_found_as_bruno_finds_them() {
    let cases = [
        ("a{{v}}b{{v}}", "aXbX"),
        // Bruno ne tolère pas d'espace autour du nom.
        ("{{ v }}", "{{ v }}"),
        ("{{v}", "{{v}"),
        ("{{}}{{v}}", "{{}}X"),
        ("{{v}x}}{{v}}", "{{v}x}}X"),
        // Le nom va des premières accolades ouvrantes à la première fermante.
        ("{{{v}}}", "{{{v}}}"),
        ("{{a{{v}}", "{{a{{v}}"),
        ("{{v}}}}", "X}}"),
        ("é{{v}}😀", "éX😀"),
    ];
    for (gabarit, expected) in cases {
        assert_eq!(text(vec![template("v", "X")], gabarit), expected);
    }
}

/// Du JSON ordinaire contient `{{}}` : le signaler ferait refuser l'envoi.
#[test]
fn empty_braces_are_not_a_missing_variable() {
    let rendered = scope(vec![]).render(r#"{"a":{{}}}"#).unwrap();

    assert_eq!(rendered.text, r#"{"a":{{}}}"#);
    assert!(rendered.missing.is_empty());
}

#[test]
fn a_name_may_contain_spaces_and_accents() {
    assert_eq!(
        text(vec![template("clé d'accès", 1)], "{{clé d'accès}}"),
        "1"
    );
}

/// Résultats relevés avec `interpolate` de `@usebruno/common` 0.28.
#[test]
fn a_path_reads_inside_an_object() {
    let user = json!({
        "nom": "Aé😀b",
        "tags": ["a", {"b.c": true, "it's": "q"}],
        "rien": null,
        "o": {"x": {"y": "z"}},
        "1.5": "un et demi",
        "": {"a": "vide"},
        "5": "cinq",
    });
    let cases = [
        ("u.nom", "Aé😀b"),
        ("u.tags[0]", "a"),
        ("u.tags[1]['b.c']", "true"),
        ("u.tags[1][\"b.c\"]", "true"),
        ("u['nom']", "Aé😀b"),
        ("u.tags", r#"["a",{"b.c":true,"it's":"q"}]"#),
        ("u.rien", "null"),
        // Points et crochets séparent les clés, sans autre rôle.
        ("u.tags.0", "a"),
        ("u.tags.[0]", "a"),
        ("u[tags][0]", "a"),
        ("u.[o].x.y", "z"),
        ("u[o.x.y]", "z"),
        ("[u].o.x.y", "z"),
        ("u.o.x.y]", "z"),
        ("u.tags[0", "a"),
        (r"u.tags[1]['it\'s']", "q"),
        ("u[1.5]", "un et demi"),
        ("u[.5]", "cinq"),
        ("u[5.]", "cinq"),
        ("u..a", "vide"),
        ("u[].a", "vide"),
        // Un texte se lit par unité UTF-16.
        ("u.nom[1]", "é"),
        ("u.nom[4]", "b"),
        ("seul[0]", "S"),
    ];
    for (path, expected) in cases {
        let vars = vec![template("u", user.clone()), template("seul", "Seul")];
        assert_eq!(text(vars, &format!("{{{{{path}}}}}")), expected, "{path}");
    }
}

#[test]
fn a_path_leading_nowhere_is_missing() {
    let user = json!({"nom": "A😀", "tags": ["a", ["b", "c"]]});
    for path in [
        "u.x",
        "u.tags[2]",
        "u.tags[-1]",
        "u.tags[00]",
        "u.tags[+0]",
        "u.tags[ 0 ]",
        "u.tags[1.0]",
        "u.nom.x",
        "u.nom[00]",
        "u.nom[9]",
        // Moitié d'un caractère : Bruno envoie ici un texte abîmé.
        "u.nom[1]",
        "u.",
        "u..nom",
        "u]",
        "u[",
        "u[0",
        "u['nom]",
        "u[]",
        ".u",
        "[.]",
        "u.tags[99999999999999999999999]",
    ] {
        let gabarit = format!("{{{{{path}}}}}");

        let rendered = scope(vec![template("u", user.clone())])
            .render(&gabarit)
            .unwrap();

        assert_eq!(rendered.text, gabarit);
        assert_eq!(missing_names(&rendered), [(path, false)]);
        assert!(rendered.uses.is_empty(), "{path}");
    }
}

/// Même venu d'une portée plus faible : Bruno cherche le nom entier dans l'ensemble des portées.
#[test]
fn a_dotted_name_wins_over_a_path() {
    let mut scopes = Scopes::default();
    scopes.add(
        Origin::Runtime,
        vec![literal("u", json!({"nom": "chemin"}))],
    );
    scopes.add(Origin::Global, vec![literal("u.nom", "entier")]);

    let rendered = scopes.render("{{u.nom}}").unwrap();

    assert_eq!(rendered.text, "entier");
    assert_eq!(rendered.uses[0].origin, Origin::Global);
}

#[test]
fn values_are_shown_in_compact_form_without_loss() {
    let cases = [
        (json!(1.0), "1.0"),
        (json!(u64::MAX), "18446744073709551615"),
        (json!(false), "false"),
        (json!(null), "null"),
        (json!(""), ""),
        (json!({"b": [1, "é"], "a": {}}), r#"{"b":[1,"é"],"a":{}}"#),
    ];
    for (value, expected) in cases {
        assert_eq!(text(vec![template("v", value.clone())], "{{v}}"), expected);
        assert_eq!(text(vec![literal("v", value)], "{{v}}"), expected);
    }
}

// Variables sans valeur.

#[test]
fn an_unknown_variable_stays_written_and_is_reported_once() {
    let vars = vec![template("a", "{{x}}")];

    let rendered = scope(vars).render("{{x}} {{a}} {{x}} {{y}}").unwrap();

    assert_eq!(rendered.text, "{{x}} {{x}} {{x}} {{y}}");
    assert_eq!(missing_names(&rendered), [("x", false), ("y", false)]);
}

#[test]
fn an_empty_value_is_not_missing() {
    let rendered = scope(vec![template("v", "")]).render("[{{v}}]").unwrap();

    assert_eq!(rendered.text, "[]");
    assert!(rendered.missing.is_empty());
}

#[test]
fn dynamic_values_are_generated_only_in_templates() {
    let vars = scope(vec![
        template("$guid", "x"),
        template("nested", "{{$guid}}"),
        literal("raw", "{{$guid}}"),
    ]);
    let render = || {
        vars.render("{{nested}} {{raw}} {{$randomInt}} {{$timestamp}} {{$isoTimestamp}} {{$randomEmail}} {{$randomFirstName}}").unwrap()
    };
    let result = render();
    assert!(result.missing.is_empty());
    let fields: Vec<_> = result.text.split(' ').collect();
    assert_eq!(
        uuid::Uuid::parse_str(fields[0]).unwrap().get_version_num(),
        4
    );
    assert_eq!(fields[1], "{{$guid}}");
    assert!(fields[2].parse::<u16>().unwrap() <= 1000);
    assert!(fields[3].parse::<i64>().unwrap() > 0);
    assert_eq!(fields[4].len(), 24);
    assert!(fields[4].ends_with('Z'));
    assert!(fields[5].ends_with("@example.org"));
    assert!(!fields[6].is_empty());
    assert!(!render().text.starts_with(fields[0]));
}

#[test]
fn names_reserved_for_dynamic_and_process_variables_cannot_be_shadowed() {
    let vars = || {
        vec![
            template("$unknown", "x"),
            template("process", json!({"env": {"HOME": "x"}})),
            template("process.env.HOME", "x"),
            template("process.environment", "ok"),
        ]
    };
    for name in [
        "$unknown",
        "process.env",
        "process.env.HOME",
        "process.env['HOME']",
        "process['env'].HOME",
    ] {
        let rendered = scope(vars()).render(&format!("{{{{{name}}}}}")).unwrap();
        assert_eq!(missing_names(&rendered), [(name, false)]);
    }
    assert_eq!(text(vars(), "{{process.environment}}"), "ok");
}

#[test]
fn a_missing_secret_hides_weaker_scopes_and_is_reported_by_its_name() {
    let mut scopes = Scopes::default();
    scopes.add(Origin::Global, vec![literal("s", json!({"a": 1}))]);
    scopes.add(Origin::Collection, vec![var("s", VarValue::MissingSecret)]);

    let rendered = scopes.render("{{s}} {{s.a}}").unwrap();

    assert_eq!(rendered.text, "{{s}} {{s.a}}");
    assert_eq!(missing_names(&rendered), [("s", true)]);
    assert!(rendered.uses.is_empty());
}

// Provenance et secrets.

#[test]
fn each_variable_used_is_listed_once_with_its_origin() {
    let mut scopes = Scopes::default();
    scopes.add(
        Origin::Environment(document("Recette")),
        vec![secret("jeton", "abc")],
    );
    scopes.add(
        Origin::Request,
        vec![
            template("auth", "Bearer {{jeton}}"),
            template("o", json!({"a": 1, "b": 2})),
            template("inutile", ""),
        ],
    );

    let rendered = scopes
        .render("{{auth}} {{o.a}}{{o.b}} {{jeton}} {{auth}}")
        .unwrap();

    let used = |name: &str, origin, secret| Use {
        name: name.into(),
        origin,
        secret,
        by_script: false,
    };
    assert_eq!(rendered.text, "Bearer abc 12 abc Bearer abc");
    assert_eq!(
        rendered.uses,
        [
            used("auth", Origin::Request, false),
            used("jeton", Origin::Environment(document("Recette")), true),
            used("o", Origin::Request, false),
        ]
    );
    assert_eq!(secret_texts(&rendered), ["abc"]);
}

#[test]
fn only_the_secrets_employed_are_listed() {
    let vars = vec![
        secret("cité", "1"),
        secret("ignoré", "2"),
        secret_object("compte", &json!({"id": "moi", "mdp": "3"})),
    ];

    let rendered = scope(vars).render("{{cité}} {{compte.mdp}}").unwrap();

    assert_eq!(rendered.text, "1 3");
    assert_eq!(secret_texts(&rendered), ["1", "3"]);
}

/// Un serveur qui renvoie l'objet réindenté ne doit rien montrer : chaque valeur est donnée à part.
/// Vaut aussi pour un objet collé dans un secret sans type.
#[test]
fn a_secret_object_cited_whole_lists_the_values_it_holds() {
    let object =
        json!({"user": "moi", "mdp": "p4\"ss", "vide": "", "ok": true, "liste": [{"pin": 1234}]});
    let whole = object.to_string();
    let whole_escaped = escaped(&whole);
    let mut expected = [&whole, &whole_escaped, "moi", "p4\"ss", r#"p4\"ss"#, "1234"];
    expected.sort_unstable();
    for var in [secret("s", &whole), secret_object("s", &object)] {
        let rendered = scope(vec![var]).render("{{s}}").unwrap();

        assert_eq!(secret_texts(&rendered), expected);
    }
}

/// Un booléen ou `null` n'est jamais donné : masquer chaque `true` d'une réponse la rendrait illisible.
/// Le texte « true », lui, est une valeur comme une autre.
#[test]
fn a_secret_read_by_path_lists_the_same_values_as_the_whole_object() {
    let inner = r#"{"pin":12}"#;
    let object = json!({
        "actif": true, "rien": null, "n": 0, "vide": "", "mot": "true", "mdp": "p4\"ss", "json": inner,
    });
    let secrets_of = |gabarit: &str| {
        let rendered = scope(vec![secret_object("s", &object)])
            .render(gabarit)
            .unwrap();
        assert!(rendered.uses[0].secret, "{gabarit}");
        rendered.secrets
    };
    let cases: [(&str, &[&str]); 7] = [
        ("actif", &[]),
        ("rien", &[]),
        ("n", &["0"]),
        ("vide", &[]),
        ("mot", &["true"]),
        ("mdp", &["p4\"ss", r#"p4\"ss"#]),
        ("json", &["12", inner, r#"{\"pin\":12}"#]),
    ];
    let mut by_path = vec![object.to_string(), escaped(&object.to_string())];
    for (field, expected) in cases {
        let listed = secrets_of(&format!("{{{{s.{field}}}}}"));
        let listed: Vec<_> = listed.iter().map(Secret::expose).collect();
        assert_eq!(listed, expected, "{field}");
        by_path.extend(listed.into_iter().map(str::to_owned));
    }
    by_path.sort_unstable();

    let whole = secrets_of("{{s}}");

    let whole: Vec<_> = whole.iter().map(Secret::expose).collect();
    assert_eq!(whole, by_path);
}

/// Sans cela, un gros secret cité sous trente écritures remplirait la mémoire.
#[test]
fn a_secret_value_is_listed_once_however_it_is_written() {
    let vars = vec![
        secret_object("s", &json!([1, 1, [1]])),
        secret("autre", "1"),
    ];

    let rendered = scope(vars)
        .render("{{s}}{{[s]}}{{[[s]}}{{s[0]}}{{s[1]}}{{s[2]}}{{autre}}")
        .unwrap();

    assert_eq!(secret_texts(&rendered), ["1", "[1,1,[1]]", "[1]"]);
}

/// Un serveur renvoie souvent ce qu'il a reçu dans un JSON. Le second secret est ici l'écriture
/// échappée du premier : il lui faut quand même la sienne.
#[test]
fn a_secret_is_also_listed_as_json_writes_it() {
    let vars = || vec![secret("a", "\""), secret("b", r#"\""#)];
    for gabarit in ["{{a}}{{b}}", "{{b}}{{a}}"] {
        let rendered = scope(vars()).render(gabarit).unwrap();

        assert_eq!(secret_texts(&rendered), ["\"", r#"\""#, r#"\\\""#]);
    }
}

// Substitution pure (D-SAFE-03).

#[test]
fn a_literal_or_secret_value_is_never_read_again() {
    let hostile = "{{c}} {{o.x}}";
    let vars = || {
        vec![
            literal("serveur", hostile),
            literal("objet", json!({"x": hostile})),
            secret("mdp", hostile),
            template("cite", "<{{serveur}}{{mdp}}>"),
            template("dans", json!({"k": "{{serveur}}"})),
            template("c", "FUITE"),
        ]
    };
    let cases = [
        ("{{serveur}}", hostile.to_owned()),
        ("{{objet.x}}", hostile.to_owned()),
        ("{{objet}}", format!(r#"{{"x":"{hostile}"}}"#)),
        ("{{mdp}}", hostile.to_owned()),
        ("{{cite}}", format!("<{hostile}{hostile}>")),
        ("{{dans}}", format!(r#"{{"k":"{hostile}"}}"#)),
        ("{{dans.k}}", hostile.to_owned()),
    ];
    for (gabarit, expected) in cases {
        let rendered = scope(vars()).render(gabarit).unwrap();
        assert_eq!(rendered.text, expected, "{gabarit}");
        assert!(rendered.missing.is_empty(), "{gabarit}");
    }
}

#[test]
fn a_placeholder_split_between_two_values_is_not_read() {
    let vars = vec![
        literal("ouvre", "{{"),
        template("ouvre2", "{"),
        template("c", "FUITE"),
    ];

    assert_eq!(text(vars, "{{ouvre}}c}} {{ouvre2}}{c}}"), "{{c}} {{c}}");
}

#[test]
fn a_template_value_is_substituted_in_turn() {
    let vars = vec![
        template("base", "https://{{hote}}/{{o.v}}"),
        template("hote", "{{sous}}.test"),
        template("sous", "api"),
        template("o", json!({"v": "{{sous}}", "w": ["{{hote}}"]})),
    ];

    assert_eq!(
        text(vars, "{{base}} {{o}}"),
        r#"https://api.test/api {"v":"api","w":["api.test"]}"#
    );
}

// Propriétés.

/// Texte riche en accolades, crochets et caractères de plusieurs octets.
const SYNTAX: &str = "(\\{\\{|\\}\\}|\\{|\\}|a|b|\\.|\\[|\\]|0|'|\"|\\$|é|😀| |\\n){0,24}";

proptest! {
    #[test]
    fn a_text_without_opening_braces_is_unchanged(input in "(\\{?[^{])*") {
        let rendered = scope(vec![template("a", "X")]).render(&input).unwrap();
        prop_assert_eq!(rendered.text, input);
        prop_assert!(rendered.uses.is_empty() && rendered.missing.is_empty());
    }

    #[test]
    fn a_literal_value_is_unchanged(value in prop_oneof![SYNTAX, any::<String>()]) {
        let vars = vec![
            literal("v", value.clone()),
            template("t", "<{{v}}>"),
            template("a", "FUITE"),
        ];
        let rendered = scope(vars).render("{{v}}|{{t}}").unwrap();
        prop_assert_eq!(rendered.text, format!("{value}|<{value}>"));
        prop_assert!(rendered.missing.is_empty());
    }

    /// Un nom fait surtout de ponctuation : l'essai précédent n'en forme presque jamais.
    #[test]
    fn any_path_is_read_or_missing(path in "([ab0é'\"\\\\]|[.\\[\\]]){1,6}") {
        let vars = vec![template("a", json!({"a": ["é", {"b": 1}]})), template("b", "texte")];
        let gabarit = format!("{{{{{path}}}}}");
        let rendered = scope(vars).render(&gabarit).unwrap();
        if rendered.uses.is_empty() {
            prop_assert_eq!(&rendered.text, &gabarit);
            prop_assert_eq!(missing_names(&rendered), [(path.as_str(), false)]);
        } else {
            prop_assert!(rendered.missing.is_empty());
        }
    }

    /// Tout nom sans valeur reste écrit ; la seule erreur possible ici est un cycle.
    #[test]
    fn any_input_gives_a_text_or_a_cycle(input in SYNTAX, a in SYNTAX, b in SYNTAX) {
        let vars = vec![template("a", a.clone()), template("b", json!({"a": [b, a]}))];
        match scope(vars).render(&input) {
            Ok(rendered) => for missing in &rendered.missing {
                let written = format!("{{{{{}}}}}", missing.name);
                prop_assert!(rendered.text.contains(&written), "{}", written);
            },
            Err(error) => prop_assert_eq!(error.code, Code::VarsCycle),
        }
    }
}
