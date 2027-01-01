//! Une série, et l'utilisateur devant son terminal : il répond une seule fois à chaque question. Il l'interrompt : `series/stopped.rs`.

use super::*;
use serde_json::Value;

/// Un disque plein : ce rapport manque et se dit, les autres sont écrits, et la série réussie n'en est plus une pour qui attend le fichier.
#[test]
fn a_report_that_cannot_be_written_does_not_lose_the_others() {
    let (port, _) = serve(ok);
    let bench = Bench::with_collection();
    bench.request("a.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    let args = [
        ".",
        "--reporter-html",
        "/dev/full",
        "--reporter-json",
        "r.json",
    ];
    let shown = bench.run(&args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let report: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
    assert_eq!(report["success"], true);
    let expected = text(Code::StoreWrite, [("path", "/dev/full")]);
    assert_eq!(shown.errors.lines().last(), Some(&*expected));
}

/// Dans un terminal, la commande et ce qu'elle affiche.
fn in_terminal(bench: &Bench, args: &str) -> (Child, ChildStdout) {
    let program = bench.command(&[]).get_program().to_owned();
    let line = format!("tty; '{}' run {args}", program.display());
    let mut child = Command::new("script")
        .args(["-qec", &line, "/dev/null"])
        .current_dir(bench.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = child.stdout.take().unwrap();
    (child, output)
}

fn paths(received: &std::sync::mpsc::Receiver<Vec<u8>>) -> Vec<String> {
    let sent = requests(received).into_iter();
    sent.map(|one| one.split(' ').nth(1).unwrap().to_owned())
        .collect()
}

/// Trois itérations de front, deux requêtes qui la citent : une seule question, et chaque requête a la réponse.
#[test]
fn a_prompted_value_is_asked_once_for_the_series() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    for name in ["a", "b"] {
        let url = format!("http://127.0.0.1:{port}/{name}/{{{{?Dossier}}}}");
        bench.request(&format!("{name}.yml"), "GET", &url, "");
    }
    let question = text(Code::CliPrompt, [("name", "Dossier")]);
    let args = ". --iteration-count 3 --parallel 3";
    let (mut child, mut output) = in_terminal(&bench, args);
    read_until(&mut output, &question);
    let mut keyboard = child.stdin.take().unwrap();
    keyboard.write_all(b"42\n").unwrap();
    let (code, rest) = ended(child, output);
    assert_eq!(code, Some(0), "{rest}");
    assert!(!rest.contains(&question), "{rest}");
    let mut paths = paths(&received);
    paths.sort();
    assert_eq!(
        paths,
        ["/a/42", "/a/42", "/a/42", "/b/42", "/b/42", "/b/42"]
    );

    // Entrée, sans réponse, renonce à toute la série.
    let (mut child, mut output) = in_terminal(&bench, ".");
    read_until(&mut output, &question);
    let mut keyboard = child.stdin.take().unwrap();
    keyboard.write_all(b"\n").unwrap();
    let (code, rest) = ended(child, output);
    assert_eq!(code, Some(130), "{rest}");
    assert!(requests(&received).is_empty());
}

/// Demandée avant la première requête, même si seule la dernière a un secret ; `Ctrl+C` y arrête tout de suite la commande.
#[test]
fn the_passphrase_is_asked_once_before_the_series() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("valeur");
    let url = format!("http://127.0.0.1:{port}/");
    for (name, path) in [("a.yml", "a"), ("b.yml", "{{s}}"), ("c.yml", "{{s}}")] {
        bench.request(name, "GET", &format!("{url}{path}"), "");
    }
    let question = text(Code::CliPassphrase, []);
    for (typed, expected) in [
        (
            format!("{}\n", bench::PASSPHRASE),
            vec!["/a", "/valeur", "/valeur"],
        ),
        ("\u{3}".to_owned(), vec![]),
    ] {
        let (mut child, mut output) = in_terminal(&bench, ". --delay 1");
        let screen = read_until(&mut output, &question);
        assert!(requests(&received).is_empty());
        while echoes(screen.lines().next().unwrap()) {
            sleep(PAUSE);
        }
        let mut keyboard = child.stdin.take().unwrap();
        keyboard.write_all(typed.as_bytes()).unwrap();
        let (code, rest) = ended(child, output);
        assert_eq!(code == Some(0), !expected.is_empty(), "{code:?} {rest}");
        assert!(!rest.contains(&question), "{rest}");
        assert!(
            !rest.contains(bench::PASSPHRASE) && !rest.contains("valeur"),
            "{rest}"
        );
        assert_eq!(paths(&received), expected);
    }
}
