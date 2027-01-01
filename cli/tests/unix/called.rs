//! Une requête qu'un script appelle (`bru.runRequest`), et l'utilisateur devant son terminal : il l'annule, répond à sa question, ou n'a pas
//! de terminal.

use super::*;

fn before(code: &str) -> String {
    format!("runtime:\n  scripts:\n    - type: before-request\n      code: \"{code}\"\n")
}

/// `me.yml`, dont ce script joue avant l'envoi, et `autre.yml`, qu'il peut appeler, vers le même serveur.
fn bench(port: u16, code: &str, other: &str) -> Bench {
    let bench = Bench::with_collection();
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    bench.request("me.yml", "GET", &at("/me"), &before(code));
    bench.request("dossier/autre.yml", "GET", &at(other), "");
    bench
}

const HUSHED: &str = "try { await bru.runRequest('dossier/autre') } catch {}";

fn paths(received: &std::sync::mpsc::Receiver<Vec<u8>>) -> Vec<String> {
    let sent = requests(received).into_iter();
    sent.map(|one| one.split(' ').nth(1).unwrap().to_owned())
        .collect()
}

#[test]
fn an_interruption_stops_the_called_request_and_the_command() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let bench = bench(listener.local_addr().unwrap().port(), HUSHED, "/lente");
    let mut command = bench.command(&["me.yml", "--scripts"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn().unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream.read_exact(&mut [0; 4]).unwrap();

    send("-INT", &child);

    let done = Shown::of(child.wait_with_output().unwrap());
    assert_eq!(done.code, 130, "{}", done.errors);
    assert_eq!(done.errors.trim_end(), text(Code::CliCancelled, []));
    let _ = stream.read_to_end(&mut Vec::new());
    assert_eq!(bench.temporary_files(), 0);
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "une requête est partie ensuite");
}

/// Sa question se pose comme celle d'une requête envoyée seule. Entrée, sans réponse, renonce à tout l'envoi, même si le script le tait.
#[test]
fn the_question_of_the_called_request_is_asked_at_the_terminal() {
    let (port, received) = serve(ok);
    let bench = bench(port, HUSHED, "/{{?Dossier}}");
    let program = bench.command(&[]).get_program().to_owned();
    let line = format!("'{}' run me.yml --scripts", program.display());
    let question = text(Code::CliPrompt, [("name", "Dossier")]);
    for (typed, code, sent) in [("42\n", 0, vec!["/42", "/me"]), ("\n", 130, vec![])] {
        let mut child = Command::new("script")
            .args(["-qec", &line, "/dev/null"])
            .current_dir(bench.root())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = child.stdout.take().unwrap();
        let screen = read_until(&mut output, &question);
        assert!(screen.contains("dossier/autre › "), "{screen}");
        let mut keyboard = child.stdin.take().unwrap();
        keyboard.write_all(typed.as_bytes()).unwrap();
        let (ended, rest) = ended(child, output);
        assert_eq!(ended, Some(code), "{rest}");
        assert_eq!(paths(&received), sent, "{rest}");
    }
}

const ARGS: [&str; 4] = ["run", "me.yml", "--scripts", "--script-modules"];

/// Sans terminal où demander la phrase de passe, ni variable qui la donne.
fn detached(bench: &Bench) -> Shown {
    let program = bench.command(&[]).get_program().to_owned();
    let mut detached = Command::new("setsid");
    detached.arg("--wait").arg(program).args(ARGS);
    Shown::of(detached.current_dir(bench.root()).output().unwrap())
}

/// Le secret de `autre.yml` est à son dossier : `me.yml` n'en a aucun.
fn with_a_closed_vault(port: u16) -> Bench {
    let bench = bench(port, "", "/autre");
    let secret = "request:\n  variables:\n    - name: cle\n      secret: true\n";
    bench.write("dossier/folder.yml", secret);
    bench.secret("folder/dossier", "cle", "valeur-du-coffre");
    let read = before("console.log('lu', bru.getFolderVar('cle'))");
    let url = format!("http://127.0.0.1:{port}/autre");
    bench.request("dossier/autre.yml", "GET", &url, &read);
    bench
}

/// La phrase de passe se demande avant le premier script, même si seul un module appelle l'autre requête. Rien ne l'annonce ? L'envoi
/// s'arrête, au lieu de laisser la requête appelée lire un secret vide.
#[test]
fn a_closed_vault_is_opened_first_or_stops_everything() {
    let (port, received) = serve(ok);
    let bench = with_a_closed_vault(port);
    let call = "module.exports = () => bru.runRequest('dossier/autre')";
    bench.write("lib/interne/appel.js", call);
    let module = "module.exports = require('./interne/appel')";
    bench.write("lib/appel.js", module);
    let missing = text(Code::CliNoTerminal, [("variable", "IAMAPI_PASSPHRASE")]);
    let url = format!("http://127.0.0.1:{port}/me");
    for (code, is_foreseen) in [
        ("await bru.runRequest('dossier/autre')", true),
        ("await require('./lib/appel')()", true),
        (
            "try { await bru['run' + 'Request']('dossier/autre') } catch {}",
            false,
        ),
    ] {
        let code = format!("console.log('joue'); {code}");
        bench.request("me.yml", "GET", &url, &before(&code));
        let shown = detached(&bench);
        assert_eq!(shown.code, 6, "{code} : {}", shown.errors);
        assert!(shown.errors.contains(&missing), "{code} : {}", shown.errors);
        let has_played = shown.errors.contains("joue");
        assert_eq!(has_played, !is_foreseen, "{code} : {}", shown.errors);
        assert!(requests(&received).is_empty(), "{code}");

        let variables = [("IAMAPI_PASSPHRASE", bench::PASSPHRASE)];
        let shown = bench.run_with(&ARGS[1..], &variables);
        assert_eq!(shown.code, 0, "{code} : {}", shown.errors);
        assert!(shown.errors.contains("lu •••"), "{code} : {}", shown.errors);
        assert_eq!(paths(&received), ["/autre", "/me"], "{code}");
    }
}

/// Un module qui n'appelle rien ne demande rien, même s'il se charge lui-même.
#[test]
fn a_harmless_module_leaves_the_vault_closed() {
    let (port, received) = serve(ok);
    let bench = with_a_closed_vault(port);
    let module = "require('./date'); module.exports = () => 'mardi'";
    bench.write("lib/date.js", module);
    let code = before("console.log(require('./lib/date')())");
    let url = format!("http://127.0.0.1:{port}/me");
    bench.request("me.yml", "GET", &url, &code);
    let shown = detached(&bench);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("mardi"), "{}", shown.errors);
    assert_eq!(paths(&received), ["/me"]);
}
