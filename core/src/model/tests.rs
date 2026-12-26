//! Exemples complets et outils communs aux tests du modèle.

use super::*;
use serde_json::{Value, json};

mod accessors;
mod hostile;
mod round_trip;
mod tolerant;

/// Problèmes sous la forme « code chemin ».
fn issues(issues: &[Error]) -> Vec<String> {
    issues
        .iter()
        .map(|issue| {
            let path = issue.params.get("path").map_or("", String::as_str);
            format!("{} {path}", issue.code.as_str())
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn request(value: &Value) -> Request {
    let parsed = Request::from_value(value);
    assert_eq!(issues(&parsed.issues), Vec::<String>::new());
    parsed.value
}

fn http(value: Value) -> Http {
    match request(&json!({"info": {"type": "http"}, "http": value})).details {
        Details::Http(http) => http,
        other => panic!("{other:?}"),
    }
}

fn full_runtime() -> Value {
    json!({
        "variables": [
            {"name": "texte", "value": "a", "description": "d", "disabled": true},
            {"name": "nombre", "value": {"type": "number", "data": "300"}, "disabled": true}
        ],
        "scripts": [
            {"type": "before-request", "code": "a()"},
            {"type": "tests", "code": "b()"}
        ],
        "assertions": [
            {"expression": "res.status", "operator": "eq", "value": "201"},
            {"expression": "res.body", "operator": "isJson", "description": "d", "disabled": true}
        ],
        "actions": [{
            "type": "set-variable",
            "phase": "after-response",
            "selector": {"expression": "res.body.id", "method": "jsonq"},
            "variable": {"name": "id", "scope": "runtime"},
            "description": "d",
            "disabled": true
        }]
    })
}

fn full_examples() -> Value {
    json!([{
        "name": "Créé",
        "description": "d",
        "request": {"url": "/users", "method": "POST", "body": {"type": "text", "data": "x"}},
        "response": {
            "status": 201,
            "statusText": "Created",
            "headers": [{"name": "Content-Type", "value": "application/json"}],
            "body": {"type": "json", "data": "{}"}
        }
    }])
}

/// Requête HTTP avec tous les champs du format, dans l'ordre où Bruno les écrit.
fn full_http() -> Value {
    json!({
        "info": {
            "name": "Créer", "type": "http", "seq": 1000, "tags": ["smoke", "v2"],
            "description": {"content": "Texte **riche**", "type": "text/markdown"}
        },
        "http": {
            "method": "POST",
            "url": "{{host}}/users/:id?debug=1",
            "headers": [
                {"name": "Accept", "value": "application/json", "description": "Format"},
                {"name": "X-Off", "value": "", "disabled": true}
            ],
            "params": [
                {"name": "id", "value": "42", "type": "path"},
                {"name": "debug", "value": "1", "type": "query", "description": "d", "disabled": true}
            ],
            "body": {"type": "json", "data": "{\"nom\": \"Ada\"}"},
            "auth": {"type": "bearer", "token": "{{token}}"}
        },
        "runtime": full_runtime(),
        "settings": {
            "encodeUrl": false,
            "timeout": "inherit",
            "followRedirects": "inherit",
            "maxRedirects": 0,
            "forwardAuthorizationHeader": true,
            "omitHeaders": ["User-Agent"]
        },
        "examples": full_examples(),
        "docs": "# Titre",
        "app": {"enabled": false, "code": "<p>"}
    })
}

fn full_collection() -> Value {
    json!({
        "opencollection": "1.0.0",
        "info": {
            "name": "API", "summary": "s", "version": "2",
            "authors": [{"name": "Ada", "email": "a@example.org", "url": "https://example.org"}]
        },
        "config": {
            "environments": [{"name": "Local", "variables": [{"name": "h", "value": "v"}]}],
            "protobuf": {
                "protoFiles": [{"type": "file", "path": "a.proto"}],
                "importPaths": [{"path": "protos"}, {"path": "vieux", "disabled": true}]
            },
            "proxy": {
                "inherit": false,
                "config": {
                    "protocol": "http", "hostname": "proxy.local", "port": 3128,
                    "auth": {"username": "u", "password": "{{p}}", "disabled": true},
                    "bypassProxy": "localhost"
                },
                "disabled": true
            },
            "clientCertificates": [
                {
                    "domain": "a.example", "type": "pem",
                    "certificateFilePath": "a.crt", "privateKeyFilePath": "a.key", "passphrase": "{{p}}"
                },
                {"domain": "b.example", "type": "pkcs12", "pkcs12FilePath": "b.pfx", "disabled": true}
            ]
        },
        "items": [{"info": {"name": "Dossier", "type": "folder"}, "items": []}],
        "request": {
            "headers": [{"name": "X", "value": "1"}],
            "metadata": [{"name": "m", "value": "2"}],
            "auth": {"type": "basic", "username": "u", "password": "{{p}}"},
            "variables": [{"name": "v", "value": "1"}],
            "scripts": [{"type": "after-response", "code": "c()"}],
            "settings": {"http": {"timeout": 5}, "graphql": {"encodeUrl": true}}
        },
        "docs": {"content": "doc", "type": "text/markdown"},
        "bundled": false,
        "extensions": {"bruno": {"ignore": ["node_modules"]}, "iamapi": {"id": "u-u-i-d"}}
    })
}

/// Ordre de `stringifyEnvironment.ts`. Bruno n'écrit pas `description`, `clientCertificates` ni
/// `dotEnvFilePath`, que le format prévoit : leur place est libre.
fn full_environment() -> Value {
    json!({
        "name": "Recette",
        "extends": ["base", "commun"],
        "color": "#ff0000",
        "description": "d",
        "variables": [
            {"name": "host", "value": "https://example.org", "disabled": true, "description": "d"},
            {"secret": true, "name": "token"},
            {"secret": true, "name": "pin", "type": "number", "disabled": true, "description": "d"},
            {"name": "choix", "value": [
                {"title": "a", "value": "1"},
                {"title": "b", "selected": true, "value": {"type": "boolean", "data": "true"}}
            ]}
        ],
        "externalSecrets": {
            "type": "hashicorp-vault-server",
            "variables": [
                {"name": "a", "path": "secret/data/a"},
                {"name": "b", "secretName": "b", "description": "d", "disabled": true},
                {"name": "c", "vaultName": "c"},
                {"name": "d", "projectId": "d"},
                {"name": "e", "secretReference": "op://x/y"}
            ]
        },
        "clientCertificates": [{"domain": "x", "type": "pkcs12", "pkcs12FilePath": "x.pfx"}],
        "dotEnvFilePath": ".env"
    })
}
