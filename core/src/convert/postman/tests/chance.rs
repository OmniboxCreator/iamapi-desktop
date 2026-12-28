//! Fichiers abîmés au hasard, et fichiers faits pour nuire : ni panique, ni pile épuisée, ni élément perdu.

use super::*;
use proptest::prelude::*;

const TEXTS: [&str; 26] = [
    "",
    "noauth",
    "basic",
    "bearer",
    "oauth2",
    "raw",
    "formdata",
    "urlencoded",
    "graphql",
    "file",
    "json",
    "secret",
    "http",
    "{{a}}",
    "{{$guid}}",
    "http://u:p@h/?token=x",
    "://@",
    "token=x&a",
    "\"token\":\"x",
    "GET",
    "prerequest",
    "é\u{0}\u{85}",
    "{{",
    "x()",
    "a: b\nc",
    "%C3%28",
];

const KEYS: [&str; 42] = [
    "name",
    "item",
    "request",
    "response",
    "url",
    "raw",
    "host",
    "path",
    "query",
    "variable",
    "header",
    "body",
    "mode",
    "auth",
    "type",
    "basic",
    "bearer",
    "oauth2",
    "key",
    "value",
    "disabled",
    "event",
    "listen",
    "script",
    "exec",
    "options",
    "language",
    "formdata",
    "urlencoded",
    "graphql",
    "file",
    "src",
    "description",
    "content",
    "protocolProfileBehavior",
    "originalRequest",
    "disabledSystemHeaders",
    "strictSSL",
    "accessToken",
    "id",
    "method",
    "code",
];

/// Valeurs quelconques, avec les clés que le lecteur cherche.
fn json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        proptest::sample::select(&TEXTS[..]).prop_map(Value::from),
        "[ -~é]{0,10}".prop_map(Value::from),
    ];
    leaf.prop_recursive(6, 60, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
            prop::collection::vec((proptest::sample::select(&KEYS[..]), inner), 0..7).prop_map(
                |fields| {
                    Value::Object(
                        fields
                            .into_iter()
                            .map(|(key, value)| (key.to_owned(), value))
                            .collect(),
                    )
                }
            ),
        ]
    })
}

fn check(plan: &Plan, expected: usize) -> std::result::Result<(), TestCaseError> {
    prop_assert_eq!(plan.requests, expected);
    prop_assert_eq!(
        plan.lines.iter().filter(|line| line.request).count(),
        expected
    );
    let mut paths = HashSet::new();
    for file in &plan.files {
        prop_assert!(yaml::emit(&file.value).is_ok());
        prop_assert!(RelPath::new(file.path.as_str()).is_ok());
        prop_assert!(paths.insert(file.path.as_str()));
        prop_assert_eq!(
            crate::sensitive::in_clear(&file.value),
            Vec::<String>::new()
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3_000))]

    #[test]
    fn any_collection_is_read(items in prop::collection::vec(json(), 0..6), extra in json()) {
        let mut source = with_items(items.into());
        for field in ["auth", "variable", "event", "protocolProfileBehavior"] {
            source[field] = extra[field].clone();
        }
        let expected = requests(&source["item"]);
        check(&planned(&source), expected)?;
    }

    #[test]
    fn any_environment_is_read(values in prop::collection::vec(json(), 0..8)) {
        check(&planned(&json!({ "name": "e", "values": values })), 0)?;
    }

    /// Octets retirés, changés ou ajoutés dans un vrai fichier.
    #[test]
    fn a_damaged_file_is_read_or_refused(at in 0.0..1.0_f64, byte in any::<u8>(), kind in 0..3) {
        let mut bytes = std::fs::read(fixtures().join("abimee.json")).unwrap();
        let at = (bytes.len() as f64 * at) as usize;
        match kind {
            0 => bytes.truncate(at),
            1 => bytes[at] = byte,
            _ => bytes.insert(at, byte),
        }
        if let Err(error) = Import::read(&bytes) {
            prop_assert!(error.code.as_str().starts_with("import."), "{}", error);
        }
    }
}

const PIECES: [&str; 45] = [
    "&token=",
    "?password=",
    " key=",
    ";x=",
    "/cookie=",
    "abcdefgh",
    "valeur-gardee",
    "abcdefgh%2B",
    "YWJjZGVmZ2g=",
    "Bearer ",
    "a b",
    " ",
    "&",
    "?",
    ";",
    "#",
    "/",
    ":",
    "@",
    "=",
    "http://",
    "redis://",
    "https://ada:valeur-gardee@h/",
    "{{x}}",
    "{{token}}",
    "{{",
    "}}",
    "{",
    "}",
    "\"token\": \"",
    "\"",
    "\\",
    "é",
    "%C3%A9",
    "\n",
    "0",
    " token = ",
    "\npassword=",
    ",token=\"",
    " Authorization=Bearer ",
    "token=\\\"",
    "'",
    "{{a b}}",
    "Authorization: Bearer ",
    "\\ntoken: '",
];

/// Remplace chaque référence à l'un de ces secrets par sa valeur.
fn restored(value: &Value, secrets: &[(String, Secret)]) -> Value {
    match value {
        Value::String(text) => {
            let mut restored = String::new();
            let mut rest = text.as_str();
            while let Some((before, name, after)) = next_placeholder(rest) {
                restored.push_str(before);
                match secrets.iter().find(|(known, _)| known == name) {
                    Some((_, secret)) => restored.push_str(secret.expose()),
                    None => restored.push_str(&rest[before.len()..rest.len() - after.len()]),
                }
                rest = after;
            }
            restored.push_str(rest);
            restored.into()
        }
        Value::Array(items) => items.iter().map(|item| restored(item, secrets)).collect(),
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields = fields.map(|(key, field)| (key.clone(), restored(field, secrets)));
            Value::Object(fields.collect())
        }
        other => other.clone(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]

    /// Cacher ne change pas un octet de ce qui part, et ne laisse nulle part une valeur déjà reconnue.
    #[test]
    fn hiding_changes_nothing_that_is_sent(
        texts in prop::collection::vec(prop::collection::vec(proptest::sample::select(&PIECES[..]), 0..9), 6),
    ) {
        let text = |rank: usize| texts[rank].concat();
        let value = json!({
            "http": {
                "url": text(0),
                "headers": [{ "name": "X", "value": text(1) }, { "name": "Authorization", "value": text(2) }],
                "params": [{ "name": "token", "value": text(3), "type": "query" }],
                "body": { "type": "text", "data": text(4) },
                "auth": { "type": "bearer", "token": text(3) },
            },
            "docs": text(5),
        });
        let mut taken = HashSet::new();
        cite(&value, &mut taken);
        let mut hidden = value.clone();
        let mut hider = Hider::new(&taken);
        hider.document(&mut hidden);

        prop_assert_eq!(restored(&hidden, &hider.found), value);
        let names = hider.found.iter().map(|(name, _)| (name.clone(), Secret::new("•")));
        let shown = restored(&hidden, &names.collect::<Vec<_>>()).to_string();
        // `secret` : morceau pris à la fin, d'après une valeur dont il n'est qu'une autre écriture.
        let named = hider.found.iter().filter(|(name, _)| !name.starts_with("secret"));
        for (_, secret) in named {
            for sought in ["abcdefgh", "valeur-gardee"] {
                // Le nom d'une variable se montre, quel qu'il soit.
                let is_named = taken.iter().any(|name| name.contains(sought));
                // L'hôte d'une adresse aussi.
                let is_host = hider.hosts.contains(sought);
                let is_left = secret.expose() == sought && shown.contains(sought);
                prop_assert!(is_named || is_host || !is_left, "{}", shown);
            }
        }
    }
}

fn refusal(text: &str) -> String {
    Import::read(text.as_bytes())
        .err()
        .map_or("lu".to_owned(), |error| error.to_string())
}

#[test]
fn a_broken_json_is_located_without_being_quoted() {
    assert_eq!(
        refusal("{\n  \"é\": MOTDEPASSE\n}"),
        "import.syntax column=8 line=2"
    );
    assert_eq!(
        refusal("{\"info\":{\"name\":\"x\""),
        "import.syntax column=19 line=1"
    );
    assert_eq!(refusal(""), "import.syntax column=1 line=1");
    assert!(refusal("{\"a\":1e999}").starts_with("import.syntax"));
    let latin = Import::read(b"{\n\"a\": \"\xe9\"}").err().unwrap();
    assert_eq!(latin.to_string(), "import.syntax column=7 line=2");
}

#[test]
fn a_byte_order_mark_and_utf_16_are_read() {
    let text = with_items(json!([{ "name": "Été", "request": "http://a.test/" }])).to_string();
    let little: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let big: Vec<u8> = [0xFE, 0xFF]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
        .collect();
    for bytes in [format!("\u{feff}{text}").into_bytes(), little, big] {
        let import = Import::read(&bytes).unwrap();
        assert_eq!(import.plan("x", None).unwrap().lines[0].source, "Été");
    }
}

/// Refusé d'après sa taille, avant d'être lu : le fichier est creux, il ne prend pas de place.
#[test]
fn a_file_too_large_is_refused_before_it_is_read() {
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(200 << 20).unwrap();
    let start = std::time::Instant::now();
    let error = Import::open(file.path()).err().unwrap();
    assert_eq!(error.to_string(), "import.too_large mib=64 values=2000000");
    assert!(start.elapsed().as_secs() < 5);
    assert_eq!(
        Import::open(Path::new("/absent.json"))
            .err()
            .unwrap()
            .to_string(),
        "import.read"
    );
    assert_eq!(
        Import::open(file.path().parent().unwrap())
            .err()
            .unwrap()
            .to_string(),
        "import.read"
    );
}

#[test]
fn too_many_values_items_or_levels_are_refused() {
    let many = format!("{{\"a\":[{}0]}}", "0,".repeat(2_000_000));
    assert_eq!(refusal(&many), "import.too_large mib=64 values=2000000");
    let folders = 60;
    let deep = "{\"item\":[".repeat(folders) + &"]}".repeat(folders);
    let text = with_items(json!(["ICI"]))
        .to_string()
        .replace("\"ICI\"", &deep);
    assert_eq!(refusal(&text), "import.too_deep max=120");
    assert_eq!(refusal(&"[".repeat(1_000_000)), "import.too_deep max=120");
    // Des accolades dans un texte ne comptent pas.
    let text =
        with_items(json!([{ "name": "{".repeat(500), "request": "http://a.test/" }])).to_string();
    assert_eq!(refusal(&text), "lu");
}

/// 100 000 requêtes : `store` ne saurait pas rouvrir une telle collection. Des milliers d'homonymes, si.
#[test]
fn a_huge_collection_is_refused_and_a_large_one_is_planned() {
    let one = json!({ "name": "Lister", "request": "http://a.test/?token=abcdefgh" });
    let text = |count: usize| with_items(vec![one.clone(); count].into()).to_string();
    assert_eq!(refusal(&text(100_000)), "import.too_many max=50000");

    let import = Import::read(text(3_000).as_bytes()).unwrap();
    let plan = import.plan("x", None).unwrap();
    assert_eq!((plan.requests, plan.files.len()), (3_000, 3_001));
    assert_eq!(
        plan.lines[2_999].target.as_deref(),
        Some("Lister (3000).yml")
    );
}

/// Un exemple énorme ne fait perdre que lui.
#[test]
fn a_file_that_would_be_too_large_loses_its_examples_then_itself() {
    let line = "x".repeat(17 << 20);
    let example = json!({ "name": "gros", "body": line });
    let plan = planned(&with_items(json!([
        { "name": "a", "request": "http://a.test/", "response": [example] },
        { "name": "b", "request": { "method": "POST", "url": "http://a.test/", "body": { "mode": "raw", "raw": line } } },
        { "name": "c", "request": "http://a.test/" },
    ])));

    assert_eq!(line_of(&plan, "a"), (ImportStatus::Converted, vec![]));
    assert_eq!(
        line_of(&plan, "a / gros"),
        (ImportStatus::Ignored, vec!["import.example".to_owned()])
    );
    assert_eq!(
        line_of(&plan, "b"),
        (
            ImportStatus::Ignored,
            vec!["yaml.too_large size=16 values=500000".to_owned()]
        )
    );
    assert_eq!(line_of(&plan, "c"), (ImportStatus::Converted, vec![]));
}

fn line_of(plan: &Plan, source: &str) -> (ImportStatus, Vec<String>) {
    super::line(plan, source)
}

/// Ce qu'un élément hérite ne se recopie pas dans tous ceux qu'il contient : ni dans le rapport, ni sur le disque.
#[test]
fn inherited_settings_are_not_multiplied_by_the_requests() {
    let names = (0..50).map(|n| (format!("reglage-{n}"), Value::from(true)));
    let mut behavior: serde_json::Map<_, _> = names.clone().collect();
    behavior.insert("disabledSystemHeaders".to_owned(), names.collect());
    let requests = vec![json!({ "name": "r", "request": "http://a.test/" }); 50];
    let mut source = with_items(requests.into());
    source["protocolProfileBehavior"] = behavior.into();

    let plan = planned(&source);

    let reasons: usize = plan.lines.iter().map(|line| line.reasons.len()).sum();
    assert_eq!(reasons, 50, "une par nom, sur la ligne de la collection");
    let written = file(&plan, "r.yml").to_string();
    assert!(!written.contains("reglage"), "{written}");
}

/// Des couples `nom=valeur` à la suite, que rien ne sépare, ou beaucoup de secrets dans un long texte.
#[test]
fn a_long_text_is_read_in_a_linear_time() {
    let secrets = (0..5_000).map(|n| format!("token=secret-{n:05}&x={n:05}&"));
    for text in [
        "?token=a".repeat(25_000),
        "password=a;".repeat(18_000),
        " token=\"a".repeat(18_000),
        "\ntoken = a".repeat(18_000),
        "token:".repeat(30_000),
        ",token=a&x=1".repeat(15_000),
        secrets.collect::<String>() + &"secret-0000".repeat(18_000),
    ] {
        let body = json!({ "mode": "raw", "raw": text });
        let request = json!({ "method": "POST", "url": "http://a.test/", "body": body });
        let source = with_items(json!([{ "name": "r", "request": request }]));
        let start = std::time::Instant::now();
        planned(&source);
        // Quelques secondes au plus ; au carré de la longueur, des minutes.
        assert!(start.elapsed().as_secs() < 60, "{}…", &text[..20]);
    }
}

/// Un nom sans fin ne multiplie pas la taille du rapport.
#[test]
fn endless_names_are_shortened_in_the_report() {
    let name = "n".repeat(100_000);
    let mut item = json!({ "name": name, "request": "http://a.test/" });
    for _ in 0..30 {
        item = json!({ "name": name, "item": [item] });
    }
    // 30 niveaux de 100 octets dépassent ce qu'un système accepte : refusé, avec sa raison.
    let import = Import::read(with_items(json!([item])).to_string().as_bytes()).unwrap();
    let error = import.plan("x", None).err().unwrap();
    assert_eq!(error.code, Code::StoreTooDeep);
    assert!(error.to_string().len() < 1_000);
}

/// Fichier de 10 000 requêtes : le lire et le convertir, puis en faire un plan.
/// `cargo test --release -p iamapi-core chance::measure -- --ignored --nocapture`
#[test]
#[ignore = "mesure"]
fn measure_ten_thousand_requests() {
    let source = std::fs::read_to_string(fixtures().join("boutique.json")).unwrap();
    let source: Value = serde_json::from_str(&source).unwrap();
    let count = 10_000 / requests(&source["item"]) + 1;
    let folders = (0..count).map(|n| json!({ "name": format!("d{n}"), "item": source["item"] }));
    let text = with_items(folders.collect()).to_string();
    let start = std::time::Instant::now();
    let import = Import::read(text.as_bytes()).unwrap();
    let read = start.elapsed();
    let plan = import.plan("x", None).unwrap();
    eprintln!(
        "{} octets, {} requêtes : lu en {read:?}, plan en {:?}",
        text.len(),
        plan.requests,
        start.elapsed() - read
    );
}

#[test]
fn raw_value_key_does_not_replace_a_postman_request() {
    let items = json!([{
        "$serde_json::private::RawValue": "null",
        "name": "Exemple",
        "request": "http://a.test/"
    }]);
    let source = with_items(items).to_string();
    let import = Import::read(source.as_bytes()).unwrap();
    let plan = import.plan("x", None).unwrap();
    assert_eq!(plan.lines[0].source, "Exemple");
}
