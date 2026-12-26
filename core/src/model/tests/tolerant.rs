//! Lecture tolérante : chaque écart est signalé à sa place, le reste est lu.

use super::*;

#[track_caller]
fn check(source: Value, expected: &[&str]) -> Request {
    let parsed = Request::from_value(&source);
    assert_eq!(issues(&parsed.issues), expected);
    for issue in &parsed.issues {
        // Un chemin se retrouve dans le fichier, sauf pour un champ manquant.
        let path = issue.params.get("path").map_or("", String::as_str);
        assert!(
            source.pointer(path).is_some() || path.ends_with("/type") || path.ends_with("/body"),
            "{path}"
        );
    }
    parsed.value
}

#[test]
fn bare_numbers_and_booleans_are_accepted_as_written() {
    let source = json!({
        "info": {"name": 404, "type": "http"},
        "http": {
            "url": "/",
            "headers": [{"name": "A", "value": 42}, {"name": "B", "value": true}, {"name": "C", "value": -1.5}],
            "auth": {"type": "basic", "username": 7, "password": 123_456}
        }
    });
    let request = request(&source);
    assert_eq!(request.info.name.as_deref(), Some("404"));
    let Details::Http(http) = &request.details else {
        panic!()
    };
    let values: Vec<_> = http.headers.iter().map(|h| &*h.value).collect();
    assert_eq!(values, ["42", "true", "-1.5"]);
    let Some(Auth::Basic(basic)) = &http.auth else {
        panic!()
    };
    assert_eq!(basic.password.as_deref(), Some("123456"));
    // Un nombre nu le reste à l'écriture.
    assert_eq!(request.to_value(), source);
}

#[test]
fn a_wrong_optional_field_costs_only_itself() {
    let request = check(
        json!({
            "info": {"name": ["x"], "type": "http", "seq": "deux", "tags": "smoke"},
            "http": {
                "method": "POST",
                "url": {"a": 1},
                "headers": [{"name": "A", "value": []}, 42, {"name": "B", "value": "b", "disabled": "oui"}],
                "params": [{"name": "p", "value": "1", "type": "cookie"}],
                "auth": ["bearer"]
            },
            "settings": {"timeout": -1, "encodeUrl": "peut-être", "maxRedirects": 3},
            "docs": "gardé"
        }),
        &[
            "model.text /info/name",
            "model.integer /info/seq",
            "model.list /info/tags",
            "model.text /http/url",
            "model.text /http/headers/0/value",
            "model.object /http/headers/1",
            "model.boolean /http/headers/2/disabled",
            "model.choice /http/params/0/type",
            "model.object /http/auth",
            "model.boolean /settings/encodeUrl",
            "model.integer /settings/timeout",
        ],
    );
    assert_eq!(request.method(), "POST");
    let Details::Http(http) = &request.details else {
        panic!()
    };
    assert_eq!(
        http.headers.iter().map(|h| &*h.name).collect::<Vec<_>>(),
        ["A", "B"]
    );
    assert_eq!(request.settings.max_redirects, Some(Setting::Value(3)));
    assert_eq!(
        request.docs.map(|d| d.content.to_string()).as_deref(),
        Some("gardé")
    );
}

#[test]
fn an_issue_says_what_was_expected() {
    let parsed = Environment::from_value(&json!({
        "externalSecrets": {"type": "coffre-maison"},
        "clientCertificates": [{"domain": "x", "type": "der"}]
    }));
    let choices: Vec<_> = parsed
        .issues
        .iter()
        .map(|i| i.params["choices"].as_str())
        .collect();
    assert!(choices[0].starts_with("hashicorp-vault-cloud, hashicorp-vault-server, "));
    assert_eq!(choices[1], "pem, pkcs12");
    let status = json!({"info": {"type": "http"}, "examples": [{"response": {"status": 65536}}]});
    assert_eq!(
        Request::from_value(&status).issues[0].params["max"],
        "65535"
    );
}

#[test]
fn an_issue_never_quotes_the_file() {
    let secret = "S3CR3T";
    let parsed = Request::from_value(&json!({
        "info": {"type": "http"},
        "http": {"auth": {"type": "bearer", "token": [secret]}, "headers": secret, secret: secret,
                 "params": [{"name": "a", "value": "b", "type": secret}]},
        "runtime": {"variables": [{"secret": true, "name": secret, "value": secret}]}
    }));
    assert_eq!(parsed.issues.len(), 4);
    assert!(
        !serde_json::to_string(&parsed.issues)
            .unwrap()
            .contains(secret)
    );
}

#[test]
fn null_is_an_absent_field() {
    let source = json!({
        "info": {"name": null, "type": "http", "description": null},
        "http": {"headers": [{"name": "A", "value": null}], "auth": null, "body": null},
        "runtime": null, "settings": null, "docs": null
    });
    let request = check(source, &[]);
    assert_eq!(
        request.to_value(),
        json!({"info": {"type": "http"}, "http": {"headers": [{"name": "A", "value": ""}]}})
    );
}

/// Bruno remplace les variables dans le port du proxy, et écrit `port: ""` quand il n'y en a pas.
#[test]
fn a_proxy_port_is_kept_as_written() {
    for port in [json!(3128), json!("8080"), json!("{{port}}"), json!("")] {
        let source = json!({"config": {"proxy": {"config": {"hostname": "p", "port": port}}}});
        let parsed = OpenCollection::from_value(&source);
        assert_eq!(issues(&parsed.issues), Vec::<String>::new(), "{port}");
        assert_eq!(parsed.value.to_value(), source);
    }
}

#[test]
fn a_name_without_quotes_equals_the_same_name_with_quotes() {
    let headers =
        http(json!({"headers": [{"name": 404}, {"name": "404"}, {"name": "405"}]})).headers;
    assert!(headers[0].name == headers[1].name);
    assert!(headers[0].name != headers[2].name);
}

/// Bruno 3.0.0-rc1 rangeait l'authentification dans `runtime`, et Bruno la lit encore là.
#[test]
fn auth_at_its_former_place_is_reported_unless_the_block_has_one() {
    let source = |kind: &str, block: Value| json!({"info": {"type": kind}, kind: block, "runtime": {"auth": {"type": "bearer", "token": "t"}}});
    for kind in ["http", "graphql", "grpc", "websocket"] {
        check(
            source(kind, json!({"url": "/"})),
            &["model.runtime_auth /runtime/auth"],
        );
        check(source(kind, json!({"url": "/", "auth": "inherit"})), &[]);
    }
}

#[test]
fn unknown_request_type_is_kept_whole() {
    let source = json!({
        "info": {"name": "Capteur", "type": "mqtt", "seq": 4, "description": {"content": "d"}},
        "mqtt": {"url": "mqtt://x", "qos": 1}, "runtime": 12
    });
    let request = check(source.clone(), &[]);
    assert_eq!(request.details, Details::Unknown(Masked(source.clone())));
    assert_eq!(
        (request.info.name.as_deref(), request.info.seq),
        (Some("Capteur"), Some(4))
    );
    assert_eq!(request.to_value(), source);
}

#[test]
fn unknown_auth_is_kept_but_auth_without_type_is_reported() {
    let later = json!({"type": "futur", "clientToken": "c"});
    assert_eq!(
        http(json!({"auth": later})).auth,
        Some(Auth::Unknown(Masked(later)))
    );
    let auth = json!({"mode": "bearer"});
    let request = check(
        json!({"info": {"type": "http"}, "http": {"auth": auth}}),
        &["model.text /http/auth/type"],
    );
    // Conservée : une requête ne doit pas partir sans authentification à l'insu de l'utilisateur.
    let Details::Http(http) = request.details else {
        panic!()
    };
    assert_eq!(http.auth, Some(Auth::Unknown(Masked(auth))));
}

/// Absent voudrait dire « rien à envoyer ». Inutilisable doit rester visible, pour refuser l'envoi.
#[test]
fn unusable_auth_and_body_are_not_mistaken_for_absent_ones() {
    for wrong in [
        json!("bearer"),
        json!(["bearer"]),
        json!(42),
        json!({"type": 3}),
    ] {
        let source =
            json!({"info": {"type": "http"}, "http": {"auth": wrong, "body": {"type": [wrong]}}});
        let parsed = Request::from_value(&source);
        assert_eq!(parsed.issues.len(), 2, "{wrong}");
        let Details::Http(http) = parsed.value.details else {
            panic!()
        };
        assert_eq!(http.auth, Some(Auth::Unknown(Masked(wrong))));
        assert!(matches!(http.body.selected(), Some(Body::Unknown(_))));
    }
    let source = json!({"info": {"type": "http"}, "http": {"body": "texte brut"}});
    let Details::Http(http) = Request::from_value(&source).value.details else {
        panic!()
    };
    assert_eq!(
        http.body.selected(),
        Some(&Body::Unknown(Masked(json!("texte brut"))))
    );
}

/// À moitié lus, ils partiraient sans ce qui manque : la valeur du fichier reste entière.
#[test]
fn half_readable_auth_and_body_are_not_mistaken_for_complete_ones() {
    let form = "form-urlencoded";
    for (key, written, issue) in [
        (
            "body",
            json!({"type": "json", "data": {"nom": "Ada"}}),
            "model.text /http/body/data",
        ),
        (
            "body",
            json!({"type": form, "data": {"a": "1"}}),
            "model.list /http/body/data",
        ),
        (
            "body",
            json!({"type": form, "data": ["a=1"]}),
            "model.object /http/body/data/0",
        ),
        (
            "auth",
            json!({"type": "bearer", "token": ["t"]}),
            "model.text /http/auth/token",
        ),
        (
            "auth",
            json!({"type": "apikey", "placement": "cookie"}),
            "model.choice /http/auth/placement",
        ),
    ] {
        let source = json!({"info": {"type": "http"}, "http": {key: written}});
        let request = check(source.clone(), &[issue]);
        assert_eq!(request.to_value(), source);
        let Details::Http(http) = request.details else {
            panic!()
        };
        let kept = match key {
            "body" => matches!(http.body.selected(), Some(Body::Unknown(_))),
            _ => matches!(http.auth, Some(Auth::Unknown(_))),
        };
        assert!(kept, "{written}");
    }
    let empty = http(json!({"body": {"type": "json", "data": null}})).body;
    assert!(matches!(empty.selected(), Some(Body::Raw { data, .. }) if data.is_empty()));
}

/// Une variante illisible compte comme choisie si `selected` l'est aussi.
#[test]
fn an_unreadable_chosen_body_variant_is_not_dropped() {
    let text = json!({"type": "text", "data": "a"});
    for (variants, issue) in [
        (json!(["texte"]), "model.object /http/body/0"),
        (json!([{"title": "a"}]), "model.object /http/body/0/body"),
        (
            json!([{"title": "a", "body": text}, {"title": "b", "selected": "oui", "body": text}]),
            "model.boolean /http/body/1/selected",
        ),
    ] {
        let source = json!({"info": {"type": "http"}, "http": {"body": variants}});
        let request = check(source.clone(), &[issue]);
        assert_eq!(request.to_value(), source);
        let Details::Http(http) = request.details else {
            panic!()
        };
        assert!(
            matches!(http.body.selected(), Some(Body::Unknown(_))),
            "{variants}"
        );
    }
}

#[test]
fn both_ways_of_disabling_auth_are_read() {
    for auth in [json!("none"), json!({"type": "none"})] {
        assert_eq!(http(json!({"auth": auth})).auth, Some(Auth::None));
    }
    assert_eq!(http(json!({"auth": "inherit"})).auth, Some(Auth::Inherit));
}

#[test]
fn missing_request_type_is_reported_and_deduced_from_the_block() {
    let request = check(
        json!({"meta": {}, "graphql": {"url": "/g"}}),
        &["model.text /info/type"],
    );
    assert_eq!((request.kind(), request.url()), ("graphql", "/g"));
    let source = json!({"rien": 1});
    let request = check(source.clone(), &["model.text /info/type"]);
    assert_eq!(request.details, Details::Unknown(Masked(source)));
}

#[test]
fn invalid_request_type_is_reported_once() {
    check(
        json!({"info": {"type": []}, "http": {}}),
        &["model.text /info/type"],
    );
}

#[test]
fn a_secret_never_keeps_a_value_written_in_the_file() {
    let source = json!({"variables": [
        {"secret": true, "name": "a", "value": "en clair"},
        {"secret": true, "name": "b", "value": ""},
        {"secret": false, "name": "c", "value": "visible"}
    ]});
    let parsed = Environment::from_value(&source);
    assert_eq!(
        issues(&parsed.issues),
        ["model.secret_value /variables/0/value"]
    );
    assert_eq!(
        parsed.value.variables[0].content,
        VariableContent::Secret(None)
    );
    assert_eq!(
        parsed.value.to_value(),
        json!({"variables": [
            {"secret": true, "name": "a"}, {"secret": true, "name": "b"}, {"name": "c", "value": "visible"}
        ]})
    );
}

#[test]
fn an_unreadable_secret_flag_hides_the_value() {
    let source = json!({"variables": [{"secret": "true", "name": "a", "value": "en clair"}]});
    let parsed = Environment::from_value(&source);
    assert_eq!(
        issues(&parsed.issues),
        [
            "model.boolean /variables/0/secret",
            "model.secret_value /variables/0/value"
        ]
    );
    assert!(!parsed.value.to_value().to_string().contains("en clair"));
}

#[test]
fn a_typed_value_needs_a_known_type() {
    let source = json!({"variables": [
        {"name": "a", "value": {"data": "1"}},
        {"name": "b", "value": {"type": "date", "data": "1"}},
        {"name": "c", "value": {"type": "number", "data": 300}}
    ]});
    let parsed = Environment::from_value(&source);
    assert_eq!(
        issues(&parsed.issues),
        [
            "model.text /variables/0/value/type",
            "model.choice /variables/1/value/type"
        ]
    );
    let VariableContent::Value(value) = &parsed.value.variables[2].content else {
        panic!()
    };
    let value = value.selected().unwrap();
    assert_eq!((value.kind, &*value.data), (Some(ValueType::Number), "300"));
}

#[test]
fn extends_accepts_one_name_or_several() {
    let parents = |extends: Value| {
        let environment = Environment::from_value(&json!({"extends": extends})).value;
        environment
            .extends
            .iter()
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(parents(json!("base")), ["base"]);
    assert_eq!(parents(json!(["base", "commun"])), ["base", "commun"]);
    assert_eq!(parents(json!([])), Vec::<String>::new());
}
