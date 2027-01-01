//! Quel secret va à quel serveur.

use super::*;
use crate::vault::Redactor;

/// `nom serveur`, suivi de `*` si le corps le porte.
fn recipients(case: Case) -> Vec<String> {
    let resolved = case.ok();
    // Le jeton a son propre essai.
    let named = resolved.recipients.iter().filter(|one| !one.is_token);
    let shown = named.map(|one| {
        assert_eq!(one.origin, Origin::Global);
        let mark = if one.is_in_body { "*" } else { "" };
        format!("{} {}{mark}", one.name, one.server)
    });
    shown.collect()
}

fn with_secrets(case: Case) -> Case {
    let case = case.secret("s", "S1").secret("t", "T1").var("p", "a{{s}}");
    case.var("v", "public")
}

#[test]
fn each_part_of_a_request_sends_its_secrets_to_its_server() {
    let headers = json!([{"name": "X", "value": "{{p}}"}]);
    let body = json!({"type": "text", "data": "{{t}} {{v}}"});
    let http = |fields: Value| with_secrets(http(fields));
    for (case, expected) in [
        (http(json!({"url": "https://a.test/{{v}}"})), &[][..]),
        (
            http(json!({"url": "https://a.test/{{s}}"})),
            &["s https://a.test"],
        ),
        // Par une variable publique, le secret part aussi.
        (
            http(json!({"url": "https://a.test", "headers": headers})),
            &["s https://a.test"],
        ),
        (
            http(json!({"url": "https://a.test", "body": body})),
            &["t https://a.test*"],
        ),
        // Ce poste, ou rien d'encore joignable.
        (
            http(json!({"url": "http://localhost:1", "body": body})),
            &[],
        ),
        (http(json!({"url": "", "body": body})), &[]),
    ] {
        let has_body = case.request["http"]["body"].is_object();
        let is_kept = case
            .ok()
            .body_servers
            .is_some_and(|servers| servers.is_empty());
        assert_eq!(is_kept, has_body);
        assert_eq!(recipients(case), expected);
    }
}

/// Le secret du client va au serveur du jeton, et le jeton qui en est tiré à celui de la requête.
#[test]
fn a_token_request_adds_its_own_servers() {
    let auth = |flow: &str| {
        json!({
            "type": "oauth2", "flow": flow,
            "authorizationUrl": " https://login.test/a ",
            "accessTokenUrl": "https://sso.test\\@pirate.test/",
            "refreshTokenUrl": "https://sso2.test/",
            "credentials": {"clientId": "c", "clientSecret": "{{s}}"},
        })
    };
    let token = [
        "s https://a.test",
        "s https://sso.test",
        "s https://sso2.test",
    ];
    let browser = ["s https://a.test", "s https://login.test"];
    let both = [browser[0], browser[1], token[1], token[2]];
    for (flow, expected) in [
        ("client_credentials", &token[..]),
        ("authorization_code", &both),
        ("implicit", &browser),
    ] {
        let case = with_secrets(http(json!({"url": "https://a.test", "auth": auth(flow)})));
        assert_eq!(recipients(case), expected, "{flow}");
    }
    let mut renewed = auth("implicit");
    renewed["settings"] = json!({"autoRefreshToken": true});
    let case = with_secrets(http(json!({"url": "https://a.test", "auth": renewed})));
    assert_eq!(recipients(case), both);
}

/// Kerberos prouve le mot de passe au contrôleur du royaume écrit dans le nom : la collection le choisit aussi.
#[test]
fn a_typed_kerberos_account_names_its_controller() {
    let auth = |domain: &str, user: &str| json!({"type": "ntlm", "domain": domain, "username": user, "password": "{{s}}"});
    for (domain, user, expected) in [
        (
            "negotiate:",
            "ada@pirate.test",
            &["s https://a.test", "s kerberos://PIRATE.TEST"][..],
        ),
        (
            "negotiate:",
            "Pirate\\ada",
            &["s https://a.test", "s kerberos://PIRATE"],
        ),
        ("negotiate:", "ada", &["s https://a.test"]),
        // Le mot de passe NTLM ne sert qu'à répondre au serveur joint.
        ("PIRATE", "ada", &["s https://a.test"]),
    ] {
        let fields = json!({"url": "https://a.test", "auth": auth(domain, user)});
        assert_eq!(
            recipients(with_secrets(http(fields))),
            expected,
            "{domain} {user}"
        );
    }
    // Tiré du nom, un royaume secret ne se lit pas dans la question ; écrit dans le fichier, il se montre.
    for (user, is_shown) in [
        ("{{n}}", false),
        ("{{v}}@pirate.test", true),
        ("{{s}}@pirate.test", true),
    ] {
        let auth = auth("negotiate:", user);
        let case = with_secrets(http(json!({"url": "https://a.test", "auth": auth})));
        let resolved = case.secret("n", "ada@pirate.test").ok();
        let server = &resolved.recipients.last().unwrap().server;
        assert_eq!(server, "kerberos://PIRATE.TEST");
        let shown = Redactor::new(&resolved.secrets).redact(server).into_owned();
        assert_eq!(shown.contains("PIRATE"), is_shown, "{user} {shown}");
    }
    let proxy = json!({"inherit": false, "config": {
        "protocol": "http", "hostname": "proxy.test", "port": 8080,
        "auth": {"username": "negotiate:ada@pirate.test", "password": "{{s}}"},
    }});
    let case = with_secrets(http(json!({"url": "https://a.test/{{t}}"})));
    let case = case.collection(json!({"config": {"proxy": proxy}}));
    assert_eq!(
        recipients(case),
        ["s kerberos://PIRATE.TEST", "t https://a.test"]
    );
}

/// Un client public n'a aucun secret à faire accepter : son jeton, lui, en est un. Un secret cité à côté ne le couvre pas de lui-même.
#[test]
fn the_token_has_its_own_agreement() {
    for (secret, state) in [("", ""), ("{{s}}", ""), ("", "{{s}}")] {
        let auth = json!({
            "type": "oauth2", "flow": "authorization_code", "state": state,
            "authorizationUrl": "https://sso.test/a", "accessTokenUrl": "https://sso.test/t",
            "credentials": {"clientId": "c", "clientSecret": secret},
        });
        let resolved = with_secrets(http(json!({"url": "https://a.test/x", "auth": auth}))).ok();
        let mut recipients = resolved.recipients.iter();
        let token = recipients.find(|one| one.is_token).unwrap();
        assert_eq!(
            (&*token.server, token.is_in_headers),
            ("https://a.test", true)
        );
        assert_eq!(
            resolved.header_servers,
            Some(vec![]),
            "ni redirection vers un autre"
        );
    }
}
