use super::*;
use proptest::prelude::*;

fn url_of(url: &str) -> String {
    get(url).ok().url
}

#[test]
fn encoded_url_keeps_every_byte_that_is_already_valid() {
    for exact in [
        "http://h/a/../b//c/./%2F%20+:@;,=/d?e=%20%2F+:&&f=g/h",
        "http://h/?a=1&a=2&&b&c=&",
        "http://h?a=1",
        "http://h/x?",
        "http://h",
        "http://h/%c3%A9?filtre[nom]=(a~b)*!'$",
        "HTTPS://Exemple.FR:443/X",
        "http://[::1]:8080/x",
        "http://h:/x",
    ] {
        assert_eq!(url_of(exact), exact);
    }
}

#[test]
fn encoded_url_only_escapes_what_a_url_cannot_contain() {
    for (written, sent) in [
        ("http://h/a b/é?c=d e", "http://h/a%20b/%C3%A9?c=d%20e"),
        (
            "http://h/?f=\"<>|^`{}\\\u{7f}",
            "http://h/?f=%22%3C%3E%7C%5E%60%7B%7D%5C%7F",
        ),
        // Un « % » isolé est un caractère ordinaire ; %20 n'est jamais encodé deux fois.
        (
            "http://h/100%?b=%zz&c=%2&d=%20",
            "http://h/100%25?b=%25zz&c=%252&d=%20",
        ),
    ] {
        assert_eq!(url_of(written), sent);
    }
}

#[test]
fn missing_scheme_becomes_http_and_written_fragment_is_removed() {
    for (written, sent) in [
        ("h/x", "http://h/x"),
        ("localhost:8080/x", "http://localhost:8080/x"),
        ("h/x?suite=https://y", "http://h/x?suite=https://y"),
        ("http://h/a?b=1#frag?x=2", "http://h/a?b=1"),
        ("http://h#a/b", "http://h"),
    ] {
        assert_eq!(url_of(written), sent);
    }
}

#[test]
fn raw_url_is_sent_as_is_or_refused() {
    let raw = |url: &str| get(url).settings(json!({"encodeUrl": false}));
    for exact in [
        "http://h/a/../b//%2F+:?e=%20&&",
        "http://h/é|^`{}\\?g=%zz\"<>'",
    ] {
        assert_eq!(raw(exact).ok().url, exact);
    }
    for (written, position) in [
        ("http://h/a b", "11"),
        ("http://h/é\tb", "11"),
        ("h/é b", "11"),
        ("http://h/a?b=\u{7f}", "14"),
        ("http://h/a?b={{ligne}}", "15"),
        ("http://h/a?b={{ancre}}", "15"),
    ] {
        let error = raw(written)
            .var("ligne", "1\r\nX: 1")
            .var("ancre", "1#2")
            .error();

        assert_eq!(error.code, Code::RequestUrlCharacter, "{written}");
        assert_eq!(error.params["position"], position, "{written}");
    }
}

/// Bruno : seul `url` est lu à l'envoi. Un paramètre désactivé n'y est pas écrit ; les lignes de
/// `params` absentes de `url` ne partent pas.
#[test]
fn url_wins_over_query_params() {
    let resolved = http(json!({
        "url": "http://h/a?x=1&z=3&z=4",
        "params": [
            {"name": "x", "value": "9", "type": "query"},
            {"name": "y", "value": "2", "type": "query", "disabled": true},
            {"name": "w", "value": "5", "type": "query"},
        ],
    }))
    .ok();

    assert_eq!(resolved.url, "http://h/a?x=1&z=3&z=4");
}

#[test]
fn path_params_fill_whole_segments_only() {
    let resolved = http(json!({
        "url": "http://h/u/:id/:_x/:9/:id.json/x:id/:vide/:off/:absent/:?q=:id",
        "params": [
            {"name": "id", "value": "{{n}}", "type": "path"},
            {"name": "_x", "value": "é b", "type": "path"},
            {"name": "9", "value": "neuf", "type": "path"},
            {"name": "vide", "value": " ", "type": "path"},
            {"name": "off", "value": "non", "type": "path", "disabled": true},
            {"name": "absent", "value": "non", "type": "query"},
        ],
    }))
    .var("n", "4/:_x")
    .ok();
    // Bruno, sauf `:9` qu'il remplit : la fonction F-REQ-02 veut une lettre ou « _ » en tête.
    assert_eq!(
        resolved.url,
        "http://h/u/4/:_x/%C3%A9%20b/:9/:id.json/x:id/:vide/:off/:absent/:?q=:id"
    );
}

#[test]
fn a_path_param_without_value_stays_in_the_url() {
    let unknown = get("http://h/:x{{n}}").var("n", "4").ok();
    assert_eq!(unknown.url, "http://h/:x4");

    // Bruno : la première ligne de ce nom compte seule, même désactivée.
    let twice = http(json!({"url": "http://h/:a/:b", "params": [
        {"name": "a", "value": "1", "type": "path"},
        {"name": "a", "value": "2", "type": "path"},
        {"name": "b", "value": "3", "type": "path", "disabled": true},
        {"name": "b", "value": "4", "type": "path"},
    ]}));
    assert_eq!(twice.ok().url, "http://h/1/:b");
}

#[test]
fn path_params_fill_odata_keys() {
    let params = json!([
        {"name": "id", "value": "7", "type": "path"},
        {"name": "b", "value": "z", "type": "path"},
        {"name": "hote", "value": "h", "type": "path"},
    ]);
    for (written, sent) in [
        // Bruno
        (
            "Produits(:id)/Lignes(a=:id,b=':b')",
            "Produits(7)/Lignes(a=7,b='z')",
        ),
        ("(:id)/a(:id)x/a(:9)", "(:id)/a(:id)x/a(:9)"),
        ("E(a)(:id)/x", "E(a)(:id)/x"),
        (
            "{{e}}(:id)/L({{k}}=:id)/{{e}}-x(:id)/a{{e}}(:id)/x",
            "Produits(7)/L(cle=7)/Produits-x(7)/aProduits(7)/x",
        ),
    ] {
        let case = http(json!({"url": format!("http://h/{written}"), "params": params}))
            .var("e", "Produits")
            .var("k", "cle");

        assert_eq!(case.ok().url, format!("http://h/{sent}"));
    }
    // Une adresse dans le chemin n'est pas l'hôte.
    let nested = http(json!({"url": "{{base}}/:id/http://autre/:b", "params": params}));
    let nested = nested.var("base", "http://h").ok();
    assert_eq!(nested.url, "http://h/7/http://autre/z");
    // Bruno : le chemin seul a des paramètres, pas l'hôte.
    for url in ["http://:hote/x", "http://h(:hote)/x", ":hote/x"] {
        let host = http(json!({"url": url, "params": params}));
        assert_eq!(host.code(), Code::RequestUrlHost, "{url}");
    }
}

#[test]
fn punctuation_inside_a_placeholder_does_not_cut_the_url() {
    let resolved = get("http://h/{{a/b?c#:d}}/y?z=1").var("a/b?c#:d", "v").ok();

    assert_eq!(resolved.url, "http://h/v/y?z=1");
}

#[test]
fn a_value_cannot_add_a_line_nor_move_the_host_unseen() {
    let with = |value: &str| get("http://bon.test{{v}}/x?q={{v}}").var("v", value);

    for (value, code) in [
        ("@mauvais.test", Code::RequestUrlCredentials),
        ("\\@mauvais.test", Code::RequestUrlCredentials),
        ("\r\nX-P: 1", Code::RequestUrlHost),
        ("\n", Code::RequestUrlHost),
        (" ", Code::RequestUrlHost),
        ("#", Code::RequestUrlHost),
        (":80:81", Code::RequestUrlHost),
    ] {
        assert_eq!(with(value).code(), code, "{value:?}");
    }

    let moved = with(".mauvais.test").ok();
    assert_eq!(moved.url, "http://bon.test.mauvais.test/x?q=.mauvais.test");
    assert_eq!(moved.values("Host"), ["bon.test.mauvais.test"]);

    let line = with("/\r\n#").ok();
    assert_eq!(line.url, "http://bon.test/%0D%0A%23/x?q=/%0D%0A%23");
    assert_eq!(line.values("Host"), ["bon.test"]);
}

/// Une variable absente ne dispense pas de contrôler les autres : un aperçu ou une commande cURL
/// partent aussi d'une requête incomplète.
#[test]
fn a_missing_variable_does_not_let_a_line_through() {
    let raw = |url: &str| get(url).settings(json!({"encodeUrl": false}));
    let key = json!({"type": "apikey", "key": "X-{{absente}}{{v}}", "value": "1"});
    for (case, code) in [
        (
            raw("http://h/x?a={{absente}}&b={{v}}"),
            Code::RequestUrlCharacter,
        ),
        (get("http://{{absente}}{{v}}/x"), Code::RequestUrlHost),
        (
            http(json!({"headers": [{"name": "X-{{absente}}{{v}}", "value": "1"}]})),
            Code::RequestHeaderName,
        ),
        (http(json!({"auth": key})), Code::RequestApiKeyName),
    ] {
        let case = case.add("v", VarValue::Literal("a\r\nX-Injecte: 1".into()));
        assert_eq!(case.code(), code);
    }
}

/// L'envoi malgré une variable absente s'arrêterait au « # », que l'aperçu montre sans rien signaler.
#[test]
fn a_missing_variable_does_not_let_another_value_cut_the_url() {
    let raw = |url: &str| get(url).settings(json!({"encodeUrl": false}));
    for (value, position) in [
        ("1#2", "29"),
        ("a HTTP/1.1#b", "29"),
        // Le texte d'une valeur n'est pas une variable absente.
        ("{{1#2}}", "31"),
    ] {
        let value = VarValue::Literal(value.into());
        let error = raw("http://h/x?a={{absente}}&b={{v}}")
            .add("v", value)
            .error();

        assert_eq!(error.code, Code::RequestUrlCharacter);
        assert_eq!(error.params["position"], position);
    }

    // L'hôte est complet, ou coupé avant sa fin : l'un et l'autre se contrôlent déjà.
    for (url, value) in [
        ("http://bon.test{{v}}/{{absente}}", "#"),
        ("http://bon.test{{v}}/{{absente}}", ":80:81"),
        ("http://{{absente}}{{v}}/x", "#"),
        ("http://{{absente}}{{v}}/x", " "),
    ] {
        for case in [get(url), raw(url)] {
            assert_eq!(case.var("v", value).code(), Code::RequestUrlHost, "{url}");
        }
    }
}

/// Le nom d'une variable absente n'est pas ce qui partira : sa forme n'est pas contrôlée.
#[test]
fn a_missing_variable_may_have_any_name() {
    for url in [
        "http://h/{{ma variable}}?q={{n#1}}",
        "http://{{mon hôte}}.test/x",
        "http://{{a/b?c#d@e}}/x",
        "{{base #1}}/x",
        "http://{{cle.hote}}:{{cle['p #']}}/{{cle['a b']}}",
    ] {
        let case = get(url).settings(json!({"encodeUrl": false}));
        let resolved = case.add("cle", VarValue::MissingSecret).ok();

        assert_eq!(
            resolved.url.trim_start_matches("http://"),
            url.trim_start_matches("http://")
        );
        assert!(!resolved.missing.is_empty(), "{url}");
    }
}

#[test]
fn host_header_matches_the_url() {
    for (url, host) in [
        ("HTTP://Exemple.FR/x", "exemple.fr"),
        ("http://h:80/", "h"),
        ("https://h:443", "h"),
        ("https://h:80?a", "h:80"),
        ("http://h:/", "h"),
        ("http://[::1]:8080/", "[::1]:8080"),
        ("http://bücher.example/", "xn--bcher-kva.example"),
    ] {
        assert_eq!(get(url).ok().values("Host"), [host], "{url}");
    }
}

#[test]
fn unusable_addresses_are_refused() {
    for (url, code) in [
        ("http://", Code::RequestUrlHost),
        ("http:///x", Code::RequestUrlHost),
        (" http://h/x", Code::RequestUrlHost),
        ("http://h:port/", Code::RequestUrlHost),
        ("http://h:70000/", Code::RequestUrlHost),
        ("ftp://h/x", Code::RequestUrlScheme),
        ("file:///etc/passwd", Code::RequestUrlScheme),
        ("http://ada:s3cr3t@h/", Code::RequestUrlCredentials),
    ] {
        let error = get(url).error();

        assert_eq!(error.code, code, "{url}");
        assert!(error.params.is_empty(), "{url}");
    }
}

proptest! {
    /// Quelle que soit la valeur, soit la requête est refusée, soit sa tête reste une tête : pas de
    /// ligne en plus, pas d'hôte autre que celui de l'URL.
    #[test]
    fn no_value_breaks_the_request_head(
        template in "(http://)?(\\{\\{absente\\}\\})?[a-z/?#:&]{0,8}(\\{\\{v\\}\\})?[a-z/?#:(){}]{0,8}(\\{\\{v\\}\\})?",
        value in "[a-z0-9@#?/\\\\:%{} \r\n\u{0}é.]{0,12}",
        is_encoded: bool,
        // Présent, il ferait refuser d'emblée toute valeur sur deux lignes.
        has_no_header: bool,
    ) {
        let case = http(json!({
            "url": template,
            "params": [{"name": "a", "value": "{{v}}", "type": "path"}],
            "headers": [{"name": "X-A", "value": "{{v}}", "disabled": has_no_header}],
        }));
        let case = case.settings(json!({"encodeUrl": is_encoded}));
        let Ok(resolved) = case.add("v", VarValue::Literal(value.into())).run() else {
            return Ok(());
        };
        // Gabarit vide : rien ne partira.
        if resolved.url.is_empty() {
            return Ok(());
        }

        prop_assert!(!resolved.url.contains(|c: char| c.is_ascii_control()), "{:?}", resolved.url);
        prop_assert!(!resolved.values("Host")[0].contains(|c: char| c.is_ascii_control()));
        let sent = resolved.missing.iter().fold(resolved.url.clone(), |url, one| {
            url.replace(&format!("{{{{{}}}}}", one.name), "")
        });
        prop_assert!(!sent.contains([' ', '#']), "{:?}", resolved.url);
        // `{{` et `}}` mal formés dans l'URL peuvent citer une variable absente : rien ne part alors.
        if resolved.missing.is_empty() {
            let host = ::url::Url::parse(&resolved.url).unwrap();
            let port = host.port().map(|port| format!(":{port}")).unwrap_or_default();
            let host = format!("{}{port}", host.host_str().unwrap());
            prop_assert_eq!(resolved.values("Host"), [host]);
        }
        let mut header = resolved.values("X-A").into_iter();
        prop_assert!(header.all(|value| !value.contains(['\r', '\n', '\0'])));
    }
}

/// L'adresse part rognée, en minuscules et en punycode : un secret s'y masque sous cette forme, et le reste se lit.
#[test]
fn a_secret_is_found_again_in_the_server_it_became() {
    for (secret, url, shown) in [
        (
            "intranet.secret.test \n",
            "https://intranet.secret.test",
            "https://•••",
        ),
        (
            "café.interne",
            "https://api-café.interne.corp.test",
            "https://•••.•••.corp.test",
        ),
        ("cafe\u{301}", "https://café-api.test", "https://•••.test"),
        ("café", "https://thé.test", "https://thé.test"),
    ] {
        let server = crate::net::server_of(url).unwrap();
        let shown = match shown == url {
            true => server.clone(),
            false => shown.to_owned(),
        };
        let redactor = crate::vault::Redactor::new(&host_forms(secret, &server));
        assert_eq!(redactor.redact(&server), shown, "{secret:?} dans {server}");
    }
    let redactor = crate::vault::Redactor::new(&host_forms("ada@atelier.test", ""));
    let shown = redactor.redact("kerberos://ATELIER.TEST");
    assert_eq!(shown, "kerberos://•••");
}
