//! Rien d'illisible ne part en silence, et rien d'autre ne bloque.

use super::*;

/// `file` avec cette valeur à cet endroit. Un rang ouvre une liste : seul le premier sert.
fn with(mut file: Value, pointer: &str, value: Value) -> Value {
    let mut at = &mut file;
    for key in pointer.split('/').skip(1) {
        if key == "0" && !at.is_array() {
            *at = json!([{}]);
        }
        at = match key {
            "0" => &mut at[0],
            _ => &mut at[key],
        };
    }
    *at = value;
    file
}

/// Requête `a/r.yml`, dans l'environnement `e` qui étend `parent`.
fn loaded(request: &Value, file: &str, content: Value) -> Context {
    let source = Memory::default()
        .file("environments/e.yml", json!({"extends": "parent"}))
        .file("environments/parent.yml", json!({}))
        .file(file, content);
    source.load("a/r.yml", "e", request)
}

/// Champs d'un parent dont dépend ce qui part, et une valeur qui les rend illisibles.
fn inherited_fields() -> Vec<(&'static str, &'static str, Value)> {
    let defaults = [
        ("/request", json!([{"auth": "none"}])),
        ("/request/headers", json!("x")),
        ("/request/headers/0", json!("x")),
        ("/request/headers/0/value", json!([])),
        ("/request/headers/0/disabled", json!("oui")),
        ("/request/variables", json!("x")),
        ("/request/variables/0/value/0", json!(1)),
        ("/request/settings", json!("x")),
        ("/request/settings/http", json!([])),
        ("/request/settings/http/timeout", json!("x")),
    ];
    let collection = [
        ("/config", json!([{"proxy": {}}])),
        ("/config/proxy", json!("x")),
        ("/config/proxy/config/hostname", json!([])),
        ("/config/clientCertificates", json!({"domain": "h"})),
        ("/config/clientCertificates/0/type", json!("der")),
    ];
    let environment = [
        ("/extends", json!({"name": "autre"})),
        ("/extends/0", json!({"disabled": true})),
        ("/variables", json!(3)),
        ("/variables/0", json!("x")),
        ("/variables/0/name", json!([])),
        ("/clientCertificates", json!("x")),
        ("/clientCertificates/0/passphrase", json!({})),
    ];
    let cases = [
        ("opencollection.yml", &defaults[..]),
        ("opencollection.yml", &collection),
        ("a/folder.yml", &defaults),
        ("environments/parent.yml", &environment),
    ];
    let of = |(file, fields): (&'static str, &[(&'static str, Value)])| {
        let fields = fields.iter().cloned();
        let named = fields.map(|(field, value)| (file, field, value));
        named.collect::<Vec<_>>()
    };
    cases.into_iter().flat_map(of).collect()
}

/// Chaque champ, et chaque bloc qui le contient : perdu en entier, il l'emporte.
#[test]
fn an_unreadable_field_that_would_be_sent_stops_the_request() {
    for (file, field, value) in inherited_fields() {
        let context = loaded(&get("http://h/"), file, with(json!({}), field, value));
        let expected = format!("run.field field={field} path={file}");
        assert_eq!(refused(&context).to_string(), expected);
    }
    // Seule une ligne se désactive : ailleurs, ce champ est inconnu.
    for unknown in [
        "/disabled",
        "/config/disabled",
        "/config/proxy/config/disabled",
    ] {
        let content = json!({"config": {"proxy": {"config": {"hostname": []}}}});
        let content = with(content, unknown, json!(true));
        let context = loaded(&get("http://h/"), "opencollection.yml", content);
        assert_eq!(
            refused(&context).params["field"],
            "/config/proxy/config/hostname"
        );
    }
    // Le fichier entier.
    for (file, content) in [
        ("opencollection.yml", json!([])),
        ("a/folder.yml", Value::Null),
    ] {
        let context = loaded(&get("http://h/"), file, content);
        let expected = format!("run.document path={file}");
        assert_eq!(refused(&context).to_string(), expected);
    }
}

/// Sans nommer de fichier : c'est le document affiché, et l'interface en déduit le champ.
#[test]
fn an_unreadable_field_of_the_request_itself_stops_it_too() {
    let param = "/http/params/0/type";
    for (field, value) in [
        ("/http", json!("x")),
        ("/http/method", json!([])),
        ("/http/url", json!([])),
        ("/http/headers", json!("x")),
        ("/http/headers/0/value", json!(["a"])),
        ("/http/params", json!("x")),
        ("/http/params/0/value", json!([])),
        ("/runtime", json!([{"variables": []}])),
        ("/runtime/variables", json!("x")),
        ("/runtime/variables/0/value/0", json!(1)),
        // Ancien emplacement, que Bruno lit encore.
        ("/runtime/auth", json!({"type": "none"})),
        ("/settings", json!("x")),
        ("/settings/timeout", json!("x")),
    ] {
        let mut request = get("http://h/:id");
        if field.starts_with("/http/params/") {
            // Même désactivée, la première ligne d'un nom empêche les suivantes de servir.
            request = with(request, param, json!("path"));
            request = with(request, "/http/params/0/disabled", json!(true));
        }
        let context = Memory::default().load("a/r.yml", "", &with(request, field, value));
        assert_eq!(refused(&context).params["path"], field);
    }
}

#[test]
fn an_unreadable_field_that_would_not_be_sent_stops_nothing() {
    let unreadable = json!([1]);
    let row = |list: &str| with(json!({}), &format!("{list}/0/disabled"), json!(true));
    for (file, field, start) in [
        ("opencollection.yml", "/docs", json!({})),
        ("opencollection.yml", "/config/environments", json!({})),
        ("opencollection.yml", "/request/scripts", json!({})),
        ("opencollection.yml", "/request/settings/graphql", json!({})),
        (
            "opencollection.yml",
            "/request/settings/http/keepAliveInterval",
            json!({}),
        ),
        ("a/folder.yml", "/request/headers/0/description", json!({})),
        (
            "a/folder.yml",
            "/request/headers/0/value",
            row("/request/headers"),
        ),
        (
            "a/folder.yml",
            "/request/variables/0/description/content",
            json!({}),
        ),
        (
            "environments/parent.yml",
            "/variables/0/value",
            row("/variables"),
        ),
        ("environments/parent.yml", "/color", json!({})),
        (
            "environments/parent.yml",
            "/variables/0/value/0/title",
            json!({}),
        ),
    ] {
        let content = with(start, field, unreadable.clone());
        let context = loaded(&get("http://h/"), file, content);
        assert_eq!(prepared(&context).resolved.url, "http://h/", "{field}");
    }
}

#[test]
fn an_unreadable_field_of_the_request_that_would_not_be_sent_stops_nothing() {
    for (field, start) in [
        ("/http/headers/0/description", get("http://h/")),
        ("/runtime/assertions", get("http://h/")),
        ("/examples", get("http://h/")),
        (
            "/http/headers/0/value",
            with(get("http://h/"), "/http/headers/0/disabled", json!(true)),
        ),
    ] {
        let request = with(start, field, json!([1]));
        let context = Memory::default().load("r.yml", "", &request);
        assert_eq!(prepared(&context).resolved.url, "http://h/", "{field}");
    }
}

/// Le modèle garde ces deux défauts, et `request` ou `vars` en tiennent compte à leur façon.
#[test]
fn an_unreadable_authentication_only_stops_the_requests_that_use_it() {
    let collection = json!({"request": {
        "auth": {"type": "bearer", "token": []},
        "variables": [{"name": "s", "secret": true, "value": "en clair"}],
    }});
    let source = Memory::default().file("opencollection.yml", collection);
    let mut request = get("http://h/");
    let context = source.load("r.yml", "", &request);
    assert_eq!(prepared(&context).resolved.url, "http://h/");

    // La requête ne montre que « hérité » : l'erreur nomme le fichier fautif.
    request["http"]["auth"] = "inherit".into();
    let source = source.file("a/folder.yml", json!({"request": {"auth": 3}}));
    for (path, file, kind) in [
        ("r.yml", "opencollection.yml", "bearer"),
        ("a/r.yml", "a/folder.yml", "?"),
    ] {
        let context = source.load(path, "", &request);
        let expected = format!("request.auth_unsupported_inherited kind={kind} path={file}");
        assert_eq!(refused(&context).to_string(), expected);
    }
}

/// Un `folder.yml` sans clé `auth` vaut « aucune », même si rien d'autre n'y est reconnu.
#[test]
fn a_folder_file_without_authentication_stops_the_inheritance() {
    let mut request = get("http://h/");
    request["http"]["auth"] = "inherit".into();
    let source = Memory::default().file(
        "opencollection.yml",
        json!({"request": {"auth": {"type": "bearer", "token": "jeton-col"}}}),
    );
    let sent = |source: &Memory| {
        prepared(&source.load("a/r.yml", "", &request))
            .resolved
            .auth
    };
    assert!(
        sent(&source).is_some(),
        "un dossier sans fichier est traversé"
    );
    let mut source = source;
    for content in [
        json!({}),
        json!({"x": 1}),
        json!({"request": {}}),
        json!({"info": {"type": "folder"}}),
    ] {
        source = source.file("a/folder.yml", content);
        assert!(sent(&source).is_none());
    }
    source = source.file("a/folder.yml", json!({"request": {"auth": "inherit"}}));
    assert!(sent(&source).is_some());
}
