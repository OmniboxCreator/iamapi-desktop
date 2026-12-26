//! Ce que l'interface lit et écrit : `cookies_list`, `cookie_reveal`, `cookie_save`, `cookies_delete`.

use super::*;

fn key(domain: &str, path: &str, name: &str) -> CookieKey {
    CookieKey {
        domain: domain.to_owned(),
        path: path.to_owned(),
        name: name.to_owned(),
    }
}

fn cookie(domain: &str, name: &str, value: &str) -> Cookie {
    Cookie {
        key: key(domain, "/", name),
        value: Some(Secret::new(value)),
        expires_at: None,
        host_only: true,
        secure: false,
        http_only: false,
        same_site: None,
    }
}

fn value(jar: &Jar, key: &CookieKey) -> Option<String> {
    jar.value(key).map(|value| value.expose().to_owned())
}

#[test]
fn the_list_has_every_attribute_but_no_value() {
    let jar = Jar::default();
    let from = url("https://x.a.test/p/q");
    jar.receive(
        &from,
        b"b=s3cr3t; Domain=a.test; Secure; HttpOnly; SameSite=Strict; Max-Age=60",
    );
    jar.receive(&from, b"a=s3cr3t");
    jar.receive(&url("https://a.test/"), b"b=s3cr3t");

    let list = jar.list();

    let keys: Vec<_> = list.iter().map(|cookie| cookie.key.clone()).collect();
    // Même domaine et même nom : l'étendue les distingue.
    let expected = [
        key(".a.test", "/p", "b"),
        key("a.test", "/", "b"),
        key("x.a.test", "/p", "a"),
    ];
    assert_eq!(keys, expected);
    assert!(!format!("{list:?}").contains("s3cr3t"));
    assert!(list.iter().all(|cookie| cookie.value.is_none()));
    let [wide, narrow, _] = &list[..] else {
        panic!()
    };
    assert!(!wide.host_only && wide.secure && wide.http_only && wide.expires_at.is_some());
    assert_eq!(wide.same_site, Some(SameSite::Strict));
    assert!(narrow.host_only && !narrow.secure && !narrow.http_only);
    assert_eq!((narrow.expires_at, narrow.same_site), (None, None));
    assert_eq!(value(&jar, &keys[0]).as_deref(), Some("s3cr3t"));
    assert_eq!(value(&jar, &key("a.test", "/p", "b")), None);
}

#[test]
fn a_saved_cookie_is_sent_like_a_received_one() {
    let jar = Jar::default();
    let wide = Cookie {
        host_only: false,
        ..cookie("Bücher.TEST", "a", "{{x}}")
    };
    jar.save(wide, None).unwrap();
    // Le point ne décide pas : seul `host_only` le fait.
    jar.save(cookie(".a.test", "b", ""), None).unwrap();

    assert_eq!(jar.list()[0].key.domain, "a.test");
    assert_eq!(jar.list()[1].key.domain, ".xn--bcher-kva.test");
    assert_eq!(sent(&jar, "http://x.bücher.test/"), "a={{x}}");
    assert_eq!(sent(&jar, "http://a.test/"), "b=");
    assert_eq!(sent(&jar, "http://x.a.test/"), "");
}

/// « Inchangée » garde aussi les octets que l'interface n'a pas pu montrer.
#[test]
fn a_value_left_alone_and_the_creation_date_survive_a_change() {
    let jar = Jar::default();
    let from = url("http://a.test/");
    jar.receive(&from, b"a=\xe9");
    jar.receive(&from, b"b=2");
    let old = key("a.test", "/", "a");
    let renamed = Cookie {
        value: None,
        ..cookie("a.test", "c", "")
    };

    jar.save(renamed.clone(), Some(&old)).unwrap();

    let line = jar.line(&from, SiteContext::Same).unwrap();
    assert_eq!(*line, b"c=\xe9; b=2");
    // Même clé : remplacé sur place.
    jar.save(cookie("a.test", "c", "neuf"), None).unwrap();
    assert_eq!(sent(&jar, "http://a.test/"), "c=neuf; b=2");
    // L'ancien a disparu entre-temps : rien à garder, rien d'écrit.
    let error = jar.save(
        Cookie {
            key: old.clone(),
            ..renamed
        },
        Some(&old),
    );
    assert_eq!(error.unwrap_err().to_string(), "cookies.missing");
    assert_eq!(jar.list().len(), 2);
}

#[test]
fn a_refused_cookie_changes_nothing() {
    let wide = |domain: &str| Cookie {
        host_only: false,
        ..cookie(domain, "a", "2")
    };
    let at = |path: &str| Cookie {
        key: key("a.test", path, "a"),
        ..cookie("a.test", "a", "2")
    };
    for (refused, expected) in [
        (cookie("a.test", "a;b", "2"), "cookies.name"),
        (cookie("a.test", "a=b", "2"), "cookies.name"),
        (cookie("a.test", " a", "2"), "cookies.name"),
        (cookie("a.test", "a\r\nX-Pirate: 1", "2"), "cookies.name"),
        (cookie("a.test", "", ""), "cookies.name"),
        (cookie("a.test", "a", "2; Path=/"), "cookies.value"),
        (cookie("a.test", "a", "2\r\nX-Pirate: 1"), "cookies.value"),
        (cookie("a.test", "a", " 2"), "cookies.value"),
        (at("x"), "cookies.path"),
        (at("/x;y"), "cookies.path"),
        (cookie("", "a", "2"), "cookies.domain"),
        (cookie("a b", "a", "2"), "cookies.domain"),
        (wide("com"), "cookies.domain"),
        (wide("co.uk"), "cookies.domain"),
    ] {
        assert_refused(refused, expected);
    }
    // Ce seul hôte, même si c'est un suffixe public.
    Jar::default().save(cookie("com", "a", "2"), None).unwrap();
}

/// Les règles des cookies reçus valent aussi ici.
#[test]
fn a_saved_cookie_keeps_the_promises_of_its_attributes() {
    for (refused, expected) in [
        (
            cookie("a.test", "__Secure-a", "2"),
            "cookies.prefix prefix=__Secure-",
        ),
        (
            cookie("a.test", "__Host-a", "2"),
            "cookies.prefix prefix=__Host-",
        ),
        (
            Cookie {
                same_site: Some(SameSite::None),
                ..cookie("a.test", "a", "2")
            },
            "cookies.same_site",
        ),
        (
            cookie("a.test", "a", &"v".repeat(MAX_SIZE)),
            "cookies.too_large max=4096",
        ),
    ] {
        assert_refused(refused, expected);
    }
}

fn assert_refused(refused: Cookie, expected: &str) {
    let jar = filled(&[("https://a.test/", "a=1")]);
    let error = jar.save(refused, Some(&key("a.test", "/", "a")));
    assert_eq!(error.unwrap_err().to_string(), expected);
    assert_eq!(sent(&jar, "https://a.test/"), "a=1", "{expected}");
}

#[test]
fn cookies_are_deleted_one_by_one_or_all_together() {
    let from = "http://a.test/";
    let jar = filled(&[(from, "a=1"), (from, "b=2"), (from, "c=3; Path=/x")]);

    jar.delete(&[key("a.test", "/", "a"), key("a.test", "/", "c")]);
    assert_eq!(sent(&jar, "http://a.test/x"), "c=3; b=2");

    jar.clear();
    assert!(jar.list().is_empty());
}
