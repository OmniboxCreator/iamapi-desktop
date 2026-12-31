//! Signaux et terminal, que Windows ne permet pas d'imiter ainsi.

mod called;

use crate::bench::{self, Bench, Shown, free_port, ok, reply, serve};
use crate::text;
use crate::token::{oauth2, protected, requests};
use iamapi_core::error::Code;
use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};
use url::Url;

const PAUSE: Duration = Duration::from_millis(10);

/// `Ctrl+C`, puis ce qu'envoient `timeout` ou l'arrêt d'une machine, un terminal qu'on ferme, et `Ctrl+\`.
#[test]
fn an_interruption_closes_the_connection_and_leaves_no_file() {
    let bench = Bench::new();
    for signal in ["-INT", "-TERM", "-HUP", "-QUIT"] {
        let (mut child, mut stream) = blocked(&bench, bench.command(&["r.yml", "--output", "o"]));

        send(signal, &child);

        let mut errors = String::new();
        let mut output = child.stderr.take().unwrap();
        output.read_to_string(&mut errors).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1), "{signal} : {errors}");
        assert_eq!(errors.trim_end(), text(Code::CliCancelled, []));
        // Fermée par la commande : une fin ou une coupure, jamais une attente.
        let _ = stream.read_to_end(&mut Vec::new());
        assert_eq!(bench.temporary_files(), 0, "{signal}");
        assert!(!bench.root().join("o").exists());
    }
}

/// `nohup` demande de survivre à la fermeture du terminal.
#[test]
fn a_command_told_to_ignore_the_terminal_goes_on() {
    let bench = Bench::new();
    let plain = bench.command(&["r.yml"]);
    let mut ignoring = Command::new("sh");
    ignoring.args(["-c", "trap '' HUP; exec \"$@\"", "sh"]);
    ignoring.arg(plain.get_program()).args(plain.get_args());
    for (name, value) in plain.get_envs() {
        ignoring.env(name, value.unwrap_or_default());
    }
    ignoring.current_dir(bench.root()).stdin(Stdio::null());
    let (child, mut stream) = blocked(&bench, ignoring);

    send("-HUP", &child);
    stream.write_all(b"defghi").unwrap();

    let done = Shown::of(child.wait_with_output().unwrap());
    assert_eq!(
        (done.code, &*done.output),
        (0, &b"abcdefghi"[..]),
        "{}",
        done.errors
    );
}

/// Lance cette commande vers un serveur qui n'envoie que le début, `abc`, d'une réponse de neuf octets.
fn blocked(bench: &Bench, mut command: Command) -> (Child, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn().unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream.read_exact(&mut [0; 4]).unwrap();
    let start = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc";
    stream.write_all(start).unwrap();
    // Le dossier temporaire et la réponse.
    while bench.temporary_files() < 2 {
        sleep(PAUSE);
    }
    (child, stream)
}

fn send(signal: &str, child: &Child) {
    let pid = child.id().to_string();
    let sent = Command::new("kill").args([signal, &pid]).status();
    assert!(sent.unwrap().success());
}

/// Personne ne lit la sortie : la commande attend, et doit s'arrêter quand même.
#[test]
fn an_interruption_stops_a_blocked_output() {
    let (port, _) = serve(reply("", &vec![b'x'; 5_000_000]));
    let bench = Bench::new();
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    let mut command = bench.command(&["r.yml"]);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // Le statut précède le corps.
    read_until(&mut child.stderr.take().unwrap(), " ms)\n");
    send("-INT", &child);
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = loop {
        match child.try_wait().unwrap() {
            Some(ended) => break ended,
            None if Instant::now() < deadline => sleep(PAUSE),
            None => {
                child.kill().unwrap();
                panic!("toujours bloquée");
            }
        }
    };
    assert_eq!(ended.code(), Some(1));
}

/// Affiche jusqu'à `text` compris.
fn read_until(output: &mut impl Read, text: &str) -> String {
    let mut screen = Vec::new();
    let mut byte = [0];
    while !screen.ends_with(text.as_bytes()) {
        output.read_exact(&mut byte).unwrap();
        screen.extend(byte);
    }
    String::from_utf8(screen).unwrap()
}

fn echoes(terminal: &str) -> bool {
    let state = Command::new("stty").args(["-a", "-F", terminal]).output();
    let state = String::from_utf8(state.unwrap().stdout).unwrap();
    !state.contains(" -echo ")
}

/// `script` donne un terminal à la commande. La phrase tapée n'y apparaît pas.
#[test]
fn the_passphrase_is_asked_without_being_shown() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("valeur");
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    bench.request("r.yml", "GET", &url, "");
    let program = bench.command(&[]).get_program().to_owned();
    let line = format!("tty; '{}' run r.yml", program.display());
    let mut child = Command::new("script")
        .args(["-qec", &line, "/dev/null"])
        .current_dir(bench.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = child.stdout.take().unwrap();
    let screen = read_until(&mut output, &text(Code::CliPassphrase, []));
    // La question s'affiche juste avant que l'écho ne soit coupé.
    while echoes(screen.lines().next().unwrap()) {
        sleep(PAUSE);
    }

    let typed = format!("{}\n", bench::PASSPHRASE);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(typed.as_bytes())
        .unwrap();

    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert!(child.wait().unwrap().success(), "{rest}");
    assert!(
        rest.contains("200 OK") && !rest.contains(bench::PASSPHRASE),
        "{rest}"
    );
    assert!(
        received
            .recv()
            .unwrap()
            .starts_with(b"GET /valeur HTTP/1.1\r\n")
    );
}

/// `setsid` retire le terminal : la question ne peut pas être posée.
#[test]
fn without_a_terminal_the_passphrase_is_asked_through_a_variable() {
    let bench = Bench::with_secret("valeur");
    bench.request("r.yml", "GET", "http://127.0.0.1:9/{{s}}", "");
    let program = bench.command(&[]).get_program().to_owned();
    let mut detached = Command::new("setsid");
    detached.arg("--wait").arg(program).args(["run", "r.yml"]);
    let done = Shown::of(detached.current_dir(bench.root()).output().unwrap());
    let expected = text(Code::CliNoTerminal, [("variable", "IAMAPI_PASSPHRASE")]);
    assert_eq!((done.code, done.errors.trim_end()), (1, &*expected));
}

/// Faux navigateur. Note la phrase de passe si elle lui parvient, s'il est à l'abri d'un Ctrl+C tapé dans le terminal (son
/// groupe n'est pas celui du premier plan), puis chaque argument reçu.
const OPENER: &str = r#"#!/bin/sh
cd 'DOSSIER'
printf %s "$IAMAPI_PASSPHRASE" > phrase
(read -r state < /proc/$$/stat; set -- $state; [ "$5" != "$8" ] && printf oui) > abri
printf '%s\n' "$@" >> ouvert
"#;

const BROWSER: &[(&str, &str)] = &[("xdg-open", OPENER)];

/// Lance `run r.yml` dans un terminal, dont la sortie standard est redirigée vers `corps`. Ces programmes, nom et texte,
/// sont les seuls à sa portée. Sans cela, le paquet `open` lancerait celui du poste ou, sous WSL, le PowerShell de Windows.
fn in_a_terminal(bench: &Bench, openers: &[(&str, &str)]) -> (Child, ChildStdout) {
    let programs = bench.data_dir().with_file_name("programmes");
    fs::create_dir_all(&programs).unwrap();
    for (name, text) in openers {
        let opener = programs.join(name);
        let folder = bench.root().display().to_string();
        fs::write(&opener, text.replace("DOSSIER", &folder)).unwrap();
        fs::set_permissions(&opener, Permissions::from_mode(0o755)).unwrap();
    }
    let command = bench.command(&[]);
    let line = format!(
        "export PATH='{}'; exec '{}' run r.yml -v > corps",
        programs.display(),
        command.get_program().display()
    );
    let mut terminal = Command::new("script");
    terminal.args(["-qec", &line, "/dev/null"]);
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => terminal.env(name, value),
            None => terminal.env_remove(name),
        };
    }
    let mut child = terminal
        .env("IAMAPI_PASSPHRASE", bench::PASSPHRASE)
        .current_dir(bench.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = child.stdout.take().unwrap();
    (child, output)
}

/// Adresse montrée, puis celle que `xdg-open` a reçue.
fn asked_to_open(bench: &Bench, output: &mut ChildStdout) -> (String, String) {
    read_until(output, &text(Code::CliBrowser, []));
    read_until(output, "\r\n");
    let shown = read_until(output, "\r\n").trim_end().to_owned();
    (shown, opened(bench))
}

/// Ce que le faux navigateur a reçu.
fn opened(bench: &Bench) -> String {
    let noted = bench.root().join("ouvert");
    loop {
        match fs::read_to_string(&noted) {
            Ok(received) if received.ends_with('\n') => return received.trim_end().to_owned(),
            _ => sleep(PAUSE),
        }
    }
}

/// Navigateur : une requête, et sa réponse entière.
fn visit(address: &str) -> String {
    let url = Url::parse(address).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", url.port().unwrap())).unwrap();
    let target = format!("{}?{}", url.path(), url.query().unwrap_or_default());
    write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// L'adresse vient de la collection : un interpréteur de commandes qui la relirait y trouverait de quoi s'occuper.
#[test]
fn the_browser_gets_the_exact_address_and_its_return_gives_the_token() {
    const HOSTILE: &str = "/autoriser?a=$(touch%20pirate)&b=`id`;touch pirate;'\"%s|c&d=%PATH%\\";
    let (port, received) = serve(protected);
    let bench = Bench::with_secret("S3nt-client");
    let callback = format!("http://127.0.0.1:{}/retour", free_port());
    let auth = oauth2(
        "authorization_code",
        port,
        &format!("    callbackUrl: {callback}\n"),
    );
    let hostile = format!("'{}'", HOSTILE.replace('\'', "''"));
    let base = format!("http://127.0.0.1:{port}");
    let auth = auth.replace(
        &format!("{base}/autoriser?tenant=7"),
        &hostile.replacen('/', &format!("{base}/"), 1),
    );
    bench.request("r.yml", "GET", &format!("{base}/a"), &auth);
    let (mut child, mut output) = in_a_terminal(&bench, BROWSER);

    let (shown, opened) = asked_to_open(&bench, &mut output);

    assert_eq!(shown, opened);
    // Le navigateur la garderait bien après la commande, et la donnerait à ce qu'il lance.
    assert_eq!(bench.read("phrase"), "", "phrase de passe transmise");
    assert_eq!(bench.read("abri"), "oui", "Ctrl+C l'atteindrait");
    let url = Url::parse(&opened).unwrap();
    let expected = Url::parse(&format!("{base}{HOSTILE}")).unwrap();
    let prefix = expected.query().unwrap();
    assert!(url.query().unwrap().starts_with(prefix), "{opened}");
    let mut state = url.query_pairs().filter(|(name, _)| name == "state");
    let (_, state) = state.next().unwrap();
    let page = visit(&format!("{callback}?code=S3nt-code&state={state}"));
    assert!(page.starts_with("HTTP/1.1 200 "), "{page}");

    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert!(child.wait().unwrap().success(), "{rest}");
    let asked = requests(&received);
    assert!(asked[0].contains("code=S3nt-code"), "{}", asked[0]);
    assert!(
        asked[1].contains("\r\nAuthorization: Bearer S3nt-acc"),
        "{}",
        asked[1]
    );
    assert!(
        bench.read("corps").contains("S3nt-acc"),
        "réponse gardée telle quelle"
    );
    assert!(!rest.contains("S3nt"), "{rest}");
    assert!(!bench.root().join("pirate").exists());
}

/// Rien d'autre que `http` et `https`, même avec un terminal.
#[test]
fn a_hostile_scheme_opens_nothing() {
    let bench = Bench::with_secret("x");
    for address in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ms-msdt:/id",
        "-x",
    ] {
        let auth = oauth2("authorization_code", 9, "");
        let auth = auth.replace("http://127.0.0.1:9/autoriser?tenant=7", address);
        bench.request("r.yml", "GET", "http://127.0.0.1:9/a", &auth);
        let (mut child, mut output) = in_a_terminal(&bench, BROWSER);

        let mut screen = String::new();
        output.read_to_string(&mut screen).unwrap();

        assert!(!child.wait().unwrap().success());
        let expected = text(Code::OauthUrlScheme, []);
        assert_eq!(screen.lines().last(), Some(&*expected), "{address}");
        assert!(!bench.root().join("ouvert").exists(), "{address}");
    }
}

/// Tape Ctrl+C. Rend ce qui s'affiche ensuite.
fn interrupted(mut child: Child, output: ChildStdout) -> String {
    let mut keyboard = child.stdin.take().unwrap();
    keyboard.write_all(b"\x03").unwrap();
    let (code, rest) = ended(child, output);
    assert_eq!(code, Some(1), "{rest}");
    rest
}

/// Code de sortie, et tout ce qui s'affiche d'ici là.
fn ended(mut child: Child, mut output: ChildStdout) -> (Option<i32>, String) {
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    (child.wait().unwrap().code(), rest)
}

/// Ctrl+C tapé pendant que le navigateur attend.
#[test]
fn an_interruption_closes_the_door_to_the_browser() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret("x");
    let callback = free_port();
    let fields = format!("    callbackUrl: http://127.0.0.1:{callback}/\n");
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/a"),
        &oauth2("implicit", port, &fields),
    );
    let (child, mut output) = in_a_terminal(&bench, BROWSER);
    asked_to_open(&bench, &mut output);
    TcpListener::bind(("127.0.0.1", callback)).expect_err("personne n'écoute");

    let rest = interrupted(child, output);

    // Le terminal montre aussi « ^C ».
    let end = text(Code::CliCancelled, []);
    assert!(rest.trim_end().ends_with(&end), "{rest}");
    TcpListener::bind(("127.0.0.1", callback)).expect("port encore pris");
    assert_eq!(bench.temporary_files(), 0);
    assert!(requests(&received).is_empty());
}

/// Masquée, l'adresse ne se recopie pas : la commande ne le propose pas, et n'attend pas si rien ne s'est ouvert. Celle
/// qui s'ouvre est normalisée : le secret n'y est plus écrit comme dans le coffre.
#[test]
fn a_masked_address_is_not_given_to_copy() {
    let (port, received) = serve(protected);
    let base = format!("http://127.0.0.1:{port}");
    let own = format!("{base}/autoriser");
    let locked = format!("HTTP://127.0.0.1:{port}/./autoriser/S3nt-locataire?a=1");
    let part = format!("{own}/{{{{s}}}}");
    for (secret, id, address, shown) in [
        ("S3nt-client", "{{s}}", &own, own.clone()),
        (&*locked, "boutique", &"{{s}}".to_owned(), "•••".to_owned()),
        ("S3nt-a/./b", "boutique", &part, format!("{own}/•••")),
    ] {
        let bench = Bench::with_secret(secret);
        let callback = free_port();
        let fields = format!("    callbackUrl: http://127.0.0.1:{callback}/\n");
        let auth = oauth2("authorization_code", port, &fields);
        let auth = auth.replace("clientId: boutique", &format!("clientId: \"{id}\""));
        let auth = auth.replace(&format!("{own}?tenant=7"), &format!("\"{address}\""));
        bench.request("r.yml", "GET", &format!("{base}/a"), &auth);

        let (child, output) = in_a_terminal(&bench, &[]);
        let (code, mut screen) = ended(child, output);

        assert_eq!(code, Some(1), "{screen}");
        let failed = text(Code::CliBrowserFailed, []);
        assert_eq!(screen.lines().last(), Some(&*failed));

        let (child, mut output) = in_a_terminal(&bench, BROWSER);
        screen += &read_until(&mut output, &text(Code::CliBrowserSecret, []));
        read_until(&mut output, "\r\n");
        assert_eq!(read_until(&mut output, "\r\n").trim_end(), shown);
        assert!(opened(&bench).starts_with(&base));
        screen += &interrupted(child, output);
        assert!(!screen.contains("S3nt"), "{screen}");
        TcpListener::bind(("127.0.0.1", callback)).expect("port encore pris");
    }
    assert!(requests(&received).is_empty());
}

/// Requête dont l'adresse à ouvrir contient un secret : son `clientId`.
fn with_a_secret_client(flow: &str, port: u16) -> (Bench, String) {
    let bench = Bench::with_secret("S3nt-client");
    let callback = format!("http://127.0.0.1:{}/", free_port());
    let auth = oauth2(flow, port, &format!("    callbackUrl: {callback}\n"));
    let auth = auth.replace("clientId: boutique", "clientId: \"{{s}}\"");
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);
    (bench, callback)
}

/// Un programme peut chercher longtemps avant d'échouer. Le suivant est alors essayé, et la commande n'attend pas si aucun
/// n'a rien ouvert.
#[test]
fn a_program_that_fails_late_has_opened_nothing() {
    let late = (
        "xdg-open",
        "#!/bin/sh\ncd 'DOSSIER'\nuntil [ -e echec ]; do /bin/sleep 0.01; done\nexit 3\n",
    );
    let (port, received) = serve(protected);
    for next in [None, Some(("gio", OPENER))] {
        let (bench, _) = with_a_secret_client("authorization_code", port);
        let programs: Vec<_> = [late].into_iter().chain(next).collect();
        let (child, mut output) = in_a_terminal(&bench, &programs);
        // La commande attend déjà le retour du navigateur.
        read_until(&mut output, &text(Code::CliBrowserSecret, []));
        bench.write("echec", "");

        if next.is_some() {
            assert!(opened(&bench).starts_with("open\nhttp://127.0.0.1:"));
            let rest = interrupted(child, output);
            assert!(!rest.contains(&text(Code::CliBrowserFailed, [])), "{rest}");
            continue;
        }
        let (code, rest) = ended(child, output);
        assert_eq!(code, Some(1), "{rest}");
        let failed = text(Code::CliBrowserFailed, []);
        assert_eq!(rest.lines().last(), Some(&*failed));
    }
    assert!(requests(&received).is_empty());
}

/// Une fois l'accord revenu, le navigateur peut se fermer en erreur : la suite se fait quand même, et rien ne se rouvre.
#[test]
fn a_browser_that_fails_after_the_agreement_changes_nothing() {
    let opener =
        format!("{OPENER}until [ -e demande ]; do /bin/sleep 0.01; done\n: > ferme\nexit 3\n");
    for (flow, answer, count) in [
        ("authorization_code", "code=S3nt-code", 2),
        ("implicit", "access_token=S3nt-acc", 1),
    ] {
        let folder = Arc::new(Mutex::new(PathBuf::new()));
        let (port, received) = serve({
            let folder = Arc::clone(&folder);
            move |request| {
                let folder = folder.lock().unwrap();
                fs::write(folder.join("demande"), "").unwrap();
                while !folder.join("ferme").exists() {
                    sleep(PAUSE);
                }
                // Le temps que la commande l'apprenne. Trop court, l'essai serait seulement indulgent.
                sleep(30 * PAUSE);
                protected(request)
            }
        });
        let (bench, callback) = with_a_secret_client(flow, port);
        *folder.lock().unwrap() = bench.root();
        let programs = [("xdg-open", &*opener), ("gio", OPENER)];
        let (child, output) = in_a_terminal(&bench, &programs);
        let address = opened(&bench);
        let url = Url::parse(&address).unwrap();
        let mut state = url.query_pairs().filter(|(name, _)| name == "state");
        let (_, state) = state.next().unwrap();

        visit(&format!("{callback}?{answer}&state={state}"));

        let (code, rest) = ended(child, output);
        assert_eq!(code, Some(0), "{rest}");
        assert_eq!(requests(&received).len(), count);
        assert_eq!(opened(&bench), address, "{flow}");
    }
}
