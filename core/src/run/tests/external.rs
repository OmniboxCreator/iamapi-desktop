//! Secrets externes : des variables sans valeur, que seul un envoi qui les emploie va lire.

use super::*;
use crate::external::tests::server::{TOKEN, Vault};
use crate::external::{Access, Account, Allowed, Failure, Login, Reader, Server, Service, Wanted};

const PRODUCTION: &str = "environments/Production.yml";

fn at(name: &str, path: &str) -> Value {
    json!({"name": name, "path": path})
}

/// Environnement qui lit ces secrets dans Vault.
fn reading(external: &[Value], variables: &[Value]) -> Value {
    let external = json!({"type": "hashicorp-vault-server", "variables": external});
    json!({"variables": variables, "externalSecrets": external})
}

fn names(wanted: &[Wanted]) -> Vec<&str> {
    wanted.iter().map(|one| &*one.name).collect()
}

/// L'écran ne sait pas encore lire les coffres externes. « Garder » écrirait une déclaration inutilisable dans le fichier.
#[test]
fn an_external_secret_is_not_a_local_value_to_enter_or_unlock() {
    let external = [at("paiement", "secret/data/boutique")];
    let file = reading(&external, &[hidden("autre")]);
    let source = Memory::default().file(PRODUCTION, file);
    let environment = rel(PRODUCTION);
    let load = |url: &str| {
        let target = Target {
            path: None,
            request: &get(url),
            environment: Some(&environment),
        };
        Context::load(&source, &target).unwrap()
    };
    for url in [
        "http://h/{{paiement.cle}}",
        "http://h/{{$secrets.paiement.cle}}",
    ] {
        let context = load(url);
        let error = refused(&context);
        assert_eq!(error.code, Code::ExternalUnavailable);
        assert_eq!(error.params["name"], "paiement");
    }
    let context = load("http://h/{{autre}}");
    let listed = context.variables();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "autre");
    let before = prepared(&context);
    assert_eq!(before.ignored, [Ignored::ExternalSecrets]);
    assert_eq!(missing(&before), ["autre"]);
    assert!(before.resolved.missing[0].secret);
}

#[test]
fn a_local_variable_with_the_full_name_still_works_without_a_reader() {
    let external = [at("paiement", "secret/data/boutique")];
    let file = reading(&external, &[hidden("paiement.cle")]);
    let source = Memory::default().file(PRODUCTION, file).with_secret(
        "environment/Production",
        "paiement.cle",
        "saisie",
    );
    let context = source.load("r.yml", "Production", &get("http://h/{{paiement.cle}}"));
    let ready = prepared(&context);
    ready.check().unwrap();
    assert_eq!(ready.resolved.url, "http://h/saisie");
    assert_eq!(ready.redactor().redact("saisie"), "•••");
}

fn with_reader(source: &Memory, path: &str, request: &Value) -> Context {
    let target = Target {
        path: Some(&rel(path)),
        request,
        environment: Some(&rel(PRODUCTION)),
    };
    Context::load_with_external(source, &target).unwrap()
}

/// Lit ce que cette requête attend, dans ce serveur accepté.
async fn fetch(context: &mut Context, vault: &Vault) -> Vec<Failure> {
    let (client, _folder) = client();
    let account = Account {
        name: "atelier".to_owned(),
        service: Service::Vault(Server {
            address: vault.address.clone(),
            nodes: Vec::new(),
            namespace: None,
            login: Login::Token,
        }),
    };
    let allowed = Allowed {
        account: "atelier".to_owned(),
        environment: None,
    };
    let access = Access {
        client: &client,
        defaults: &defaults(""),
        accounts: &[(account, Some(Secret::new(TOKEN)))],
        allowed: &[allowed],
    };
    let wanted = context.wanted(&prepared(context));
    let reader = Reader::default();
    sendable(context.fetch(&wanted, &reader, &access)).await
}

fn shown(failure: &Failure) -> String {
    let Failure {
        wanted,
        account,
        error,
    } = failure;
    let account = account.as_deref().unwrap();
    format!("{} {account} {} {error}", wanted.name, wanted.location)
}

/// L'application attend cette lecture sur un exécuteur à plusieurs fils.
fn sendable<T: Send>(work: T) -> T {
    work
}

#[tokio::test]
async fn both_writings_take_the_value_and_everything_read_is_masked() {
    let vault = Vault::new().await;
    let external = [
        at("paiement", "secret/data/boutique"),
        at("autre", "kv1/boutique"),
    ];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[]));
    let url = "http://h/{{paiement.cle}}/{{$secrets.paiement.cle}}/{{$secrets.autre['cle']}}";
    let mut context = with_reader(&source, "r.yml", &get(url));
    let before = prepared(&context);
    assert_eq!(names(&context.wanted(&before)), ["paiement", "autre"]);
    assert_eq!(
        missing(&before),
        ["paiement", "$secrets.paiement", "$secrets.autre"]
    );
    assert!(before.check().is_err());

    assert!(fetch(&mut context, &vault).await.is_empty());

    let after = prepared(&context);
    after.check().unwrap();
    assert_eq!(after.resolved.url, "http://h/valeur-2/valeur-2/valeur-1");
    assert!(context.wanted(&after).is_empty());
    // `port` n'est pas dans la requête, mais il a été lu ; un serveur peut le renvoyer, et de bien des façons.
    let echoed = "valeur-1 valeur-2 dmFsZXVyLTI= port 5432 h";
    assert_eq!(after.redactor().redact(echoed), "••• ••• •••= port ••• h");
}

/// Secret dont chaque clé a une valeur, sous des noms à points comme ceux de Spring.
const POINTS: &str = "secret/data/points";

/// Bruno range chaque valeur sous `ligne.clé`, l'une et l'autre avec leurs points.
#[tokio::test]
async fn rows_and_keys_may_contain_dots() {
    let vault = Vault::new().await;
    let external = [
        at("paiement", POINTS),
        at("db", "kv1/boutique"),
        at("db.prod", "secret/data/boutique"),
    ];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[]));
    for (cited, row, value) in [
        ("paiement.api.key", "paiement", "valeur-point"),
        ("$secrets.paiement.api.key", "paiement", "valeur-point"),
        ("paiement['api.key']", "paiement", "valeur-point"),
        (
            "paiement.spring.datasource.password",
            "paiement",
            "valeur-spring",
        ),
        ("paiement.spring.profil", "paiement", "valeur-profil"),
        ("db.cle", "db", "valeur-1"),
        ("db.prod.cle", "db.prod", "valeur-2"),
        ("$secrets.db.prod.cle", "db.prod", "valeur-2"),
        ("db.prod['cle']", "db.prod", "valeur-2"),
    ] {
        let request = get(&format!("http://h/{{{{{cited}}}}}"));
        let mut context = with_reader(&source, "r.yml", &request);
        assert_eq!(names(&context.wanted(&prepared(&context))), [row]);
        assert!(fetch(&mut context, &vault).await.is_empty(), "{cited}");
        let after = prepared(&context);
        assert_eq!(after.resolved.url, format!("http://h/{value}"), "{cited}");
        assert_eq!(after.redactor().redact(value), "•••");
    }

    let request = get("http://h/{{paiement.api.autre}}/{{$secrets.db.prod.pin}}");
    let mut context = with_reader(&source, "r.yml", &request);
    let failures = fetch(&mut context, &vault).await;
    let shown = failures.iter().map(shown).collect::<Vec<_>>();
    let expected = [
        "paiement atelier secret/data/points external.key key=api.autre",
        "db.prod atelier secret/data/boutique external.key key=pin",
    ];
    assert_eq!(shown, expected);

    // Donnée à la main, une clé reste aussi secrète que sa ligne.
    let source = Memory::default().file(PRODUCTION, reading(&external[2..], &[]));
    let mut context = with_reader(&source, "r.yml", &get("http://h/{{db.prod.cle}}"));
    context.define("db.prod.cle", "à la main");
    assert!(context.wanted(&prepared(&context)).is_empty());
    let redactor = prepared(&context).redactor();
    assert_eq!(redactor.redact("à la main"), "•••");
}

/// Bruno y met les variables de l'environnement, de la collection et de l'exécution ; ni celles d'un dossier, ni celles de la requête.
#[tokio::test]
async fn a_location_takes_the_variables_of_its_environment() {
    let mut vault = Vault::new().await;
    let external = [at("paiement", "{{moteur}}/data/{{chemin}}")];
    let mut child = reading(&external, &[plain("chemin", "boutique")]);
    child["extends"] = "Parent".into();
    let source = Memory::default()
        .file(
            "environments/Parent.yml",
            environment(&[plain("chemin", "absent")]),
        )
        .file(PRODUCTION, child)
        .file(
            "opencollection.yml",
            declaring(&[plain("moteur", "secret")]),
        )
        .file("a/folder.yml", declaring(&[plain("moteur", "dossier")]));
    let mut request = get("http://h/{{paiement.cle}}");
    request["runtime"] = json!({"variables": [plain("chemin", "requête")]});
    let mut context = with_reader(&source, "a/r.yml", &request);
    assert!(fetch(&mut context, &vault).await.is_empty());
    assert_eq!(prepared(&context).resolved.url, "http://h/valeur-2");
    assert_eq!(vault.lines()[1], "GET /v1/secret/data/boutique");

    // L'erreur dit où elle a cherché.
    let mut context = with_reader(&source, "a/r.yml", &request);
    context.define("chemin", "autre");
    let failures = fetch(&mut context, &vault).await;
    let expected = "paiement atelier secret/data/autre external.missing";
    assert_eq!(shown(&failures[0]), expected);

    // Une ligne de données vaut `--var`.
    let mut context = with_reader(&source, "a/r.yml", &request);
    let mut session = Session::default();
    session.begin(&crate::series::Turn {
        iteration: 0,
        iterations: 1,
        row: [("chemin".to_owned(), json!("ligne"))]
            .into_iter()
            .collect(),
    });
    context.resume(&session);
    let failures = fetch(&mut context, &vault).await;
    let expected = "paiement atelier secret/data/ligne external.missing";
    assert_eq!(shown(&failures[0]), expected);
}

/// La raison n'est pas « rien à cet emplacement » : aucun coffre n'est interrogé.
#[tokio::test]
async fn a_location_without_all_its_variables_is_not_read() {
    let mut vault = Vault::new().await;
    let long = "a".repeat(5000);
    let variables = [plain("boucle", "{{boucle}}"), plain("long", &long)];
    let external = [
        at("a", "secret/data/{{absente}}"),
        at("b", "secret/data/{{boucle}}"),
        at("c", "secret/data/{{long}}"),
    ];
    let source = Memory::default().file(PRODUCTION, reading(&external, &variables));
    let request = get("http://h/{{a.x}}{{b.x}}{{c.x}}");
    let mut context = with_reader(&source, "r.yml", &request);
    let failures = fetch(&mut context, &vault).await;
    let expected = [
        "a atelier secret/data/{{absente}} request.missing_variables names=absente",
        "b atelier secret/data/{{boucle}} vars.cycle names=boucle → boucle",
        "c atelier secret/data/{{long}} external.location",
    ];
    assert_eq!(failures.iter().map(shown).collect::<Vec<_>>(), expected);
    assert_eq!(vault.lines(), [""; 0]);
}

/// Un emplacement se montre : celui qui cite un secret du coffre local reste tel qu'écrit.
#[tokio::test]
async fn a_location_never_shows_a_secret_of_this_computer() {
    let vault = Vault::new().await;
    let external = [at("paiement", "secret/data/{{dossier}}")];
    let file = reading(&external, &[hidden("dossier")]);
    let source = Memory::default().file(PRODUCTION, file.clone());
    let request = get("http://h/{{paiement.cle}}");
    for (secret, expected) in [
        ("boutique", None),
        (
            "S3cret",
            Some("paiement atelier secret/data/{{dossier}} external.missing"),
        ),
    ] {
        let source = Memory::default()
            .file(PRODUCTION, file.clone())
            .with_secret("environment/Production", "dossier", secret);
        let mut context = with_reader(&source, "r.yml", &request);
        let failures = fetch(&mut context, &vault).await;
        let shown: Vec<_> = failures.iter().map(shown).collect();
        assert_eq!(shown.first().map(String::as_str), expected);
    }
    // Coffre local fermé : il faut l'ouvrir, et non saisir une valeur qu'il a déjà.
    let source = source.refusing(Code::SecretsPassphraseRequired);
    let context = with_reader(&source, "r.yml", &request);
    assert_eq!(refused(&context).code, Code::SecretsPassphraseRequired);
}

/// Ce que la requête n'emploie pas n'est pas demandé, et une ligne désactivée n'existe pas.
#[test]
fn only_what_the_request_uses_is_wanted() {
    let mut off = at("ancien", "secret/data/ancien");
    off["disabled"] = true.into();
    let external = [
        at("paiement", "secret/data/boutique"),
        at("inutile", "secret/data/x"),
        off,
    ];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[plain("host", "h")]));
    let wanted = |url: &str| {
        let context = with_reader(&source, "r.yml", &get(url));
        context.wanted(&prepared(&context))
    };
    assert_eq!(wanted("http://{{host}}/"), []);
    assert_eq!(wanted("http://{{host}}/{{ancien.cle}}/{{absente}}"), []);
    let expected = Wanted {
        name: "paiement".to_owned(),
        environment: "Production".to_owned(),
        provider: Some(crate::model::SecretProvider::HashicorpVaultServer),
        location: "secret/data/boutique".to_owned(),
    };
    // Par une autre variable aussi.
    let source = source.file(
        "opencollection.yml",
        declaring(&[plain("v", "{{paiement.cle}}")]),
    );
    let context = with_reader(&source, "r.yml", &get("http://h/{{v}}"));
    assert_eq!(context.wanted(&prepared(&context)), [expected]);
}

#[tokio::test]
async fn the_closest_declaration_wins_as_for_any_variable() {
    let vault = Vault::new().await;
    let parent = reading(
        &[
            at("a", "kv1/boutique"),
            at("b", "secret/data/boutique"),
            at("c", "kv1/boutique"),
        ],
        &[plain("a", "du même environnement")],
    );
    let mut child = environment(&[plain("b", "de l'enfant")]);
    child["extends"] = "Parent".into();
    let source = Memory::default()
        .file("environments/Parent.yml", parent)
        .file(PRODUCTION, child)
        .file(
            "opencollection.yml",
            declaring(&[plain("c", "de la collection")]),
        );
    let request = get("http://h/{{a.cle}}/{{b}}/{{$secrets.b.cle}}/{{c.cle}}");
    let mut context = with_reader(&source, "r.yml", &request);
    let wanted = context.wanted(&prepared(&context));
    assert_eq!(names(&wanted), ["a", "b", "c"]);
    assert!(wanted.iter().all(|one| one.environment == "Parent"));

    assert!(fetch(&mut context, &vault).await.is_empty());

    let after = prepared(&context);
    assert_eq!(
        after.resolved.url,
        "http://h/valeur-1/de%20l'enfant/valeur-2/valeur-1"
    );
}

/// Un nom qu'aucun environnement ne déclare reste réservé, et une variable ordinaire n'y répond pas.
#[test]
fn the_former_writing_is_only_for_external_secrets() {
    let variables = [
        plain("x", "1"),
        plain("$secrets.x", "2"),
        plain("$secrets", "3"),
    ];
    let source = Memory::default().file(PRODUCTION, environment(&variables));
    let request = get("http://h/{{$secrets.x}}{{$secrets}}");
    let context = with_reader(&source, "r.yml", &request);
    assert_eq!(missing(&prepared(&context)), ["$secrets.x", "$secrets"]);
}

#[tokio::test]
async fn what_cannot_be_read_is_named_and_stops_the_request() {
    let vault = Vault::new().await;
    let external = [
        at("paiement", "secret/data/boutique"),
        at("absent", "secret/data/absent"),
    ];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[]));
    let request = get("http://h/{{paiement.cle}}/{{paiement.pin}}/{{absent.cle}}");
    let mut context = with_reader(&source, "r.yml", &request);

    let failures = fetch(&mut context, &vault).await;

    let shown = failures.iter().map(shown);
    let expected = [
        "absent atelier secret/data/absent external.missing",
        "paiement atelier secret/data/boutique external.key key=pin",
    ];
    assert_eq!(shown.collect::<Vec<_>>(), expected);
    let refused = prepared(&context).check().unwrap_err();
    assert_eq!(refused.code, Code::RequestMissingVariables);
    assert_eq!(refused.params["names"], "paiement.pin, absent");
}

/// Le coffre de ce poste n'a pas ces valeurs : fermé, il n'empêche pas de les demander, et n'est pas à ouvrir.
#[test]
fn a_locked_local_vault_does_not_matter() {
    let external = [at("paiement", "secret/data/boutique")];
    let source = Memory::default()
        .file(PRODUCTION, reading(&external, &[hidden("local")]))
        .refusing(Code::SecretsPassphraseRequired);
    let context = with_reader(&source, "r.yml", &get("http://h/{{paiement.cle}}"));
    assert_eq!(names(&context.wanted(&prepared(&context))), ["paiement"]);
    let context = with_reader(&source, "r.yml", &get("http://h/{{paiement.cle}}{{local}}"));
    assert_eq!(refused(&context).code, Code::SecretsPassphraseRequired);
}

#[test]
fn an_external_secret_is_listed_once_and_recognized() {
    let external = [at("paiement", "secret/data/boutique")];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[hidden("local")]));
    let mut context = with_reader(&source, "r.yml", &get("http://h/{{paiement.cle}}"));
    let listed: Vec<_> = context
        .variables()
        .into_iter()
        .map(|one| {
            assert!(one.secret && one.missing);
            let is_external = context.external(&one.name, &one.origin).is_some();
            (one.name, is_external)
        })
        .collect();
    assert_eq!(
        listed,
        [("local".to_owned(), false), ("paiement".to_owned(), true)]
    );

    // Donnée à la main, elle ne se lit plus, et reste masquée.
    context.define("paiement", r#"{"cle": "à la main"}"#);
    let prepared = prepared(&context);
    assert!(context.wanted(&prepared).is_empty());
    assert_eq!(prepared.resolved.url, "http://h/%C3%A0%20la%20main");
    assert_eq!(prepared.redactor().redact("à la main"), "•••");
}

/// La phrase de passe du certificat qui sert à cet hôte est lue ; celle d'un autre non, mais elle est nommée s'il doit servir.
#[test]
fn the_passphrase_of_the_certificate_in_use_is_wanted() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.pfx"), "").unwrap();
    let external = [at("pki", "secret/data/pki")];
    let source = Memory::default().file(PRODUCTION, reading(&external, &[]));
    for (domain, expected) in [("h.test", &["pki"][..]), ("autre.test", &[])] {
        let certificate = json!({"domain": domain, "type": "pkcs12", "pkcs12FilePath": "a.pfx",
            "passphrase": "{{pki.mdp}}"});
        let config = json!({"config": {"clientCertificates": [certificate]}});
        let mut files = source.files.clone();
        files.insert("opencollection.yml".to_owned(), config);
        let source = Memory {
            files,
            ..Memory::default()
        };
        let context = with_reader(&source, "r.yml", &get("https://h.test/"));
        let prepared = context.prepare(&defaults(folder.path())).unwrap();
        assert_eq!(names(&context.wanted(&prepared)), expected, "{domain}");
        let refused = prepared.resolved.certificates[0].files.as_ref().err();
        let refused = refused.map(ToString::to_string);
        let expected =
            (domain != "h.test").then(|| "request.missing_variables names=pki".to_owned());
        assert_eq!(refused, expected);
    }
}

/// L'avertissement reste, sauf pour qui sait que tout sera lu.
#[test]
fn what_this_version_cannot_read_is_told_apart() {
    let line = |field: &str| json!([{"name": "a", field: "x"}]);
    for (external, is_unserved) in [
        (
            json!({"type": "hashicorp-vault-server", "variables": line("path")}),
            false,
        ),
        (
            json!({"type": "one-password", "variables": line("secretReference")}),
            false,
        ),
        (
            json!({"type": "aws-secrets-manager", "variables": line("secretName")}),
            true,
        ),
        (
            json!({"type": "coffre-maison", "variables": line("path")}),
            true,
        ),
        (json!({"type": "one-password", "variables": ["x"]}), true),
        (json!("x"), true),
    ] {
        let file = json!({"externalSecrets": external});
        let source = Memory::default().file(PRODUCTION, file);
        let context = with_reader(&source, "r.yml", &get("http://h/"));
        assert_eq!(context.has_unserved_external(), is_unserved, "{external}");
        assert_eq!(
            prepared(&context).ignored,
            [Ignored::ExternalSecrets],
            "{external}"
        );
    }
}
