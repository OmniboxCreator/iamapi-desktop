//! Ce que l'aperçu annonce d'une signature, et ce qu'il refuse déjà.

use super::*;
use tempfile::TempDir;

const FORM: &str = "application/x-www-form-urlencoded";

fn aws(fields: Value) -> Value {
    let keys = json!({"type": "awsv4", "accessKeyId": "AKIA", "secretAccessKey": "s3cr3t", "service": "sqs"});
    merged(keys, fields)
}

fn oauth1(fields: Value) -> Value {
    merged(json!({"type": "oauth1", "consumerKey": "k"}), fields)
}

fn merged(mut base: Value, fields: Value) -> Value {
    let fields = fields.as_object().unwrap().clone();
    base.as_object_mut().unwrap().extend(fields);
    base
}

fn post(auth: &Value, body: Value) -> Case {
    http(json!({"method": "POST", "auth": auth, "body": body}))
}

/// En-têtes que la signature complétera : nom, valeur annoncée, et s'ils sont à cacher.
fn announced(resolved: &Resolved) -> Vec<(&str, &str, bool)> {
    let headers = resolved.headers.iter();
    let waiting = headers.filter(|one| one.origin == HeaderOrigin::Auth || one.value.is_empty());
    waiting
        .map(|one| (&*one.name, &*one.value, one.sensitive))
        .collect()
}

/// Présents, à leur place, et sans la valeur qu'ils n'ont pas encore.
#[test]
fn the_preview_announces_the_headers_of_the_signature() {
    let edge_grid = json!({"type": "akamai-edgegrid", "accessToken": "a", "clientToken": "b", "clientSecret": "c"});
    let amz = |name, value| (name, value, false);
    let own = |name, value| (name, value, true);
    let aws4 = own("Authorization", "AWS4-HMAC-SHA256");
    for (auth, kind, expected) in [
        (
            json!({"type": "wsse", "username": "ada"}),
            "wsse",
            vec![own("X-WSSE", "UsernameToken")],
        ),
        (
            edge_grid,
            "akamai-edgegrid",
            vec![own("Authorization", "EG1-HMAC-SHA256")],
        ),
        (
            oauth1(json!({})),
            "oauth1",
            vec![own("Authorization", "OAuth")],
        ),
        (oauth1(json!({"placement": "query"})), "oauth1", vec![]),
        (aws(json!({})), "awsv4", vec![aws4, amz("X-Amz-Date", "")]),
        (
            aws(json!({"service": "s3", "sessionToken": " jeton "})),
            "awsv4",
            vec![
                aws4,
                amz("X-Amz-Date", ""),
                own("X-Amz-Security-Token", "jeton"),
                amz("X-Amz-Content-Sha256", ""),
            ],
        ),
        // Le jeton d'un profil n'est lu qu'à l'envoi : rien ne dit s'il y en a un.
        (
            aws(
                json!({"profileName": "atelier", "accessKeyId": "", "secretAccessKey": "", "sessionToken": "x"}),
            ),
            "awsv4",
            vec![aws4, amz("X-Amz-Date", "")],
        ),
    ] {
        let resolved = http(json!({"auth": auth})).ok();

        assert_eq!(announced(&resolved), expected, "{auth}");
        assert!(resolved.signing.is_some());
        assert_eq!(resolved.auth.unwrap().kind, kind);
        assert_eq!(resolved.url, "http://h/x");
    }
    // Pas une signature.
    assert!(get("http://h/x").ok().signing.is_none());
}

#[test]
fn what_the_user_writes_is_kept_except_the_authentication() {
    let written = json!([
        {"name": "x-amz-date", "value": "20150830T123600Z"},
        {"name": "X-Amz-Content-Sha256", "value": "UNSIGNED-PAYLOAD"},
        {"name": "authorization", "value": "Basic écrit"},
    ]);
    let auth = aws(json!({"service": "s3"}));
    let resolved = http(json!({"auth": auth, "headers": written})).ok();

    assert_eq!(resolved.values("X-Amz-Date"), ["20150830T123600Z"]);
    assert_eq!(
        resolved.values("X-Amz-Content-Sha256"),
        ["UNSIGNED-PAYLOAD"]
    );
    assert_eq!(resolved.values("Authorization"), ["AWS4-HMAC-SHA256"]);
}

/// La signature entre dans le formulaire : sa taille n'est pas encore connue.
#[test]
fn oauth1_in_the_body_leaves_the_length_open() {
    let auth = oauth1(json!({"placement": "body"}));
    let form = json!({"type": "form-urlencoded", "data": [{"name": "a", "value": "1"}]});
    let written = json!({"name": "Content-Length", "value": "9"});
    let waiting = vec![("Content-Length", "", false)];
    for (case, expected) in [
        (post(&auth, form.clone()), waiting.clone()),
        (post(&auth, json!({"type": "none"})), waiting.clone()),
        // Comme dans Bruno, un corps part même avec GET.
        (http(json!({"auth": auth})), waiting.clone()),
        (
            http(json!({"method": "POST", "auth": auth, "body": form, "headers": [written]})),
            vec![],
        ),
        // « chunked » n'annonce aucune taille.
        (
            post(&auth, form.clone()).settings(json!({"omitHeaders": ["Content-Length"]})),
            vec![],
        ),
    ] {
        let resolved = case.ok();
        assert_eq!(announced(&resolved), expected);
        assert_eq!(resolved.values("Content-Type"), [FORM]);
    }
}

/// Un autre corps serait remplacé en silence par Bruno ; un fichier échapperait à la signature.
#[test]
fn oauth1_refuses_a_body_it_cannot_sign() {
    let json = json!({"type": "json", "data": "{}"});
    let file = json!({"type": "file", "data": [
        {"filePath": "fichiers/notice.txt", "contentType": FORM, "selected": true}]});
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("fichiers")).unwrap();
    std::fs::write(folder.path().join("fichiers/notice.txt"), "a=1").unwrap();
    for (placement, body, is_refused) in [
        ("body", &json, true),
        ("header", &json, false),
        ("header", &file, true),
        ("query", &file, true),
    ] {
        let mut case = post(&oauth1(json!({"placement": placement})), body.clone());
        case.defaults = defaults(folder.path());
        let refused = case.run().err().map(|error| error.code);
        let expected = is_refused.then_some(Code::SignaturesForm);
        assert_eq!(refused, expected, "{placement} {body}");
    }
}

#[test]
fn an_empty_field_that_the_signature_needs_is_named() {
    let edge_grid = |field: &str| {
        let all = json!({"type": "akamai-edgegrid", "accessToken": "a", "clientToken": "b", "clientSecret": "c"});
        merged(all, json!({ field: " " }))
    };
    for (auth, field) in [
        (aws(json!({"accessKeyId": ""})), "accessKeyId"),
        (aws(json!({"secretAccessKey": null})), "secretAccessKey"),
        (edge_grid("accessToken"), "accessToken"),
        (edge_grid("clientToken"), "clientToken"),
        (edge_grid("clientSecret"), "clientSecret"),
        (oauth1(json!({"signatureMethod": "RSA-SHA1"})), "privateKey"),
        (
            oauth1(
                json!({"signatureMethod": "RSA-SHA1", "privateKey": {"type": "file", "value": " "}}),
            ),
            "privateKey",
        ),
    ] {
        let error = http(json!({"auth": auth})).error();
        assert_eq!(
            error.to_string(),
            format!("signatures.missing field={field}")
        );
    }
}

/// Sans service, ou tant que l'hôte n'est pas connu.
#[test]
fn the_service_is_asked_for_only_when_the_host_is_known() {
    let auth = aws(json!({"service": ""}));
    let at = |url: &str| http(json!({"auth": auth, "url": url}));
    assert_eq!(at("http://h/").code(), Code::SignaturesAwsService);
    for url in ["", "https://{{hote}}/", "https://seau.s3.amazonaws.com/a"] {
        let resolved = at(url).ok();
        let has_hash = !resolved.values("X-Amz-Content-Sha256").is_empty();
        assert_eq!(has_hash, url.contains("s3"), "{url}");
    }
    let missing = at("https://{{hote}}/").ok().missing;
    assert_eq!(missing[0].used_in, [Place::Address]);
}

fn key_file(folder: &TempDir, path: &str) -> Case {
    let auth =
        json!({"signatureMethod": "RSA-SHA256", "privateKey": {"type": "file", "value": path}});
    let mut case = http(json!({"auth": oauth1(auth)}));
    case.defaults = defaults(&folder.path().join("col"));
    case
}

/// Mêmes règles qu'un fichier joint, contrôlées sans lire la clé.
#[test]
fn the_file_of_the_private_key_follows_the_rules_of_attachments() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("col")).unwrap();
    for path in ["dehors.pem", "col/cle.pem", "col/.cachee.pem"] {
        std::fs::write(folder.path().join(path), "clé").unwrap();
    }
    for (path, expected) in [
        ("cle.pem", None),
        ("{{absente}}.pem", None),
        ("../dehors.pem", Some(Code::RequestCertificateOutside)),
        (".cachee.pem", Some(Code::RequestCertificateOutside)),
        ("absente.pem", Some(Code::RequestFileMissing)),
        (".", Some(Code::RequestFileKind)),
    ] {
        let refused = key_file(&folder, path).run().err().map(|error| error.code);
        assert_eq!(refused, expected, "{path}");
    }
    let real = std::fs::canonicalize(folder.path().join("dehors.pem")).unwrap();
    let mut accepted = key_file(&folder, "../dehors.pem");
    // Permise comme pièce jointe, elle pourrait partir dans un corps : cet accord-là ne la fait pas signer.
    accepted.defaults.allowed_files.push(real.clone());
    let refused = accepted.run().err().map(|error| error.code);
    assert_eq!(refused, Some(Code::RequestCertificateOutside));
    accepted.defaults.allowed_certificates.push(real.clone());
    let Some(Signing::OAuth1 { key: Some(key), .. }) = accepted.ok().signing else {
        panic!("sans clé");
    };
    assert_eq!(key.path, real);
    // Une méthode sans clé privée ne cherche pas ce fichier.
    let unused = json!({"signatureMethod": "HMAC-SHA1", "privateKey": {"type": "file", "value": "../dehors.pem"}});
    assert!(http(json!({"auth": oauth1(unused)})).run().is_ok());
}

/// Un par champ sensible, écrit en clair : tous sont masqués avant même l'envoi. Un champ incomplet garde son nom.
#[test]
fn every_sensitive_field_is_collected() {
    let token = |name: &str| format!("clair-{name}\"");
    for (kind, fields) in [
        ("awsv4", vec!["secretAccessKey", "sessionToken"]),
        ("wsse", vec!["password"]),
        (
            "oauth1",
            vec![
                "consumerSecret",
                "accessToken",
                "accessTokenSecret",
                "privateKey",
            ],
        ),
        (
            "akamai-edgegrid",
            vec!["accessToken", "clientToken", "clientSecret"],
        ),
    ] {
        let mut auth = json!({"type": kind, "accessKeyId": "a", "service": "s", "signatureMethod": "RSA-SHA1"});
        for field in &fields {
            auth[field] = token(field).into();
        }
        if kind == "oauth1" {
            auth["privateKey"] = json!({"type": "text", "value": token("privateKey")});
        }
        let resolved = http(json!({"auth": auth})).ok();
        for field in fields {
            assert!(resolved.hides(&token(field)), "{kind} {field}");
            assert!(crate::sensitive::is_sensitive(
                &json!({"auth": auth}),
                &match field {
                    "privateKey" => "/auth/privateKey/value".to_owned(),
                    field => format!("/auth/{field}"),
                }
            ));
        }
    }
    let resolved = http(json!({"auth": aws(json!({"secretAccessKey": "{{absente}}"}))})).ok();
    assert_eq!(resolved.missing[0].used_in, [Place::Auth]);
    assert!(!resolved.hides("{{absente}}"));
}

/// Une ligne de plus dans l'en-tête en ajouterait un autre. L'erreur nomme l'en-tête, pas la valeur.
#[test]
fn a_line_break_never_reaches_a_header() {
    let line = "a\r\nX-Pirate: 1";
    let edge_grid = |field: &str| {
        let all = json!({"type": "akamai-edgegrid", "accessToken": "a", "clientToken": "b", "clientSecret": "c"});
        merged(all, json!({ field: line }))
    };
    for (auth, name) in [
        (json!({"type": "wsse", "username": line}), "X-WSSE"),
        (oauth1(json!({"realm": line})), "Authorization"),
        (aws(json!({"accessKeyId": line})), "Authorization"),
        (aws(json!({"region": line})), "Authorization"),
        (aws(json!({"service": line})), "Authorization"),
        (aws(json!({"sessionToken": line})), "X-Amz-Security-Token"),
        (edge_grid("accessToken"), "Authorization"),
        (edge_grid("clientToken"), "Authorization"),
        (edge_grid("nonce"), "Authorization"),
        (edge_grid("timestamp"), "Authorization"),
    ] {
        let error = http(json!({"auth": auth})).error();
        assert_eq!(
            error.to_string(),
            format!("request.header_value name={name}")
        );
    }
}
