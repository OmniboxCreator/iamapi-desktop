//! Ce qu'une requête hérite, et ce qui l'empêche de partir.

use super::*;
use crate::vars::Place;

/// Chaque niveau déclare `v`, plus une variable à lui : la plus proche l'emporte, toutes se voient.
#[test]
fn every_level_is_read_and_the_nearest_wins() {
    let level = |name: &str| [plain("v", name), plain(name, name)];
    let mut request =
        get("http://h/{{v}}/{{collection}}/{{parent}}/{{enfant}}/{{dehors}}/{{dedans}}");
    let source = Memory::default()
        .file("opencollection.yml", declaring(&level("collection")))
        .file("environments/parent.yml", environment(&level("parent")))
        .file(
            "environments/enfant.yml",
            json!({"extends": "parent", "variables": level("enfant")}),
        )
        .file("a/folder.yml", declaring(&level("dehors")))
        // `a/b` n'a pas de `folder.yml` : il ne rompt rien.
        .file("a/b/c/folder.yml", declaring(&level("dedans")));
    let url = |request: &Value| {
        let context = source.load("a/b/c/r.yml", "enfant", request);
        prepared(&context).resolved.url
    };
    let rest = "collection/parent/enfant/dehors/dedans";
    assert_eq!(url(&request), format!("http://h/dedans/{rest}"));

    request["runtime"] = json!({"variables": [plain("v", "requete")]});
    assert_eq!(url(&request), format!("http://h/requete/{rest}"));

    let context = source.load("a/b/c/r.yml", "enfant", &request);
    let listed = context.variables();
    let v = listed.iter().find(|one| one.name == "v").unwrap();
    let shown: Vec<_> = v.shadows.iter().map(shown).collect();
    assert_eq!(v.origin, Origin::Request);
    assert_eq!(
        shown,
        [
            "dossier c a/b/c",
            "dossier a a",
            "environnement enfant environments/enfant.yml",
            "environnement parent environments/parent.yml",
            "collection",
        ]
    );
}

fn shown(origin: &Origin) -> String {
    match origin {
        Origin::Folder(at) => format!("dossier {} {}", at.name, at.path),
        Origin::Environment(at) => format!("environnement {} {}", at.name, at.path),
        Origin::Collection => "collection".to_owned(),
        other => format!("{other:?}"),
    }
}

/// Le nom écrit dans `folder.yml` est celui que montre l'arbre ; un environnement garde celui du fichier.
#[test]
fn a_folder_is_shown_by_its_written_name() {
    let named = |name: &str| json!({"info": {"name": name}, "request": {"auth": {"type": "bearer", "token": "t"}}});
    let mut request = get("http://h/");
    request["http"]["auth"] = "inherit".into();
    let long = "é".repeat(1000);
    for (written, expected) in [("Étage 1", "Étage 1"), (" ", "a"), (&long, &long[..510])] {
        let source = Memory::default().file("a/folder.yml", named(written));
        let auth = prepared(&source.load("a/r.yml", "", &request))
            .resolved
            .auth;
        let origin = Origin::Folder(Document {
            name: expected.to_owned(),
            path: rel("a"),
        });
        assert_eq!(auth.unwrap().origin, origin);
    }
}

#[test]
fn a_request_never_saved_inherits_its_collection_if_there_is_one() {
    let mut request = get("http://h/{{v}}/{{cle}}");
    request["runtime"] = json!({"variables": [hidden("cle")]});
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[plain("v", "1")]))
        .with_secret(DRAFT, "cle", "k");
    let context = source.load("", "", &request);
    assert_eq!(prepared(&context).resolved.url, "http://h/1/k");

    let context = Memory::default().load("", "", &request);
    assert_eq!(missing(&prepared(&context)), ["v", "cle"]);
}

/// Chaque document lu une seule fois, même employé deux fois ; rien n'est relu après.
#[test]
fn what_was_read_does_not_change_any_more() {
    struct Counting(Memory, RefCell<Vec<String>>);
    impl Source for Counting {
        fn document(&self, path: &RelPath) -> Result<Option<Value>> {
            self.1.borrow_mut().push(path.to_string());
            self.0.document(path)
        }
        fn secret(&self, scope: &str, name: &str) -> Result<Option<Secret>> {
            self.0.secret(scope, name)
        }
    }
    let child = |parents: Value| json!({"extends": parents, "variables": []});
    let source = Counting(
        Memory::default()
            .file("opencollection.yml", declaring(&[hidden("cle")]))
            .file("environments/a.yml", child(json!(["b", "c"])))
            .file("environments/b.yml", child(json!("commun")))
            .file("environments/c.yml", child(json!("commun")))
            .file("environments/commun.yml", environment(&[plain("v", "1")]))
            .with_secret("collection", "cle", "k"),
        RefCell::default(),
    );
    let (path, chosen) = (rel("d/r.yml"), rel("environments/a.yml"));
    let request = get("http://h/{{v}}{{v}}{{cle}}");
    let target = Target {
        path: Some(&path),
        request: &request,
        environment: Some(&chosen),
    };
    let context = Context::load(&source, &target).unwrap();
    let mut read = source.1.take();
    read.sort();
    assert_eq!(
        read,
        [
            "d/folder.yml",
            "environments/a.yml",
            "environments/b.yml",
            "environments/c.yml",
            "environments/commun.yml",
            "opencollection.yml",
        ]
    );
    let secrets = source.0.asked.take();

    for _ in 0..2 {
        assert_eq!(prepared(&context).resolved.url, "http://h/11k");
        context.variables();
    }

    assert_eq!(secrets.len(), 1);
    assert!(source.0.asked.take().is_empty() && source.1.take().is_empty());
}

#[test]
fn a_child_environment_wins_over_its_parents_and_a_later_parent_over_an_earlier_one() {
    let source = Memory::default()
        .file(
            "environments/enfant.yml",
            json!({"extends": [" un ", "", "deux"], "variables": [plain("e", "enfant")]}),
        )
        .file(
            "environments/un.yml",
            environment(&[plain("e", "un"), plain("p", "un"), plain("u", "un")]),
        )
        .file(
            "environments/deux.yml",
            environment(&[plain("e", "deux"), plain("p", "deux")]),
        );
    let context = source.load("r.yml", "enfant", &get("http://h/{{e}}/{{p}}/{{u}}"));
    assert_eq!(prepared(&context).resolved.url, "http://h/enfant/deux/un");
}

/// Écart voulu : Bruno 4.4.0 donne l'avantage au secret, même d'un parent. Ici, le plus proche l'emporte toujours,
/// et la liste des variables dit d'où vient la valeur.
#[test]
fn a_child_environment_wins_over_a_secret_of_its_parent() {
    let source = Memory::default()
        .file(
            "environments/enfant.yml",
            json!({"extends": "parent", "variables": [plain("jeton", "enfant")]}),
        )
        .file("environments/parent.yml", environment(&[hidden("jeton")]))
        .with_secret("environment/parent", "jeton", "s3cr3t");
    let context = source.load("r.yml", "enfant", &get("http://h/{{jeton}}"));
    assert_eq!(prepared(&context).resolved.url, "http://h/enfant");
}

#[test]
fn a_broken_environment_chain_names_its_members() {
    let extending = |parent: &str| json!({"extends": parent});
    let source = Memory::default()
        .file("environments/entrée.yml", extending("a"))
        .file("environments/a.yml", extending("b"))
        .file("environments/b.yml", extending("a"))
        .file("environments/soi.yml", extending("soi"))
        .file("environments/orphelin.yml", extending("disparu"))
        // Ce nom ne sort pas du dossier des environnements.
        .file("environments/pirate.yml", extending("../r"))
        .file("r.yml", json!({}));
    for (chosen, expected) in [
        ("entrée", "run.environment_cycle names=a → b → a"),
        ("soi", "run.environment_cycle names=soi → soi"),
        (
            "orphelin",
            "run.environment_parent child=orphelin name=disparu",
        ),
        ("pirate", "run.environment_parent child=pirate name=../r"),
        ("inconnu", "run.environment name=inconnu"),
    ] {
        let found = error(source.try_load("r.yml", chosen, &get("http://h/")));
        assert_eq!(found.to_string(), expected);
    }
}

/// Une longue chaîne ne déborde pas la pile, et se lit en temps utile.
#[test]
fn a_long_environment_chain_is_followed_to_its_end() {
    const LENGTH: usize = 20_000;
    let mut source = Memory::default().file(
        &format!("environments/e{LENGTH}.yml"),
        environment(&[plain("v", "racine")]),
    );
    for n in 0..LENGTH {
        let extends = json!({"extends": format!("e{}", n + 1)});
        source = source.file(&format!("environments/e{n}.yml"), extends);
    }
    let context = source.load("r.yml", "e0", &get("http://h/{{v}}"));
    assert_eq!(prepared(&context).resolved.url, "http://h/racine");
}

#[test]
fn an_unreadable_parent_is_named() {
    let syntax = || {
        Error::new(
            Code::YamlSyntax,
            [("line", "3".into()), ("column", "7".into())],
        )
    };
    let deep = || Error::new(Code::YamlTooDeep, [("max", "128".into())]);
    let denied = |path: &str| Error::new(Code::StoreRead, [("path", path.into())]);
    let files = [
        "opencollection.yml",
        "a/folder.yml",
        "environments/e.yml",
        "environments/parent.yml",
    ];
    for file in files {
        for (cause, expected) in [
            (
                syntax(),
                format!("run.document_line column=7 line=3 path={file}"),
            ),
            (deep(), format!("run.document path={file}")),
            (denied(file), format!("store.read path={file}")),
        ] {
            let mut source = Memory::default()
                .file("environments/e.yml", json!({"extends": "parent"}))
                .file("environments/parent.yml", json!({}));
            source.broken.insert(file.to_owned(), cause);
            let found = error(source.try_load("a/r.yml", "e", &get("http://h/")));
            assert_eq!(found.to_string(), expected);
        }
    }
}

/// Chaque portée a son texte, que le coffre garde : le changer perdrait les secrets déjà rangés.
#[test]
fn secrets_are_asked_under_the_scope_of_their_document() {
    let variables = [hidden("s"), plain("publique", "1")];
    let source = Memory::default()
        .file("opencollection.yml", declaring(&variables))
        .file("environments/Recette v1.2.yml", environment(&variables))
        .file("Étage 1/a/folder.yml", declaring(&variables));
    let mut request = get("http://h/");
    request["runtime"] =
        json!({"variables": [hidden("s"), {"name": "off", "secret": true, "disabled": true}]});

    source.load("Étage 1/a/r.yml", "Recette v1.2", &request);

    let asked = source.asked.take();
    let scopes: Vec<_> = asked.iter().map(|(scope, _)| scope.as_str()).collect();
    assert_eq!(
        scopes,
        [
            "collection",
            "environment/Recette v1.2",
            "folder/Étage 1/a",
            "request/Étage 1/a/r.yml",
        ]
    );
    assert!(asked.iter().all(|(_, name)| name == "s"));
    assert_eq!(scope(ScopeKind::Collection, &rel("")), "collection");
}

/// Un mot de passe qui contient `{{` part tel quel.
#[test]
fn a_secret_is_literal() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[hidden("s"), plain("h", "PIRATE"), plain("via", "{{s}}")]),
        )
        .with_secret("collection", "s", "a{{h}}b");
    let mut request = get("http://h/");
    request["http"]["headers"] = json!([plain("X-A", "{{s}}"), plain("X-B", "{{via}}")]);
    let prepared = prepared(&source.load("r.yml", "", &request));
    let sent = prepared.resolved.headers.iter();
    let sent: Vec<_> = sent.filter(|one| one.name.starts_with("X-")).collect();
    assert_eq!(sent.len(), 2);
    assert!(
        sent.iter()
            .all(|one| one.value == "a{{h}}b" && one.sensitive)
    );
}

#[test]
fn a_closed_vault_only_stops_the_requests_that_need_it() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[hidden("s"), hidden("autre"), plain("via", "{{s}}")]),
        )
        .refusing(Code::SecretsPassphraseRequired);

    let context = source.load("r.yml", "", &get("http://h/"));
    assert_eq!(prepared(&context).resolved.url, "http://h/");
    assert_eq!(source.asked.take().len(), 1, "question reposée");
    let context = source.load("r.yml", "", &get("http://h/{{via}}"));
    assert_eq!(refused(&context).code, Code::SecretsPassphraseRequired);
    // Les variables se voient quand même.
    let listed = context.variables();
    assert!(listed.iter().any(|one| one.name == "s" && one.missing));

    // Une autre variable sans valeur ne fait pas ouvrir le coffre pour rien.
    let context = source.load("r.yml", "", &get("http://h/{{inconnue}}"));
    assert_eq!(missing(&prepared(&context)), ["inconnue"]);

    // Une valeur donnée à la main s'en passe.
    let mut context = source.load("r.yml", "", &get("http://h/{{s}}"));
    context.define("s", "k");
    assert_eq!(prepared(&context).resolved.url, "http://h/k");
}

#[test]
fn a_missing_secret_says_where_to_give_its_value() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[plain("s", "plus faible")]),
        )
        .file("environments/e.yml", environment(&[hidden("s")]));
    let context = source.load("r.yml", "e", &get("http://h/{{s}}"));
    let prepared = prepared(&context);
    let [missing] = &prepared.resolved.missing[..] else {
        panic!("{:?}", prepared.resolved.missing);
    };
    assert!(missing.secret);
    assert_eq!(missing.used_in, [Place::Address]);
    let origin = missing.origin.as_ref().map(shown);
    assert_eq!(
        origin.as_deref(),
        Some("environnement e environments/e.yml")
    );
}

#[test]
fn a_variable_given_by_hand_wins_and_a_declared_secret_stays_one() {
    let source = Memory::default().file("opencollection.yml", declaring(&[hidden("s")]));
    let mut request = get("http://h/{{v}}/{{s}}");
    request["runtime"] = json!({"variables": [plain("v", "fichier")]});
    let mut context = source.load("r.yml", "", &request);
    context.define("v", "{{s}}");
    context.define("s", "s3cr3t");

    let prepared = prepared(&context);

    assert_eq!(prepared.resolved.url, "http://h/%7B%7Bs%7D%7D/s3cr3t");
    assert_eq!(prepared.redactor().redact("a s3cr3t"), "a •••");
}

/// Un secret redéclaré sans l'être par un niveau plus proche, et une partie d'un secret : la valeur donnée est masquée,
/// et ne suit pas une redirection vers une autre origine.
#[test]
fn a_value_given_by_hand_is_hidden_if_any_level_declares_it_secret() {
    let object = json!({"name": "cred", "secret": true, "type": "object"});
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("jeton"), object]))
        .file("a/folder.yml", declaring(&[plain("jeton", "")]))
        .with_secret("collection", "cred", r#"{"password": "ancien"}"#);
    let mut request = get("http://h/{{jeton}}/{{cred.password}}/{{cred['password']}}");
    request["http"]["headers"] =
        json!([plain("X-A", "{{jeton}}"), plain("X-B", "{{cred.password}}")]);
    let mut context = source.load("a/r.yml", "", &request);
    context.define("jeton", "jeton-S3cret");
    context.define("cred.password", "nouveau-S3cret");

    let prepared = prepared(&context);

    let resolved = &prepared.resolved;
    assert_eq!(resolved.url, "http://h/jeton-S3cret/nouveau-S3cret/ancien");
    let shown = prepared.redactor().redact(&resolved.url).into_owned();
    assert_eq!(shown, "http://h/•••/•••/•••");
    let sent = resolved
        .headers
        .iter()
        .filter(|one| one.name.starts_with("X-"));
    assert_eq!(sent.filter(|one| one.sensitive).count(), 2);
    assert!(!format!("{:?}", context.variables()).contains("S3cret"));
}

/// Le type déclaré décide si un champ s'y lit, comme pour une valeur du fichier ou du coffre. Le texte donné reste
/// littéral et garde l'écriture de ses nombres.
#[test]
fn a_value_given_by_hand_keeps_the_declared_type() {
    let typed = |name: &str| json!({"name": name, "value": {"type": "object", "data": "{}"}});
    let secret = json!({"name": "s", "secret": true, "type": "object"});
    let variables = [
        typed("o"),
        typed("v"),
        secret,
        plain("texte", ""),
        plain("h", "PIRATE"),
    ];
    let source = Memory::default().file("opencollection.yml", declaring(&variables));
    for (template, expected) in [
        ("{{o.n}}/{{o}}", r#"1.10/{"n":1.10}"#),
        ("{{s.mdp}}", "s3cr3t"),
        ("{{texte}}", r#"{"n": 1}"#),
        ("{{v}}", r#"{"n":"{{h}}"}"#),
    ] {
        let mut request = get("http://h/");
        request["http"]["body"] = json!({"type": "text", "data": template});
        let mut context = source.load("r.yml", "", &request);
        context.define("o", r#"{"n": 1.10}"#);
        context.define("s", r#"{"mdp": "s3cr3t"}"#);
        context.define("texte", r#"{"n": 1}"#);
        context.define("v", r#"{"n": "{{h}}"}"#);

        let prepared = prepared(&context);

        let chunks = prepared.resolved.body.chunks();
        let [crate::request::Chunk::Bytes(body)] = &chunks[..] else {
            panic!("{template}");
        };
        assert_eq!(std::str::from_utf8(body).unwrap(), expected);
        let shown = prepared.redactor().redact(expected).into_owned();
        assert_eq!(shown.contains("•••"), template == "{{s.mdp}}");
    }
}

/// Ce que [`Prepared::ignored`] dit d'une requête dont `runtime` et un des parents ont ce contenu.
fn ignored(runtime: Value, file: &str, content: Value) -> Vec<Ignored> {
    let mut request = get("http://h/");
    request["runtime"] = runtime;
    let source = Memory::default()
        .file("environments/e.yml", json!({"extends": "parent"}))
        .file("environments/parent.yml", json!({}))
        .file(file, content);
    prepared(&source.load("a/r.yml", "e", &request)).ignored
}

#[test]
fn what_is_not_done_yet_is_reported_even_inherited() {
    use Ignored::*;
    let kinds = [
        (
            Scripts,
            "scripts",
            json!({"type": "tests", "code": "x"}),
            json!({"code": " \n"}),
        ),
        (
            Actions,
            "actions",
            json!({"type": "set-variable"}),
            json!({"type": "set-variable", "disabled": true}),
        ),
        (
            Assertions,
            "assertions",
            json!({"expression": "a"}),
            json!({"expression": "a", "disabled": true}),
        ),
    ];
    for (kind, key, on, off) in kinds {
        assert_eq!(ignored(json!({key: [off, on]}), "b.yml", json!({})), [kind]);
        assert_eq!(ignored(json!({key: [off]}), "b.yml", json!({})), []);
        // Une assertion n'existe que sur une requête.
        for file in ["opencollection.yml", "a/folder.yml"] {
            if kind != Assertions {
                let inherited = |line: &Value| json!({"request": {key: [line]}});
                assert_eq!(ignored(json!({}), file, inherited(&on)), [kind], "{file}");
                assert_eq!(ignored(json!({}), file, inherited(&off)), [], "{file}");
            }
        }
    }
}

#[test]
fn external_secrets_are_reported_too() {
    for (disabled, expected) in [(false, vec![Ignored::ExternalSecrets]), (true, vec![])] {
        let line = json!({"name": "a", "disabled": disabled});
        let content = json!({"externalSecrets": {"variables": [line]}});
        let found = ignored(json!({}), "environments/parent.yml", content);
        assert_eq!(found, expected);
    }
}

/// Illisible, donc pas fait non plus : le fichier le demandait, et la requête part sans.
#[test]
fn what_is_not_done_yet_is_reported_even_unreadable() {
    use Ignored::*;
    let script = json!({"type": "before-request", "code": ["a"]});
    let own = [
        (Scripts, json!({"scripts": [script]})),
        (Scripts, json!({"scripts": {"req": "bru.setVar(1)"}})),
        (Actions, json!({"actions": "x"})),
        (Actions, json!({"actions": ["x"]})),
        (Assertions, json!({"assertions": {"status": 200}})),
    ];
    for (kind, runtime) in own {
        let found = ignored(runtime.clone(), "b.yml", json!({}));
        assert_eq!(found, [kind], "{runtime}");
        for file in ["opencollection.yml", "a/folder.yml"] {
            if kind != Assertions {
                let found = ignored(json!({}), file, json!({"request": runtime}));
                assert_eq!(found, [kind], "{file} : {runtime}");
            }
        }
    }
    let parent = "environments/parent.yml";
    for (kind, file, content) in [
        (ExternalSecrets, parent, json!({"externalSecrets": "x"})),
        (
            ExternalSecrets,
            parent,
            json!({"externalSecrets": {"variables": "x"}}),
        ),
    ] {
        assert_eq!(ignored(json!({}), file, content), [kind], "{file}");
    }
}

/// Une ligne désactivée ne demande rien, et une description ne change rien.
#[test]
fn an_unreadable_line_that_asks_for_nothing_is_not_reported() {
    let line = |field: &str, disabled: bool| json!({field: [1], "disabled": disabled});
    for (runtime, expected) in [
        (json!({"actions": [line("type", true)]}), vec![]),
        (json!({"assertions": [line("value", true)]}), vec![]),
        (
            json!({"assertions": [line("value", false)]}),
            vec![Ignored::Assertions],
        ),
    ] {
        assert_eq!(
            ignored(runtime.clone(), "b.yml", json!({})),
            expected,
            "{runtime}"
        );
    }
    for content in [
        json!({"externalSecrets": {"variables": [line("name", true)]}}),
        // Un fournisseur, et aucun secret à y lire.
        json!({"externalSecrets": {"type": 3}}),
    ] {
        let found = ignored(json!({}), "environments/parent.yml", content.clone());
        assert_eq!(found, [], "{content}");
    }
}

/// Un document qui n'est pas une requête montre ses variables de la même façon.
#[test]
fn the_variables_of_a_folder_are_listed_without_a_request() {
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[plain("c", "1")]))
        .file("a/folder.yml", declaring(&[plain("d", "{{c}}")]));
    let listed = source.load("a/folder.yml", "", &json!({})).variables();
    let shown: Vec<_> = listed
        .iter()
        .map(|one| (one.name.as_str(), one.value.as_deref()))
        .collect();
    assert_eq!(shown, [("c", Some("1")), ("d", Some("1"))]);
}

/// Pour contrôler un corps dont une variable porte un morceau de JSON.
#[test]
fn a_placeholder_gives_its_value_or_nothing() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[
                plain("a", "[{{b}}]"),
                plain("b", "1"),
                plain("c", "{{c}}"),
                hidden("s"),
            ]),
        )
        .with_secret("collection", "s", "s3cret");
    let context = source.load("r.yml", "", &get("http://h"));
    let value = |name: &str| context.value(&format!("{{{{{name}}}}}"));
    assert_eq!(value("a").as_deref(), Some("[1]"));
    assert_eq!(value("s").as_deref(), Some("s3cret"));
    for name in ["absente", "c"] {
        assert_eq!(value(name), None, "{name}");
    }
}

#[test]
fn globals_are_public_literal_defaults() {
    let source = Memory::default().file("opencollection.yml", declaring(&[plain("v", "local")]));
    let mut context = source.load("r.yml", "", &get("http://h/{{v}}/{{row.id}}"));
    let globals = parse_globals(r#"{"v":"shared","row":{"id":42},"raw":"{{v}}"}"#).unwrap();
    context.add_globals(&globals);
    assert_eq!(prepared(&context).resolved.url, "http://h/local/42");
    assert_eq!(context.value("{{raw}}").unwrap(), "{{v}}");
    for invalid in [
        "[]",
        "false",
        r#"{"process.env":1}"#,
        r#"{"process.env.HOME":1}"#,
        r#"{"?q":1}"#,
    ] {
        assert!(parse_globals(invalid).is_none());
    }
    assert!(parse_globals(&" ".repeat((1 << 20) + 1)).is_none());
}

#[test]
fn runtime_values_stay_literal_and_never_replace_vault_declarations() {
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("s")]))
        .with_secret("collection", "s", "protected");
    let mut context = source.load("r.yml", "", &get("http://h/{{item.id}}/{{s}}"));
    context.restore_runtime(&HashMap::from([
        ("item".into(), json!({"id":"{{s}}"})),
        ("s".into(), json!("other")),
    ]));
    let prepared = prepared(&context);
    assert_eq!(prepared.resolved.url, "http://h/%7B%7Bs%7D%7D/protected");
    assert_eq!(prepared.redactor().redact("protected"), "•••");
}
