use super::*;

/// Nom, valeur et origine des en-têtes, `Host` et les en-têtes d'office mis à part.
fn written(resolved: &Resolved) -> Vec<(&str, &str, Origin)> {
    let headers = resolved.headers.iter();
    headers
        .filter_map(|header| match &header.origin {
            HeaderOrigin::Written(origin) => Some((&*header.name, &*header.value, origin.clone())),
            _ => None,
        })
        .collect()
}

fn level(headers: Value) -> Value {
    json!({"request": {"headers": headers}})
}

#[test]
fn nearest_level_replaces_the_name_whatever_its_case() {
    let resolved = http(json!({"headers": [
        {"name": "x-b", "value": "requête 1"},
        {"name": "X-B", "value": "requête 2"},
    ]}))
    .collection(level(json!([
        {"name": "X-A", "value": "collection"},
        {"name": "X-B", "value": "collection"},
        {"name": "X-C", "value": "collection"},
        {"name": "X-E", "value": "1"},
        {"name": "X-E", "value": "2"},
    ])))
    .folder(level(
        json!([{"name": "x-a", "value": "loin"}, {"name": "X-D", "value": "loin"}]),
    ))
    .folder(level(json!([{"name": "X-a", "value": "près"}])))
    .ok();

    assert_eq!(
        written(&resolved),
        [
            ("X-C", "collection", Origin::Collection),
            ("X-E", "1", Origin::Collection),
            ("X-E", "2", Origin::Collection),
            ("X-D", "loin", Origin::Folder(document(0))),
            ("X-a", "près", Origin::Folder(document(1))),
            ("x-b", "requête 1", Origin::Request),
            ("X-B", "requête 2", Origin::Request),
        ]
    );
}

/// Bruno : la ligne désactivée est ignorée, l'en-tête hérité part quand même.
#[test]
fn disabled_header_does_not_hide_a_farther_one() {
    let resolved = http(json!({"headers": [
        {"name": "X-A", "value": "requête", "disabled": true},
        {"name": " ", "value": "sans nom"},
    ]}))
    .collection(level(json!([{"name": "X-A", "value": "collection"}])))
    .ok();

    assert_eq!(
        written(&resolved),
        [("X-A", "collection", Origin::Collection)]
    );
}

#[test]
fn a_replaced_header_does_not_ask_for_its_variables() {
    let resolved = http(json!({"headers": [{"name": "X-A", "value": "v"}]}))
        .collection(level(json!([{"name": "X-A", "value": "{{absente}}"}])))
        .ok();

    assert!(resolved.missing.is_empty());
}

#[test]
fn names_are_rendered_and_values_lose_only_their_outer_spaces() {
    let resolved = http(json!({"headers": [
        {"name": "X-{{n}}", "value": " a  b\t"},
        {"name": "X-Vide", "value": ""},
        {"name": "X-Accent", "value": "é"},
    ]}))
    .var("n", "a")
    .ok();

    let pairs: Vec<_> = written(&resolved)
        .into_iter()
        .map(|(name, value, _)| (name, value))
        .collect();
    assert_eq!(pairs, [("X-a", "a  b"), ("X-Vide", ""), ("X-Accent", "é")]);
}

/// Bruno retire aussi ces blancs, qui ne se voient pas : ils viennent d'un copier-coller.
#[test]
fn names_lose_their_outer_spaces() {
    let key = |name: &str, placement: &str| {
        let auth = json!({"type": "apikey", "key": name, "value": "k", "placement": placement});
        http(json!({"auth": auth})).ok()
    };
    let resolved = http(json!({"headers": [
        {"name": " X-A\t", "value": "1"},
        {"name": "x-b", "value": "requête"},
    ]}))
    .collection(level(json!([{"name": "X-B ", "value": "collection"}])))
    .ok();

    assert_eq!(
        written(&resolved),
        [
            ("X-A", "1", Origin::Request),
            ("x-b", "requête", Origin::Request)
        ]
    );
    assert_eq!(key("X-Cle ", "header").header("X-Cle").value, "k");
    assert_eq!(key("cle ", "query").url, "http://h/x?cle+=k");
}

/// Le rang seul ferait chercher la ligne dans la requête.
#[test]
fn an_invalid_inherited_name_is_located() {
    let bad = level(json!([{"name": "X-Ok", "value": ""}, {"name": "X A", "value": ""}]));
    for (case, place) in [
        (
            http(json!({})).collection(bad.clone()),
            "opencollection.yml",
        ),
        (http(json!({})).folder(Value::Null).folder(bad), "d1"),
    ] {
        let error = case.error();

        assert_eq!(error.code, Code::RequestHeaderNameInherited);
        assert_eq!(error.params["position"], "2");
        assert_eq!(error.params["level"], place);
    }
}

#[test]
fn automatic_headers_are_complete_and_ordered() {
    let resolved = http(json!({
        "method": "POST",
        "headers": [{"name": "X-A", "value": "1"}],
        "auth": {"type": "bearer", "token": "t"},
        "body": {"type": "json", "data": "{}"},
    }))
    .ok();

    let all: Vec<_> = resolved
        .headers
        .iter()
        .map(|h| (&*h.name, &*h.value, h.origin.clone()))
        .collect();
    assert_eq!(
        all,
        [
            ("Host", "h", HeaderOrigin::Automatic),
            ("X-A", "1", HeaderOrigin::Written(Origin::Request)),
            ("Authorization", "Bearer t", HeaderOrigin::Auth),
            (
                "User-Agent",
                concat!("IamApi/", env!("CARGO_PKG_VERSION")),
                HeaderOrigin::Automatic
            ),
            (
                "Accept",
                "application/json, text/plain, */*",
                HeaderOrigin::Automatic
            ),
            (
                "Accept-Encoding",
                "gzip, deflate, br, zstd",
                HeaderOrigin::Automatic
            ),
            ("Content-Type", "application/json", HeaderOrigin::Body),
            ("Content-Length", "2", HeaderOrigin::Body),
        ]
    );
}

#[test]
fn a_written_header_replaces_the_automatic_one() {
    let names = [
        "host",
        "user-agent",
        "accept",
        "accept-encoding",
        "content-type",
        "content-length",
    ];
    let headers: Vec<_> = names
        .iter()
        .map(|name| json!({"name": name, "value": "7"}))
        .collect();

    let resolved = http(json!({
        "method": "POST", "headers": headers, "body": {"type": "json", "data": "{}"},
    }))
    .ok();

    let all: Vec<_> = resolved
        .headers
        .iter()
        .map(|h| (&*h.name, &*h.value))
        .collect();
    assert_eq!(all, names.map(|name| (name, "7")));
}

/// Bruno : `Host` reste, un en-tête écrit aussi ; sans `Content-Length`, le corps part découpé.
#[test]
fn omitted_headers_are_only_automatic_ones() {
    let resolved = http(json!({
        "method": "POST",
        "headers": [{"name": "X-A", "value": "1"}, {"name": "accept", "value": "2"}],
        "body": {"type": "json", "data": "{}"},
    }))
    .settings(json!({"omitHeaders": [
        "user-agent", " Accept-Encoding ", "Host", "X-A", "Accept", "Content-Type", "Content-Length",
    ]}))
    .ok();

    let all: Vec<_> = resolved
        .headers
        .iter()
        .map(|h| (&*h.name, &*h.value))
        .collect();
    assert_eq!(
        all,
        [
            ("Host", "h"),
            ("X-A", "1"),
            ("accept", "2"),
            ("Transfer-Encoding", "chunked")
        ]
    );
}

#[test]
fn length_is_never_sent_with_a_written_transfer_encoding() {
    let resolved = http(json!({
        "method": "POST",
        "headers": [{"name": "transfer-encoding", "value": "chunked"}],
        "body": {"type": "text", "data": "abc"},
    }))
    .ok();

    assert_eq!(resolved.values("Transfer-Encoding"), ["chunked"]);
    assert!(resolved.values("Content-Length").is_empty());
}

/// Bruno, y compris les méthodes inconnues.
#[test]
fn length_without_body_depends_on_the_method() {
    for method in ["POST", "PUT", "PATCH", "PURGE"] {
        let resolved = http(json!({"method": method})).ok();
        assert_eq!(resolved.values("Content-Length"), ["0"], "{method}");
        assert!(resolved.values("Content-Type").is_empty(), "{method}");
    }
    for method in ["GET", "HEAD", "DELETE", "OPTIONS", "TRACE", "CONNECT"] {
        let resolved = http(json!({"method": method})).ok();
        assert!(resolved.values("Content-Length").is_empty(), "{method}");
    }
}

#[test]
fn invalid_names_and_values_are_refused_without_being_shown() {
    for name in [
        "X A",
        "X:",
        "Clé",
        "X-{{t}}",
        "Authorization: Bearer s3cr3t",
    ] {
        let error =
            http(json!({"headers": [{"name": "X-Ok", "value": ""}, {"name": name, "value": "v"}]}))
                .var("t", "a\r\nX-P: 1")
                .error();

        assert_eq!(error.code, Code::RequestHeaderName, "{name}");
        assert_eq!(error.params["position"], "2");
    }
    for value in ["a\nb", "a\rb", "a\0", "\u{7f}", "jeton\n"] {
        let error = http(json!({"headers": [{"name": "X-{{n}}", "value": "{{t}}"}]}))
            .var("n", "a")
            .var("t", value)
            .error();

        assert_eq!(error.code, Code::RequestHeaderValue, "{value:?}");
        assert_eq!(error.params["name"], "X-{{n}}");
    }
}

#[test]
fn headers_with_credentials_or_secrets_are_sensitive() {
    let resolved = http(json!({"url": "http://{{cle}}.test/", "headers": [
        {"name": "authorization", "value": "Jeton abc"},
        {"name": "COOKIE", "value": "a=1"},
        {"name": "Proxy-Authorization", "value": "Basic eA=="},
        {"name": "X-Cle", "value": "{{indirecte}}"},
        {"name": "X-Absente", "value": "{{perdue}}"},
        {"name": "X-Libre", "value": "{{libre}}"},
    ]}))
    .secret("cle", "s3cr3t")
    .var("indirecte", "v={{cle}}")
    .add("perdue", VarValue::MissingSecret)
    .var("libre", "rien")
    .ok();

    let sensitive: Vec<_> = resolved
        .headers
        .iter()
        .filter(|h| h.sensitive)
        .map(|h| &*h.name)
        .collect();
    assert_eq!(
        sensitive,
        [
            "Host",
            "authorization",
            "COOKIE",
            "Proxy-Authorization",
            "X-Cle",
            "X-Absente"
        ]
    );
}

/// Un secret d'un caractère se retrouve dans bien des valeurs : seules celles qui l'ont employé
/// comptent, sinon `net` retirerait `Content-Length` d'une redirection.
#[test]
fn a_short_secret_does_not_make_unrelated_headers_sensitive() {
    let sensitive = |resolved: &Resolved| -> Vec<String> {
        let headers = resolved.headers.iter().filter(|header| header.sensitive);
        headers.map(|header| header.name.clone()).collect()
    };
    let body = |kind: &str| {
        json!({"type": "file", "data": [
            {"filePath": "fichiers/pixel.png", "contentType": kind, "selected": true},
        ]})
    };

    let header = http(json!({
        "method": "POST",
        "url": "http://h1/{{code}}",
        "headers": [{"name": "X-Code", "value": "{{code}}"}],
        "body": {"type": "multipart-form", "data": [{"name": "a", "value": "0123456789abcdef"}]},
    }))
    .secret("code", "a");
    assert_eq!(sensitive(&header.ok()), ["X-Code"]);

    let file = http(json!({"method": "POST", "body": body("image/{{code}}")})).secret("code", "a");
    assert_eq!(sensitive(&file.ok()), ["Content-Type"]);
    let file = http(json!({"method": "POST", "body": body("image/png")}));
    assert_eq!(sensitive(&file.ok()), [""; 0]);
}

#[test]
fn host_is_sensitive_only_when_the_host_itself_uses_a_secret() {
    for (url, name, secret, is_sensitive) in [
        ("http://{{s}}.test/", "s", "Interne", true),
        ("{{s}}", "s", "interne.test", true),
        // Le secret porte l'adresse entière.
        ("{{s}}:8080/x", "s", "https://Interne.FR", true),
        ("{{s}}/x", "s", "https://Interne.FR/api", true),
        ("{{base}}/x", "s", "https://Interne.FR/api", true),
        // « a » se trouve aussi dans `api.test`, par hasard.
        ("http://api.test/{{s}}", "s", "a", false),
        ("http://api.test?q={{s}}", "s", "a", false),
        ("http://api.test/:p", "s", "a", false),
        ("{{base}}", "s", "s3cr3t", false),
    ] {
        let base = if is_sensitive {
            "{{s}}"
        } else {
            "http://api.test/{{s}}"
        };
        let params = json!([{"name": "p", "value": "{{s}}", "type": "path"}]);
        let case = http(json!({"url": url, "params": params}))
            .var("base", base)
            .secret(name, secret);

        let resolved = case.ok();

        assert_eq!(resolved.header("Host").sensitive, is_sensitive, "{url}");
    }
}
