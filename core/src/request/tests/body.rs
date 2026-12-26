use super::*;

fn post(kind: &str, data: Value) -> Case {
    http(json!({"method": "POST", "body": {"type": kind, "data": data}}))
}

fn with_type(mut case: Case, content_type: &str) -> Case {
    case.request["http"]["headers"] = json!([{"name": "content-type", "value": content_type}]);
    case
}

fn sent(case: &Case) -> (String, String) {
    let resolved = case.ok();
    assert_eq!(
        resolved.values("Content-Length"),
        [resolved.body.len().to_string()]
    );
    let [content_type] = resolved.values("Content-Type")[..] else {
        panic!("un seul Content-Type attendu");
    };
    (content_type.to_owned(), text(&resolved.body))
}

/// Corps multipart dont la limite tirée au hasard devient `LIM`.
fn multipart(case: &Case) -> String {
    let (content_type, body) = sent(case);
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap();
    assert!(body.contains(boundary));
    body.replace(boundary, "LIM")
}

#[test]
fn raw_bodies_are_sent_as_written_after_substitution() {
    let json = "{\"a\": \"{{v}}\",\n  \"o\": {{o}}, // note\n \"abs\": 1.0}";
    let rendered = "{\"a\": \"x\"y\nz\",\n  \"o\": [1, 2.0], // note\n \"abs\": 1.0}";
    for (kind, data, content_type, body) in [
        ("json", json, "application/json", rendered),
        ("json", "", "application/json", ""),
        ("text", "é {{o}}\r\n", "text/plain", "é [1, 2.0]\r\n"),
        ("xml", "<a>{{o}}</a>", "application/xml", "<a>[1, 2.0]</a>"),
        (
            "sparql",
            "SELECT ?s",
            "application/sparql-query",
            "SELECT ?s",
        ),
    ] {
        let case = post(kind, json!(data))
            .var("v", "x\"y\nz")
            .var("o", "[1, 2.0]");

        assert_eq!(sent(&case), (content_type.into(), body.into()));
    }
}

#[test]
fn inherited_content_type_wins_over_the_automatic_one() {
    let case = post("json", json!("{}")).collection(json!({"request": {"headers": [
        {"name": "Content-Type", "value": "application/vnd.x+json"},
    ]}}));

    assert_eq!(sent(&case).0, "application/vnd.x+json");
}

/// Bruno : tout corps part, quelle que soit la méthode.
#[test]
fn every_method_sends_its_body() {
    for method in ["GET", "HEAD", "DELETE", "OPTIONS", "TRACE", "PURGE"] {
        let body = json!({"type": "text", "data": "abc"});
        let case = http(json!({"method": method, "body": body}));

        assert_eq!(sent(&case), ("text/plain".into(), "abc".into()), "{method}");
    }
}

/// Octets de Bruno, sauf les variables dans les noms, qu'il ne remplace pas.
#[test]
fn form_fields_are_url_encoded_in_order() {
    let case = post(
        "form-urlencoded",
        json!([
            {"name": "nom", "value": "Zoé & Cie"},
            {"name": "a+b", "value": "c=d/~*'()!-._ %20"},
            {"name": "{{v}}", "value": "{{v}}"},
            {"name": "vide", "value": ""},
            {"name": "off", "value": "1", "disabled": true},
            {"name": "a+b", "value": "2"},
            {"name": "", "value": "sans nom"},
        ]),
    )
    .var("v", "&=");

    assert_eq!(
        sent(&case),
        (
            "application/x-www-form-urlencoded".into(),
            "nom=Zo%C3%A9+%26+Cie&a%2Bb=c%3Dd%2F%7E*%27%28%29%21-._+%2520&%26%3D=%26%3D&vide=\
             &a%2Bb=2&=sans+nom"
                .into()
        )
    );
}

/// Octets de Bruno, qui joint par une virgule les valeurs d'un champ texte. Deux écarts : il ne
/// remplace les variables ni dans les noms ni dans les types ; il n'envoie pas un champ sans `type`,
/// et ne le dit pas.
#[test]
fn multipart_has_the_framing_and_default_types_of_bruno() {
    let folder = tempfile::tempdir().unwrap();
    for (name, content) in [("a.png", "PNG"), ("b.txt", "TXT"), ("c dé.json", "{}")] {
        std::fs::write(folder.path().join(name), content).unwrap();
    }
    let mut case = post(
        "multipart-form",
        json!([
            {"name": "légende \"q\"", "type": "text", "value": "é"},
            {"name": "méta", "type": "text", "value": "{}", "contentType": "application/json"},
            {"name": "liste", "type": "text", "value": ["un", "{{v}}"]},
            {"name": "vide", "type": "text", "value": ""},
            {"name": "sans valeur", "type": "text"},
            {"name": "image", "type": "file", "value": ["a.png", " {{v}}\\b.txt "], "contentType": "image/x"},
            {"name": "annexe", "type": "file", "value": ["c dé.json"]},
            {"name": "{{v}}", "value": "sans type"},
            {"name": "off", "type": "text", "value": "1", "disabled": true},
            {"name": "aucun", "type": "file", "value": []},
        ]),
    )
    .var("v", ".");
    case.defaults = defaults(folder.path());

    let expected = "\
        --LIM\nContent-Disposition: form-data; name=\"légende %22q%22\"\n\né\n\
        --LIM\nContent-Disposition: form-data; name=\"méta\"\nContent-Type: application/json\n\n{}\n\
        --LIM\nContent-Disposition: form-data; name=\"liste\"\n\nun,.\n\
        --LIM\nContent-Disposition: form-data; name=\"vide\"\n\n\n\
        --LIM\nContent-Disposition: form-data; name=\"sans valeur\"\n\n\n\
        --LIM\nContent-Disposition: form-data; name=\"image\"; filename=\"a.png\"\nContent-Type: image/x\n\nPNG\n\
        --LIM\nContent-Disposition: form-data; name=\"image\"; filename=\"b.txt\"\nContent-Type: image/x\n\nTXT\n\
        --LIM\nContent-Disposition: form-data; name=\"annexe\"; filename=\"c dé.json\"\nContent-Type: application/json\n\n{}\n\
        --LIM\nContent-Disposition: form-data; name=\".\"\n\nsans type\n\
        --LIM--\n";
    assert_eq!(multipart(&case), expected.replace('\n', "\r\n"));
}

/// Types que Bruno 4.4.0 envoie (form-data 4.0.6, mime-types 2.1.35).
#[test]
fn part_types_are_those_of_bruno() {
    for (name, kind) in [
        ("f.json", "application/json"),
        ("f.txt", "text/plain"),
        ("f.log", "text/plain"),
        ("F.PNG", "image/png"),
        ("a.b.jpg", "image/jpeg"),
        ("f.pdf", "application/pdf"),
        ("f.csv", "text/csv"),
        ("f.xml", "application/xml"),
        ("f.js", "application/javascript"),
        ("f.yml", "text/yaml"),
        ("f.gz", "application/gzip"),
        ("f.wav", "audio/wave"),
        ("f.ico", "image/vnd.microsoft.icon"),
        ("f.sql", "application/x-sql"),
        ("f.exe", "application/x-msdos-program"),
        ("f.py", "application/octet-stream"),
        ("f.inconnue", "application/octet-stream"),
        ("sans", "application/octet-stream"),
        ("png", "application/octet-stream"),
    ] {
        assert_eq!(crate::request::mime::of(name), kind, "{name}");
    }
}

/// Bruno : la limite écrite est reprise, sinon elle est ajoutée au type écrit.
#[test]
fn written_multipart_type_always_ends_up_with_the_right_boundary() {
    let case = || post("multipart-form", json!([{"name": "a", "value": "1"}]));

    for written in [
        "multipart/form-data; boundary=LIM",
        "multipart/mixed; Boundary=\"LIM\"; a=b",
    ] {
        let (content_type, body) = sent(&with_type(case(), written));
        assert_eq!(content_type, written);
        assert!(body.starts_with("--LIM\r\n") && body.ends_with("\r\n--LIM--\r\n"));
    }

    let (content_type, body) = sent(&with_type(case(), "multipart/mixed"));
    let boundary = content_type
        .strip_prefix("multipart/mixed; boundary=")
        .unwrap();
    assert!(body.starts_with(&format!("--{boundary}\r\n")));

    assert_eq!(sent(&with_type(case(), "application/x")).0, "application/x");
}

/// Une valeur reçue d'un serveur fermerait sa partie et en ajouterait une autre.
#[test]
fn written_boundary_is_refused_when_a_field_contains_it() {
    let hostile = "Ada\r\n--XyZ\r\nContent-Disposition: form-data; name=\"role\"\r\n\r\nadmin";
    let case = |name: &str, value: &str| {
        let fields = json!([{"name": name, "value": value}]);
        let case = post("multipart-form", fields).add("v", VarValue::Literal(hostile.into()));
        with_type(case, "multipart/form-data; boundary=XyZ")
    };

    for case in [
        case("nom", "{{v}}"),
        case("{{v}}", ""),
        case("nom", "--XyZ"),
    ] {
        assert_eq!(case.code(), Code::RequestBoundary);
    }
    // Sans ses deux tirets, le même mot ne coupe rien.
    assert_eq!(
        sent(&case("XyZ", "XyZ")).1,
        "--XyZ\r\nContent-Disposition: form-data; name=\"XyZ\"\r\n\r\nXyZ\r\n--XyZ--\r\n"
    );
}

#[test]
fn boundary_changes_every_time_and_avoids_the_content() {
    let case = post("multipart-form", json!([{"name": "a", "value": "1"}]));
    assert_ne!(sent(&case).0, sent(&case).0);

    let part = |name: &str, text: &str| Part {
        name: name.into(),
        content: PartContent::Text(text.into()),
        content_type: None,
    };
    let mut draws = ["dans-le-texte", "dans-le-nom", "libre"]
        .into_iter()
        .map(str::to_owned);
    let parts = [
        part("x dans-le-nom", ""),
        part("a", "\r\n--dans-le-texte--"),
    ];
    let chosen = crate::request::body::boundary(&parts, || draws.next().unwrap());
    assert_eq!(chosen, "libre");
}

#[test]
fn selected_binary_file_is_sent_with_its_type() {
    let entry = |path: &str, kind: &str, selected: bool| json!({"filePath": path, "contentType": kind, "selected": selected});
    let image = std::fs::read(fixtures().join("boutique/fichiers/pixel.png")).unwrap();
    let case = |kind: &str| {
        let files = json!([
            entry("fichiers/notice.txt", "text/plain", false),
            entry("{{d}}/pixel.png", kind, true)
        ]);
        post("file", files).var("d", "fichiers")
    };
    for (case, content_type) in [
        (case("image/png"), "image/png"),
        (case(""), "application/octet-stream"),
        (with_type(case("image/png"), "image/x"), "image/x"),
    ] {
        let resolved = case.ok();

        assert_eq!(resolved.values("Content-Type"), [content_type]);
        assert_eq!(resolved.values("Content-Length"), [image.len().to_string()]);
        assert_eq!(bytes(&resolved.body), image);
    }

    // Bruno : aucun fichier choisi, corps vide.
    let none = post(
        "file",
        json!([entry("fichiers/notice.txt", "text/plain", false)]),
    )
    .ok();
    assert!(none.body.is_empty());
}

#[test]
fn chosen_variant_is_sent() {
    let variant = |title: &str, selected: bool| json!({"title": title, "selected": selected, "body": {"type": "text", "data": title}});
    for (variants, body) in [
        (json!([variant("a", false), variant("b", true)]), "b"),
        (json!([variant("a", false), variant("b", false)]), "a"),
    ] {
        let case = http(json!({"method": "POST", "body": variants}));

        assert_eq!(sent(&case).1, body);
    }
}

#[test]
fn unknown_body_stops_the_request() {
    for (body, kind) in [
        (json!({"type": "msgpack", "data": "s3cr3t"}), "msgpack"),
        (json!({"type": "json", "data": {"a": "s3cr3t"}}), "json"),
        (json!({"data": "s3cr3t"}), "?"),
        (json!("s3cr3t"), "?"),
        (
            json!([{"title": "a", "selected": true, "body": {"type": "s3 cr3t"}}]),
            "?",
        ),
    ] {
        let error = http(json!({"method": "POST", "body": body})).error();

        assert_eq!(error.code, Code::RequestBodyUnsupported);
        assert_eq!(error.params["kind"], kind);
    }
}

#[test]
fn a_file_type_cannot_add_a_line() {
    let entry = json!({"filePath": "fichiers/pixel.png", "contentType": "{{v}}", "selected": true});
    let error = post("file", json!([entry]))
        .var("v", "a/b\r\nX-Injecte: 1")
        .error();

    assert_eq!(error.code, Code::RequestHeaderValue);
    assert_eq!(error.params["name"], "Content-Type");
}

/// Le format impose un `body` à chaque variante. Envoyer un corps vide, ou une autre variante,
/// passerait inaperçu.
#[test]
fn an_unreadable_variant_is_not_an_absent_body() {
    let variant = |title: &str| json!({"title": title, "body": {"type": "text", "data": title}});
    let chosen = |title: &str, selected: Value| {
        let mut variant = variant(title);
        variant["selected"] = selected;
        variant
    };
    let case = |variants: Value| http(json!({"method": "POST", "body": variants}));

    for variants in [
        json!(["texte"]),
        json!([3, variant("b")]),
        json!([{"title": "a", "selected": true}]),
        json!([{"title": "a", "selected": true, "body": null}]),
        json!([variant("a"), chosen("b", json!("true"))]),
        json!([{"title": "a", "selected": true, "body": "texte"}]),
        json!([{"title": "a", "selected": true, "body": 3}]),
        json!([{"title": "a", "selected": true, "body": []}]),
    ] {
        assert_eq!(
            case(variants.clone()).code(),
            Code::RequestBodyUnsupported,
            "{variants}"
        );
    }
    // Ici le choix est clair, ou l'absence de corps est écrite.
    let readable = json!(["texte", {"title": "a"}, chosen("b", json!(true))]);
    assert_eq!(sent(&case(readable)).1, "b");
    for none in [
        json!([]),
        json!([{"title": "a", "selected": true, "body": {"type": "none"}}]),
    ] {
        assert!(case(none).ok().body.is_empty());
    }
}
