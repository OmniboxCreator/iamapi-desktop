//! Ce qui part vers une adresse (RFC 6265bis, section 5.8).

use super::*;
use crate::request::distinct;

const LOGIN: &str = "https://x.a.test/dossier/page";

#[test]
fn only_the_right_host_and_path_receive_a_cookie() {
    let jar = filled(&[
        (LOGIN, "seul=1; Path=/"),
        (LOGIN, "large=2; Domain=a.test; Path=/"),
        (LOGIN, "chemin=3"),
        (LOGIN, "sur=4; Secure; Path=/"),
        (LOGIN, "barre=5; Path=/dossier/"),
    ]);
    for (to, expected) in [
        ("https://x.a.test/", "seul=1; large=2; sur=4"),
        ("https://X.A.TEST:8443/", "seul=1; large=2; sur=4"),
        ("http://x.a.test/", "seul=1; large=2"),
        ("https://a.test/", "large=2"),
        ("https://y.x.a.test/", "large=2"),
        ("https://xa.test/", ""),
        ("https://b.test/", ""),
        // Le plus précis d'abord, puis le plus ancien.
        (
            "https://x.a.test/dossier/z",
            "barre=5; chemin=3; seul=1; large=2; sur=4",
        ),
        (
            "https://x.a.test/dossier",
            "chemin=3; seul=1; large=2; sur=4",
        ),
        ("https://x.a.test/dossiers", "seul=1; large=2; sur=4"),
        (
            "https://x.a.test/dossier?q=/x",
            "chemin=3; seul=1; large=2; sur=4",
        ),
    ] {
        assert_eq!(sent(&jar, to), expected, "{to}");
    }
}

#[test]
fn an_address_never_matches_as_a_name() {
    let jar = filled(&[("http://127.0.0.1/", "a=1"), ("http://[::1]/", "b=2")]);
    assert_eq!(sent(&jar, "http://127.0.0.1:81/"), "a=1");
    assert_eq!(sent(&jar, "http://[::1]:81/"), "b=2");
    for other in [
        "http://1.127.0.0.1.test/",
        "http://127.0.0.2/",
        "http://localhost/",
    ] {
        assert_eq!(sent(&jar, other), "", "{other}");
    }
}

/// F-RESP-13, et le développement local : `Secure` part aussi vers ce poste.
#[test]
fn secure_cookies_reach_localhost_in_clear() {
    for (local, elsewhere) in [
        ("http://localhost:3000/", "http://a.test/"),
        ("http://127.0.0.1:3000/", "http://10.0.0.1/"),
    ] {
        assert_eq!(echo(local, "a=1; Secure"), "a=1", "{local}");
        assert_eq!(echo(elsewhere, "a=1; Secure"), "", "{elsewhere}");
    }
}

#[test]
fn another_site_only_leads_to_what_it_may() {
    let to = "https://a.test/";
    let jar = filled(&[
        (to, "strict=1; SameSite=Strict"),
        (to, "lax=2; SameSite=Lax"),
        (to, "aucun=3; SameSite=None; Secure"),
        (to, "muet=4"),
        (to, "faute=5; SameSite=Autre"),
    ]);
    for (is_same_site, method, expected) in [
        (true, "POST", "strict=1; lax=2; aucun=3; muet=4; faute=5"),
        (false, "GET", "lax=2; aucun=3; muet=4; faute=5"),
        (false, "HEAD", "lax=2; aucun=3; muet=4; faute=5"),
        (false, "POST", "aucun=3"),
        (false, "DELETE", "aucun=3"),
        (false, "get", "aucun=3"),
    ] {
        let context = SiteContext::new(is_same_site, method);
        assert_eq!(
            sent_at(&jar, to, context, now()),
            expected,
            "{is_same_site} {method}"
        );
    }
}

#[test]
fn a_site_is_a_scheme_and_a_registrable_domain() {
    for (one, other, expected) in [
        ("https://a.test/x", "https://a.test:8443/y", true),
        ("https://x.a.test/", "https://y.a.test/", true),
        ("https://a.test/", "https://b.test/", false),
        ("https://a.test/", "http://a.test/", false),
        ("https://a.co.uk/", "https://b.co.uk/", false),
        ("https://x.a.co.uk/", "https://a.co.uk/", true),
        ("https://moi.github.io/", "https://toi.github.io/", false),
        ("https://a.test./", "https://x.a.test./", true),
        ("http://127.0.0.1/", "http://127.0.0.1:81/", true),
        // Pas des sous-domaines de « 0.1 ».
        ("http://127.0.0.1/", "http://10.0.0.1/", false),
        ("http://localhost/", "http://localhost:3000/", true),
        ("http://localhost/", "http://127.0.0.1/", false),
        ("http://serveur/", "http://autre/", false),
    ] {
        assert_eq!(same_site(&url(one), &url(other)), expected, "{one} {other}");
        assert_eq!(same_site(&url(other), &url(one)), expected, "{other} {one}");
    }
}

#[test]
fn the_header_is_sensitive_and_absent_when_empty() {
    let jar = filled(&[("http://a.test/", "a=1")]);

    let header = jar
        .header(&url("http://a.test/"), SiteContext::Same)
        .unwrap();

    assert_eq!(
        (&*header.name, &*header.value, header.sensitive),
        ("Cookie", "a=1", true)
    );
    assert!(
        jar.header(&url("http://b.test/"), SiteContext::Same)
            .is_none()
    );
}

/// Une valeur assez longue pour être une session est cherchée seule ; « 1 » ou « fr-FR », avec son nom, sans quoi tout
/// deviendrait illisible. Chaque écriture de la valeur a sa propre longueur. Les guillemets peuvent être encodés eux aussi,
/// ou protéger d'autres signes : `\"` pour tous, `\054` pour Python.
#[test]
fn what_must_be_hidden_depends_on_the_length() {
    for (pair, expected) in [
        (" session=abcdefgh", &["abcdefgh"][..]),
        ("theme=1", &["theme=1"]),
        ("seul", &["seul"]),
        (" ", &[]),
        ("lang=\"fr-FR\"", &["lang=\"fr-FR\"", "lang=fr-FR"]),
        ("n=%31%32%33", &["%31%32%33", "n=123"]),
        (
            "s=\"a%2Fb+c%C3%A9\"",
            &["\"a%2Fb+c%C3%A9\"", "a%2Fb+c%C3%A9", "s=a/b cé", "s=a/b+cé"],
        ),
        (
            "s=%22abcd/efgh%22",
            &["\"abcd/efgh\"", "%22abcd/efgh%22", "abcd/efgh"],
        ),
        (
            r#"s="abcd\"efgh""#,
            &[r#""abcd\"efgh""#, r#"abcd"efgh"#, r#"abcd\"efgh"#],
        ),
        (
            r#"s="abcd\054\303\251ef""#,
            &[r#""abcd\054\303\251ef""#, "abcd,éef", r"abcd\054\303\251ef"],
        ),
    ] {
        let hidden = distinct(secrets(pair));
        let hidden: Vec<_> = hidden.iter().map(Secret::expose).collect();
        assert_eq!(hidden, expected, "{pair}");
    }
}

/// Partagé entre les envois.
#[test]
fn a_jar_can_be_shared() {
    fn shared<T: Send + Sync>() {}
    shared::<Jar>();
}
