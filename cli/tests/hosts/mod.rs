//! Un secret ne part que vers un serveur accepté dans l'application, ou par `--allow-host` (D-SEC-07). Un proxy local, celui du poste,
//! tient lieu de tous les serveurs.

use super::*;
use crate::bench::{PASSPHRASE, Shown};
use crate::token::requests;

const BEARER: &str = "  auth:\n    type: bearer\n    token: \"{{s}}\"\n";

fn run(bench: &Bench, port: u16, args: &[&str]) -> Shown {
    let proxy = format!("http://127.0.0.1:{port}");
    let variables = [("http_proxy", &*proxy), ("IAMAPI_PASSPHRASE", PASSPHRASE)];
    bench.run_with(args, &variables)
}

fn refusal<const N: usize>(code: Code, params: [(&'static str, &str); N], server: &str) -> String {
    let refused = text(code, params);
    format!("{refused}\n{}", text(Code::CliHost, [("server", server)]))
}

/// Un `git pull` a pu changer l'adresse : la commande ne demande rien, elle refuse et dit quoi écrire.
#[test]
fn a_secret_goes_only_to_a_server_the_user_accepted() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret(SENTINEL);
    bench.request("r.yml", "GET", "http://API.test/", BEARER);
    let new = [("name", "s"), ("server", "http://api.test")];
    let expected = refusal(Code::CliServer, new, "http://api.test");
    for args in [
        &["r.yml"][..],
        &["r.yml", "--allow-host", "http://api.test:81"],
        // Accepté en TLS, il ne l'est pas en clair.
        &["r.yml", "--allow-host", "https://api.test"],
    ] {
        let shown = run(&bench, port, args);
        assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
    }
    assert!(requests(&received).is_empty());

    let before = bench.snapshot();
    let shown = run(&bench, port, &["r.yml", "--allow-host", "http://api.test"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(bench.snapshot() == before, "le coffre ne change pas");
    assert_eq!(run(&bench, port, &["r.yml"]).code, 1);
    bench.accept("collection", "s", "http://api.test");
    assert_eq!(run(&bench, port, &["r.yml"]).code, 0);
    assert_eq!(requests(&received).len(), 2);

    // Donnée à la main, la valeur n'est pas au coffre : rien ne la retient.
    bench.request("r.yml", "GET", "http://autre.test/", BEARER);
    assert_eq!(run(&bench, port, &["r.yml", "--var", "s=x"]).code, 0);
}

/// Tiré d'un secret, le serveur à accepter ne se montre pas.
#[test]
fn a_secret_server_is_not_shown() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("S3nt.exemple.test");
    bench.request("r.yml", "GET", "http://{{s}}/", "");
    let shown = run(&bench, port, &["r.yml"]);
    let server = "http://•••";
    let expected = refusal(Code::CliServer, [("name", "s"), ("server", server)], server);
    assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
    assert!(requests(&received).is_empty());
}

/// Le corps ne suit une redirection que là où ses secrets peuvent aller, valeur de `--var` comprise.
#[test]
fn a_secret_body_does_not_follow_a_redirection_elsewhere() {
    let head = "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://autre.test/\r\nContent-Length: 0\r\n\r\n";
    let (port, received) =
        serve(
            move |request| match request.starts_with(b"POST http://api.test/") {
                true => head.as_bytes().to_vec(),
                false => ok(request),
            },
        );
    let bench = Bench::with_secret(SENTINEL);
    let body = "  body:\n    type: text\n    data: \"{{s}}\"\n";
    bench.request("r.yml", "POST", "http://api.test/", body);
    bench.accept("collection", "s", "http://api.test");
    let server = "http://autre.test";
    let expected = refusal(Code::NetRedirectSecret, [("server", server)], server);
    for args in [&["r.yml"][..], &["r.yml", "--var", "s=x"]] {
        let shown = run(&bench, port, args);
        assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
        assert_eq!(requests(&received).len(), 1);
        let shown = run(&bench, port, &[args, &["--allow-host", server]].concat());
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert_eq!(requests(&received).len(), 2);
    }
}
