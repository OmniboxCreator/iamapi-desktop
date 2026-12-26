//! Ce qu'une commande porte de secret ne se retrouve ni dans la requête, ni dans ce qui en est dit.

use super::*;

const SECRET: &str = "Zq7xK2mP9vL4wR8t";

/// Rien de `secret` dans ce qui est écrit ou dit ; rend ce qui va au coffre.
fn hidden(text: &str, secret: &str) -> Vec<String> {
    let read = read(text);
    let told = format!("{} {:?}", read.request, read.line);
    assert!(!told.contains(secret), "{text}\n{told}");
    let secrets = read.secrets.iter();
    secrets.map(|(_, one)| one.expose().to_owned()).collect()
}

/// Formulaire envoyé par `FormData`, tel que Chrome et Firefox le copient, pour bash et pour cmd.
#[test]
fn the_telling_fields_of_a_copied_multipart_body_are_hidden() {
    let part = |mark: &str, name: &str, value: &str| {
        format!(
            "--{mark}\\r\\nContent-Disposition: form-data; name=\"{name}\"\\r\\n\\r\\n{value}\\r\\n"
        )
    };
    let pem = format!("-----BEGIN PRIVATE KEY-----\\n{SECRET}\\n-----END PRIVATE KEY-----");
    for mark in [
        "----WebKitFormBoundaryAbC123xYz",
        "---------------------------3141592653",
    ] {
        let body = [
            part(mark, "nom", "Ada"),
            part(mark, "password", &format!("{SECRET}-a")),
            part(mark, "private_key", &pem),
            part(mark, "vide_token", ""),
            // Sa nature vient parfois avant son nom.
            format!(
                "--{mark}\\r\\nContent-Type: text/plain\\r\\ncontent-disposition: form-data; NAME=csrf_token\\r\\n\\r\\n{SECRET}-b\\r\\n"
            ),
            format!("--{mark}--\\r\\n"),
        ];
        let text = format!(
            "curl 'https://a.test/login' -H 'content-type: multipart/form-data; boundary={mark}' --data-raw $'{}'",
            body.concat()
        );
        let pem = pem.replace("\\n", "\n");
        assert_eq!(
            hidden(&text, SECRET),
            [format!("{SECRET}-a"), pem, format!("{SECRET}-b")]
        );
        let sent = http(&text)["body"]["data"].as_str().unwrap().to_owned();
        let field = |name: &str, value: &str| format!("name=\"{name}\"\r\n\r\n{value}\r\n--{mark}");
        assert!(sent.contains(&field("nom", "Ada")), "{sent}");
        assert!(sent.contains(&field("password", "{{password}}")), "{sent}");
    }

    let cmd = format!(
        "curl ^\"https://a.test/login^\" ^\n  --data-raw ^\"------X^\n\nContent-Disposition: form-data; name=^\\^\"password^\\^\"^\n\n^\n\n{SECRET}^\n\n------X--^\n\n^\""
    );
    assert_eq!(hidden(&cmd, SECRET), [SECRET]);
}

/// Aucun navigateur n'encode ainsi un nom, d'autres outils si ; à côté de sa forme simple, ou seul.
#[test]
fn a_field_with_an_encoded_name_is_hidden_too() {
    for name in [
        "name*=UTF-8\\'\\'password",
        "name=\"champ\"; NAME*=utf-8\\'en\\'user%5Fpassword",
        "name=\"password\"; name*=UTF-8\\'\\'champ",
    ] {
        let text = format!(
            "curl 'https://a.test/login' -H 'content-type: multipart/form-data; boundary=--B' --data-raw $'----B\\r\\nContent-Disposition: form-data; {name}\\r\\n\\r\\n{SECRET}\\r\\n----B--\\r\\n'"
        );
        assert_eq!(hidden(&text, SECRET), [SECRET], "{name}");
    }
}

/// Des traits et un nom ne font pas un formulaire : rien d'autre ne change.
#[test]
fn a_text_that_only_looks_like_one_stays_whole() {
    for body in [
        "-- requête\\nContent-Disposition: x; name=\"password\"",
        "Content-Disposition: form-data; name=\"password\"\\n\\nrien",
        "--\\n\\nname=\"password\"\\n\\nrien",
    ] {
        let text = format!("curl http://a.test/ -H 'content-type: text/plain' -d $'{body}'");
        assert_eq!(read(&text).secrets.len(), 0, "{body}");
    }
}

/// Au-delà du plafond, des valeurs resteraient en clair : la commande entière n'est pas lue.
#[test]
fn a_command_with_too_many_secrets_is_not_read() {
    let command = |count: usize| {
        let pairs = (0..count).map(|n| format!("{{\"password\":\"Kq{n:07}\"}}"));
        let body = pairs.collect::<Vec<_>>().join(",");
        curl(&format!("curl http://a.test/ --json '[{body}]'"))
    };
    assert_eq!(command(1_000).unwrap().secrets.len(), 1_000);
    assert!(command(MAX_SECRETS + 1).is_none());
}

/// `$` et `%` ne sont pas toujours des signes du terminal : dans un mot de passe écrit pour un autre, ce qui les suit en est un
/// morceau.
#[test]
fn what_the_shell_would_replace_is_never_a_piece_of_a_secret() {
    for (text, expected) in [
        (
            format!("curl -u \"admin:Pa${SECRET}\" http://a.test/"),
            "$…",
        ),
        (format!("curl -u \"admin:${SECRET}\" http://a.test/"), "$…"),
        (
            format!("curl.exe -u \"admin:%{SECRET}%\" http://a.test/"),
            "%…%",
        ),
        (
            format!("curl -H \"X-Api-Key: abc${SECRET}\" http://a.test/"),
            "$…",
        ),
        // Sans place dans la requête, elle ne se cite pas davantage.
        (format!("curl --pass \"abc${SECRET}\" http://a.test/"), "$…"),
        (
            format!("curl -x \"http://u:abc${SECRET}@p.test\" http://a.test/"),
            "$…",
        ),
        // Plus long que ce qu'une raison montre.
        (
            format!(
                "curl -u \"admin:Pa${SECRET}{}\" http://a.test/",
                "x".repeat(300)
            ),
            "$…",
        ),
    ] {
        hidden(&text, SECRET);
        let shell = format!("import.curl_shell name={expected}");
        assert_eq!(reasons(&text)[0], shell, "{text}");
    }
    // Celle d'une documentation se reconnaît, et ne dit rien d'un secret.
    for name in ["$TOKEN", "$GITHUB_TOKEN", "$env:API_KEY"] {
        let text =
            format!("curl.exe -H \"Authorization: Bearer {name}\" -H \"X-A: `\"\" http://a.test/");
        assert_eq!(reasons(&text), [format!("import.curl_shell name={name}")]);
    }
}
