//! Digest, NTLM et Negotiate : ce que la résolution retient, et ce qu'elle refuse de deviner.

use super::*;

/// Méthode, compte et mot de passe.
fn login(case: &Case) -> (&'static str, Option<(String, String)>) {
    let login = case.ok().login.unwrap();
    let account = login.account;
    let account = account.map(|(user, password)| (user, password.expose().to_owned()));
    (login.method.scheme(), account)
}

#[test]
fn a_login_keeps_its_account_and_announces_only_its_method() {
    let typed = |user: &str| Some((user.to_owned(), "s3cr3t".to_owned()));
    for (auth, expected, kind) in [
        (
            json!({"type": "digest", "username": "andré"}),
            ("Digest", typed("andré")),
            "digest",
        ),
        (
            json!({"type": "ntlm", "username": "ada"}),
            ("NTLM", typed("ada")),
            "ntlm",
        ),
        (
            json!({"type": "ntlm", "username": "ada", "domain": "{{d}}"}),
            ("NTLM", typed("ATELIER\\ada")),
            "ntlm",
        ),
        // Le domaine écrit avec le nom l'emporte.
        (
            json!({"type": "ntlm", "username": "AUTRE\\ada", "domain": "ATELIER"}),
            ("NTLM", typed("AUTRE\\ada")),
            "ntlm",
        ),
        (
            json!({"type": "ntlm", "username": "ada@A.TEST", "domain": " Negotiate: "}),
            ("Negotiate", typed("ada@A.TEST")),
            "negotiate",
        ),
        // La méthode se lit une fois les variables remplacées.
        (
            json!({"type": "ntlm", "username": "ada@A.TEST", "domain": "{{n}}"}),
            ("Negotiate", typed("ada@A.TEST")),
            "negotiate",
        ),
    ] {
        let mut auth = auth;
        auth["password"] = json!("{{mdp}}");
        let case =
            http(json!({"auth": auth, "headers": [{"name": "authorization", "value": "x"}]}));
        let case = case.var("d", "ATELIER").var("n", "negotiate:");
        let case = case.secret("mdp", "s3cr3t");

        assert_eq!(login(&case), expected);

        let resolved = case.ok();
        assert_eq!(resolved.auth.as_ref().unwrap().kind, kind);
        let header = resolved.header("Authorization");
        assert!(header.sensitive && header.origin == HeaderOrigin::Auth);
        assert_eq!(header.value, expected.0);
        assert_eq!(resolved.values("authorization").len(), 1);
        assert!(resolved.hides("s3cr3t"));
    }
}

/// Aucun compte écrit : la session, que rien ne doit remplacer ni apporter en silence.
#[test]
fn the_open_session_is_only_what_no_account_means() {
    for (auth, expected) in [
        (json!({"type": "ntlm"}), "NTLM"),
        (
            json!({"type": "ntlm", "username": " ", "domain": "ATELIER"}),
            "NTLM",
        ),
        (json!({"type": "ntlm", "domain": "negotiate:"}), "Negotiate"),
    ] {
        assert_eq!(login(&http(json!({"auth": auth}))), (expected, None));
    }

    // Une variable vide, ou un mot de passe seul : le compte attendu manque.
    for auth in [
        json!({"type": "ntlm", "username": "{{vide}}", "password": "x"}),
        json!({"type": "ntlm", "username": "{{vide}}"}),
        json!({"type": "ntlm", "username": "ATELIER\\{{vide}}", "password": "x"}),
        json!({"type": "ntlm", "password": "x"}),
        json!({"type": "digest", "password": "x"}),
        json!({"type": "digest"}),
    ] {
        let error = http(json!({"auth": auth})).var("vide", " ").error();
        assert_eq!(
            error.to_string(),
            "signatures.missing field=username",
            "{auth}"
        );
    }
    // Une variable absente, elle, se dit comme partout ; celle du domaine aussi, qui peut porter la méthode.
    for field in ["username", "domain"] {
        let absent = http(json!({"auth": {"type": "ntlm", field: "{{absente}}"}})).ok();
        assert_eq!(absent.missing[0].name, "absente", "{field}");
    }

    let error = http(json!({"auth": {"type": "digest", "username": "a\r\nX: 1"}})).error();
    assert_eq!(error.code, Code::RequestHeaderValue);
}

/// L'accord vient des réglages de l'appelant, jamais du fichier.
#[test]
fn allowed_sessions_come_from_the_caller() {
    let mut case = http(json!({"auth": {"type": "ntlm"}}));
    assert!(case.ok().settings.allowed_sessions.is_empty());
    let accepted = "https://h:443".to_owned();
    case.defaults.allowed_sessions.push(accepted.clone());
    assert_eq!(case.ok().settings.allowed_sessions, [accepted]);
}

/// Requête sans authentification, par ce proxy de la collection.
fn by_proxy(kind: &str, user: &str, password: &str) -> Case {
    let auth = json!({"username": user, "password": password});
    let config = json!({"protocol": kind, "hostname": "p", "auth": auth});
    http(json!({})).collection(json!({"config": {"proxy": {"inherit": false, "config": config}}}))
}

/// Méthode et nom retenus pour ce proxy.
fn found(case: &Case) -> (ProxyMethod, Option<String>) {
    match case.ok().proxy {
        Proxy::Manual(proxy) => (proxy.method, proxy.credentials.map(|(user, _)| user)),
        _ => panic!("autre proxy"),
    }
}

#[test]
fn the_proxy_of_a_collection_names_its_method_before_the_account() {
    let typed = |user: &str| Some(user.to_owned());
    use LoginMethod::{Digest, Negotiate, Ntlm};
    for (kind, user, password, expected) in [
        ("http", "ada", "x", (ProxyMethod::Basic, typed("ada"))),
        (
            "http",
            "NTLM:A\\ada",
            "x",
            (ProxyMethod::Login(Ntlm), typed("A\\ada")),
        ),
        (
            "https",
            "digest:ada",
            "x",
            (ProxyMethod::Login(Digest), typed("ada")),
        ),
        (
            "http",
            "negotiate:",
            "",
            (ProxyMethod::Login(Negotiate), None),
        ),
        // Un deux-points ordinaire : le proxy en jugera.
        ("http", "a:b", "x", (ProxyMethod::Basic, typed("a:b"))),
        // SOCKS n'a pas ces méthodes : le nom est celui du compte.
        (
            "socks5",
            "ntlm:ada",
            "x",
            (ProxyMethod::Basic, typed("ntlm:ada")),
        ),
    ] {
        let case = by_proxy(kind, user, password);
        assert_eq!(found(&case), expected, "{kind} {user}");
        assert!(password.is_empty() || case.ok().hides(password));
    }
}

/// Prise pour un nom, une méthode qui vient d'une variable enverrait le compte en clair, en Basic.
#[test]
fn a_variable_may_carry_the_method_of_a_proxy() {
    let case = |user: &str, password: &str| {
        let case = by_proxy("http", user, password);
        let case = case.var("ntlm", "ntlm:A\\ada").var("vide", " ");
        let case = case.var("negotiate", "negotiate:");
        let case = case.var("compte", "negotiate:{{vide}}");
        case.secret("litteral", "ntlm:{{vide}}")
    };
    use LoginMethod::{Negotiate, Ntlm};
    for (user, password, method, name) in [
        ("{{ntlm}}", "x", Ntlm, Some("A\\ada")),
        ("{{negotiate}}ada", "x", Negotiate, Some("ada")),
        ("{{negotiate}}", "", Negotiate, None),
        // Une valeur n'est jamais relue comme un gabarit.
        ("{{litteral}}", "x", Ntlm, Some("{{vide}}")),
    ] {
        let expected = (ProxyMethod::Login(method), name.map(str::to_owned));
        assert_eq!(found(&case(user, password)), expected, "{user}");
    }
    // Un compte attendu et vide n'est pas la session, où que soit la variable restée vide.
    for (user, password) in [
        ("digest:", ""),
        ("ntlm: ", "x"),
        ("{{negotiate}}", "x"),
        ("negotiate:{{vide}}", ""),
        ("ntlm:{{vide}}\\{{vide}}", "x"),
        ("{{negotiate}}{{vide}}", ""),
        ("{{compte}}", ""),
    ] {
        let code = case(user, password).code();
        assert_eq!(code, Code::SignaturesMissing, "{user}");
    }
    // Sans valeur, personne ne sait la méthode : envoyée quand même, la requête ne livre pas le mot de passe en Basic.
    let absent = case("{{absente}}", "{{litteral}}");
    assert_eq!(absent.ok().missing[0].name, "absente");
    assert_eq!(found(&absent), (ProxyMethod::Basic, None));
    assert!(absent.ok().hides("ntlm:{{vide}}"));
}
