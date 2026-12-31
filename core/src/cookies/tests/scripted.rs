//! Ce qu'un script lit et écrit dans le bocal. Les accords : `run::tests::jar`.

use super::*;
use crate::script;

/// Adresse, attributs, puis où le cookie est rangé.
const PLACES: [(&str, &str, &str); 11] = [
    ("https://a.x.test/v1/login", "{}", "a.x.test /v1 s"),
    ("https://a.x.test/v1/", r#"{"path": "/"}"#, "a.x.test / s"),
    (
        "https://a.x.test/",
        r#"{"domain": "x.test"}"#,
        ".x.test / s",
    ),
    (
        "https://a.x.test/",
        r#"{"domain": ".X.test"}"#,
        ".x.test / s",
    ),
    ("https://a.x.test/", OWN, "a.x.test / s"),
    ("https://b.a.x.test/", OWN, FOREIGN),
    ("https://a.x.test/", r#"{"domain": "b.x.test"}"#, FOREIGN),
    ("https://a.x.test/", r#"{"domain": "pirate.test"}"#, FOREIGN),
    ("https://x.co.uk/", r#"{"domain": "co.uk"}"#, FOREIGN),
    (
        "http://127.0.0.1/",
        r#"{"domain": "127.0.0.1"}"#,
        "127.0.0.1 / s",
    ),
    (
        "http://localhost/",
        r#"{"domain": "localhost"}"#,
        "localhost / s",
    ),
];
const OWN: &str = r#"{"domain": "a.x.test", "hostOnly": true}"#;
const FOREIGN: &str = "script.cookie_domain";

#[test]
fn an_address_sets_cookies_for_itself_and_its_parents_only() {
    for (from, attributes, expected) in PLACES {
        let mut cookie: script::Cookie = serde_json::from_str(attributes).unwrap();
        cookie.key = "s".into();
        let place = match cookie.at(&url(from)) {
            Ok(cookie) => {
                let CookieKey { domain, path, name } = &cookie.key;
                format!("{domain} {path} {name}")
            }
            Err(error) => error.code.as_str().to_owned(),
        };
        assert_eq!(place, expected, "{from} {attributes}");
    }
}

#[test]
fn a_cookie_read_and_written_back_is_the_same() {
    let from = "https://a.x.test/";
    let day = Duration::from_secs(86_400);
    let expires = SystemTime::UNIX_EPOCH + day * 40_000;
    for set_cookie in [
        "s=1; Domain=x.test; Path=/v1; Secure; HttpOnly; SameSite=Strict",
        "s=1",
    ] {
        let jar = Jar::default();
        jar.receive(&url(from), set_cookie.as_bytes());
        let mut kept = jar.list().remove(0);
        kept.expires_at = Some(expires);
        kept.value = Some(Secret::new("1"));
        jar.save(kept.clone(), None).unwrap();
        let read = jar.sent_to(&url("https://a.x.test/v1/a"));
        let back = script::Cookie::from(&read[0]).at(&url(from)).unwrap();
        assert_eq!(back.key, kept.key);
        assert_eq!(back.value.unwrap().expose(), "1");
        assert_eq!(
            (
                back.expires_at,
                back.host_only,
                back.secure,
                back.http_only,
                back.same_site
            ),
            (
                kept.expires_at,
                kept.host_only,
                kept.secure,
                kept.http_only,
                kept.same_site
            )
        );
    }
}

/// La liste d'un script et l'en-tête de l'envoi disent la même chose, dans le même ordre.
#[test]
fn a_script_sees_what_the_request_would_send() {
    let jar = Jar::default();
    for (from, set_cookie) in [
        ("https://a.x.test/", "large=1; Domain=x.test; Path=/"),
        ("https://a.x.test/", "sid=racine; Path=/"),
        ("https://a.x.test/", "sid=v1; Path=/v1"),
        ("https://a.x.test/", "sur=1; Path=/; Secure"),
        ("https://b.x.test/", "autre=1"),
    ] {
        jar.receive(&url(from), set_cookie.as_bytes());
    }
    for to in [
        "https://a.x.test/v1/b",
        "http://a.x.test/v1/b",
        "https://b.x.test/",
    ] {
        let read = jar.sent_to(&url(to)).into_iter();
        let read = read.map(|one| format!("{}={}", one.key.name, one.value.unwrap().expose()));
        let line = jar.line(&url(to), SiteContext::Same).unwrap();
        assert_eq!(
            read.collect::<Vec<_>>().join("; "),
            String::from_utf8(line.to_vec()).unwrap(),
            "{to}"
        );
    }
    let names = |to: &str| {
        let read = jar.sent_to(&url(to)).into_iter();
        read.map(|one| one.key.name + &one.key.path)
            .collect::<Vec<_>>()
    };
    // Un seul, le plus précis ; puis tous ceux de l'adresse, et eux seuls.
    let forget = |to: &str, name: Option<&str>| {
        let gone = jar.aimed(&url(to), name).into_iter();
        jar.delete(&gone.map(|one| one.key).collect::<Vec<_>>());
    };
    forget("https://a.x.test/v1/b", Some("sid"));
    assert_eq!(names("https://a.x.test/v1/b"), ["large/", "sid/", "sur/"]);
    forget("http://a.x.test/", None);
    assert_eq!(names("https://a.x.test/v1/b"), ["sur/"]);
    assert_eq!(names("https://b.x.test/"), ["autre/"]);
}
