//! Fichiers de `fixtures/postman`, écrits pour ces essais.

mod address;
mod bruno;
mod chance;
mod secrecy;

use super::*;
use crate::convert::import::ImportStatus::{self, Converted, Degraded, Ignored};
use crate::convert::import::Plan;
use crate::store::RelPath;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/postman")
}

fn open(name: &str) -> Import {
    Import::open(&fixtures().join(name)).unwrap_or_else(|error| panic!("{name} : {error}"))
}

/// Plan d'une nouvelle collection, sous le nom de la source.
fn plan(name: &str) -> Plan {
    let import = open(name);
    import.plan(import.name(), None).unwrap()
}

/// Même chose, d'un objet JSON.
fn planned(source: &Value) -> Plan {
    let import =
        Import::read(source.to_string().as_bytes()).unwrap_or_else(|error| panic!("{error}"));
    import.plan("Essai", None).unwrap()
}

/// Collection de ces éléments.
fn with_items(items: Value) -> Value {
    let schema = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";
    json!({ "info": { "name": "Essai", "schema": schema }, "item": items })
}

fn file<'p>(plan: &'p Plan, path: &str) -> &'p Value {
    let file = plan.files.iter().find(|file| file.path.as_str() == path);
    &file.unwrap_or_else(|| panic!("{path} manque")).value
}

/// Ligne de cet élément : état, puis raisons.
fn line(plan: &Plan, source: &str) -> (ImportStatus, Vec<String>) {
    let line = plan.lines.iter().find(|line| line.source == source);
    let line = line.unwrap_or_else(|| panic!("{source} manque"));
    (
        line.status,
        line.reasons.iter().map(ToString::to_string).collect(),
    )
}

/// Compte à part, dans le fichier : tout élément sans `item` est une requête.
fn requests(items: &Value) -> usize {
    let items = items.as_array().map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .map(|item| {
            if item["item"].is_null() {
                1
            } else {
                requests(&item["item"])
            }
        })
        .sum()
}

/// D-IMP-01 : aucune requête ne manque au rapport, ni au disque sans que le rapport le dise.
#[test]
fn every_request_of_the_source_has_its_line_and_its_file() {
    let mut total = 0;
    for name in [
        "boutique",
        "ancienne",
        "noms",
        "authentifications",
        "secrets",
        "abimee",
    ] {
        let name = format!("{name}.json");
        let source: Value =
            serde_json::from_slice(&std::fs::read(fixtures().join(&name)).unwrap()).unwrap();
        let plan = plan(&name);
        let expected = requests(&source["item"]);
        let lines: Vec<_> = plan.lines.iter().filter(|line| line.request).collect();
        assert_eq!((plan.requests, lines.len()), (expected, expected), "{name}");

        let paths: HashSet<_> = plan.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths.len(),
            plan.files.len(),
            "{name} : deux fichiers au même endroit"
        );
        let created = lines.iter().filter_map(|line| line.target.as_deref());
        let created: HashSet<_> = created.collect();
        let lost = lines
            .iter()
            .filter(|line| line.status == ImportStatus::Ignored);
        let lost: Vec<_> = lost.collect();
        assert_eq!(
            created.len() + lost.len(),
            expected,
            "{name} : une ligne par fichier"
        );
        assert!(created.iter().all(|path| paths.contains(path)), "{name}");
        assert!(
            lost.iter()
                .all(|line| !line.reasons.is_empty() && line.target.is_none()),
            "{name}"
        );
        total += expected;
    }
    assert!(total > 200, "{total} requêtes");
}

#[test]
fn every_file_is_readable_by_the_model_and_by_yaml() {
    for name in [
        "boutique",
        "ancienne",
        "noms",
        "authentifications",
        "secrets",
        "abimee",
    ] {
        for file in plan(&format!("{name}.json")).files {
            let value = yaml::parse(&yaml::emit(&file.value).unwrap()).unwrap();
            assert!(yaml::same(&value, &file.value), "{name} {}", file.path);
            let issues = match file.path.name() {
                "opencollection.yml" => crate::model::OpenCollection::from_value(&value).issues,
                "folder.yml" => Folder::from_value(&value).issues,
                _ => Request::from_value(&value).issues,
            };
            assert!(issues.is_empty(), "{name} {} : {issues:?}", file.path);
        }
    }
}

/// Ordre des clés de Bruno : celui de `model`, qu'un aller-retour ne change pas.
#[test]
fn keys_are_in_the_order_bruno_writes() {
    for name in ["boutique", "secrets"] {
        for file in plan(&format!("{name}.json")).files {
            let again = match file.path.name() {
                "opencollection.yml" => crate::model::OpenCollection::from_value(&file.value)
                    .value
                    .to_value(),
                "folder.yml" => Folder::from_value(&file.value).value.to_value(),
                _ => Request::from_value(&file.value).value.to_value(),
            };
            assert_eq!(again.to_string(), file.value.to_string(), "{}", file.path);
        }
    }
}

#[test]
fn names_never_collide_nor_escape() {
    let plan = plan("noms.json");
    let folds: Vec<_> = plan
        .files
        .iter()
        .map(|file| file.path.as_str().to_lowercase())
        .collect();
    let distinct: HashSet<_> = folds.iter().collect();
    assert_eq!(distinct.len(), folds.len(), "deux noms que Windows confond");
    for file in &plan.files {
        assert!(RelPath::new(file.path.as_str()).is_ok(), "{}", file.path);
        // `bru run` sauterait ce dossier.
        assert!(!file.path.parent().as_str().contains("node_modules"));
        for name in file.path.as_str().split('/') {
            assert!(!name.starts_with('.') && name.len() <= 120, "{name}");
        }
    }
    // Un nom gardé, un nom déjà pris, un nom refusé par Windows, un nom que Bruno réserve.
    let target = |rank: usize| {
        let requests = plan
            .lines
            .iter()
            .filter(|line| line.request && !line.source.contains(" / "));
        let line = requests.clone().nth(rank).unwrap();
        (line.target.clone().unwrap(), line.renamed)
    };
    assert_eq!(target(0), ("Lister.yml".into(), false));
    assert_eq!(target(1), ("Lister (2).yml".into(), true));
    assert_eq!(target(4), ("Été.yml".into(), false));
    assert_eq!(target(5), ("Été (2).yml".into(), true));
    assert_eq!(target(13), ("git.yml".into(), true));
    assert_eq!(target(15), ("_CON.yml".into(), true));
    assert_eq!(target(21), ("folder (2).yml".into(), true));
    // Le nom affiché, lui, reste celui de la source.
    assert_eq!(file(&plan, "folder (2).yml")["info"]["name"], "folder");
    assert_eq!(file(&plan, "Lister (2).yml")["info"]["name"], "Lister");
    assert_eq!(file(&plan, "Lister/folder.yml")["info"]["name"], "Lister");
}

/// Élément, état, raisons.
type Said = (&'static str, ImportStatus, &'static [&'static str]);

const SAID_OF_THE_SHOP: [Said; 9] = [
    ("Pre-request Script", Converted, &[]),
    ("Articles / Lister", Converted, &[]),
    ("Articles / Lister / 200 OK", Converted, &[]),
    ("Corps / Corps désactivé", Degraded, &["import.body_unsent"]),
    (
        "Corps / GET avec un corps",
        Degraded,
        &["import.body_unsent"],
    ),
    (
        "Corps / GraphQL",
        Degraded,
        &["import.protocol type=GraphQL"],
    ),
    (
        "Corps / Binaire",
        Degraded,
        &["import.file path=/home/ada/notice.pdf"],
    ),
    (
        "Réglages / Sans contrôle du certificat",
        Degraded,
        &[
            "import.insecure",
            "import.setting name=tlsDisabledProtocols",
            "import.setting name=followOriginalHttpMethod",
        ],
    ),
    ("Dynamique", Converted, &[]),
];

const SAID_OF_THE_DAMAGED: [Said; 14] = [
    (
        "Réglages illisibles",
        Degraded,
        &["import.unreadable name=protocolProfileBehavior"],
    ),
    (
        "Dossier et requête",
        Degraded,
        &["import.unreadable name=request"],
    ),
    (
        "Exemples en objet",
        Degraded,
        &["import.unreadable name=response"],
    ),
    (
        "Abîmée",
        Degraded,
        &[
            "import.unreadable name=auth",
            "import.unreadable name=variable",
        ],
    ),
    (
        "Requête nulle",
        Ignored,
        &["import.unreadable name=request"],
    ),
    (
        "Dossier illisible",
        Degraded,
        &["import.unreadable name=item"],
    ),
    (
        "Corps sans mode",
        Degraded,
        &["import.unreadable name=body"],
    ),
    ("Corps inconnu", Degraded, &["import.unreadable name=body"]),
    (
        "Champs inconnus",
        Degraded,
        &[
            "import.setting name=proxy",
            "import.setting name=certificate",
            "import.setting name=demain",
        ],
    ),
    ("Adresse contredite", Degraded, &["import.address"]),
    ("Paramètre désactivé dans raw", Converted, &[]),
    ("Autre protocole", Degraded, &["import.protocol type=ws"]),
    (
        "Exemples illisibles / GraphQL",
        Ignored,
        &["import.example"],
    ),
    (
        "Identifiants en double",
        Degraded,
        &["import.address_account"],
    ),
];

#[test]
fn what_is_not_taken_is_said() {
    let shop = plan("boutique.json");
    let damaged = plan("abimee.json");
    let shop_lines = SAID_OF_THE_SHOP.iter().map(|said| (&shop, said));
    for (plan, (source, status, reasons)) in
        shop_lines.chain(SAID_OF_THE_DAMAGED.iter().map(|said| (&damaged, said)))
    {
        let reasons: Vec<_> = reasons.iter().map(ToString::to_string).collect();
        assert_eq!(line(plan, source), (*status, reasons), "{source}");
    }
    // Aucun appel Postman ne reste dans les scripts traduits.
    assert!(
        shop.files
            .iter()
            .all(|file| !file.value.to_string().contains("pm."))
    );
}

/// Sans clé `auth`, un fichier vaut « aucune » et arrête l'héritage : l'écart entre « rien écrit » et `noauth` compte.
#[test]
fn an_absent_authentication_is_inherited_and_noauth_is_none() {
    let request =
        |auth: Value| json!({ "name": "r", "request": { "url": "http://a.test/", "auth": auth } });
    let none = json!({ "type": "noauth" });
    let plan = planned(&with_items(json!([
        { "name": "a", "item": [request(Value::Null), request(none.clone())] },
        { "name": "b", "auth": none, "item": [{ "name": "r", "request": "http://a.test/" }] },
        { "name": "c", "auth": null, "item": [] },
    ])));

    assert!(
        file(&plan, "opencollection.yml")["request"].is_null(),
        "collection sans authentification : aucune"
    );
    assert_eq!(file(&plan, "a/folder.yml")["request"]["auth"], "inherit");
    assert_eq!(file(&plan, "a/r.yml")["http"]["auth"], "inherit");
    assert!(file(&plan, "a/r (2).yml")["http"].get("auth").is_none());
    assert!(file(&plan, "b/folder.yml").get("request").is_none());
    assert_eq!(file(&plan, "b/r.yml")["http"]["auth"], "inherit");
    assert_eq!(file(&plan, "c/folder.yml")["request"]["auth"], "inherit");
}

/// `headerPrefix` absent vaut `Bearer` ; vide, le jeton part seul.
#[test]
fn an_empty_token_prefix_is_not_an_absent_one() {
    let auth = |prefix: Value| {
        let mut oauth = json!({ "accessToken": "{{t}}" });
        if !prefix.is_null() {
            oauth["headerPrefix"] = prefix;
        }
        let auth = json!({ "type": "oauth2", "oauth2": oauth });
        let request = json!({ "url": "http://a.test/", "auth": auth });
        let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
        file(&plan, "r.yml")["http"]["auth"].clone()
    };
    assert_eq!(
        auth(Value::Null),
        json!({ "type": "bearer", "token": "{{t}}" })
    );
    let alone = json!({ "type": "apikey", "key": "Authorization", "value": "{{t}}", "placement": "header" });
    assert_eq!(auth("".into()), alone);
}

/// Un jeton déjà obtenu ne suit pas : il se redemande. L'envoi n'est plus tout à fait le même, et le rapport le dit.
#[test]
fn a_token_already_obtained_is_reported() {
    let oauth = json!({
        "grant_type": "client_credentials", "accessTokenUrl": "http://a.test/jeton", "accessToken": "ancien-jeton",
        "refreshToken": "ancien-autre", "tokenType": "bearer", "tokenName": "essai",
    });
    let auth = json!({ "type": "oauth2", "oauth2": oauth });
    let request = json!({ "url": "http://a.test/", "auth": auth });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
    assert_eq!(
        line(&plan, "r").1,
        [
            "import.setting name=accessToken",
            "import.setting name=refreshToken"
        ]
    );
}

/// Le code d'un script peut n'être qu'une adresse.
#[test]
fn a_script_given_by_its_address_is_reported() {
    let event = |src: Value| json!([{ "listen": "test", "script": { "src": src } }]);
    let request =
        |src: Value| json!({ "name": "r", "request": "http://a.test/", "event": event(src) });
    for (src, expected) in [
        (
            json!("https://a.test/essai.js"),
            &["import.script name=Tests"][..],
        ),
        (
            json!({ "raw": "https://a.test/essai.js" }),
            &["import.script name=Tests"],
        ),
        (json!(""), &[]),
        (Value::Null, &[]),
    ] {
        let plan = planned(&with_items(json!([request(src.clone())])));
        assert_eq!(line(&plan, "r").1, expected, "{src}");
    }
}

/// Un réglage hérité vaut pour chaque requête, et se dit une fois : là où il est écrit.
#[test]
fn an_inherited_setting_is_reported_where_it_is_written() {
    let behavior = json!({
        "strictSSL": false, "demain": true, "followRedirects": false,
        "disabledSystemHeaders": { "User-Agent": true, "accept": false, "x-autre": true },
    });
    let request = json!({ "name": "r", "request": "http://a.test/" });
    let own = json!({ "name": "s", "request": "http://a.test/", "protocolProfileBehavior": { "apres": 1, "followRedirects": true } });
    let folder =
        json!({ "name": "d", "item": [request, own], "protocolProfileBehavior": behavior });
    let mut source = with_items(json!([folder]));
    source["protocolProfileBehavior"] = json!({ "hier": true });
    let plan = planned(&source);

    assert_eq!(line(&plan, "Essai").1, ["import.setting name=hier"]);
    assert_eq!(
        line(&plan, "d").1,
        [
            "import.insecure",
            "import.setting name=demain",
            "import.setting name=x-autre"
        ]
    );
    assert_eq!(line(&plan, "d / r"), (Converted, vec![]));
    assert_eq!(line(&plan, "d / s").1, ["import.setting name=apres"]);
    let settings = &file(&plan, "d/r.yml")["settings"];
    assert_eq!(settings["followRedirects"], false);
    assert_eq!(settings["omitHeaders"], json!(["user-agent"]));
    let settings = &file(&plan, "d/s.yml")["settings"];
    assert_eq!(settings["followRedirects"], true);
    assert_eq!(settings["omitHeaders"], json!(["user-agent"]));
}

#[test]
fn a_graphql_operation_name_is_reported() {
    let graphql = json!({ "query": "query A {a} query B {b}", "operationName": "B" });
    let body = json!({ "mode": "graphql", "graphql": graphql });
    let request = json!({ "method": "POST", "url": "http://a.test/", "body": body });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
    assert_eq!(
        line(&plan, "r").1,
        [
            "import.protocol type=GraphQL",
            "import.setting name=operationName"
        ]
    );
}

/// Le schéma en permet, que l'application Postman n'écrit pas.
#[test]
fn variables_of_a_request_are_kept_with_it() {
    let plan = planned(&with_items(json!([{
        "name": "r",
        "variable": [{ "key": "page", "value": 2 }, { "key": "jeton", "value": "abcdef" }],
        "request": { "url": "http://a.test/?token=abcdef&p={{page}}" },
    }])));
    let request = file(&plan, "r.yml");
    assert_eq!(
        request["runtime"]["variables"],
        json!([{ "name": "page", "value": "2" }, { "secret": true, "name": "jeton" }])
    );
    // Une même valeur, une seule variable.
    assert_eq!(
        request["http"]["url"],
        "http://a.test/?token={{jeton}}&p={{page}}"
    );
    assert_eq!(plan.secrets[0].0.scope, "request/r.yml");
}

/// Les deux formats disent la même chose.
#[test]
fn authentication_reads_the_same_in_both_formats() {
    let auth = |list: Value, object: Value| {
        [list, object].map(|one| json!({ "type": "basic", "basic": one }))
    };
    let both = auth(
        json!([{ "key": "username", "value": "ada" }, { "key": "password", "value": "{{p}}" }]),
        json!({ "username": "ada", "password": "{{p}}" }),
    );
    for auth in both {
        let plan = planned(&with_items(
            json!([{ "name": "r", "request": { "url": "http://a.test/", "auth": auth } }]),
        ));
        assert_eq!(
            file(&plan, "r.yml")["http"]["auth"],
            json!({ "type": "basic", "username": "ada", "password": "{{p}}" })
        );
    }
}

#[test]
fn an_environment_becomes_one_file_with_a_line_per_variable() {
    let plan = plan("recette.postman_environment.json");

    let path = "environments/Recette- EU.yml";
    assert_eq!(
        plan.files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["opencollection.yml", path]
    );
    assert_eq!((plan.requests, plan.lines.len()), (0, 11));
    assert!(
        plan.lines
            .iter()
            .all(|line| line.target.as_deref() == Some(path) && !line.request)
    );
    assert!(plan.lines[0].renamed);
    assert_eq!(line(&plan, "date"), (Converted, vec![]));

    let name = &file(&plan, path)["name"];
    assert_eq!(name, "Recette- EU", "Bruno montre le nom du fichier");
}

#[test]
fn an_environment_keeps_its_variables_and_hands_over_its_secrets() {
    let plan = plan("recette.postman_environment.json");
    let environment = file(&plan, "environments/Recette- EU.yml");
    let variable = |name: &str| {
        let all = environment["variables"].as_array().unwrap();
        all.iter().find(|one| one["name"] == name).unwrap().clone()
    };
    assert_eq!(
        variable("jeton"),
        json!({ "secret": true, "name": "jeton" })
    );
    assert_eq!(variable("ancien")["disabled"], true);
    assert_eq!(variable("n")["value"], "3");
    // Secrète, mais vide dans la source : elle reste à saisir.
    assert_eq!(variable("mdp"), json!({ "secret": true, "name": "mdp" }));
    let secrets: Vec<_> = plan
        .secrets
        .iter()
        .map(|(place, secret)| (place.name.as_str(), secret.expose()))
        .collect();
    assert_eq!(
        secrets,
        [
            ("jeton", "SENT-env-1"),
            ("access_token", "SENT-env-2"),
            ("password", "SENT-env-3")
        ]
    );
    assert!(
        plan.secrets
            .iter()
            .all(|(place, _)| place.scope == "environment/Recette- EU")
    );
}

/// Un nom, plusieurs valeurs, une seule en service : l'usage de Postman pour en changer d'un clic. Le coffre n'a qu'une
/// place par nom, et doit garder celle qui sert.
#[test]
fn the_secret_in_use_keeps_its_name_and_the_others_are_kept_apart() {
    let one = |value: &str, is_on: bool| json!({ "key": "jeton", "value": value, "type": "secret", "enabled": is_on });
    let values = [
        one("ancien", true),
        one("en service", true),
        one("de côté", false),
    ];
    let plan = planned(&json!({ "name": "e", "values": values }));

    let secrets: Vec<_> = plan
        .secrets
        .iter()
        .map(|(place, secret)| (place.name.as_str(), secret.expose()))
        .collect();
    assert_eq!(
        secrets,
        [
            ("jeton_2", "ancien"),
            ("jeton", "en service"),
            ("jeton_3", "de côté")
        ]
    );
    let variables = &file(&plan, "environments/Essai.yml")["variables"];
    assert_eq!(variables[0]["value"], "{{jeton_2}}");
    assert_eq!(variables[1], json!({ "secret": true, "name": "jeton" }));
    assert_eq!(
        variables[2],
        json!({ "name": "jeton", "value": "{{jeton_3}}", "disabled": true })
    );
}

#[test]
fn other_files_are_refused_with_a_reason() {
    let refused = |bytes: &[u8]| Import::read(bytes).err().expect("lu").to_string();
    let read = |name: &str| refused(&std::fs::read(fixtures().join(name)).unwrap());
    assert_eq!(read("format-1.json"), "import.old_format");
    assert_eq!(read("archive.json"), "import.archive");
    assert_eq!(refused(b"PK\x03\x04reste"), "import.archive");
    for other in [
        "{}",
        "[]",
        "null",
        "3",
        "\"texte\"",
        r#"{"openapi":"3.0.0"}"#,
        r#"{"info":{"name":"x"},"item":3}"#,
        r#"{"info":{"schema":"https://schema.getpostman.com/json/collection/v3.0.0/collection.json"},"item":[]}"#,
    ] {
        assert_eq!(refused(other.as_bytes()), "import.format", "{other}");
    }
}

#[test]
fn postman_scripts_are_translated_at_their_own_level() {
    let shop = plan("boutique.json");
    let collection = file(&shop, "opencollection.yml");
    assert_eq!(
        collection["request"]["scripts"][0]["code"],
        r#"bru.setVar("t", Date.now());"#
    );
    let list = file(&shop, "Articles/Lister.yml");
    assert_eq!(
        list["runtime"]["scripts"][0]["code"],
        r#"test("répond", () => expect(res.getStatus()).to.equal(200));"#
    );
    let folder = json!({"name":"A","item":[],"event":[{
        "listen":"test","script":{"exec":[
            "pm.environment.set('id', pm.response.json().data.id);",
            "pm.test('code', function () { pm.expect(pm.response.code).to.equal(201); });"
        ]}
    }]});
    let plan = planned(&with_items(json!([folder])));
    let folder = file(&plan, "A/folder.yml");
    assert_eq!(folder["request"]["scripts"][0]["type"], "after-response");
    let code = folder["request"]["scripts"][0]["code"].as_str().unwrap();
    assert!(
        code.contains(r#"bru.setEnvVar("id", jsonBody().data.id);"#),
        "{code}"
    );
    assert!(code.contains("to.equal(201)"));
}

#[test]
fn scoped_variables_and_response_checks_are_translated() {
    let events = json!([
        {"listen":"prerequest","script":{"exec":[
            "pm.variables.set('a', pm.environment.get('source'));",
            "pm.collectionVariables.set('b', pm.globals.get('g'));",
            "pm.globals.unset('old');"
        ]}},
        {"listen":"test","script":{"exec":[
            "pm.environment.set('id', pm.response.json().data[0].id);",
            "pm.test('id', () => pm.expect(pm.response.json().data[0].id).to.equal(42));",
            "pm.test('ok', () => pm.response.to.have.header('Content-Type'));",
            "pm.test('temps', function () { pm.expect(pm.response.responseTime).to.be.below(500); });"
        ]}}
    ]);
    let request = json!({"name":"a","request":"https://a.test/","event":events});
    let plan = planned(&with_items(json!([request])));
    let scripts = &file(&plan, "a.yml")["runtime"]["scripts"];
    assert_eq!(
        scripts[0]["code"],
        r#"bru.setVar("a", bru.getEnvVar("source"));
bru.setCollectionVar("b", bru.getGlobalEnvVar("g"));
bru.deleteGlobalEnvVar("old");"#
    );
    assert_eq!(
        scripts[1]["code"],
        r#"const jsonBody = () => { const body = res.getBody(); expect(body).to.be.json; return body; };
bru.setEnvVar("id", jsonBody().data[0].id);
test("id", () => expect(jsonBody().data[0].id).to.equal(42));
test("ok", () => expect(res.getHeaders()).to.have.own.property("content-type"));
test("temps", () => expect(res.getResponseTime()).to.below(500));"#
    );
}

#[test]
fn unsupported_events_are_never_partially_copied_or_run() {
    for code in [
        "pm.variables.set('a', pm.variables.get('b'));",
        "pm.environment.unset('b'); pm.variables.set('a', pm.response.json()[foo()]);",
        "pm.variables.set('a', pm.response.json()[0].__proto__);",
        "pm.test('x', () => pm.expect(pm.response.responseTime).to.be.below(010));",
        "pm.test('x', () => pm.response.to.have.header('x?'));",
        "pm.test('x', () => pm.response.to.have.header('x', 'secret'));",
        "pm.test('x', () => pm.response.to.have.status(600));",
        "pm.variables.set('a', Date.now()); fetch('SENT-1')",
        "pm.environment.set('password', 'SENT-2');",
        "pm.test('ok', () => pm.response.to.have.status(200)); evil();",
        "pm.test('x\");evil();//', () => pm.response.to.have.status(200));",
        "pm.variables.set('a', pm.response.json().constructor.constructor('SENT-3')());",
    ] {
        let request = json!({"name":"a","request":"https://a.test/","event":[{"listen":"test","script":{"exec":code}}]});
        let plan = planned(&with_items(json!([request])));
        assert_eq!(line(&plan, "a").1, ["import.script name=Tests"]);
        assert!(file(&plan, "a.yml")["runtime"]["scripts"].is_null());
    }
}
