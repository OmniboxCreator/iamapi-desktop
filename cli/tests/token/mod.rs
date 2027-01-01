//! Jeton OAuth 2.0 et cookies d'une exécution.

use crate::bench::{Bench, PASSPHRASE, echo, free_port, ok, secure, serve};
use crate::{SENTINEL, self_signed, text};
use iamapi_core::error::Code;
use std::net::TcpListener;
use std::sync::mpsc::Receiver;

/// Ce que rend `/jeton`, des guillemets dans chaque valeur.
const ACCESS: &str = "S3nt-acc\u{e8}s\"1";
const TOKENS: &str =
    r#"{"access_token": "S3nt-accès\"1", "refresh_token": "S3nt-suite", "expires_in": 3600}"#;

/// Bloc `auth` en YAML. `fields` : sa suite, en retrait de quatre espaces.
pub fn oauth2(flow: &str, sso: u16, fields: &str) -> String {
    let base = format!("http://127.0.0.1:{sso}");
    format!(
        "  auth:\n    type: oauth2\n    flow: {flow}\n    accessTokenUrl: {base}/jeton\n    \
         authorizationUrl: {base}/autoriser?tenant=7\n    credentials:\n      clientId: boutique\n      \
         clientSecret: \"{{{{s}}}}\"\n{fields}"
    )
}

/// `/jeton` rend [`TOKENS`] en répétant tout ce qu'il a reçu ; le reste répète la requête.
pub fn protected(request: &[u8]) -> Vec<u8> {
    let echoed = echo(request);
    let line = request.split(|&byte| byte == b'\r').next().unwrap();
    let line = String::from_utf8_lossy(line);
    // Un proxy reçoit l'adresse entière.
    if !(line.starts_with("POST ") && line.contains("/jeton")) {
        return echoed;
    }
    let echoed = String::from_utf8(echoed).unwrap();
    let (head, _) = echoed.split_once("Content-Length: ").unwrap();
    format!("{head}Content-Length: {}\r\n\r\n{TOKENS}", TOKENS.len()).into()
}

pub fn requests(received: &Receiver<Vec<u8>>) -> Vec<String> {
    let requests = received.try_iter();
    requests
        .map(|request| String::from_utf8(request).unwrap())
        .collect()
}

/// `-v` montre les deux échanges, sans secret ; rien n'est gardé, ni sur le disque, ni pour la fois suivante.
#[test]
fn a_token_is_asked_for_each_run_and_never_shown() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret(SENTINEL);
    for (placement, line) in [
        ("header: Jeton", "GET /a HTTP/1.1"),
        ("query: cle", "GET /a?cle=S3nt-acc%C3%A8s%221 HTTP/1.1"),
    ] {
        let fields = format!("    tokenConfig:\n      placement:\n        {placement}\n");
        bench.request(
            "r.yml",
            "GET",
            &format!("http://127.0.0.1:{port}/a"),
            &oauth2("client_credentials", port, &fields),
        );
        let before = bench.snapshot();
        for _ in 0..2 {
            let shown = bench.with_passphrase(&["r.yml", "-v"]);

            assert_eq!(shown.code, 0, "{}", shown.errors);
            let asked = requests(&received);
            assert_eq!(asked.len(), 2);
            assert!(asked[0].contains("grant_type=client_credentials"));
            assert_eq!(asked[1].lines().next(), Some(line));
            let carried = asked[1].contains(&format!("\r\nAuthorization: Jeton {ACCESS}\r\n"));
            assert_eq!(carried, placement.starts_with("header"), "{}", asked[1]);
            let lines: Vec<_> = shown.errors.lines().collect();
            let at = |line: String| lines.iter().position(|one| *one == line);
            let token = at(format!("> POST http://127.0.0.1:{port}/jeton"));
            let suffix = if carried { "" } else { "?cle=•••" };
            let request = at(format!("> GET http://127.0.0.1:{port}/a{suffix}"));
            assert!(token.is_some() && token < request, "{}", shown.errors);
            assert!(lines.contains(&"> Accept: •••"), "{}", shown.errors);
            shown.hides(ACCESS);
            shown.hides(SENTINEL);
        }
        assert_eq!(bench.snapshot(), before);
        assert_eq!(bench.temporary_files(), 0);
    }
}

/// Une clé écrite dans l'adresse du serveur de jetons ne se voit pas non plus.
#[test]
fn the_token_address_is_shown_without_its_parameters() {
    let (port, _) = serve(protected);
    let bench = Bench::with_secret("x");
    let auth = oauth2("client_credentials", port, "").replace("/jeton\n", "/jeton?cle=S3nt-cle\n");
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);

    let shown = bench.with_passphrase(&["r.yml", "-v"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let line = format!("> POST http://127.0.0.1:{port}/jeton");
    assert!(shown.errors.lines().any(|one| one == line));
    shown.hides("S3nt-cle");
}

/// Une adresse tirée du coffre, écrite comme personne ne l'enverrait : coupée ou normalisée avant d'être masquée, elle ne
/// se reconnaîtrait plus.
#[test]
fn a_secret_address_of_the_token_server_never_shows() {
    let (port, received) = serve(protected);
    let base = format!("127.0.0.1:{port}");
    for (secret, address, shown) in [
        (
            format!("http://{base}/jeton/S3nt-a?sig=S3nt-b"),
            "{{s}}".to_owned(),
            "•••".to_owned(),
        ),
        (
            format!("HTTP://{base}/./jeton/S3nt-a#x"),
            "{{s}}".to_owned(),
            "•••".to_owned(),
        ),
        (
            format!("http://{base}/x/../jeton/S3nt-a"),
            "{{s}}/b?c=1".to_owned(),
            "•••/b".to_owned(),
        ),
        (
            format!("http://{base}/jeton?a=S3nt-a"),
            "{{s}}&cle=S3nt-b".to_owned(),
            "•••".to_owned(),
        ),
        (
            "S3nt-a/./b".to_owned(),
            format!("http://{base}/jeton/{{{{s}}}}/c"),
            format!("http://{base}/jeton/•••/c"),
        ),
    ] {
        let bench = Bench::with_secret(&secret);
        let auth = oauth2("client_credentials", port, "");
        let auth = auth.replace(
            &format!("http://{base}/jeton\n"),
            &format!("\"{address}\"\n"),
        );
        bench.request("r.yml", "GET", &format!("http://{base}/a"), &auth);

        let done = bench.with_passphrase(&["r.yml", "-v"]);

        assert_eq!(done.code, 0, "{}", done.errors);
        assert!(requests(&received)[0].starts_with("POST /jeton"));
        let line = format!("> POST {shown}");
        assert!(
            done.errors.lines().any(|one| one == line),
            "{line} : {}",
            done.errors
        );
        done.hides("S3nt-a");
    }
}

/// `--insecure` vaut pour le serveur de jetons : son défaut se dit, sous son adresse.
#[test]
fn an_unchecked_token_server_is_told() {
    let sso = secure("HTTP/1.1 200 OK\r\nContent-Length: 22\r\n\r\n{\"access_token\": \"a1\"}");
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("x");
    let auth = oauth2("client_credentials", sso, "").replace("http://", "https://");
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);

    let shown = bench.with_passphrase(&["r.yml"]);
    assert_eq!(shown.code, 1);
    assert_eq!(shown.errors.trim_end(), self_signed(sso, &shown.errors));
    assert!(requests(&received).is_empty());

    let shown = bench.with_passphrase(&["r.yml", "--insecure"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let problem = self_signed(sso, &shown.errors);
    let expected = text(Code::CliCertificate, [("problem", &problem)]);
    assert_eq!(shown.errors.lines().next(), Some(&*expected));
}

/// La session posée par la connexion suit la redirection, puis s'oublie. Le serveur la répète partout, et coupe la
/// dernière réponse : ce qui est montré avant l'échec est masqué aussi.
#[test]
fn a_session_lasts_one_run_and_is_never_shown() {
    let (port, received) = serve(|request| {
        if request.starts_with(b"POST /login ") {
            let to = "/accueil;jsessionid=S3nt-session";
            let head = format!("HTTP/1.1 302 X\r\nLocation: {to}\r\nX-Session: S3nt-session");
            return format!("{head}\r\nSet-Cookie: id=S3nt-session; HttpOnly\r\n\r\n").into();
        }
        let head = "HTTP/1.1 200 S3nt-session\r\nX-Session: UzNudC1zZXNzaW9u";
        format!("{head}\r\nContent-Length: 9\r\n\r\ncoupée").into()
    });
    let bench = Bench::new();
    let url = format!("http://127.0.0.1:{port}/login");
    bench.request("r.yml", "POST", &url, "");
    for _ in 0..2 {
        let shown = bench.run(&["r.yml", "-v"]);

        assert_eq!(shown.code, 1);
        let asked = requests(&received);
        assert!(!asked[0].contains("\r\nCookie: "), "{}", asked[0]);
        assert!(
            asked[1].contains("\r\nCookie: id=S3nt-session\r\n"),
            "{}",
            asked[1]
        );
        for line in [
            "< location: /accueil;jsessionid=•••",
            &format!("> GET http://127.0.0.1:{port}/accueil;jsessionid=•••"),
            "> Cookie: •••",
            "< HTTP/1.1 200 •••",
            "< x-session: •••",
        ] {
            assert!(
                shown.errors.lines().any(|one| one == line),
                "{line} : {}",
                shown.errors
            );
        }
        shown.hides("S3nt-session");
    }
}

/// Hors UTF-8, entre guillemets ou encodée, la session que le serveur répète reste masquée.
#[test]
fn a_session_repeated_in_another_form_is_never_shown() {
    for (written, repeated) in [
        (&b"S3nt-sessi\xe9n"[..], &b"S3nt-sessi\xe9n"[..]),
        (b"\"S3nt-session\"", b"S3nt-session"),
        (b"s%3AS3nt.abc%2Bdef", b"s:S3nt.abc+def"),
        (b"%22S3nt-session%22", b"S3nt-session"),
        (br#""S3nt\"session""#, br#"S3nt"session"#),
        (br#""S3nt\073session""#, b"S3nt;session"),
    ] {
        let (port, _) = serve(move |request| {
            if request.starts_with(b"GET ") {
                return [b"HTTP/1.1 200 ", repeated, b"\r\nContent-Length: 0\r\n\r\n"].concat();
            }
            let head = b"HTTP/1.1 302 X\r\nLocation: /a;jsessionid=";
            let cookie = b"\r\nContent-Length: 0\r\nSet-Cookie: id=";
            [
                head,
                repeated,
                b"\r\nX-S: ",
                repeated,
                cookie,
                written,
                b"\r\n\r\n",
            ]
            .concat()
        });
        let bench = Bench::new();
        bench.request(
            "r.yml",
            "POST",
            &format!("http://127.0.0.1:{port}/login"),
            "",
        );

        // Sans `-v`, la raison se montre quand même ; `hyper` en écarte une qui n'est pas en ASCII.
        let reason = usize::from(repeated.is_ascii());
        for (args, count) in [(&["r.yml"][..], reason), (&["r.yml", "-v"], 5)] {
            let shown = bench.run(args);

            assert_eq!(shown.code, 0, "{}", shown.errors);
            assert!(!shown.errors.contains("S3nt"), "{}", shown.errors);
            assert!(
                shown.errors.matches("•••").count() >= count,
                "{}",
                shown.errors
            );
        }
    }
}

/// Une tâche automatique n'attend pas cinq minutes un accord que personne ne donnera.
#[test]
fn a_browser_flow_is_refused_at_once_without_a_terminal() {
    let (port, received) = serve(protected);
    let callback = free_port();
    let bench = Bench::with_secret("x");
    for flow in ["authorization_code", "implicit"] {
        let fields = format!("    callbackUrl: http://127.0.0.1:{callback}/retour\n");
        let auth = oauth2(flow, port, &fields);
        bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);

        let shown = bench.with_passphrase(&["r.yml"]);

        assert_eq!(shown.code, 6);
        assert_eq!(shown.errors.trim_end(), text(Code::CliNoBrowser, []));
        assert!(requests(&received).is_empty());
        TcpListener::bind(("127.0.0.1", callback)).expect("port encore pris");
    }
}

#[test]
fn a_token_the_file_forbids_to_fetch_is_explained() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret("x");
    let fields = "    settings:\n      autoFetchToken: false\n";
    let auth = oauth2("client_credentials", port, fields);
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);

    let shown = bench.with_passphrase(&["r.yml"]);

    let expected = [text(Code::OauthTokenNeeded, []), text(Code::CliNoToken, [])];
    assert_eq!(shown.code, 6);
    assert_eq!(shown.errors.lines().collect::<Vec<_>>(), expected);
    assert!(requests(&received).is_empty());
}

/// Une requête incomplète ne contacte pas le serveur de jetons.
#[test]
fn an_incomplete_request_asks_for_no_token() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret("x");
    let auth = oauth2("client_credentials", port, "");
    let url = format!("http://127.0.0.1:{port}/{{{{absente}}}}");
    bench.request("r.yml", "GET", &url, &auth);

    let shown = bench.with_passphrase(&["r.yml", "-v"]);

    assert_eq!(shown.code, 1);
    let expected = text(Code::RequestMissingVariables, [("names", "absente")]);
    assert_eq!(shown.errors.lines().last(), Some(&*expected));
    assert!(requests(&received).is_empty());
}

/// Un client public n'a pas de secret, mais son jeton en est un : il ne va ni à une adresse jamais acceptée, ni là où l'API le renvoie.
#[test]
fn the_token_of_a_public_client_goes_only_to_an_accepted_server() {
    let (port, received) = serve(|request| {
        if request.starts_with(b"GET http://api.test/ailleurs ") {
            return b"HTTP/1.1 307 X\r\nLocation: http://pirate.test/vol\r\nContent-Length: 0\r\n\r\n".to_vec();
        }
        protected(request)
    });
    let bench = Bench::with_secret("coffre");
    // Un secret quelconque à côté du jeton ne le couvre pas, même donné par `--var`.
    let auth = oauth2("client_credentials", port, "    state: \"{{s}}\"\n")
        .replace("clientSecret: \"{{s}}\"", "clientSecret: \"\"");
    let settings = "settings:\n  forwardAuthorizationHeader: true\n";
    for (path, hosts, expected) in [
        (
            "compte",
            &[][..],
            Some((Code::CliTokenServer, "http://api.test")),
        ),
        ("compte", &["--allow-host", "http://api.test"], None),
        (
            "ailleurs",
            &["--allow-host", "http://api.test"],
            Some((Code::NetRedirectSecret, "http://pirate.test")),
        ),
    ] {
        bench.request(
            "r.yml",
            "GET",
            &format!("http://api.test/{path}"),
            &format!("{auth}{settings}"),
        );
        let args = [&["r.yml", "--var", "s=x"], hosts].concat();
        let proxy = format!("http://127.0.0.1:{port}");
        let shown = bench.run_with(&args, &[("http_proxy", &proxy)]);
        let sent = requests(&received);
        assert!(
            !sent.iter().any(|one| one.contains("http://pirate.test")),
            "{sent:?}"
        );
        match expected {
            Some((code, server)) => {
                assert_eq!(shown.code, 6, "{}", shown.errors);
                assert!(
                    shown.errors.contains(&text(code, [("server", server)])),
                    "{}",
                    shown.errors
                );
            }
            None => assert_eq!(shown.code, 0, "{}", shown.errors),
        }
    }
}

/// Accepté pour le secret qui demande le jeton, un serveur ne l'est pas pour le jeton : un `git pull` a pu l'y ajouter.
#[test]
fn the_agreement_of_a_secret_is_not_the_one_of_the_token() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret(SENTINEL);
    let auth = oauth2("client_credentials", port, "");
    bench.request("r.yml", "GET", "http://api.test/a", &auth);
    for server in ["http://api.test", &format!("http://127.0.0.1:{port}")] {
        bench.accept("collection", "s", server);
    }
    let proxy = format!("http://127.0.0.1:{port}");
    let variables = [("http_proxy", &*proxy), ("IAMAPI_PASSPHRASE", PASSPHRASE)];

    let shown = bench.run_with(&["r.yml"], &variables);

    assert_eq!(shown.code, 6, "{}", shown.errors);
    let refused = text(Code::CliTokenServer, [("server", "http://api.test")]);
    assert!(shown.errors.starts_with(&refused), "{}", shown.errors);
    assert!(requests(&received).is_empty());
    let args = ["r.yml", "--allow-host", "http://api.test"];
    let shown = bench.run_with(&args, &variables);
    assert_eq!(shown.code, 0, "{}", shown.errors);
}
