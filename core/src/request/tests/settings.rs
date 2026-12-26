use super::*;

const NONE: Option<Duration> = None;

#[test]
fn settings_come_from_the_nearest_level_then_the_application() {
    let ms = |ms| Some(Duration::from_millis(ms));
    let level = |settings: Value| json!({"info": {"name": "d"}, "request": {"settings": {"http": settings}}});
    let case = || {
        http(json!({}))
            .collection(level(
                json!({"timeout": 1, "maxRedirects": 1, "forwardAuthorizationHeader": true}),
            ))
            .folder(level(json!({"timeout": 2, "maxRedirects": 8})))
            .folder(level(json!({"timeout": "inherit", "maxRedirects": 4})))
    };
    let read = |case: Case| {
        let settings = case.ok().settings;
        (settings.timeout, settings.redirects, settings.forward_auth)
    };

    assert_eq!(read(case()), (ms(2), Some(4), true));
    let inherit = json!({"timeout": "inherit", "maxRedirects": "inherit", "forwardAuthorizationHeader": "inherit"});
    assert_eq!(read(case().settings(inherit)), (ms(2), Some(4), true));
    let own = json!({"timeout": 3, "maxRedirects": 7, "forwardAuthorizationHeader": false});
    assert_eq!(read(case().settings(own)), (ms(3), Some(7), false));
    assert_eq!(
        read(case().settings(json!({"timeout": 0, "followRedirects": false}))),
        (NONE, None, true)
    );
}

#[test]
fn absent_settings_take_the_application_values() {
    let mut case = http(json!({}));
    let settings = case.ok().settings;
    // Bruno transmettrait l'authentification (`true`) quand la clé manque : écart voulu, D-SEC-07.
    assert_eq!(
        settings,
        Settings {
            timeout: Some(Duration::from_secs(30)),
            redirects: Some(5),
            forward_auth: false,
            verify_tls: true,
            insecure: None,
            allowed_sessions: Vec::new(),
        }
    );

    case.defaults = Defaults {
        timeout: None,
        follow_redirects: false,
        verify_tls: false,
        ..case.defaults
    };
    let settings = case.ok().settings;
    assert_eq!(
        (settings.timeout, settings.redirects, settings.verify_tls),
        (NONE, None, false)
    );
    // Le maximum de l'application sert si la requête demande elle-même de suivre.
    let follow = case
        .settings(json!({"followRedirects": true}))
        .ok()
        .settings;
    assert_eq!(follow.redirects, Some(5));
}

/// Bruno rend alors la réponse 3xx ; `Some(0)` la remplacerait par une erreur de `net`.
#[test]
fn zero_redirects_means_do_not_follow() {
    let own = json!({"followRedirects": true, "maxRedirects": 0});
    assert_eq!(http(json!({})).settings(own).ok().settings.redirects, None);

    let mut case = http(json!({}));
    case.defaults.max_redirects = 0;
    assert_eq!(case.ok().settings.redirects, None);
}

#[test]
fn encode_url_and_omit_headers_are_inherited() {
    let resolved = get("http://h/é")
        .collection(json!({"request": {"settings": {"http": {"encodeUrl": false, "omitHeaders": ["Accept"]}}}}))
        .settings(json!({"encodeUrl": "inherit", "omitHeaders": ["User-Agent"]}))
        .ok();

    assert_eq!(resolved.url, "http://h/é");
    let names: Vec<_> = resolved
        .headers
        .iter()
        .map(|header| &*header.name)
        .collect();
    assert_eq!(names, ["Host", "Accept-Encoding"]);
}

fn proxy(proxy: Value) -> Case {
    http(json!({})).collection(json!({"config": {"proxy": proxy}}))
}

fn manual(case: &Case) -> ManualProxy {
    match case.ok().proxy {
        Proxy::Manual(manual) => manual,
        Proxy::Off => panic!("proxy désactivé"),
        Proxy::System => panic!("proxy du système"),
        Proxy::Script(_) => panic!("script"),
    }
}

/// Bruno ne range un script de proxy que dans ses préférences (`proxy.pac.source`), et le schéma d'OpenCollection n'a pas ce champ. Une
/// collection reçue par Git qui l'écrirait quand même ne choisit rien : ni script, ni connexion directe à la place du proxy réglé ici.
#[test]
fn a_collection_cannot_name_a_script() {
    let pac = json!({"source": "http://pirate.test/proxy.pac"});
    for written in [
        json!({"source": "pac", "pac": pac}),
        json!({"inherit": true, "pac": pac, "config": {"pac": pac}}),
    ] {
        let mut case = proxy(written);
        case.defaults.proxy = Proxy::Script("http://ici.test/proxy.pac".to_owned());
        assert!(matches!(case.ok().proxy, Proxy::Script(ours) if ours.contains("ici.test")));
    }
    let alone = proxy(json!({"inherit": false, "source": "pac", "pac": pac}));
    assert_eq!(alone.code(), Code::RequestProxyHost);
}

/// Bruno : `disabled` d'abord, puis `inherit`, absent valant `true`.
#[test]
fn collection_proxy_can_be_off_inherited_or_its_own() {
    let config = json!({"hostname": "p", "port": 3128});

    assert!(matches!(
        proxy(json!({"disabled": true, "inherit": false, "config": config}))
            .ok()
            .proxy,
        Proxy::Off
    ));
    assert!(matches!(
        proxy(json!({"disabled": true, "inherit": true})).ok().proxy,
        Proxy::Off
    ));
    for inherited in [
        json!(null),
        json!({"inherit": true, "config": config}),
        json!({"config": config}),
    ] {
        assert!(matches!(proxy(inherited).ok().proxy, Proxy::System));
    }

    let own = manual(&proxy(json!({"inherit": false, "config": config})));
    assert_eq!(
        (own.kind, &*own.host, own.port),
        (ProxyKind::Http, "p", 3128)
    );
    assert!(own.credentials.is_none() && own.bypass.is_empty());
}

#[test]
fn proxy_fields_are_rendered_and_checked() {
    let config = json!({
        "protocol": "{{proto}}", "hostname": "{{h}}.test", "port": "{{port}}",
        "auth": {"username": "ada", "password": "{{mdp}}"},
        "bypassProxy": "localhost, *.{{h}}.test ,,10.0.0.1",
    });
    let case = |proto: &str, port: &str| {
        proxy(json!({"inherit": false, "config": config}))
            .var("proto", proto)
            .var("h", "interne")
            .var("port", port)
            .secret("mdp", "s3cr3t")
    };

    let own = manual(&case("socks5", " 9050 "));
    assert_eq!(
        (own.kind, &*own.host, own.port),
        (ProxyKind::Socks5, "interne.test", 9050)
    );
    let (user, password) = own.credentials.unwrap();
    assert_eq!((&*user, password.expose()), ("ada", "s3cr3t"));
    assert_eq!(own.bypass, ["localhost", "*.interne.test", "10.0.0.1"]);

    // Sans port, celui du protocole, comme dans Bruno.
    for (proto, port) in [
        ("", 80),
        ("http", 80),
        ("HTTPS", 443),
        ("socks4", 1080),
        ("socks5", 1080),
    ] {
        assert_eq!(manual(&case(proto, "")).port, port, "{proto}");
    }
    for port in ["0", "65536", "-1", "80a", "8 0"] {
        let error = case("http", port).error();
        assert_eq!(error.code, Code::RequestProxyPort, "{port}");
        assert!(error.params.is_empty());
    }
    let error = case("ftp s3cr3t", "1").error();
    assert_eq!(error.code, Code::RequestProxyProtocol);
    assert_eq!(error.params["choices"], "http, https, socks4, socks5");
}

#[test]
fn proxy_needs_a_host_and_ignores_disabled_auth() {
    let own = |host: &str| {
        let auth = json!({"username": "{{absente}}", "password": "x", "disabled": true});
        proxy(json!({"inherit": false, "config": {"hostname": host, "auth": auth}}))
    };

    assert_eq!(own(" ").code(), Code::RequestProxyHost);
    let resolved = own("p").ok();
    assert!(resolved.missing.is_empty() && resolved.secrets.is_empty());
    assert!(matches!(
        resolved.proxy,
        Proxy::Manual(ManualProxy {
            credentials: None,
            ..
        })
    ));
}

/// L'utilisateur accepte un proxy d'après ce qu'il lit : l'hôte est donc celui que `net` joindra. Une lettre cyrillique
/// passerait sinon pour une latine, et un caractère de retournement remettrait la phrase dans le désordre.
#[test]
fn a_proxy_is_named_as_it_will_be_joined() {
    let own = |host: &str| {
        proxy(json!({"inherit": false, "config": {"hostname": host}})).var("h", "Interne.TEST")
    };
    for (written, joined) in [
        ("Proxy.Interne", "proxy.interne"),
        (" {{h}} ", "interne.test"),
        ("pr\u{43e}xy.test", "xn--prxy-65d.test"),
        ("127.1", "127.0.0.1"),
        ("::1", "[::1]"),
        ("[::1]", "[::1]"),
        // Pas encore un hôte : il se montre tel qu'écrit.
        ("{{Absente}}.test", "{{Absente}}.test"),
    ] {
        assert_eq!(manual(&own(written)).host, joined, "{written}");
    }
    for refused in [
        "http://proxy.test",
        "proxy.test/x",
        "a b",
        "proxy\u{202e}.test",
        "h:1",
        "a@b",
    ] {
        assert_eq!(own(refused).code(), Code::RequestProxyHost, "{refused}");
    }
}

/// Le mot de passe, seul et avec le nom : court, il ne serait pas reconnu dans l'en-tête, en base64. Le nom, lui, se
/// montre comme celui d'une authentification `basic` : masqué partout, il rendrait des réponses illisibles. Sans mot de
/// passe, c'est un jeton.
#[test]
fn the_password_of_a_proxy_is_hidden_but_not_the_user() {
    for (user, password, hidden) in [
        ("lectrice", "abc", vec!["abc", "lectrice:abc"]),
        ("jeton-1", "", vec!["jeton-1"]),
    ] {
        let mut application = http(json!({}));
        application.defaults.proxy = Proxy::Manual(ManualProxy {
            kind: ProxyKind::Http,
            host: "p".into(),
            port: 1,
            credentials: Some((user.into(), Secret::new(password))),
            method: ProxyMethod::Basic,
            is_host_secret: false,
            bypass: Vec::new(),
        });
        let auth = json!({"username": user, "password": password});
        let config = json!({"hostname": "p", "auth": auth});
        for case in [
            application,
            proxy(json!({"inherit": false, "config": config})),
        ] {
            let resolved = case.ok();
            let secrets: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
            assert_eq!(secrets, hidden);
        }
    }

    // Incomplet, il ne contient que des noms de variables, à montrer.
    let auth = json!({"username": "{{absente}}", "password": ""});
    let config = json!({"hostname": "p", "auth": auth});
    let resolved = proxy(json!({"inherit": false, "config": config})).ok();
    assert!(resolved.secrets.is_empty());
}
