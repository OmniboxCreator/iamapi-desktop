use super::*;

fn level(auth: Value) -> Value {
    json!({"info": {"name": "d", "type": "folder"}, "request": {"auth": auth}})
}

fn bearer(token: &str) -> Value {
    json!({"type": "bearer", "token": token})
}

fn applied(case: &Case) -> Option<(&'static str, Origin, Vec<String>)> {
    let resolved = case.ok();
    let sent = resolved
        .values("Authorization")
        .into_iter()
        .map(str::to_owned)
        .collect();
    match resolved.auth {
        Some(auth) => Some((auth.kind, auth.origin, sent)),
        None => {
            assert!(
                sent.is_empty(),
                "une authentification part sans être annoncée"
            );
            None
        }
    }
}

#[test]
fn inherited_auth_comes_from_the_nearest_level() {
    let inherit = || {
        http(json!({"auth": "inherit"}))
            .collection(json!({"request": {"auth": bearer("collection")}}))
    };
    let from = |origin, token: &str| Some(("bearer", origin, vec![format!("Bearer {token}")]));

    let nearest = inherit()
        .folder(level(bearer("loin")))
        .folder(level(bearer("près")));
    assert_eq!(applied(&nearest), from(Origin::Folder(document(1)), "près"));

    let through = inherit()
        .folder(level(bearer("loin")))
        .folder(level(json!("inherit")));
    assert_eq!(applied(&through), from(Origin::Folder(document(0)), "loin"));

    let top = inherit().folder(level(json!("inherit")));
    assert_eq!(applied(&top), from(Origin::Collection, "collection"));

    let own = inherit().folder(level(json!("inherit")));
    let own = Case {
        request: http(json!({"auth": bearer("requête")})).request,
        ..own
    };
    assert_eq!(applied(&own), from(Origin::Request, "requête"));
}

/// Bruno, application de bureau : sans clé `auth`, une requête ou un `folder.yml` n'a pas
/// d'authentification, et l'héritage s'arrête là. Un dossier sans `folder.yml` est traversé.
#[test]
fn absent_auth_means_none_except_for_a_folder_without_file() {
    let collection = json!({"request": {"auth": bearer("collection")}});

    let request = http(json!({})).collection(collection.clone());
    assert_eq!(applied(&request), None);

    for folder in [
        json!({"info": {"name": "d"}}),
        json!({"info": {"name": "d"}, "request": {}}),
        level(json!("none")),
        level(json!({"type": "none"})),
    ] {
        let case = http(json!({"auth": "inherit"}))
            .collection(collection.clone())
            .folder(folder);
        assert_eq!(applied(&case), None);
    }

    let without_file = http(json!({"auth": "inherit"}))
        .collection(collection)
        .folder(Value::Null);
    assert!(applied(&without_file).is_some());

    let nowhere =
        http(json!({"auth": "inherit"})).collection(json!({"request": {"auth": "inherit"}}));
    assert_eq!(applied(&nowhere), None);
}

#[test]
fn basic_and_bearer_have_the_exact_bytes_of_bruno() {
    for (auth, sent) in [
        (
            json!({"type": "basic", "username": "ada", "password": "é"}),
            "Basic YWRhOsOp",
        ),
        (
            json!({"type": "basic", "username": "ada"}),
            "Basic YWRhOg==",
        ),
        (json!({"type": "basic"}), "Basic Og=="),
        (
            json!({"type": "basic", "username": "{{u}}", "password": "{{u}}"}),
            "Basic YTph",
        ),
        (bearer("t"), "Bearer t"),
        (bearer(""), "Bearer"),
    ] {
        let resolved = http(json!({"auth": auth})).var("u", "a").ok();
        let header = resolved.header("Authorization");

        assert_eq!(header.value, sent);
        assert_eq!(header.origin, HeaderOrigin::Auth);
        assert!(header.sensitive);
    }
}

#[test]
fn token_with_a_line_break_is_refused() {
    let error = http(json!({"auth": bearer("{{t}}")}))
        .var("t", "jeton\n")
        .error();

    assert_eq!(error.code, Code::RequestHeaderValue);
    assert_eq!(error.params["name"], "Authorization");
}

/// Bruno : l'authentification active remplace l'en-tête écrit, à tous les niveaux.
#[test]
fn active_auth_replaces_a_written_header() {
    let headers = json!([{"name": "authorization", "value": "{{absente}}"}, {"name": "x-cle", "value": "moi"}]);
    let case = |auth: Value| {
        http(json!({"headers": headers, "auth": auth}))
            .collection(json!({"request": {"headers": headers}}))
    };

    let basic = case(json!({"type": "basic", "username": "a", "password": "b"})).ok();
    assert_eq!(basic.values("Authorization"), ["Basic YTpi"]);
    assert!(basic.missing.is_empty());

    let key =
        case(json!({"type": "apikey", "key": "X-{{n}}", "value": "k", "placement": "header"}))
            .var("n", "Cle")
            .ok();
    assert_eq!(key.values("X-Cle"), ["k"]);
    assert_eq!(key.header("X-Cle").origin, HeaderOrigin::Auth);
    assert!(key.header("X-Cle").sensitive);

    let none = case(json!("none")).var("absente", "écrit").ok();
    assert_eq!(none.values("Authorization"), ["écrit"]);
}

#[test]
fn api_key_in_the_query_leaves_the_other_bytes_alone() {
    let key = |url: &str, name: &str| {
        let auth = json!({"type": "apikey", "key": name, "value": "v a&é+%", "placement": "query"});
        http(json!({"url": url, "auth": auth})).ok()
    };
    for (written, sent) in [
        ("http://h/x", "http://h/x?X-Cle=v+a%26%C3%A9%2B%25"),
        ("http://h/x?#f", "http://h/x?X-Cle=v+a%26%C3%A9%2B%25"),
        // Bruno remplace aussi la paire du même nom, mais réécrit toute la requête.
        (
            "http://h/x?a=%20b+c&&X-Cle=1&d&X%2DCle=2",
            "http://h/x?a=%20b+c&&d&X-Cle=v+a%26%C3%A9%2B%25",
        ),
    ] {
        let resolved = key(written, "X-Cle");

        assert_eq!(resolved.url, sent);
        assert!(resolved.hides("v a&é+%"));
        assert_eq!(resolved.auth.unwrap().kind, "apikey");
    }
    assert_eq!(
        key("http://h/x", "a b").url,
        "http://h/x?a+b=v+a%26%C3%A9%2B%25"
    );
}

/// Bruno n'envoie rien, sans le dire, quand `placement` manque. Ici la clé part en en-tête.
#[test]
fn api_key_without_placement_is_a_header() {
    let resolved = http(json!({"auth": {"type": "apikey", "key": "X-Cle", "value": "k"}})).ok();

    assert_eq!(resolved.values("X-Cle"), ["k"]);
}

#[test]
fn unusable_api_key_is_refused() {
    for name in ["", " ", "X Cle", "X-Cle: k"] {
        let auth = json!({"type": "apikey", "key": name, "value": "k", "placement": "header"});
        assert_eq!(http(json!({"auth": auth})).code(), Code::RequestApiKeyName);
    }
    let auth = json!({"type": "apikey", "key": "", "value": "k", "placement": "query"});
    assert_eq!(http(json!({"auth": auth})).code(), Code::RequestApiKeyName);
    let auth = json!({"type": "apikey", "key": "c", "value": "k", "placement": "body"});
    assert_eq!(
        http(json!({"auth": auth})).code(),
        Code::RequestAuthUnsupported
    );
}

#[test]
fn unsupported_auth_is_never_sent_without_it() {
    for (auth, kind) in [
        // Illisible, ce nom ne vaut pas « la session ouverte ».
        (json!({"type": "ntlm", "username": ["s3cr3t"]}), "ntlm"),
        (json!({"type": "oauth2"}), "oauth2"),
        (json!({"type": "futur", "clientSecret": "s3cr3t"}), "futur"),
        (json!({"type": "jeton s3cr3t"}), "?"),
        (json!({"token": "s3cr3t"}), "?"),
        (json!("s3cr3t"), "?"),
        // Type connu, contenu illisible.
        (json!({"type": "basic", "password": ["s3cr3t"]}), "basic"),
        (
            json!({"type": "oauth1", "signatureMethod": "s3cr3t"}),
            "oauth1",
        ),
        (
            json!({"type": "akamai-edgegrid", "maxBodySize": "s3cr3t"}),
            "akamai-edgegrid",
        ),
        (
            json!({"type": "apikey", "key": "c", "placement": "body"}),
            "apikey-body",
        ),
    ] {
        let own = http(json!({"auth": auth})).error();
        assert_eq!(
            own.to_string(),
            format!("request.auth_unsupported kind={kind}")
        );

        // La requête ne montre que « hérité » : l'erreur nomme le fichier.
        let inherit = || http(json!({"auth": "inherit"}));
        for (case, path) in [
            (inherit().folder(level(auth.clone())), "d0/folder.yml"),
            (
                inherit().collection(json!({"request": {"auth": auth}})),
                "opencollection.yml",
            ),
        ] {
            let expected = format!("request.auth_unsupported_inherited kind={kind} path={path}");
            assert_eq!(case.error().to_string(), expected);
        }
    }
}

/// Le reste de l'erreur est juste : seule une authentification refusée a besoin de son fichier.
#[test]
fn another_error_of_an_inherited_auth_is_left_as_it_is() {
    let case = http(json!({"auth": "inherit"})).folder(level(bearer("a\nb")));
    assert_eq!(case.code(), Code::RequestHeaderValue);
}
