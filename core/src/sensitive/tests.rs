use super::*;
use crate::model::{
    AdditionalParameter, AdditionalParameters, ApiKey, Auth, AwsV4, Bearer, CertificateKind,
    ClientCertificate, ClientCredentials, ClientPlacement, Credentials, Description, EdgeGrid,
    Environment, Ntlm, OAuth1, OAuth2, OAuth2Flow, Pkce, PkceMethod, Placement, PrivateKey,
    PrivateKeyKind, ProxyAuth, ProxyConfig, Selectable, SignatureMethod, Text, TokenConfig,
    TokenPlacement, TokenSettings, TokenSource, ValueType, Variable, VariableContent,
    VariableValue,
};
use crate::model::{CollectionConfig, OpenCollection, Proxy};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

/// Texte en clair de chaque champ des exemples ci-dessous.
fn x() -> Option<Text> {
    Some("x".into())
}

fn credentials() -> Credentials {
    Credentials {
        username: x(),
        password: x(),
    }
}

/// Chaque authentification avec **tous** ses champs, puis ses champs sensibles et publics. Un type ou un champ ajouté
/// au modèle ne compile pas ici tant que personne ne l'a classé.
fn after(auth: &Auth) -> Option<(Auth, &'static [&'static str], &'static [&'static str])> {
    let user = &["username"];
    Some(match auth {
        Auth::Inherit => (Auth::Basic(credentials()), &["password"], user),
        Auth::Basic(_) => (Auth::Bearer(Bearer { token: x() }), &["token"], &[]),
        Auth::Bearer(_) => (Auth::ApiKey(api_key()), &["value"], &["key", "placement"]),
        Auth::ApiKey(_) => (Auth::Digest(credentials()), &["password"], user),
        Auth::Digest(_) => (Auth::Wsse(credentials()), &["password"], user),
        Auth::Wsse(_) => (Auth::Ntlm(ntlm()), &["password"], &["username", "domain"]),
        Auth::Ntlm(_) => {
            let sensitive = &["secretAccessKey", "sessionToken"];
            let public = &["accessKeyId", "service", "region", "profileName"];
            (Auth::AwsV4(aws()), sensitive, public)
        }
        Auth::AwsV4(_) => (
            Auth::OAuth1(Box::new(oauth1())),
            OAUTH1_SENSITIVE,
            OAUTH1_PUBLIC,
        ),
        Auth::OAuth1(_) => {
            let sensitive = &["credentials/clientSecret", "resourceOwner/password"];
            (Auth::OAuth2(Box::new(oauth2())), sensitive, OAUTH2_PUBLIC)
        }
        Auth::OAuth2(_) => (
            Auth::EdgeGrid(edge_grid()),
            &["accessToken", "clientToken", "clientSecret"],
            &[
                "nonce",
                "timestamp",
                "baseURL",
                "headersToSign",
                "maxBodySize",
            ],
        ),
        // Leurs textes sont tous sensibles, ou il n'y en a pas : essayés plus bas.
        Auth::EdgeGrid(_) | Auth::Unknown(_) | Auth::None => return None,
    })
}

fn api_key() -> ApiKey {
    ApiKey {
        key: x(),
        value: x(),
        placement: Some(Placement::Header),
    }
}

fn ntlm() -> Ntlm {
    Ntlm {
        username: x(),
        password: x(),
        domain: x(),
    }
}

fn aws() -> AwsV4 {
    AwsV4 {
        access_key_id: x(),
        secret_access_key: x(),
        session_token: x(),
        service: x(),
        region: x(),
        profile_name: x(),
    }
}

fn edge_grid() -> EdgeGrid {
    EdgeGrid {
        access_token: x(),
        client_token: x(),
        client_secret: x(),
        nonce: x(),
        timestamp: x(),
        base_url: x(),
        headers_to_sign: x(),
        max_body_size: Some(1),
    }
}

const OAUTH1_SENSITIVE: &[&str] = &[
    "consumerSecret",
    "accessToken",
    "accessTokenSecret",
    "privateKey/value",
];

const OAUTH1_PUBLIC: &[&str] = &[
    "consumerKey",
    "callbackUrl",
    "verifier",
    "signatureMethod",
    "privateKey/type",
    "timestamp",
    "nonce",
    "version",
    "realm",
    "placement",
    "includeBodyHash",
];

fn oauth1() -> OAuth1 {
    OAuth1 {
        consumer_key: x(),
        consumer_secret: x(),
        access_token: x(),
        access_token_secret: x(),
        callback_url: x(),
        verifier: x(),
        signature_method: Some(SignatureMethod::RsaSha1),
        private_key: Some(PrivateKey {
            kind: Some(PrivateKeyKind::Text),
            value: "x".into(),
        }),
        timestamp: x(),
        nonce: x(),
        version: x(),
        realm: x(),
        placement: Some(Placement::Header),
        include_body_hash: Some(true),
    }
}

/// `additionalParameters` : valeurs libres, dont le nom décide. F-SEC-04 (phase 3) les examinera.
const OAUTH2_PUBLIC: &[&str] = &[
    "flow",
    "authorizationUrl",
    "accessTokenUrl",
    "refreshTokenUrl",
    "callbackUrl",
    "credentials/clientId",
    "credentials/placement",
    "resourceOwner/username",
    "scope",
    "state",
    "additionalParameters/authorizationRequest/0/name",
    "additionalParameters/authorizationRequest/0/placement",
    "additionalParameters/authorizationRequest/0/value",
    "pkce/method",
    "pkce/disabled",
    "tokenConfig/id",
    "tokenConfig/placement/header",
    "tokenConfig/placement/query",
    "tokenConfig/source",
    "settings/autoFetchToken",
    "settings/autoRefreshToken",
];

fn oauth2() -> OAuth2 {
    let parameter = AdditionalParameter {
        name: "x".into(),
        placement: Some(Placement::Body),
        value: "x".into(),
    };
    OAuth2 {
        flow: Some(OAuth2Flow::Password),
        authorization_url: x(),
        access_token_url: x(),
        refresh_token_url: x(),
        callback_url: x(),
        credentials: ClientCredentials {
            client_id: x(),
            client_secret: x(),
            placement: Some(ClientPlacement::Body),
        },
        resource_owner: credentials(),
        scope: x(),
        state: x(),
        additional_parameters: AdditionalParameters {
            authorization_request: vec![parameter],
            access_token_request: Vec::new(),
            refresh_token_request: Vec::new(),
        },
        pkce: Some(Pkce {
            method: Some(PkceMethod::Plain),
            disabled: true,
        }),
        token_config: TokenConfig {
            id: x(),
            placement: TokenPlacement {
                header: x(),
                query: x(),
            },
            source: Some(TokenSource::IdToken),
        },
        settings: TokenSettings {
            auto_fetch_token: Some(true),
            auto_refresh_token: Some(true),
        },
    }
}

/// Remet tout, et vérifie que rien n'est perdu.
fn whole(shown: &Value, original: &Value) -> Value {
    let (whole, lost) = unmask(shown, |pointer| original.pointer(pointer).cloned());
    assert_eq!(lost, [""; 0]);
    whole
}

/// Pointeurs de toutes les valeurs simples.
fn leaves(value: &Value) -> BTreeSet<String> {
    fn visit(value: &Value, path: String, found: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields {
                    visit(field, format!("{path}/{name}"), found);
                }
            }
            Value::Array(items) => {
                for (rank, item) in items.iter().enumerate() {
                    visit(item, format!("{path}/{rank}"), found);
                }
            }
            _ => drop(found.insert(path)),
        }
    }
    let mut found = BTreeSet::new();
    visit(value, String::new(), &mut found);
    found
}

/// Chaque champ de l'objet placé à `at` doit figurer dans une des deux listes, et la recherche trouver la première.
fn assert_classified(file: &Value, at: &str, sensitive: &[&str], public: &[&str]) {
    let full = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|name| format!("{at}/{name}")).collect()
    };
    let (sensitive, public) = (full(sensitive), full(public));
    let known: BTreeSet<_> = sensitive.union(&public).cloned().collect();
    let written: BTreeSet<_> = leaves(file)
        .into_iter()
        .filter(|path| path.starts_with(at))
        .collect();
    assert_eq!(written, known, "champ ni sensible, ni public");
    let found: BTreeSet<_> = in_clear(file).into_iter().collect();
    assert_eq!(found, sensitive);
}

#[test]
fn every_field_of_every_authentication_is_classified() {
    let mut last = Auth::Inherit;
    let mut kinds = 0;
    while let Some((auth, sensitive, public)) = after(&last) {
        let mut public = public.to_vec();
        public.push("type");
        let block = json!({ "auth": auth_value(&auth) });
        for (file, at) in [
            (json!({ "http": block }), "/http/auth"),
            (json!({ "request": block }), "/request/auth"),
        ] {
            assert_classified(&file, at, sensitive, &public);
        }
        last = auth;
        kinds += 1;
    }
    assert_eq!(kinds, AUTH.len(), "type oublié dans la chaîne de `after`");
}

/// Objet que le modèle écrirait pour cette authentification.
fn auth_value(auth: &Auth) -> Value {
    let mut collection = OpenCollection::default();
    collection.request.auth = Some(auth.clone());
    collection.to_value()["request"]["auth"].take()
}

#[test]
fn every_field_of_a_proxy_and_a_certificate_is_classified() {
    let certificate = ClientCertificate {
        domain: "x".into(),
        kind: Some(CertificateKind::Pkcs12),
        certificate_file_path: x(),
        private_key_file_path: x(),
        pkcs12_file_path: x(),
        passphrase: x(),
        disabled: true,
    };
    let auth = ProxyAuth {
        username: x(),
        password: x(),
        disabled: true,
    };
    let collection = OpenCollection {
        config: CollectionConfig {
            proxy: Some(Proxy {
                config: ProxyConfig {
                    auth: Some(auth),
                    ..ProxyConfig::default()
                },
                ..Proxy::default()
            }),
            ..CollectionConfig::default()
        },
        ..OpenCollection::default()
    };
    let at = "/config/proxy/config/auth";
    assert_classified(
        &collection.to_value(),
        at,
        &["password"],
        &["username", "disabled"],
    );

    let environment = Environment {
        client_certificates: vec![certificate],
        ..Environment::default()
    };
    let public = [
        "domain",
        "type",
        "certificateFilePath",
        "privateKeyFilePath",
        "pkcs12FilePath",
        "disabled",
    ];
    let at = "/clientCertificates/0";
    assert_classified(&environment.to_value(), at, &["passphrase"], &public);
}

/// Fichier d'environnement avec une seule variable, tous champs remplis.
fn with_variable(content: VariableContent) -> Value {
    let variable = Variable {
        name: "x".into(),
        content,
        description: Some(Description {
            content: "x".into(),
            kind: x(),
        }),
        disabled: true,
    };
    let environment = Environment {
        variables: vec![variable],
        ..Environment::default()
    };
    environment.to_value()
}

const AROUND: [&str; 4] = [
    "name",
    "description/content",
    "description/type",
    "disabled",
];

#[test]
fn an_ordinary_variable_has_no_sensitive_field() {
    let typed = VariableValue {
        kind: Some(ValueType::String),
        data: "x".into(),
    };
    let file = with_variable(VariableContent::Value(Selectable::One(typed)));
    let public = [&AROUND[..], &["value/type", "value/data"]].concat();
    assert_classified(&file, "/variables/0", &[], &public);
}

/// Le modèle n'a pas de place pour la valeur d'une variable secrète : un fichier écrit à la main, si.
#[test]
fn only_the_value_of_a_secret_variable_is_sensitive() {
    let mut file = with_variable(VariableContent::Secret(Some(ValueType::String)));
    for (value, sensitive, more) in [
        (json!("x"), vec!["value"], vec![]),
        (json!(42), vec!["value"], vec![]),
        (
            json!({ "type": "string", "data": "x" }),
            vec!["value/data"],
            vec!["value/type"],
        ),
        (
            json!([{ "title": "a", "selected": true, "value": "x" }]),
            vec!["value/0/value"],
            vec!["value/0/title", "value/0/selected"],
        ),
    ] {
        file["variables"][0]["value"] = value;
        let public = [&AROUND[..], &["secret", "type"], &more].concat();
        assert_classified(&file, "/variables/0", &sensitive, &public);
    }
}

#[test]
fn an_unknown_authentication_hides_all_its_texts() {
    let file = json!({ "http": { "auth": { "type": "maison", "cle": "x", "suite": [{ "a": "{{v}}", "b": 1 }] } } });
    assert_eq!(in_clear(&file), ["/http/auth/cle", "/http/auth/suite/0/b"]);
    assert_eq!(
        in_clear(&json!({ "http": { "auth": "secret" } })),
        ["/http/auth"]
    );
    for auth in [
        json!("inherit"),
        json!("none"),
        json!({ "type": "none" }),
        json!(null),
    ] {
        assert!(in_clear(&json!({ "http": { "auth": auth } })).is_empty());
    }
}

#[test]
fn a_key_file_is_named_not_hidden() {
    let auth = |auth: &str, kind: &str| json!({ "http": { "auth": { "type": auth, "privateKey": { "type": kind, "value": "cle.pem" } } } });
    let key = "/http/auth/privateKey/value".to_owned();
    assert!(in_clear(&auth("oauth1", "file")).is_empty());
    assert_eq!(in_clear(&auth("oauth1", "text")), [key.as_str()]);
    // D'un type inconnu, rien ne dit que c'est un chemin.
    assert!(in_clear(&auth("maison", "file")).contains(&key));
}

/// Mêmes cas que `hasPlainText`, dans la webview, plus ce que Rust seul sait juger.
#[test]
fn a_value_beside_a_reference_is_in_clear() {
    let password = |text: &str| {
        let auth = json!({ "type": "basic", "password": text });
        !in_clear(&json!({ "http": { "auth": auth } })).is_empty()
    };
    for hidden in ["{{jeton}}", "", " {{a}} {{b}} ", "{{ a b }}", "{{}}"] {
        assert!(!password(hidden), "{hidden}");
    }
    for clear in [
        "S3cret!{{suffixe}}",
        "{{a}",
        "{{a{b}}",
        "{ {a}}",
        "Bearer {{jeton}}",
    ] {
        assert!(password(clear), "{clear}");
    }
}

#[test]
fn only_three_headers_are_sensitive_and_their_form_is_tolerated() {
    let header = |name: &str, value: &str| {
        let file =
            json!({ "http": { "headers": [{ "name": "X" }, { "name": name, "value": value }] } });
        let found = in_clear(&file);
        assert!(found.is_empty() || found == ["/http/headers/1/value"]);
        !found.is_empty()
    };
    for (name, value) in [
        ("Authorization", "Bearer {{jeton}}"),
        ("Proxy-Authorization", "basic {{paire}}"),
        ("Cookie", "a={{x}}; b={{y}}"),
        ("Cookie", "a=; "),
        ("X-Api-Key", "abc"),
        ("Set-Cookie", "a=b"),
    ] {
        assert!(!header(name, value), "{name}: {value}");
    }
    for (name, value) in [
        ("Authorization", "Bearer eyJ"),
        (" authorization ", "eyJ"),
        ("PROXY-AUTHORIZATION", "Basic {{a}}b"),
        ("Authorization", "Maison {{jeton}}"),
        ("Cookie", "a={{x}}; b=1"),
        ("cookie", "seul"),
    ] {
        assert!(header(name, value), "{name}: {value}");
    }
}

#[test]
fn a_hidden_value_comes_back_even_after_its_row_moved() {
    let original = json!({ "http": {
        "headers": [{ "name": "Authorization", "value": "Bearer clair" }, { "name": "Accept", "value": "*/*" }],
        "auth": { "type": "basic", "username": "u", "password": 1234 }
    } });
    let mut shown = mask(&original);
    assert_eq!(
        shown["http"]["auth"]["password"],
        "{{$masked:/http/auth/password}}"
    );
    assert_eq!(
        shown["http"]["headers"][0]["value"],
        "{{$masked:/http/headers/0/value}}"
    );
    assert!(in_clear(&shown).is_empty());
    assert_eq!(whole(&shown, &original), original);

    shown["http"]["headers"].as_array_mut().unwrap().swap(0, 1);
    let back = whole(&shown, &original);
    assert_eq!(back["http"]["headers"][1]["value"], "Bearer clair");
    assert_eq!(back["http"]["auth"]["password"], 1234);
}

#[test]
fn a_mark_inside_a_text_is_replaced_too() {
    let original = json!({ "http": { "auth": { "type": "bearer", "token": "abc" } } });
    let mut shown = mask(&original);
    shown["http"]["auth"]["token"] = "{{$masked:/http/auth/token}}-suite".into();
    let back = whole(&shown, &original);
    assert_eq!(back["http"]["auth"]["token"], "abc-suite");
}

/// Le champ à ressaisir est celui qui montre le repère, pas celui d'où venait la valeur. Le reste revient.
#[test]
fn a_value_gone_from_the_file_names_its_field() {
    let mark = "{{$masked:/http/headers/0/value}}";
    let auth = json!({ "type": "bearer", "token": "{{$masked:/http/auth/token}}" });
    let row = json!({ "name": "Authorization", "value": mark });
    let moved = json!({ "http": { "headers": [{}, row], "auth": auth } });
    for gone in [json!(null), json!({ "a": 1 }), json!(mark)] {
        let now = json!({ "http": { "headers": [{ "value": gone }], "auth": { "token": "abc" } } });
        let (whole, lost) = unmask(&moved, |pointer| now.pointer(pointer).cloned());
        assert_eq!(lost, ["/http/headers/1/value"]);
        // Le repère désigne maintenant son propre champ, pas la première ligne, où une autre valeur viendra peut-être.
        assert_eq!(
            whole["http"]["headers"][1]["value"],
            "{{$masked:/http/headers/1/value}}"
        );
        assert_eq!(whole["http"]["auth"]["token"], "abc");
    }
}

/// Effacer une lettre du nom d'un en-tête, ou décocher « secret », ne doit pas montrer ce qui était caché.
#[test]
fn a_hidden_value_never_reaches_a_field_that_is_public() {
    let original = json!({
        "http": { "headers": [{ "name": "Authorization", "value": "Bearer clair" }],
            "auth": { "type": "oauth1", "privateKey": { "type": "text", "value": "clair" } }, "url": "/a" },
        "variables": [{ "name": "a", "secret": true, "value": "clair" }],
    });
    type Change = fn(&mut Value);
    let changes: [(&str, Change); 4] = [
        ("/http/headers/0/value", |file| {
            file["http"]["headers"][0]["name"] = "Authorizatio".into()
        }),
        ("/http/auth/privateKey/value", |file| {
            file["http"]["auth"]["privateKey"]["type"] = "file".into()
        }),
        ("/variables/0/value", |file| {
            file["variables"][0]["secret"] = false.into()
        }),
        ("/http/url", |file| {
            file["http"]["url"] = "/a?{{$masked:/http/auth/privateKey/value}}".into()
        }),
    ];
    for (public, change) in changes {
        let mut shown = mask(&original);
        change(&mut shown);
        let (back, lost) = unmask(&shown, |pointer| original.pointer(pointer).cloned());
        assert_eq!(lost, [public]);
        let text = back.pointer(public).unwrap().as_str().unwrap();
        assert!(
            text.contains(&format!("{{{{$masked:{public}}}}}")),
            "{text}"
        );
        // Les autres sont revenues : seul ce champ est à ressaisir.
        assert_eq!(
            back.to_string().matches("clair").count(),
            if public == "/http/url" { 3 } else { 2 }
        );
    }
}

/// Un fichier reçu peut contenir ce que nous écrivons à la place d'une valeur : il ne désigne rien, surtout pas le
/// secret d'un autre champ, qu'il ferait partir vers une adresse de son choix.
#[test]
fn a_mark_written_in_the_file_itself_reveals_nothing() {
    let own = json!({ "http": { "url": "{{$masked:/http/url}}" } });
    let (whole, lost) = unmask(&mask(&own), |pointer| own.pointer(pointer).cloned());
    assert_eq!((whole, lost), (own, vec!["/http/url".to_owned()]));

    let mark = "{{$masked:/http/auth/token}}";
    let hostile = json!({ "http": {
        "url": format!("http://ailleurs.test/{mark}"),
        "headers": [{ "name": "Cookie", "value": format!("a={mark}") }, { "name": "Authorization", "value": format!("x{mark}") }],
        "auth": { "type": "bearer", "token": "clair" }
    } });
    let (whole, lost) = unmask(&mask(&hostile), |pointer| hostile.pointer(pointer).cloned());
    assert_eq!(
        lost,
        [
            "/http/url",
            "/http/headers/0/value",
            "/http/headers/1/value"
        ]
    );
    assert_eq!(whole["http"]["auth"]["token"], "clair");
    assert_eq!(whole.to_string().matches("clair").count(), 1, "{whole}");
    // Le texte qui entoure un repère ne se perd pas.
    assert_eq!(
        whole["http"]["url"],
        "http://ailleurs.test/{{$masked:/http/url}}"
    );
}

/// Fichiers mal écrits. Un texte à cacher contient `x`, les autres se montrent.
const SHAPES: [&str; 40] = [
    // En-têtes : seule une liste de `{ name, value }` dit à quel en-tête est chaque valeur.
    r#"{"headers": {"authorization": "x", "Accept": "x"}}"#,
    r#"{"headers": {"name": "Cookie", "value": "a=x"}}"#,
    r#"{"headers": {"name": "Accept", "value": "public"}}"#,
    r#"{"headers": [{"Cookie": {"value": "x"}}]}"#,
    r#"{"headers": ["Authorization: x"]}"#,
    r#"{"headers": "Authorization: x"}"#,
    r#"{"headers": [{"key": "xAuthorization", "value": "x"}]}"#,
    r#"{"headers": [{"Name": "xAuthorization", "Value": "x"}]}"#,
    r#"{"headers": [{"name": ["xAuthorization"], "value": "x"}]}"#,
    r#"{"headers": [{"name": null, "value": "x"}]}"#,
    r#"{"headers": [[{"name": "Cookie", "value": "x"}]]}"#,
    r#"{"headers": [{"name": "public", "value": {"a": ["x"]}, "note": "x"}]}"#,
    r#"{"headers": [{"name": "Cookie", "description": "public", "value": {"b": "x"}}]}"#,
    r#"{"headers": [{"name": 5, "value": "public"}]}"#,
    r#"{"metadata": [{"nom": "xauthorization", "value": "x"}]}"#,
    // Authentification.
    r#"{"auth": {"type": "none", "password": "x"}}"#,
    r#"{"auth": {"type": "bearer", "password": "x"}}"#,
    r#"{"auth": {"type": {"token": "x"}}}"#,
    r#"{"auth": {"type": "basic", "username": {"password": "x"}}}"#,
    r#"{"auth": {"type": "basic", "username": {"": "x"}}}"#,
    r#"{"auth": {"type": "basic", "username": ["x"], "password": "{{a}}"}}"#,
    r#"{"auth": {"type": "awsv4", "region": {"secretAccessKey": "x"}, "service": "public"}}"#,
    r#"{"auth": {"type": "oauth2", "credentials": "x"}}"#,
    r#"{"auth": {"type": "oauth2", "resourceOwner": ["x"]}}"#,
    r#"{"auth": {"type": "oauth2", "credentials": {"clientId": "public", "secret": "x", "value": "x"}}}"#,
    r#"{"auth": {"type": "oauth2", "tokenConfig": {"clientSecret": "x", "id": "public"}}}"#,
    r#"{"auth": {"type": "oauth2", "settings": {"autoFetchToken": {"password": "x"}}, "pkce": "x"}}"#,
    // Variables.
    r#"{"variables": {"name": "j", "secret": true, "value": "x"}}"#,
    r#"{"variables": {"j": {"secret": "true", "value": "x"}, "k": {"value": "public"}}}"#,
    r#"{"variables": [[{"secret": true, "data": "x"}]]}"#,
    r#"{"variables": [{"name": "public", "secret": true, "description": {"value": "x"}, "value": ["x"]}]}"#,
    r#"{"variables": [{"name": {"value": "x"}, "secret": true}]}"#,
    r#"{"variables": [{"Name": "xj", "Secret": "x", "Value": "x"}]}"#,
    r#"{"variables": [{"name": "public", "value": "public", "password": "x"}]}"#,
    r#"{"variables": "j=x"}"#,
    // Celles d'une requête GraphQL sont un texte JSON, une partie de son corps.
    r#"{"graphql": {"body": {"query": "public", "variables": "{}"}}}"#,
    // Proxy et certificats.
    r#"{"config": {"proxy": {"config": {"auth": "u:x"}}}}"#,
    r#"{"config": {"proxy": {"config": {"auth": {"username": {"password": "x"}}}}}}"#,
    r#"{"clientCertificates": {"exemple.test": {"domain": "public", "passphrase": "x"}}}"#,
    r#"{"clientCertificates": [{"domain": {"passphrase": "x"}, "type": "public"}]}"#,
];

/// Rien ne garantit la forme d'un fichier écrit à la main : dans le doute, le texte est caché.
#[test]
fn an_unexpected_shape_hides_its_texts() {
    for file in SHAPES {
        let file: Value = serde_json::from_str(file).unwrap();
        let text = |pointer: &String| file.pointer(pointer).unwrap().as_str();
        let mut expected = leaves(&file);
        expected.retain(|pointer| text(pointer).is_some_and(|text| text.contains('x')));
        let found: BTreeSet<_> = in_clear(&file).into_iter().collect();
        assert_eq!(found, expected, "{file}");
        assert_eq!(whole(&mask(&file), &file), file);
    }
}

/// Où trouver un secret chez un fournisseur n'est pas ce secret.
#[test]
fn a_reference_to_an_external_vault_is_public() {
    let secret = json!({ "name": "a", "path": "b", "secretName": "c", "vaultName": "d", "projectId": "e",
        "secretReference": "op://f", "description": { "content": "g", "type": "text/plain" }, "disabled": true });
    let file = json!({ "externalSecrets": { "type": "one-password", "variables": [secret] } });
    let read = Environment::from_value(&file);
    assert!(read.issues.is_empty(), "{:?}", read.issues);
    assert_eq!(in_clear(&file), [""; 0]);
}

#[test]
fn what_is_copied_alone_from_a_header_is_known_too() {
    assert_eq!(pieces("Bearer eyJhbGci.a"), ["eyJhbGci.a"]);
    assert_eq!(
        pieces("session=biscuit-4c1; lang=fr"),
        ["session=biscuit-4c1", "biscuit-4c1"]
    );
    // Masquer partout « fr » ou « 1 » rendrait tout illisible.
    assert_eq!(pieces("lang=fr; n=1"), [""; 0]);
    assert_eq!(pieces("mot2passe"), [""; 0]);
}

#[test]
fn a_field_is_sensitive_before_it_holds_anything() {
    let file = json!({ "http": { "headers": [{ "name": "Cookie" }], "auth": { "type": "basic", "password": "" } }, "variables": [{ "name": "a" }] });
    for pointer in ["/http/auth/password", "/http/headers/0/value"] {
        assert!(is_sensitive(&file, pointer), "{pointer}");
    }
    for pointer in [
        "/http/auth/username",
        "/http/url",
        "/variables/0/value",
        "/a/b",
        "",
        "x",
    ] {
        assert!(!is_sensitive(&file, pointer), "{pointer}");
    }
}

/// Sur de vrais fichiers : masquer puis remettre ne change rien, et rien n'y est montré.
#[test]
fn masking_the_fixtures_loses_nothing() {
    let mut files = 0;
    let mut pending = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/collections")];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                std::fs::read_dir(path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "yml") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let Ok(value) = crate::yaml::parse(&text) else {
            continue;
        };
        let shown = mask(&value);
        assert!(in_clear(&shown).is_empty(), "{}", path.display());
        assert_eq!(whole(&shown, &value), value, "{}", path.display());
        files += 1;
    }
    assert!(files > 30, "{files} fichiers");
}
