//! Le coffre de Postman : cité dans les textes, lu et écrit par les scripts.

use super::scripts::{PRE, job, translated, written};
use super::*;
use crate::script::{Answered, Change, Host, Incoming, Outgoing, Ran, Runner, Scope};
use crate::vault::Secret;

#[test]
fn a_vault_secret_becomes_a_secret_variable_of_the_collection() {
    let event = json!([{ "listen": "prerequest", "script": { "exec": [
        "const key = await pm.vault.get('Stripe key');",
        "pm.sendRequest('https://a.test/{{vault:script}}', () => {});",
        "await pm.vault.set(\"token\", key); pm.vault.unset(`token`);",
    ] } }]);
    let mut source = with_items(json!([{ "name": "A", "event": event, "request": {
        "url": "https://a.test/{{ vault:api.key }}?t={{vault:token}}&v={{vault:}}{{{{vault:in}}",
        "auth": { "type": "bearer", "bearer": [{ "key": "token", "value": "{{vault:bearer}}" }] },
    } }]));
    source["variable"] = json!([{ "key": "vault_token", "value": "", "type": "secret" }]);
    let plan = planned(&source);
    let request = file(&plan, "A.yml");
    let url = "https://a.test/{{vault_api_key}}?t={{vault_token}}&v={{vault:}}{{{{vault_in}}";
    assert_eq!(request["http"]["url"], url);
    assert_eq!(request["http"]["auth"]["token"], "{{vault_bearer}}");
    let code = request["runtime"]["scripts"][0]["code"].as_str().unwrap();
    for call in [
        "await pmVault().get('Stripe key');",
        "https://a.test/{{vault_script}}",
        "await pmVault().set(\"token\", key); pmVault().unset(`token`);",
    ] {
        assert!(code.contains(call), "{call}\n{code}");
    }
    let variables = &file(&plan, "opencollection.yml")["request"]["variables"];
    let names = [
        "vault_token",
        "vault_Stripe_key",
        "vault_api_key",
        "vault_bearer",
        "vault_in",
        "vault_script",
    ];
    let expected = names.map(|name| json!({ "secret": true, "name": name }));
    assert_eq!(*variables, json!(expected));
    assert!(plan.secrets.is_empty());
}

#[test]
fn the_report_names_what_has_to_be_typed() {
    let event = |code: &str| json!([{ "listen": "test", "script": { "exec": code } }]);
    let read = "const secret = pm.vault; await secret.get('a')";
    let items =
        json!([{ "name": "A", "event": event(read), "request": "https://a.test/{{vault:b}}" }]);
    let plan = planned(&with_items(items));
    let (_, reasons) = line(&plan, "A");
    assert_eq!(reasons, ["import.vault_computed name=Tests"]);
    let code = &file(&plan, "A.yml")["runtime"]["scripts"][0]["code"];
    assert!(
        code.as_str()
            .unwrap()
            .contains("const secret = pmVault(); await")
    );
    let top = &plan.lines[0].reasons;
    assert_eq!(top[0].to_string(), "import.vault_names names=vault_b");

    // Un environnement le cite sans le déclarer : il cacherait la valeur donnée dans la collection.
    let source =
        json!({ "name": "E", "values": [{ "key": "url", "value": "https://{{vault:hote}}" }] });
    let plan = planned(&source);
    let variables = &file(&plan, "environments/Essai.yml")["variables"];
    assert_eq!(
        *variables,
        json!([{ "name": "url", "value": "https://{{vault_hote}}" }])
    );
    let told = plan.lines.iter().flat_map(|line| &line.reasons);
    let told: Vec<_> = told.map(ToString::to_string).collect();
    assert_eq!(told, ["import.vault_cited names=vault_hote"]);
}

struct Safe;

impl Host for Safe {
    async fn send(&self, _: Outgoing) -> crate::error::Result<Incoming> {
        panic!("envoi imprévu")
    }

    async fn keep(&self, name: String, value: Option<Secret>) -> Ran {
        let value = value.map(|value| value.expose().into());
        let change = Change {
            scope: Scope::Collection,
            name,
            value,
            secret: true,
        };
        Ran {
            answer: Ok(Answered::Kept),
            changes: vec![change],
            secrets: Vec::new(),
        }
    }
}

/// Un nom calculé suit la même règle que l'import.
#[tokio::test]
async fn the_translated_calls_read_and_write_the_vault() {
    let code = "const name = 'clé ' + 'à moi';
await pm.vault.set(name, 'v1').then(() => pm.environment.set('fini', true));
pm.environment.set('lu', [await pm.vault.get(name), bru.getSecretVar('vault_cl____moi'), await pm.vault.get('absent')]);
await pm.vault.unset(name);
pm.environment.set('vide', (await pm.vault.get(name)) === undefined);";
    let (code, reasons) = translated(PRE, code);
    let reasons: Vec<_> = reasons.iter().map(ToString::to_string).collect();
    assert_eq!(reasons, ["import.vault_computed name=Pre-request"]);
    let mut job = job(&code, false);
    job.variables.push(crate::script::Variable {
        scope: Scope::Collection,
        name: "vault_cl____moi".into(),
        value: crate::script::Content::Missing,
    });
    let mut runner = Runner::with_program(Default::default());
    let outcome = runner.run(&job, &Safe).await.unwrap();
    if let Some(failure) = &outcome.failure {
        panic!("{}\n{code}", failure.message);
    }
    assert_eq!(written(&outcome, "fini"), Some(json!(true)));
    assert_eq!(written(&outcome, "lu"), Some(json!(["v1", "v1", null])));
    assert_eq!(written(&outcome, "vide"), Some(json!(true)));
}
