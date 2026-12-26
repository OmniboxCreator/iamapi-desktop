use super::*;
use crate::vault::Redactor;

const SECRET: &str = "s3cr\"3t é";

/// Un secret dans chaque champ qui accepte une variable : il part, il est retenu pour le masquage.
#[test]
fn a_secret_is_collected_wherever_it_is_used() {
    let basic = |user: &str, password: &str| json!({"auth": {"type": "basic", "username": user, "password": password}});
    let key = |placement: &str| json!({"auth": {"type": "apikey", "key": "c", "value": "{{s}}", "placement": placement}});
    let post =
        |kind: &str, data: Value| json!({"method": "POST", "body": {"type": kind, "data": data}});
    for fields in [
        json!({"url": "http://h/{{s}}"}),
        json!({"url": "http://h/?q={{s}}"}),
        json!({"url": "http://h/:p", "params": [{"name": "p", "value": "{{s}}", "type": "path"}]}),
        json!({"headers": [{"name": "X-A", "value": "a{{s}}"}]}),
        basic("{{s}}", ""),
        basic("ada", "{{s}}"),
        json!({"auth": {"type": "bearer", "token": "{{s}}"}}),
        key("header"),
        key("query"),
        post("json", json!("{\"a\": \"{{s}}\"}")),
        post("form-urlencoded", json!([{"name": "a", "value": "{{s}}"}])),
        post("form-urlencoded", json!([{"name": "{{s}}", "value": ""}])),
        post("multipart-form", json!([{"name": "a", "value": "{{s}}"}])),
        post("multipart-form", json!([{"name": "{{s}}", "value": ""}])),
        post(
            "multipart-form",
            json!([{"name": "a", "value": "", "contentType": "{{s}}"}]),
        ),
    ] {
        let case = http(fields.clone()).secret("s", SECRET);
        let resolved = case.ok();

        assert!(resolved.hides(SECRET), "{fields}");
        assert!(resolved.hides("s3cr\\\"3t é"), "{fields}");
        assert!(
            resolved
                .uses
                .iter()
                .any(|one| one.name == "s" && one.secret),
            "{fields}"
        );
    }
}

/// Même champ, valeur refusée : l'erreur ne montre ni le secret, ni la valeur où il se trouve.
#[test]
fn no_error_ever_contains_a_secret() {
    let post =
        |kind: &str, data: Value| json!({"method": "POST", "body": {"type": kind, "data": data}});
    let proxy = |config: Value| json!({"config": {"proxy": {"inherit": false, "config": config}}});
    let cases = [
        get("http://{{s}}/"),
        get("{{s}}://h/"),
        get("http://u:{{s}}@h/"),
        get("http://h/{{s}}").settings(json!({"encodeUrl": false})),
        http(json!({"headers": [{"name": "{{s}}", "value": ""}]})),
        http(json!({"headers": [{"name": "X-A", "value": "{{s}}"}]})),
        http(json!({"auth": {"type": "bearer", "token": "{{s}}"}})),
        http(
            json!({"auth": {"type": "apikey", "key": "{{s}}", "value": "v", "placement": "header"}}),
        ),
        http(
            json!({"auth": {"type": "apikey", "key": "c", "value": "{{s}}", "placement": "header"}}),
        ),
        http(post(
            "file",
            json!([{"filePath": "{{s}}", "contentType": "", "selected": true}]),
        )),
        http(post(
            "multipart-form",
            json!([{"name": "a", "type": "file", "value": "../{{s}}"}]),
        )),
        get("http://h/").collection(proxy(json!({"protocol": "{{s}}", "hostname": "p"}))),
        get("http://h/").collection(proxy(json!({"hostname": "p", "port": "{{s}}"}))),
    ];
    for (rank, case) in cases.into_iter().enumerate() {
        let error = case.secret("s", "s3cr3t \n#").error();

        assert!(error.code.as_str().starts_with("request."), "cas {rank}");
        let shown = format!(
            "{error} {error:?} {}",
            serde_json::to_string(&error).unwrap()
        );
        assert!(!shown.contains("s3cr3t"), "cas {rank}");
    }
}

/// Écrits en clair dans la collection, ces champs sont masqués comme un secret du coffre.
#[test]
fn clear_text_credentials_are_collected() {
    let config = json!({"hostname": "p", "auth": {"username": "ada", "password": "clair-p"}});
    let collection = json!({"config": {"proxy": {"inherit": false, "config": config}}});
    for (fields, hidden) in [
        (
            json!({"auth": {"type": "basic", "username": "u", "password": "clair\"1"}}),
            vec![
                "clair\"1",
                "clair\\\"1",
                "dTpjbGFpciIx",
                "Basic dTpjbGFpciIx",
            ],
        ),
        (
            json!({"auth": {"type": "bearer", "token": "clair-2"}}),
            vec!["clair-2", "Bearer clair-2"],
        ),
        (
            json!({"auth": {"type": "apikey", "key": "c", "value": "clair-3"}}),
            vec!["clair-3"],
        ),
        (
            json!({"headers": [{"name": "authorization", "value": "Jeton clair-4"}]}),
            vec!["Jeton clair-4", "clair-4"],
        ),
        (
            json!({"headers": [{"name": "Proxy-Authorization", "value": "clair-5"}, {"name": "Cookie", "value": "a=clair-6"}]}),
            vec!["clair-5", "a=clair-6"],
        ),
        (
            json!({"auth": {"type": "apikey", "key": "authorization", "value": "Jeton clair-7"}}),
            vec!["Jeton clair-7", "clair-7"],
        ),
        (
            json!({"auth": {"type": "apikey", "key": "Proxy-Authorization ", "value": " Jeton clair-8"}}),
            vec!["Jeton clair-8", "clair-8"],
        ),
    ] {
        let resolved = http(fields).collection(collection.clone()).ok();

        for text in hidden.into_iter().chain(["ada:clair-p", "clair-p"]) {
            assert!(resolved.hides(text), "{text}");
        }
    }
}

/// La clé part encodée dans l'URL : cette forme est retenue aussi. Le mot « Bearer » n'est pas un secret.
#[test]
fn only_what_is_secret_is_collected() {
    let key = json!({"type": "apikey", "key": "c", "value": "a b+", "placement": "query"});
    let resolved = http(json!({"auth": key})).ok();
    assert!(resolved.hides("a b+") && resolved.hides("a+b%2B"));

    // Un mot d'un en-tête ordinaire n'est pas un jeton.
    let key = json!({"type": "apikey", "key": "X-Cle", "value": "de la"});
    let resolved = http(json!({"auth": key})).ok();
    let secrets: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
    assert_eq!(secrets, ["de la"]);

    for auth in [
        json!({"type": "bearer", "token": ""}),
        json!({"type": "bearer", "token": " "}),
        json!({"type": "apikey", "key": "Authorization", "value": "Jeton {{absente}}"}),
    ] {
        let resolved = http(json!({"auth": auth})).ok();
        assert!(resolved.secrets.is_empty(), "{auth}");
    }
}

#[test]
fn secrets_are_never_empty_nor_repeated() {
    let resolved = http(json!({
        "url": "http://h/{{s}}",
        "headers": [{"name": "X-A", "value": "{{s}}"}],
        "auth": {"type": "basic", "username": "{{s}}", "password": ""},
    }))
    .secret("s", "k")
    .ok();

    let mut all: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
    all.sort_unstable();
    assert_eq!(all, ["Basic azo=", "azo=", "k"]);
}

/// C'est la valeur envoyée, sans ses blancs, qu'un serveur renverra.
#[test]
fn a_secret_sent_without_its_outer_spaces_is_still_hidden() {
    for secret in ["jeton-abc ", " jeton-abc", "jeton-abc\t"] {
        let key = |value: &str| json!({"auth": {"type": "apikey", "key": "X-A", "value": value}});
        for fields in [
            json!({"headers": [{"name": "X-A", "value": "{{s}}"}]}),
            key("{{s}}"),
            key(secret),
        ] {
            let resolved = http(fields.clone()).secret("s", secret).ok();

            assert_eq!(resolved.values("X-A"), ["jeton-abc"]);
            assert!(resolved.hides("jeton-abc"), "{fields}");
            assert!(resolved.hides(secret), "{fields}");
        }
    }
}

/// Ni la valeur brute, ni un encodage courant : la règle est celle de ce module.
#[test]
fn the_form_a_secret_takes_in_the_url_is_hidden() {
    let resolved = get("http://h/{{s}}?k={{s}}")
        .secret("s", "p@ss/mot de+passe")
        .ok();
    assert_eq!(
        resolved.url,
        "http://h/p@ss/mot%20de+passe?k=p@ss/mot%20de+passe"
    );
    assert!(resolved.hides("p@ss/mot%20de+passe"));

    for (url, secret, host) in [
        ("http://{{s}}/x", "Interne.Exemple.FR", "interne.exemple.fr"),
        (
            "{{s}}:8080/x",
            "https://Interne.Exemple.FR",
            "interne.exemple.fr:8080",
        ),
        ("http://{{s}}.fr/", "Bücher", "xn--bcher-kva.fr"),
        // Joint à du texte, il change toute l'écriture de l'étiquette.
        ("http://a{{s}}.fr/", "bücher", "xn--abcher-4ya.fr"),
        // Une erreur de `net` cite l'hôte sans son port.
        ("http://{{s}}/x", "Bücher.fr:8080", "xn--bcher-kva.fr:8080"),
        (
            "{{s}}/x",
            "https://Bücher.fr:8080/api",
            "xn--bcher-kva.fr:8080",
        ),
        (
            "http://a{{s}}/x",
            ".Bücher.fr:8080",
            "a.xn--bcher-kva.fr:8080",
        ),
    ] {
        let resolved = get(url).secret("s", secret).ok();

        assert_eq!(resolved.values("Host"), [host]);
        let name = host.trim_end_matches(":8080");
        for sent in [host, name] {
            let shown = Redactor::new(&resolved.secrets).redact(sent).into_owned();
            assert!(
                shown.contains("•••") && !shown.contains("bcher"),
                "{url} : {shown}"
            );
            assert!(
                !shown.contains("interne") && !shown.contains("exemple"),
                "{url} : {shown}"
            );
        }
    }

    // Un port n'est pas un nom : rien d'autre que lui n'est à masquer.
    let resolved = get("http://h:{{s}}/").secret("s", "8080").ok();
    let secrets: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
    assert_eq!(secrets, ["8080"]);
}

/// `net` cite le proxy tel qu'il l'a joint : en minuscules, ou en punycode.
#[test]
fn the_name_of_a_secret_proxy_is_hidden() {
    let config = json!({"hostname": "{{s}}", "port": 3128});
    let collection = json!({"config": {"proxy": {"inherit": false, "config": config}}});
    for (secret, joined) in [
        ("Relais.Interne.fr", "relais.interne.fr:3128"),
        ("Bücher.fr", "xn--bcher-kva.fr:3128"),
        // Sans crochets, comme un réglage peut l'écrire.
        ("2001:DB8::1", "[2001:db8::1]:3128"),
    ] {
        let case = get("http://h/").collection(collection.clone());
        let resolved = case.secret("s", secret).ok();
        let redactor = Redactor::new(&resolved.secrets);
        assert_eq!(redactor.redact(joined), "•••:3128", "{secret}");
    }
}

/// En base64, un nom de variable absente ne se lit pas : autant tout masquer.
#[test]
fn basic_header_is_hidden_even_when_incomplete() {
    let auth = json!({"type": "basic", "username": "{{absente}}", "password": "{{s}}"});
    let resolved = http(json!({"auth": auth})).secret("s", "motdepasse").ok();

    let sent = resolved.values("Authorization")[0];
    assert_eq!(sent, "Basic e3thYnNlbnRlfX06bW90ZGVwYXNzZQ==");
    assert!(resolved.hides(sent) && resolved.hides("e3thYnNlbnRlfX06bW90ZGVwYXNzZQ=="));
}

/// La session est souvent la première. Une valeur seule n'est pas retenue : masquer « 1 » partout
/// rendrait tout illisible.
#[test]
fn each_cookie_is_hidden_on_its_own() {
    let line = "session=abc123; theme=1;";
    for fields in [
        json!({"headers": [{"name": "Cookie", "value": line}]}),
        json!({"auth": {"type": "apikey", "key": "cookie", "value": line}}),
    ] {
        let resolved = http(fields).ok();

        let mut secrets: Vec<_> = resolved.secrets.iter().map(Secret::expose).collect();
        secrets.sort_unstable();
        assert_eq!(secrets, ["session=abc123", line, "theme=1"]);
    }
}
