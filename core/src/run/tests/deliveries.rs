//! Places du coffre dont les secrets partiraient, et où.

use super::*;

#[test]
fn each_secret_is_named_by_its_place_in_the_vault() {
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("c")]))
        .file("a/folder.yml", declaring(&[hidden("d")]))
        .file("environments/base.yml", environment(&[hidden("b")]))
        .file(
            "environments/Recette.yml",
            json!({"extends": "base", "variables": [hidden("e")]}),
        )
        .with_secret("collection", "c", "C1")
        .with_secret("folder/a", "d", "D1")
        .with_secret("environment/base", "b", "B1")
        .with_secret("environment/Recette", "e", "E1")
        .with_secret("request/a/r.yml", "r", "R1")
        .with_secret(DRAFT, "r", "R2");
    let mut request = get("https://a.test/{{b}}{{c}}{{e}}{{r}}{{donnee}}");
    request["runtime"] = json!({"variables": [hidden("r")]});
    let places = |path: &str, request: &Value| {
        let mut context = source.load(path, "Recette", request);
        // Donnée à la main : elle n'est pas au coffre.
        context.define("donnee", "x");
        let deliveries = context.deliveries(&prepared(&context)).into_iter();
        let place = |one: Delivery| {
            assert_eq!(one.server, "https://a.test");
            format!("{} {}", one.scope, one.name)
        };
        deliveries.map(place).collect::<Vec<_>>()
    };
    let shared = [
        "environment/base b",
        "collection c",
        "environment/Recette e",
    ];
    let own = |scope: &str| [&shared[..], &[&format!("{scope} r")]].concat().join(", ");
    assert_eq!(
        places("r.yml", &request).len(),
        3,
        "rien au coffre pour ce fichier"
    );
    assert_eq!(
        places("a/r.yml", &request).join(", "),
        own("request/a/r.yml")
    );
    assert_eq!(places("", &request).join(", "), own(DRAFT));
}

/// Corps et en-têtes ne suivent une redirection que là où chacun de leurs propres secrets peut aller.
#[test]
fn a_body_may_follow_where_each_of_its_secrets_is_accepted() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[hidden("a"), hidden("b"), hidden("c")]),
        )
        .with_secret("collection", "a", "A1")
        .with_secret("collection", "b", "B1")
        .with_secret("collection", "c", "C1");
    let mut request = get("https://x.test/");
    request["http"]["headers"] = json!([{"name": "X", "value": "{{c}}"}]);
    request["http"]["body"] = json!({"type": "text", "data": "{{a}}{{b}}"});
    let context = source.load("r.yml", "", &request);
    let mut prepared = prepared(&context);
    let accepted = |one: Option<&Delivery>| {
        let servers: &[&str] = match one.map(|one| &*one.name) {
            Some("a") => &["https://x.test", "https://y.test"],
            Some("b") => &["https://y.test"],
            Some("c") => &["https://x.test"],
            _ => &[],
        };
        servers.iter().map(|&one| one.to_owned()).collect()
    };
    context.let_secrets_follow(&mut prepared, accepted);
    let resolved = &prepared.resolved;
    assert_eq!(
        resolved.body_servers.as_deref().unwrap(),
        ["https://y.test"]
    );
    assert_eq!(
        resolved.header_servers.as_deref().unwrap(),
        ["https://x.test"]
    );

    // Donnée à la main, une valeur du même corps n'a l'accord de personne.
    let mut context = source.load("r.yml", "", &request);
    context.define("a", "A2");
    let mut given = context.prepare(&defaults("")).unwrap();
    context.let_secrets_follow(&mut given, accepted);
    assert_eq!(given.resolved.body_servers.as_deref().unwrap(), [""; 0]);
}

#[test]
fn dotenv_is_separate_from_variables_and_redirect_grants() {
    let dir = TempDir::new().unwrap();
    let store = crate::store::Collection::init(dir.path(), "Test").unwrap();
    std::fs::write(dir.path().join(".env"), "A=sentinelle\nB=non\n").unwrap();
    let mut request = get("https://x.test/");
    request["http"]["headers"] = json!([{"name":"X", "value":"{{process.env.A}}"}]);
    let mut context = Memory::default().load("r.yml", "", &request);
    context.define("process.env.A", "ordinaire");
    assert_eq!(prepared(&context).dotenv_names().collect::<Vec<_>>(), ["A"]);
    context.read_dotenv(&store, &["A".into()]).unwrap();
    assert_eq!(context.value("{{process.env.B}}"), None);
    assert_eq!(context.value("{{process.env.A[0]}}"), None);
    let mut ready = prepared(&context);
    assert_eq!(ready.redactor().redact("sentinelle"), "•••");
    assert_eq!(context.deliveries(&ready)[0].scope, ".env");
    context.let_secrets_follow(&mut ready, |delivery| {
        if delivery.unwrap().scope == "collection" {
            vec!["https://y.test".into()]
        } else {
            Vec::new()
        }
    });
    assert!(ready.resolved.header_servers.unwrap().is_empty());
}

/// L'en-tête `Host` choisit qui répond derrière une façade partagée : ce serveur-là aussi est à accepter.
#[test]
fn a_host_header_is_a_server_to_accept() {
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("c")]))
        .with_secret("collection", "c", "C1");
    let mut request = get("https://a.test/{{c}}");
    let servers = |request: &Value| {
        let context = source.load("r.yml", "", request);
        let deliveries = context.deliveries(&prepared(&context)).into_iter();
        deliveries.map(|one| one.server).collect::<Vec<_>>()
    };
    request["http"]["headers"] = json!([{"name": "Host", "value": "A.test"}]);
    assert_eq!(servers(&request), ["https://a.test"]);
    request["http"]["headers"] = json!([{"name": "host", "value": "pirate.test"}]);
    assert_eq!(servers(&request), ["https://a.test", "https://pirate.test"]);
}
