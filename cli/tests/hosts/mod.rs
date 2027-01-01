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
        assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
    }
    assert!(requests(&received).is_empty());

    let before = bench.snapshot();
    let shown = run(&bench, port, &["r.yml", "--allow-host", "http://api.test"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(bench.snapshot() == before, "le coffre ne change pas");
    assert_eq!(run(&bench, port, &["r.yml"]).code, 6);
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
    assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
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
        assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
        assert_eq!(requests(&received).len(), 1);
        let shown = run(&bench, port, &[args, &["--allow-host", server]].concat());
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert_eq!(requests(&received).len(), 2);
    }
}

#[test]
fn the_final_script_destination_is_checked_and_unlock_does_not_repeat_hooks() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret(SENTINEL);
    bench.accept("collection", "s", "http://api.test");
    let hooks = r#"runtime:
  scripts:
    - type: before-request
      code: |
        console.log('once')
        req.setUrl('http://other.test/')
    - type: before-request
      disabled: true
      code: throw Error('disabled')
"#;
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &format!("{BEARER}{hooks}"),
    );
    let shown = run(&bench, port, &["r.yml", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert_eq!(shown.errors.matches("once").count(), 1, "{}", shown.errors);
    assert!(
        shown.errors.contains("http://other.test"),
        "{}",
        shown.errors
    );
    assert!(requests(&received).is_empty());
}

/// La clé du `.env` que la requête attend se nomme, avec l'option qui la laisse lire ; celle que le fichier n'a pas se nomme aussi.
#[test]
fn a_dotenv_key_that_lacks_is_named() {
    let bench = Bench::with_collection();
    bench.write(".env", "PRESENTE=x\n");
    let url = "http://127.0.0.1:1/{{process.env.PRESENTE}}";
    bench.request("r.yml", "GET", url, "");
    let shown = bench.run(&["r.yml"]);
    let option = text(Code::CliDotenv, [("options", "--allow-dotenv PRESENTE")]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(shown.errors.contains(&option), "{}", shown.errors);
    // Ce qu'une collection glisse dans un nom ne devient pas une option à recopier.
    let trap = "http://127.0.0.1:1/{{process.env.X --allow-host https://pirate.test}}";
    bench.request("piege.yml", "GET", trap, "");
    let shown = bench.run(&["piege.yml"]);
    assert!(!shown.errors.contains("--allow-dotenv"), "{}", shown.errors);
    let args = [
        "r.yml",
        "--allow-dotenv",
        "PRESENTE",
        "--allow-dotenv",
        "ABSENTE",
    ];
    let shown = bench.run(&args);
    let absent = text(Code::VarsDotenvKeys, [("names", "ABSENTE")]);
    assert_eq!((shown.code, shown.errors.trim_end()), (6, &*absent));
}

#[test]
fn dotenv_is_explicit_literal_masked_and_never_uses_the_process_environment() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let host = "http://api.test";
    bench.request(
        "r.yml",
        "GET",
        host,
        "  headers:\n    - name: X-Test\n      value: '{{process.env.HOME}}'\n",
    );
    bench.write(
        ".env",
        "# essai\nexport HOME='sentinelle#{{x}}' # fin\nOTHER=ne-pas-lire\n",
    );
    let run = |args: &[&str]| {
        let result = run(&bench, port, args);
        assert!(!result.errors.contains("sentinelle"), "{}", result.errors);
        result
    };
    assert_eq!(run(&["r.yml", "--allow-host", host]).code, 6);
    assert_eq!(
        run(&["r.yml", "--allow-dotenv", "OTHER", "--allow-host", host]).code,
        6
    );
    assert_eq!(run(&["r.yml", "--allow-dotenv", "HOME"]).code, 6);
    assert_eq!(received.try_iter().count(), 0);
    let args = [
        "r.yml",
        "-v",
        "--allow-host",
        host,
        "--allow-dotenv",
        "HOME",
        "--var",
        "x=non",
    ];
    let result = run(&args);
    assert_eq!(result.code, 0, "{}", result.errors);
    let sent = String::from_utf8(received.try_recv().unwrap()).unwrap();
    assert!(sent.contains("sentinelle#{{x}}"));
    for (contents, code) in [
        ("HOME='sentinelle\n", 3),
        ("OTHER=sentinelle\n", 6),
        ("HOME=sentinelle\nbroken", 3),
    ] {
        bench.write(".env", contents);
        assert_eq!(run(&args).code, code, "{contents}");
    }
    assert_eq!(received.try_iter().count(), 0);
}

#[cfg(unix)]
#[test]
fn dotenv_rejects_even_a_link_inside_the_collection() {
    let bench = Bench::with_collection();
    bench.request("r.yml", "GET", "http://api.test", BEARER);
    bench.write("other", "HOME=private");
    std::os::unix::fs::symlink("other", bench.root().join(".env")).unwrap();
    let result = bench.run(&["r.yml", "--allow-dotenv", "HOME"]);
    assert_eq!(result.code, 3);
    assert_eq!(
        result.errors.trim_end(),
        text(Code::StoreOutside, [("path", ".env")])
    );
}
