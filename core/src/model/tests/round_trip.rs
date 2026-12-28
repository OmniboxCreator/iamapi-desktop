//! Value -> modèle -> Value : rien de perdu, clés dans l'ordre de Bruno.
//!
//! Les exemples suivent l'ordre des fonctions `stringify*` et `toOpenCollection*` de Bruno 4.4.0
//! (`packages/bruno-filestore/src/formats/yml`), pas celui du modèle.

use super::*;

/// Compare le texte, pas les objets : l'égalité de `Value` ignore l'ordre des clés.
#[track_caller]
fn same(written: &Value, source: &Value) {
    assert_eq!(written.to_string(), source.to_string());
}

#[track_caller]
fn round_trip(source: &Value) {
    same(&request(source).to_value(), source);
}

#[test]
fn http_request() {
    round_trip(&full_http());
}

#[test]
fn collection_file() {
    let source = full_collection();
    let parsed = OpenCollection::from_value(&source);
    assert_eq!(issues(&parsed.issues), Vec::<String>::new());
    same(&parsed.value.to_value(), &source);
}

#[test]
fn environment_file() {
    let source = full_environment();
    let parsed = Environment::from_value(&source);
    assert_eq!(issues(&parsed.issues), Vec::<String>::new());
    same(&parsed.value.to_value(), &source);
}

#[test]
fn folder_file() {
    let source = json!({
        "info": {"name": "Clients", "type": "folder", "seq": 2, "tags": ["a"]},
        "request": {
            "auth": "inherit",
            "actions": [{
                "type": "set-variable",
                "selector": {"expression": "res.body.id", "method": "jsonq"},
                "variable": {"name": "id", "scope": "folder"}
            }]
        },
        "docs": "texte"
    });
    let parsed = Folder::from_value(&source);
    assert_eq!(issues(&parsed.issues), Vec::<String>::new());
    same(&parsed.value.to_value(), &source);
}

#[test]
fn graphql_request() {
    for body in [
        json!({"query": "{ a }", "variables": "{}"}),
        json!([{"title": "A", "selected": true, "body": {"query": "{ a }"}}]),
    ] {
        round_trip(&json!({
            "info": {"name": "Q", "type": "graphql", "seq": 1},
            "graphql": {
                "method": "POST", "url": "/graphql",
                "headers": [{"name": "A", "value": "b"}],
                "params": [{"name": "p", "value": "1", "type": "query"}],
                "body": body, "auth": "inherit"
            },
            "settings": {"encodeUrl": true, "timeout": 0}
        }));
    }
}

#[test]
fn grpc_request() {
    for message in [
        json!("{}"),
        json!([{"title": "m1", "message": "{}"}, {"title": "m2", "message": "[]"}]),
    ] {
        round_trip(&json!({
            "info": {"name": "G", "type": "grpc"},
            "grpc": {
                "url": "grpc://localhost:50051", "method": "/pkg.Service/Method",
                "methodType": "bidi-streaming", "protoFilePath": "a.proto",
                "metadata": [{"name": "k", "value": "v"}],
                "message": message, "auth": "none"
            },
            "runtime": {"scripts": [{"type": "grpc:before-message-send", "code": "x"}]}
        }));
    }
}

#[test]
fn websocket_request() {
    for message in [
        json!({"type": "json", "data": "{}"}),
        json!([{"title": "m", "selected": true, "message": {"type": "binary", "data": "AA=="}}]),
    ] {
        round_trip(&json!({
            "info": {"name": "W", "type": "websocket"},
            "websocket": {"url": "ws://localhost", "headers": [{"name": "A", "value": "b"}], "message": message},
            "settings": {"timeout": 5, "keepAliveInterval": "inherit"}
        }));
    }
}

#[test]
fn script_and_app_files() {
    round_trip(&json!({"type": "script", "script": "x()"}));
    round_trip(&json!({"info": {"name": "A", "type": "app", "seq": 3}, "code": "<p>"}));
}

#[test]
fn every_body_kind() {
    for body in [
        json!({"type": "text", "data": "x"}),
        json!({"type": "xml", "data": "<x/>"}),
        json!({"type": "sparql", "data": "SELECT"}),
        json!({"type": "form-urlencoded", "data": [
            {"name": "a", "value": "1"}, {"name": "b", "value": "2", "description": "d", "disabled": true}
        ]}),
        json!({"type": "multipart-form", "data": [
            {"name": "t", "type": "text", "value": "v", "contentType": "text/plain"},
            {"name": "f", "type": "file", "value": ["a.txt", "b.txt"],
             "contentType": "text/plain", "description": "d", "disabled": true},
            // Bruno parcourt toujours une liste, même pour un fichier ou aucun.
            {"name": "un", "type": "file", "value": ["a.txt"]},
            {"name": "aucun", "type": "file", "value": [], "contentType": "text/plain"}
        ]}),
        json!({"type": "file", "data": [
            {"filePath": "a.bin", "contentType": "", "selected": true, "description": "d"},
            {"filePath": "b.bin", "contentType": "image/png", "selected": false}
        ]}),
        json!([
            {"title": "A", "body": {"type": "json", "data": "1"}},
            {"title": "B", "selected": true, "body": {"type": "text", "data": "2"}}
        ]),
        json!({"type": "protobuf", "data": {"futur": true}}),
    ] {
        round_trip(&json!({"info": {"type": "http"}, "http": {"url": "/", "body": body}}));
    }
}

#[test]
fn every_auth_kind() {
    for auth in [
        json!("inherit"),
        json!("none"),
        json!({"type": "awsv4", "accessKeyId": "a", "secretAccessKey": "b", "sessionToken": "c",
               "service": "d", "region": "e", "profileName": "f"}),
        json!({"type": "wsse", "username": "u", "password": "p"}),
        json!({"type": "digest", "username": "u", "password": "p"}),
        json!({"type": "ntlm", "username": "u", "password": "p", "domain": "d"}),
        json!({"type": "apikey", "key": "k", "value": "v", "placement": "query"}),
        json!({"type": "oauth1", "consumerKey": "a", "consumerSecret": "b", "accessToken": "c",
               "accessTokenSecret": "d", "callbackUrl": "oob", "verifier": "e",
               "signatureMethod": "RSA-SHA256", "privateKey": {"type": "file", "value": "k.pem"},
               "timestamp": "1", "nonce": "2", "version": "1.0", "realm": "r",
               "placement": "body", "includeBodyHash": false}),
        json!({"type": "akamai-edgegrid", "accessToken": "a", "clientToken": "b",
               "clientSecret": "c", "nonce": "d", "timestamp": "e", "baseURL": "https://f",
               "headersToSign": "X-Un,X-Deux", "maxBodySize": 2048}),
        json!({"type": "futur", "jeton": "a", "liste": ["X"]}),
    ] {
        round_trip(&json!({"info": {"type": "http"}, "http": {"url": "/", "auth": auth}}));
    }
}

/// Champs et ordre des fonctions `build*Flow` de `auth-oauth2.ts`. Seul `authorization_code` écrit
/// `additionalParameters` avant `scope` et `state`.
#[test]
fn every_oauth2_flow() {
    let token =
        json!({"id": "credentials", "placement": {"header": "Bearer"}, "source": "id_token"});
    let settings = json!({"autoFetchToken": true, "autoRefreshToken": false});
    let credentials =
        json!({"clientId": "i", "clientSecret": "s", "placement": "basic_auth_header"});
    let more = |key: &str| json!({key: [{"name": "a", "placement": "query", "value": "1"}]});
    for auth in [
        json!({
            "type": "oauth2", "flow": "client_credentials",
            "accessTokenUrl": "b", "refreshTokenUrl": "c", "credentials": credentials,
            "scope": "s", "additionalParameters": more("accessTokenRequest"),
            "tokenConfig": token, "settings": settings
        }),
        json!({
            "type": "oauth2", "flow": "resource_owner_password_credentials",
            "accessTokenUrl": "b", "refreshTokenUrl": "c", "credentials": credentials,
            "resourceOwner": {"username": "u", "password": "p"},
            "scope": "s", "additionalParameters": more("refreshTokenRequest"),
            "tokenConfig": token, "settings": settings
        }),
        json!({
            "type": "oauth2", "flow": "authorization_code",
            "authorizationUrl": "a", "accessTokenUrl": "b", "refreshTokenUrl": "c", "callbackUrl": "d",
            "credentials": credentials, "additionalParameters": more("authorizationRequest"),
            "scope": "s", "state": "t", "pkce": {"method": "S256", "disabled": true},
            "tokenConfig": token, "settings": settings
        }),
        json!({
            "type": "oauth2", "flow": "implicit",
            "authorizationUrl": "a", "callbackUrl": "d", "credentials": {"clientId": "i"},
            "scope": "s", "state": "t", "additionalParameters": more("authorizationRequest"),
            "tokenConfig": token, "settings": settings
        }),
    ] {
        round_trip(&json!({"info": {"type": "http"}, "http": {"url": "/", "auth": auth}}));
    }
}

/// Le texte attendu est littéral : sans l'option `preserve_order` de `serde_json`, un `json!` serait
/// trié comme le résultat et la comparaison ne verrait rien.
#[test]
fn a_new_request_is_ordered_and_omits_what_is_absent() {
    let new = Request {
        info: Info {
            name: Some("Liste".into()),
            seq: Some(1000),
            ..Info::default()
        },
        details: Details::Http(Http {
            url: Some("/users".into()),
            ..Http::default()
        }),
        runtime: Runtime {
            scripts: vec![Script {
                kind: Some(ScriptType::Tests),
                disabled: false,
                code: "t()".into(),
            }],
            ..Runtime::default()
        },
        settings: Settings {
            timeout: Some(Setting::Value(0)),
            ..Settings::default()
        },
        docs: Some(Description {
            content: "d".into(),
            kind: None,
        }),
        ..Request::default()
    };
    let expected = concat!(
        r#"{"info":{"name":"Liste","type":"http","seq":1000},"http":{"url":"/users"},"#,
        r#""runtime":{"scripts":[{"type":"tests","code":"t()"}]},"settings":{"timeout":0},"docs":"d"}"#
    );
    assert_eq!(new.to_value().to_string(), expected);
}

#[test]
fn a_new_folder_carries_its_type() {
    let info = Info {
        name: Some("Clients".into()),
        ..Info::default()
    };
    let new = Folder {
        info,
        ..Folder::default()
    };
    same(
        &new.to_value(),
        &json!({"info": {"name": "Clients", "type": "folder"}}),
    );
}

/// Oublier `details` ne doit pas écrire un fichier vide.
#[test]
fn a_new_request_is_http_unless_told_otherwise() {
    let info = Info {
        name: Some("Nouvelle".into()),
        ..Info::default()
    };
    let new = Request {
        info,
        ..Request::default()
    };
    assert_eq!(new.kind(), "http");
    same(
        &new.to_value(),
        &json!({"info": {"name": "Nouvelle", "type": "http"}}),
    );
}

#[test]
fn a_change_of_identity_is_written_even_for_an_unknown_type() {
    let mut source = json!({
        "info": {"type": "mqtt", "name": "a", "futur": 1, "seq": 2},
        "mqtt": {"url": "mqtt://x"}
    });
    let mut request = request(&source);
    request.info.name = Some("b".into());
    source["info"]["name"] = json!("b");
    same(&request.to_value(), &source);

    request.info.seq = None;
    let info = json!({"type": "mqtt", "name": "b", "futur": 1});
    assert_eq!(request.to_value()["info"], info);

    let mut request = Request::from_value(&json!({"rien": 1})).value;
    request.info.name = Some("b".into());
    same(
        &request.to_value(),
        &json!({"rien": 1, "info": {"name": "b"}}),
    );
}
