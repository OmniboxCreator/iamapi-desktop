//! La commande construite, lancée contre des serveurs locaux.
//!
//! Elle tourne en mode portable, dans un dossier temporaire : ni le vrai dossier de données, ni le trousseau ne sont
//! touchés. `IAMAPI_BIN` désigne un exécutable construit ailleurs, pour la VM Windows.

// Sans quoi clippy ne sait pas que `unwrap` y sert à des tests.
#[cfg(test)]
mod bench;
#[cfg(test)]
mod docs;
#[cfg(test)]
mod external;
#[cfg(test)]
mod hooks;
#[cfg(test)]
mod hosts;
#[cfg(test)]
mod logins;
#[cfg(test)]
mod proxied;
#[cfg(test)]
mod script;
#[cfg(test)]
mod series;
#[cfg(test)]
mod signed;
#[cfg(test)]
mod token;
#[cfg(test)]
mod trust;
#[cfg(test)]
#[cfg(unix)]
mod unix;

use bench::{Bench, client, countdown, echo, ok, reply, secure, secure_for, serve, status};
use iamapi_core::error::{Code, Error};
use iamapi_core::i18n::{Lang, message};
use std::io::Read;
use std::process::{Command, Stdio};

/// Le guillemet et l'espace changent d'écriture en JSON et dans une URL.
const SENTINEL: &str = "S3nt\"in elle&é";

/// Texte attendu, dans la langue de ce poste : c'est aussi celle de la commande.
fn text<const N: usize>(code: Code, params: [(&'static str, &str); N]) -> String {
    let params = params.map(|(name, value)| (name, value.to_owned()));
    message(Lang::system(), &Error::new(code, params))
}

/// Toutes les valeurs d'un octet, sauts de ligne et octets nuls compris.
#[test]
fn the_body_goes_alone_and_untouched_to_the_output() {
    let body: Vec<u8> = (0..=255).cycle().take(100_000).collect();
    let (port, _) = serve(reply("X-Recu: 1\r\n", &body));
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("127.0.0.1:{port}/x"), "");

    let shown = bench.run(&["r.yml"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.output == body, "{} octets", shown.output.len());
    let lines: Vec<_> = shown.errors.lines().collect();
    assert_eq!(lines.len(), 1, "{}", shown.errors);
    assert!(lines[0].starts_with("HTTP/1.1 200 OK (") && lines[0].ends_with(" ms)"));
    assert_eq!(bench.temporary_files(), 0);
}

#[test]
fn the_body_can_go_to_a_file_instead() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request("r.yml", "POST", &format!("http://127.0.0.1:{port}/"), "");
    bench.write("sortie.txt", "contenu plus long, à remplacer");

    let shown = bench.run(&["r.yml", "--output", "sortie.txt"]);
    assert_eq!(
        (shown.code, &*shown.output),
        (0, &b""[..]),
        "{}",
        shown.errors
    );
    assert_eq!(bench.read("sortie.txt"), "ok");
    assert_eq!(received.try_iter().count(), 1);

    // Rien ne part si la réponse n'a nulle part où aller.
    bench.write("protégé.txt", "ancien");
    let protected = bench.root().join("protégé.txt");
    let mut rights = std::fs::metadata(&protected).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&protected, rights.clone()).unwrap();
    for path in ["absent/sortie.txt", ".", "protégé.txt"] {
        let shown = bench.run(&["r.yml", "--output", path]);
        let expected = text(Code::StoreWrite, [("path", path)]);
        assert_eq!((shown.code, shown.errors.trim_end()), (2, &*expected));
    }
    assert_eq!(received.try_iter().count(), 0);
    assert_eq!(bench.read("protégé.txt"), "ancien");
    // Sans quoi Windows n'effacerait pas ce fichier.
    #[expect(clippy::permissions_set_readonly_false, reason = "fichier jetable")]
    rights.set_readonly(false);
    std::fs::set_permissions(&protected, rights).unwrap();
}

/// Un envoi manqué ne vide pas un fichier, et n'en laisse pas un vide.
#[test]
fn a_failed_request_leaves_the_output_as_it_was() {
    let bench = Bench::new();
    bench.request("r.yml", "GET", "http://127.0.0.1:9/{{absente}}", "");
    bench.write("ancien.txt", "contenu");
    // Un lien dont la cible n'existe pas : elle est créée, puis retirée ; le lien, lui, était là avant.
    bench.link("cible.txt", "lien.txt");
    for output in ["ancien.txt", "nouveau.txt", "lien.txt"] {
        assert_eq!(bench.run(&["r.yml", "--output", output]).code, 1);
    }
    assert_eq!(bench.read("ancien.txt"), "contenu");
    assert!(!bench.root().join("nouveau.txt").exists());
    assert!(!bench.root().join("cible.txt").exists());
    let link = std::fs::read_link(bench.root().join("lien.txt")).unwrap();
    assert_eq!(link.to_str(), Some("cible.txt"));

    let (port, _) = serve(ok);
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    assert_eq!(bench.run(&["r.yml", "--output", "lien.txt"]).code, 0);
    assert_eq!(bench.read("cible.txt"), "ok");
}

/// Dossier, environnement étendu, coffre et `--var` à la fois, l'environnement désigné par son nom.
#[test]
fn a_request_inherits_from_its_collection_and_reads_the_vault() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.write(
        "environments/base.yml",
        &format!("variables:\n  - name: host\n    value: http://127.0.0.1:{port}\n"),
    );
    bench.write(
        "environments/Recette.yml",
        "extends: base\nvariables:\n  - name: jeton\n    secret: true\n",
    );
    bench.write(
        "a/folder.yml",
        "request:\n  auth:\n    type: bearer\n    token: \"{{jeton}}\"\n",
    );
    bench.request("a/r.yml", "GET", "{{host}}/{{v}}", "  auth: inherit\n");
    bench.secret("environment/Recette", "jeton", "coffre-1");
    let before = bench.snapshot();

    let args = ["a/r.yml", "--env", "Recette", "--var", "v=main", "-v"];
    let shown = bench.with_passphrase(&args);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = String::from_utf8(received.recv().unwrap()).unwrap();
    assert!(sent.starts_with("GET /main HTTP/1.1\r\n"), "{sent}");
    assert!(
        sent.contains("\r\nAuthorization: Bearer coffre-1\r\n"),
        "{sent}"
    );
    for line in [
        &format!("> GET http://127.0.0.1:{port}/main"),
        "> Authorization: •••",
        "< HTTP/1.1 200 OK",
        "< content-length: 2",
    ] {
        assert!(
            shown.errors.lines().any(|one| one == line),
            "{line} : {}",
            shown.errors
        );
    }
    assert!(!shown.errors.contains("coffre-1"));
    assert_eq!(bench.snapshot(), before, "la commande n'écrit rien");
}

/// Une valeur du coffre, une donnée à la main et une écrite dans le fichier, dans chaque partie de la requête ; le
/// serveur renvoie tout, tel quel et encodé.
#[test]
fn no_secret_is_shown_even_when_the_server_repeats_it() {
    let (port, _) = serve(echo);
    let bench = Bench::with_collection();
    bench.write(
        "opencollection.yml",
        "request:\n  variables:\n    - name: s\n      secret: true\n    - name: main\n      secret: true\n",
    );
    bench.secret("collection", "s", &format!("{SENTINEL}-1"));
    let main = format!("main={SENTINEL}-2");
    let clear = format!("{SENTINEL}-3").replace('"', "\\\"");
    for auth in [
        "type: basic\n    username: ada\n    password: \"{{s}}\"".to_owned(),
        format!("type: basic\n    username: ada\n    password: \"{clear}\""),
        format!("type: bearer\n    token: \"{clear}\""),
        "type: apikey\n    key: cle\n    value: \"{{main}}\"\n    placement: query".to_owned(),
    ] {
        let rest = format!(
            "  auth:\n    {auth}\n  headers:\n    - name: X-Cle\n      value: a{{{{s}}}}b\n    - name: Cookie\n      \
             value: \"s={{{{main}}}}\"\n  body:\n    type: json\n    data: '{{\"a\": \"{{{{s}}}}\"}}'\n"
        );
        bench.request(
            "r.yml",
            "POST",
            &format!("http://127.0.0.1:{port}/{{{{s}}}}?q={{{{main}}}}"),
            &rest,
        );

        let shown = bench.with_passphrase(&["r.yml", "-v", "--var", &main]);

        assert_eq!(shown.code, 0, "{}", shown.errors);
        let echoed = String::from_utf8_lossy(&shown.output);
        assert!(echoed.contains("S3nt"), "le serveur n'a rien renvoyé");
        assert!(shown.errors.contains("< x-recu: "), "{}", shown.errors);
        shown.hides(SENTINEL);
    }

    // Valeur refusée avant l'envoi : l'erreur ne la cite pas non plus.
    bench.request("r.yml", "GET", "http://{{s}}/", "");
    let shown = bench.with_passphrase(&["r.yml", "-v"]);
    assert_eq!(shown.code, 1);
    shown.hides(SENTINEL);
}

#[test]
fn prompts_in_noninteractive_runs_require_explicit_values() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{?Compte}}}}/{{{{?Compte}}}}"),
        "",
    );
    let missing = bench.run(&["r.yml"]);
    assert_eq!(missing.code, 1);
    assert_eq!(
        missing.errors.trim_end(),
        text(Code::RequestMissingVariables, [("names", "?Compte")])
    );
    assert_eq!(received.try_iter().count(), 0);
    let answered = bench.run(&["r.yml", "--var", "?Compte=42"]);
    assert_eq!(answered.code, 0, "{}", answered.errors);
    assert!(received.try_recv().unwrap().starts_with(b"GET /42/42 "));
}

#[test]
fn a_missing_secret_stops_everything_and_is_named() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.write(
        "environments/e.yml",
        "variables:\n  - name: jeton\n    secret: true\n",
    );
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{jeton}}}}/{{{{autre}}}}"),
        "",
    );
    let before = bench.snapshot();

    let shown = bench.run(&["r.yml", "--env", "e"]);

    assert_eq!((shown.code, &*shown.output), (6, &b""[..]));
    let expected = text(Code::RequestMissingVariables, [("names", "jeton, autre")]);
    assert_eq!(shown.errors.trim_end(), expected);
    assert_eq!(received.try_iter().count(), 0);
    assert_eq!(bench.snapshot(), before, "aucun coffre n'est créé");

    let args = [
        "r.yml", "--env", "e", "--var", "jeton=1", "--var", "autre=2",
    ];
    assert_eq!(bench.run(&args).code, 0);
}

/// Le coffre ne s'ouvre que si la requête s'en sert.
#[test]
fn a_locked_vault_only_matters_to_the_requests_that_need_it() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("valeur");
    let url = format!("http://127.0.0.1:{port}/");
    bench.request("sans.yml", "GET", &url, "");
    bench.request("avec.yml", "GET", &format!("{url}{{{{s}}}}"), "");
    let wrong = [("IAMAPI_PASSPHRASE", "autre")];

    assert_eq!(bench.run_with(&["sans.yml"], &wrong).code, 0);
    let shown = bench.run_with(&["avec.yml"], &wrong);

    assert_eq!(shown.code, 6);
    assert_eq!(
        shown.errors.trim_end(),
        text(Code::SecretsPassphraseWrong, [])
    );
    assert_eq!(received.try_iter().count(), 1);
}

/// Une copie n'a pas les secrets de l'original ; une collection renommée garde les siens.
#[test]
fn a_copied_collection_gets_no_secret_and_a_renamed_one_keeps_them() {
    let (port, _) = serve(ok);
    let bench = Bench::with_secret("valeur");
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    bench.request("r.yml", "GET", &url, "");
    let before = bench.snapshot();

    let copy = bench.copy("copie");
    let shown = copy.with_passphrase(&["r.yml"]);
    assert_eq!(shown.code, 6);
    let expected = [text(Code::SecretsCopy, []), text(Code::CliCopy, [])].join("\n");
    assert_eq!(shown.errors.trim_end(), expected);

    let renamed = bench.rename("renommée");
    let shown = renamed.with_passphrase(&["r.yml"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(renamed.data(), before.data, "le coffre n'a pas changé");
}

#[test]
fn what_the_command_cannot_use_has_its_own_code() {
    let bench = Bench::with_collection();
    bench.request("r.yml", "GET", "http://127.0.0.1:9/", "");
    bench.write("a/folder.yml", "info:\n  name: a\n  type: folder\n");
    bench.write("casse.yml", "a: [\n");
    let absent = [("path", "absent.yml")];
    let syntax = [("line", "1"), ("column", "4")];
    let file = |path| text(Code::RunFile, [("path", path)]);
    let option = |code, name| text(code, [("name", name)]);
    for (code, args, expected) in [
        (3, &["absent.yml"][..], text(Code::StoreMissing, absent)),
        (3, &["a/folder.yml"], file("a/folder.yml")),
        (3, &["opencollection.yml"], file("opencollection.yml")),
        (3, &["casse.yml"], text(Code::YamlSyntax, syntax)),
        (
            4,
            &["r.yml", "--env", "absent"],
            option(Code::RunEnvironment, "absent"),
        ),
        (
            2,
            &["r.yml", "--rapide"],
            option(Code::CliOption, "--rapide"),
        ),
        (
            2,
            &["r.yml", "--insecure=false"],
            option(Code::CliOptionAlone, "--insecure"),
        ),
        (
            2,
            &["r.yml", "--output="],
            option(Code::CliOptionValue, "--output"),
        ),
    ] {
        let shown = bench.run(args);
        assert_eq!((shown.code, &*shown.output), (code, &b""[..]), "{args:?}");
        assert_eq!(shown.errors.trim_end(), expected, "{args:?}");
    }
}

#[test]
fn the_help_goes_to_the_output() {
    let help = Bench::new().run(&["--help"]);
    assert_eq!((help.code, &*help.errors), (0, ""));
    let help = String::from_utf8(help.output).unwrap();
    assert!(help.contains("iamapi run <"), "{help}");
}

/// Dans l'archive d'une version, elle s'appelle `iamapi-cli` : un `iamapi` installé est l'application.
#[test]
fn the_help_names_the_command_as_it_was_launched() {
    let bench = Bench::new();
    let name = format!("iamapi-cli{}", std::env::consts::EXE_SUFFIX);
    let program = bench.program().with_file_name(name);
    std::fs::rename(bench.program(), &program).unwrap();
    let help = Command::new(program).arg("--help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("iamapi-cli run <"), "{help}");
    assert!(!help.contains("iamapi run"), "{help}");
}

/// Le fil principal n'a que 1 Mio de pile sous Windows.
#[test]
fn a_deeply_nested_file_is_read_or_refused() {
    let (port, _) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/");
    let nested = |levels: usize| format!("inconnu: {}{}\n", "[".repeat(levels), "]".repeat(levels));
    for (levels, code) in [(120, 0), (200, 3)] {
        let rest = format!("  auth: none\n{}", nested(levels));
        bench.request("r.yml", "GET", &url, &rest);
        bench.write("opencollection.yml", &nested(120));
        let shown = bench.run(&["r.yml"]);
        assert_eq!(shown.code, code, "{}", shown.errors);
    }
}

/// Hors de toute collection : la requête se suffit.
#[test]
fn a_lonely_file_is_sent_too() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "seule.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{v}}}}"),
        "",
    );
    let shown = bench.run(&["seule.yml", "--var", "v=1"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(received.recv().unwrap().starts_with(b"GET /1 HTTP/1.1\r\n"));
    assert_eq!(
        bench.run(&["seule.yml", "--var", "v=1", "--env", "e"]).code,
        4
    );
}

#[test]
fn a_refusal_of_the_server_fails_only_on_demand() {
    let (port, _) = serve(status);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{n}}}}"),
        "",
    );
    for (number, code) in [("399", 0), ("400", 1), ("404", 1), ("500", 1)] {
        let number = format!("n={number}");
        for (args, code) in [
            (&["r.yml", "--var", &number][..], 0),
            (&["r.yml", "--var", &number, "--fail"], code),
        ] {
            let shown = bench.run(args);
            assert_eq!(
                (shown.code, &*shown.output),
                (code, &b"non"[..]),
                "{args:?}"
            );
            let line = format!("HTTP/1.1 {} Statut (", &number[2..]);
            assert!(shown.errors.starts_with(&line), "{}", shown.errors);
        }
    }
}

/// Cinq redirections au plus, comme Bruno ; `-v` montre l'adresse de chaque étape.
#[test]
fn redirections_are_followed_and_shown() {
    let (port, _) = serve(countdown);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{n}}}}"),
        "",
    );

    let shown = bench.run(&["r.yml", "-v", "--var", "n=5"]);
    assert_eq!(
        (shown.code, &*shown.output),
        (0, &b"ok"[..]),
        "{}",
        shown.errors
    );
    let lines = shown
        .errors
        .lines()
        .filter(|line| line.starts_with("> GET "));
    let expected = (0..=5)
        .rev()
        .map(|n| format!("> GET http://127.0.0.1:{port}/{n}"));
    assert!(lines.eq(expected), "{}", shown.errors);

    let shown = bench.run(&["r.yml", "--var", "n=6"]);
    assert_eq!(shown.code, 1);
    let expected = text(Code::NetRedirectLimit, [("max", "5")]);
    assert_eq!(shown.errors.trim_end(), expected);
}

/// `Location` en ISO-8859-1 : l'adresse montrée est celle que le second serveur reçoit (D-NET-03), et un secret que le
/// premier renvoie ainsi reste masqué.
#[test]
fn the_address_shown_after_a_redirection_is_the_one_sent() {
    const SECRET: &str = "motdepass\u{e9}-S3nt";
    let latin: Vec<u8> = SECRET.chars().map(|c| u8::try_from(c).unwrap()).collect();
    let (other, received) = serve(ok);
    let (port, _) = serve(move |_| {
        let to = format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{other}/");
        let end = b"\r\nContent-Length: 0\r\n\r\n";
        [to.as_bytes(), b"\xe9x y/", &latin, end].concat()
    });
    let bench = Bench::with_secret(SECRET);
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    bench.request("r.yml", "GET", &url, "");

    let shown = bench.with_passphrase(&["r.yml", "-v"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = received.recv().unwrap();
    assert!(
        sent.starts_with(b"GET /%E9x%20y/motdepass%E9-S3nt HTTP/1.1\r\n"),
        "{}",
        String::from_utf8_lossy(&sent)
    );
    for expected in [
        format!("< location: http://127.0.0.1:{other}/%E9x y/•••"),
        format!("> GET http://127.0.0.1:{other}/%E9x%20y/•••"),
    ] {
        assert!(
            shown.errors.lines().any(|line| line == expected),
            "{expected} : {}",
            shown.errors
        );
    }
    shown.hides(SECRET);
}

#[test]
fn what_is_not_done_and_what_was_discarded_are_said() {
    // Une séquence d'échappement effacerait l'écran, un saut de ligne imiterait un de nos messages.
    let hostile =
        "HTTP/1.1 200 \u{9b}2J\r\nX-A: \u{9b}2J\r\nSans deux-points\r\nContent-Length: 2\r\n\r\nok";
    let (port, _) = serve(|_| hostile.as_bytes().to_vec());
    let bench = Bench::with_collection();
    bench.write(
        "opencollection.yml",
        "request:\n  scripts:\n    - type: tests\n      code: x\n",
    );
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");

    let shown = bench.run(&["r.yml", "-v"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    for expected in [
        text(Code::CliScripts, []),
        text(Code::CliDiscarded, [("count", "1")]),
        "< x-a: \\u{9b}2J".to_owned(),
    ] {
        assert!(
            shown.errors.lines().any(|line| line == expected),
            "{expected} : {}",
            shown.errors
        );
    }
    assert!(!shown.errors.contains('\u{9b}'));
}

/// Défaut du certificat de [`secure`]. L'empreinte, nouvelle à chaque essai, est reprise de ce qui est affiché :
/// `core` contrôle sa valeur.
fn self_signed(port: u16, shown: &str) -> String {
    let mut words = shown.split([' ', '.']);
    let print = words
        .find(|word| word.split(':').count() == 32)
        .unwrap_or_default();
    let params = [
        ("host", "127.0.0.1"),
        ("port", &port.to_string()),
        ("address", "127.0.0.1"),
        ("issuer", "CN=Essai"),
        ("subject", "CN=Essai"),
        ("fingerprint", print),
    ];
    text(Code::NetTlsSelfSigned, params)
}

/// Certificat auto-signé, et réponse sans longueur que rien ne termine.
#[test]
fn a_certificate_is_checked_unless_told_otherwise() {
    let port = secure("HTTP/1.1 200 OK\r\n\r\ncoupée ?");
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("https://127.0.0.1:{port}/"), "");

    let shown = bench.run(&["r.yml"]);
    assert_eq!((shown.code, &*shown.output), (1, &b""[..]));
    assert_eq!(shown.errors.trim_end(), self_signed(port, &shown.errors));

    let shown = bench.run(&["r.yml", "--insecure"]);
    assert_eq!(
        (shown.code, &*shown.output),
        (0, "coupée ?".as_bytes()),
        "{}",
        shown.errors
    );
    let problem = self_signed(port, &shown.errors);
    for expected in [
        text(Code::CliCertificate, [("problem", &problem)]),
        text(Code::CliEndUnconfirmed, []),
    ] {
        assert!(
            shown.errors.lines().any(|line| line == expected),
            "{expected} : {}",
            shown.errors
        );
    }
}

/// La requête est partie, avec ses secrets : le défaut du certificat se dit même si aucune réponse n'arrive.
#[test]
fn an_unchecked_certificate_is_told_even_if_the_request_fails() {
    let port = secure("");
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("https://127.0.0.1:{port}/"), "");

    let shown = bench.run(&["r.yml", "--insecure"]);

    assert_eq!(shown.code, 1);
    let problem = self_signed(port, &shown.errors);
    let expected = [
        text(Code::CliCertificate, [("problem", &problem)]),
        text(Code::NetClosed, []),
    ];
    assert_eq!(shown.errors.lines().collect::<Vec<_>>(), expected);
}

/// Le certificat client de la collection sert, `-v` dit lequel est parti, et rien ne montre sa clé.
#[test]
fn the_client_certificate_of_the_collection_is_used_and_told() {
    let (certificate, file) = client("Poste 12");
    let port = secure_for(
        Some(certificate),
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
    );
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("https://127.0.0.1:{port}/"), "");
    bench.write("client.pem", &file);
    let collection = |path: &str| {
        let line = format!("- {{domain: 127.0.0.1, type: pem, certificateFilePath: {path}}}");
        let text = format!("config:\n  clientCertificates:\n    {line}\n");
        bench.write("opencollection.yml", &text);
    };

    collection("client.pem");
    let shown = bench.run(&["r.yml", "--insecure", "-v"]);
    collection("absent.pem");
    let refused = bench.run(&["r.yml", "--insecure"]);

    assert_eq!(
        (shown.code, &*shown.output),
        (0, &b"ok"[..]),
        "{}",
        shown.errors
    );
    let mut lines = shown.errors.lines();
    let told = lines.find(|line| line.contains("CN=Poste 12")).unwrap();
    let print = told.rsplit(' ').next().unwrap();
    let params = [("subject", "CN=Poste 12"), ("fingerprint", print)];
    assert_eq!(told, text(Code::CliClientCertificate, params));
    assert_eq!(print.split(':').count(), 32);
    let key = file.lines().rev().nth(1).unwrap();
    assert!(!shown.errors.contains(key) && !shown.errors.contains("PRIVATE"));
    let missing = text(Code::RequestFileMissing, [("path", "absent.pem")]);
    assert_eq!((refused.code, refused.errors.trim_end()), (1, &*missing));
}

/// Un serveur qui ne réclame le certificat qu'après avoir lu la requête répond 403 : rien d'autre ne dirait pourquoi.
#[test]
fn a_refusal_tells_that_the_client_certificate_was_not_asked_for() {
    let (_, file) = client("Poste 12");
    let port = secure("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("https://127.0.0.1:{port}/"), "");
    bench.write("client.pem", &file);
    let line = "- {domain: 127.0.0.1, type: pem, certificateFilePath: client.pem}";
    let expected = text(Code::NetTlsClientUnasked, [("host", "127.0.0.1")]);
    for (certificates, is_told) in [(line, true), ("[]", false)] {
        let text = format!("config:\n  clientCertificates:\n    {certificates}\n");
        bench.write("opencollection.yml", &text);

        let shown = bench.run(&["r.yml", "--insecure"]);

        assert_eq!(shown.code, 0, "{}", shown.errors);
        let said = shown.errors.lines().any(|line| line == expected);
        assert_eq!(said, is_told, "{}", shown.errors);
    }
}

/// `iamapi run … | head -c 10` : le lecteur part avant la fin.
#[test]
fn a_reader_that_leaves_early_is_not_a_failure() {
    let (port, _) = serve(reply("", &vec![b'x'; 5_000_000]));
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    let mut child = bench
        .command(&["r.yml"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut start = [0; 10];
    child.stdout.take().unwrap().read_exact(&mut start).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0));
}
