//! Ce qu'un serveur a le droit de poser (RFC 6265bis, sections 5.6 et 5.7).

use super::*;

#[test]
fn name_and_value_are_read_like_a_browser() {
    let long = "v".repeat(MAX_SIZE - 1);
    let too_long = "v".repeat(MAX_SIZE);
    for (written, expected) in [
        ("a=1", "a=1"),
        (" a = 1 ; Path=/", "a=1"),
        ("a=1=2", "a=1=2"),
        ("a=\"x y\"", "a=\"x y\""),
        ("a=", "a="),
        // Sans « = », tout est la valeur d'un cookie sans nom.
        ("seul", "seul"),
        ("=seul", "seul"),
        ("a=\t", "a="),
        ("", ""),
        (" ; Path=/", ""),
        ("=", ""),
        // Un caractère de contrôle annule la ligne entière.
        ("a=1\u{1}", ""),
        ("a=1\u{7f}", ""),
        ("a=1; Path=/\u{0}", ""),
        (&format!("a={long}"), &format!("a={long}")),
        (&format!("a={too_long}"), ""),
    ] {
        assert_eq!(echo("http://a.test/", written), expected, "{written:?}");
    }
}

/// D-SAFE-03 : une valeur reçue n'est jamais relue comme gabarit.
#[test]
fn a_template_in_a_cookie_comes_back_unchanged() {
    let value = "a={{host}}{% x %}${b}";
    assert_eq!(echo("http://a.test/", value), value);
}

/// Elles se lisent en ISO-8859-1, comme partout où un serveur les répète.
#[test]
fn bytes_that_are_not_text_come_back_unchanged() {
    let jar = Jar::default();
    let from = url("http://a.test/");
    jar.receive(&from, b"nom=Ren\xe9\xff; Path=/");
    // Un nom, lui, doit pouvoir être désigné.
    jar.receive(&from, b"n\xe9=1");

    let line = jar.line(&from, SiteContext::Same).unwrap();
    let shown = jar.header(&from, SiteContext::Same).unwrap();

    assert_eq!(*line, b"nom=Ren\xe9\xff");
    assert_eq!(shown.value, "nom=Ren\u{e9}\u{ff}");
    let key = &jar.list()[0].key;
    assert_eq!(jar.value(key).unwrap().expose(), "Ren\u{e9}\u{ff}");
}

#[test]
fn domain_belongs_to_the_server_that_sets_it() {
    for (from, domain, kept) in [
        ("http://x.a.test/", "", Some("x.a.test")),
        ("http://x.a.test/", "a.test", Some(".a.test")),
        ("http://x.a.test/", ".a.test", Some(".a.test")),
        ("http://x.a.test/", "X.A.TEST", Some(".x.a.test")),
        ("http://x.a.test/", "y.a.test", None),
        ("http://x.a.test/", "z.x.a.test", None),
        ("http://xa.test/", "a.test", None),
        ("http://x.a.test/", "b.test", None),
        ("http://x.a.test/", "..a.test", None),
        ("http://x.a.test/", "a.test.", None),
        ("http://x.a.test/", "é.test", None),
        // Suffixes que se partagent des sites sans rapport.
        ("http://x.a.test/", "test", None),
        ("http://exemple.com/", "com", None),
        ("http://exemple.co.uk/", "co.uk", None),
        (
            "http://exemple.co.uk/",
            "exemple.co.uk",
            Some(".exemple.co.uk"),
        ),
        ("http://moi.github.io/", "github.io", None),
        ("http://a.xn--55qx5d.cn/", "xn--55qx5d.cn", None),
        ("http://exemple.com./", "com.", None),
        ("http://app.intranet/", "intranet", None),
        ("http://app.localhost/", "localhost", None),
        // Le serveur est lui-même ce suffixe : le cookie n'est que pour lui.
        ("http://github.io/", "github.io", Some("github.io")),
        ("http://localhost/", "localhost", Some("localhost")),
        // Une adresse IP n'a pas de sous-domaine.
        ("http://127.0.0.1/", "127.0.0.1", Some("127.0.0.1")),
        ("http://127.0.0.1/", "0.0.1", None),
        ("http://[::1]/", "[::1]", Some("[::1]")),
    ] {
        let jar = filled(&[(from, &format!("a=1; Domain={domain}"))]);
        let found = jar.list().pop().map(|cookie| cookie.key.domain);
        assert_eq!(found.as_deref(), kept, "{domain} depuis {from}");
    }
    // Le dernier attribut compte seul.
    let last = filled(&[("http://x.a.test/", "a=1; Domain=b.test; Domain=a.test")]);
    assert_eq!(last.list()[0].key.domain, ".a.test");
}

#[test]
fn path_defaults_to_the_folder_of_the_address() {
    for (from, attribute, expected) in [
        ("http://a.test", "", "/"),
        ("http://a.test/x", "", "/"),
        ("http://a.test/x/y?z=/w", "", "/x"),
        ("http://a.test/x/y/", "", "/x/y"),
        ("http://a.test/x/y", "; Path=/w", "/w"),
        ("http://a.test/x/y", "; Path=w", "/x"),
        ("http://a.test/x/y", "; Path=/w; path=", "/x"),
    ] {
        let jar = filled(&[(from, &format!("a=1{attribute}"))]);
        assert_eq!(jar.list()[0].key.path, expected, "{from} {attribute}");
    }
}

#[test]
fn expiry_follows_max_age_then_expires() {
    let after = |days: u32| Some(now() + DAY * days);
    let gone = None;
    for (attributes, expected) in [
        ("", Some(None)),
        ("; Max-Age=86400", Some(after(1))),
        ("; Expires=Fri, 02 Jan 2026 00:00:00 GMT", Some(after(1))),
        (
            "; Max-Age=86400; Expires=Thu, 01 Jan 1970 00:00:00 GMT",
            Some(after(1)),
        ),
        (
            "; Expires=Mon, 05 Jan 2026 00:00:00 GMT; Max-Age=86400",
            Some(after(1)),
        ),
        ("; Max-Age=0", gone),
        ("; Max-Age=-1", gone),
        ("; Max-Age=-99999999999999999999999", gone),
        ("; Expires=Wed, 31 Dec 2025 23:59:59 GMT", gone),
        // Illisible : comme absent.
        ("; Max-Age=", Some(None)),
        ("; Max-Age=1.5", Some(None)),
        ("; Max-Age=-", Some(None)),
        ("; Max-Age=+5", Some(None)),
        ("; Expires=demain", Some(None)),
        // Plafond de 400 jours.
        ("; Max-Age=99999999999999999999999", Some(after(400))),
        ("; Expires=Fri, 01 Jan 2999 00:00:00 GMT", Some(after(400))),
    ] {
        let jar = Jar::default();
        jar.receive_at(
            &url("http://a.test/"),
            format!("a=1{attributes}").as_bytes(),
            now(),
        );
        let shelf = jar.0.lock().unwrap();
        let found = shelf.cookies.first().map(|cookie| cookie.expires_at);
        assert_eq!(found, expected, "{attributes}");
    }
}

/// RFC 6265bis, section 5.6 : un attribut trop long est ignoré, pas le cookie.
#[test]
fn an_attribute_too_long_is_ignored() {
    for (length, is_read) in [(1024, true), (1025, false)] {
        let path = format!("/{}", "p".repeat(length - 1));
        let jar = filled(&[("http://a.test/", &format!("a=1; Path={path}"))]);
        let expected = if is_read { &*path } else { "/" };
        assert_eq!(jar.list()[0].key.path, expected, "{length}");
    }
}

/// Formes rencontrées, et celles que la norme refuse.
#[test]
fn dates_are_read_in_any_usual_form() {
    let read = |date: &str| {
        let line = format!("a=1; Expires={date}");
        let long_ago = SystemTime::UNIX_EPOCH;
        SetCookie::parse(line.as_bytes(), long_ago + DAY * 11_000)
            .and_then(|cookie| cookie.accept(&url("http://a.test/")))
            .and_then(|cookie| cookie.expires_at)
            .map(|at| at.duration_since(long_ago).unwrap().as_secs())
    };
    for date in [
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
        "6 november 94 8:49:37",
        "08:49:37 1994 Nov 6",
    ] {
        assert_eq!(read(date), Some(784_111_777), "{date}");
    }
    assert_eq!(read("29 Feb 2000 00:00:00"), Some(951_782_400));
    for date in [
        "30 Feb 1994 00:00:00",
        "06 Nov 1994",
        "06 Nov 1994 24:00:00",
        "06 Nov 1994 08:60:00",
        "Nov 1994 08:49:37",
        "06 Brumaire 1994 08:49:37",
        "06 Nov 1600 08:49:37",
        "",
    ] {
        assert_eq!(read(date), None, "{date}");
    }
}

#[test]
fn secure_needs_a_trustworthy_origin() {
    for (from, is_kept) in [
        ("https://a.test/", true),
        ("http://a.test/", false),
        ("http://localhost:8080/", true),
        ("http://app.localhost/", true),
        ("http://127.0.0.1/", true),
        ("http://[::1]/", true),
        ("http://192.168.1.1/", false),
    ] {
        let jar = filled(&[(from, "a=1; Secure")]);
        assert_eq!(jar.list().len(), usize::from(is_kept), "{from}");
    }
    // `SameSite=None` exige `Secure`.
    assert_eq!(echo("https://a.test/", "a=1; SameSite=None"), "");
    assert_eq!(echo("https://a.test/", "a=1; SameSite=None; Secure"), "a=1");
}

/// Une réponse en clair se forge en route : elle ne remplace pas un cookie posé en `https`.
#[test]
fn a_plain_response_cannot_shadow_a_secure_cookie() {
    let secure = (
        "https://x.a.test/",
        "a=vrai; Secure; Domain=a.test; Path=/p",
    );
    for (from, forged, is_kept) in [
        ("http://x.a.test/", "a=faux; Domain=a.test; Path=/p", false),
        ("http://x.a.test/", "a=faux; Path=/p/q", false),
        ("http://a.test/", "a=faux; Domain=a.test; Path=/p", false),
        ("http://x.a.test/", "a=faux; Path=/", true),
        ("http://x.a.test/", "b=faux; Path=/p", true),
        ("http://b.test/", "a=faux; Path=/p", true),
        ("https://x.a.test/", "a=faux; Path=/p", true),
    ] {
        let jar = filled(&[secure, (from, forged)]);
        assert_eq!(
            jar.list().len(),
            1 + usize::from(is_kept),
            "{forged} depuis {from}"
        );
        assert_eq!(sent(&jar, "https://a.test/p"), "a=vrai");
    }
}

#[test]
fn prefixes_keep_their_promises() {
    for (from, written, is_kept) in [
        ("https://a.test/", "__Secure-a=1; Secure", true),
        ("https://a.test/", "__Secure-a=1", false),
        ("https://a.test/", "__SECURE-a=1", false),
        ("https://a.test/", "__Host-a=1; Secure; Path=/", true),
        ("https://a.test/", "__Host-a=1; Secure", false),
        ("https://a.test/", "__Host-a=1; Path=/", false),
        ("https://a.test/", "__host-a=1; Secure; Path=/x", false),
        (
            "https://a.test/",
            "__Host-a=1; Secure; Path=/; Domain=a.test",
            false,
        ),
        // Sans nom, la valeur seule serait lue comme un nom.
        ("https://a.test/", "=__Host-a=1; Secure; Path=/", false),
        ("https://a.test/", "__Secure-a; Secure", false),
    ] {
        let jar = filled(&[(from, written)]);
        assert_eq!(jar.list().len(), usize::from(is_kept), "{written}");
    }
}

#[test]
fn replacing_keeps_the_place_and_an_expired_one_deletes() {
    let from = "http://a.test/";
    let jar = filled(&[(from, "a=1"), (from, "b=2"), (from, "a=3")]);
    assert_eq!(sent(&jar, from), "a=3; b=2");

    // Autre chemin, ou autre étendue : un autre cookie.
    jar.receive_at(&url(from), b"a=4; Path=/x", now());
    jar.receive_at(&url(from), b"a=5; Domain=a.test", now());
    assert_eq!(sent(&jar, "http://a.test/x"), "a=4; a=3; b=2; a=5");

    jar.receive_at(&url(from), b"a=; Max-Age=0", now());
    assert_eq!(sent(&jar, "http://a.test/x"), "a=4; b=2; a=5");
}

#[test]
fn an_expired_cookie_is_no_longer_sent() {
    let jar = filled(&[
        ("http://a.test/", "a=1; Max-Age=60"),
        ("http://a.test/", "b=2"),
    ]);
    let at = |seconds| {
        let later = now() + Duration::from_secs(seconds);
        sent_at(&jar, "http://a.test/", SiteContext::Same, later)
    };
    assert_eq!(at(59), "a=1; b=2");
    assert_eq!(at(60), "b=2");
}

/// Un serveur hostile ne remplit pas la mémoire, et ne chasse pas ses cookies `Secure` les premiers.
#[test]
fn numbers_are_bounded_oldest_and_insecure_first() {
    let jar = filled(&[
        ("https://a.test/", "sur=1; Secure"),
        ("https://a.test/", "vieux=1"),
        ("https://a.test/", "employe=1; Path=/ailleurs"),
    ]);
    for n in 0..MAX_PER_DOMAIN - 3 {
        jar.receive_at(&url("https://a.test/"), format!("n{n}=1").as_bytes(), now());
    }
    assert_eq!(jar.list().len(), MAX_PER_DOMAIN);
    sent(&jar, "https://a.test/ailleurs");
    jar.receive_at(&url("https://a.test/"), b"nouveau=1", now());
    jar.receive_at(&url("https://b.test/"), b"ailleurs=1", now());

    let names: Vec<_> = jar
        .list()
        .into_iter()
        .map(|cookie| cookie.key.name)
        .collect();
    assert_eq!(names.len(), MAX_PER_DOMAIN + 1);
    for name in ["sur", "nouveau", "ailleurs"] {
        assert!(names.iter().any(|kept| kept == name), "{name}");
    }

    for n in 0..MAX_COOKIES + 5 {
        let from = url(&format!("https://h{n}.test/"));
        jar.receive_at(&from, b"a=1", now());
    }
    let kept = jar.list();
    assert_eq!(kept.len(), MAX_COOKIES);
    assert!(kept.iter().any(|cookie| cookie.key.name == "sur"));
}

/// Un hôte à nombreux niveaux n'a pas une part par niveau : il chasserait les sessions des autres sites.
#[test]
fn a_site_has_one_share_whatever_its_subdomains() {
    let fill = |jar: &Jar, host: &str, domains: &[&str]| {
        for (at, domain) in domains.iter().enumerate() {
            for n in 0..MAX_PER_DOMAIN {
                let set_cookie = format!("n{at}-{n}=1; Domain={domain}");
                jar.receive_at(
                    &url(&format!("http://{host}/")),
                    set_cookie.as_bytes(),
                    now(),
                );
            }
        }
    };
    let jar = filled(&[("https://banque.test/", "session=vrai")]);
    fill(
        &jar,
        "x.y.pirate.test",
        &["", "pirate.test", "y.pirate.test"],
    );
    let own = |jar: &Jar, end: &str| {
        let kept = jar.list().into_iter();
        kept.filter(|cookie| cookie.key.domain.ends_with(end))
            .count()
    };
    assert_eq!(own(&jar, "pirate.test"), MAX_PER_DOMAIN);
    assert_eq!(sent(&jar, "https://banque.test/"), "session=vrai");

    // Sans rapport entre eux : chacun a la sienne.
    for host in [
        "moi.github.io",
        "toi.github.io",
        "10.0.0.1",
        "10.1.0.1",
        "[::1]",
        "[::2]",
    ] {
        fill(&jar, host, &[""]);
        assert_eq!(own(&jar, host), MAX_PER_DOMAIN, "{host}");
    }
    assert_eq!(jar.list().len(), 1 + 7 * MAX_PER_DOMAIN);
}
