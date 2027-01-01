//! Une série que l'utilisateur interrompt : par un signal, ou par le vrai `Ctrl+C` de la console sous Windows.

use super::*;
use crate::bench::read_until;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::process::Child;
use std::time::{Duration, Instant};

/// `Ctrl+C`, puis ce qu'envoie `timeout`.
#[cfg(unix)]
const STOPS: [&str; 2] = ["-INT", "-TERM"];
/// `Ctrl+C`, puis `Ctrl+Pause`.
#[cfg(windows)]
const STOPS: [&str; 2] = ["0", "1"];

/// Lance la commande ; [`stop`] l'interrompra ainsi.
#[cfg(unix)]
fn start(bench: &Bench, args: &[&str], _: &str) -> Child {
    piped(bench.command(args))
}

#[cfg(unix)]
fn stop(child: &mut Child, how: &str) {
    crate::unix::send(how, child);
}

/// Seul un programme attaché à la même console peut y envoyer `Ctrl+C` : PowerShell le fait, sans `unsafe` ici.
#[cfg(windows)]
fn start(bench: &Bench, args: &[&str], how: &str) -> Child {
    let script = bench.program().with_file_name("console.ps1");
    std::fs::write(&script, include_str!("console.ps1")).unwrap();
    let plain = bench.command(args);
    let mut command = std::process::Command::new("powershell");
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
    command.arg(script).arg(how);
    command.arg(plain.get_program()).args(plain.get_args());
    for (name, value) in plain.get_envs() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command.current_dir(bench.root()).stdin(Stdio::piped());
    piped(command)
}

/// La fin de son entrée dit à `console.ps1` d'interrompre la commande.
#[cfg(windows)]
fn stop(child: &mut Child, _: &str) {
    drop(child.stdin.take());
}

fn piped(mut command: std::process::Command) -> Child {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().unwrap()
}

/// Un serveur répond à `/vite` ; `/lente` ne reçoit jamais rien, et prévient quand elle est demandée.
fn slow() -> (u16, std::sync::mpsc::Receiver<TcpStream>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, waiting) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read_until(&mut stream, "\r\n\r\n");
            if request.starts_with("GET /vite") {
                let _ = stream.write_all(&ok(&[]));
            } else {
                let _ = sender.send(stream);
            }
        }
    });
    (port, waiting)
}

/// Le bilan et les rapports sont écrits quand même : ce qui a joué, ce qui a été coupé, ce qui restait.
#[test]
fn an_interrupted_series_still_has_its_summary_and_reports() {
    for how in STOPS {
        let (port, waiting) = slow();
        let bench = Bench::with_collection();
        for (name, path) in [("a.yml", "vite"), ("b.yml", "lente"), ("c.yml", "vite")] {
            bench.request(name, "GET", &format!("http://127.0.0.1:{port}/{path}"), "");
        }
        let args = [
            ".",
            "--iteration-count",
            "2",
            "--reporter-json",
            "r.json",
            "--reporter-junit",
            "r.xml",
        ];
        let mut child = start(&bench, &args, how);
        let mut stream = waiting.recv().unwrap();
        // Le dossier seul : la première réponse est déjà effacée.
        assert_eq!(bench.temporary_files(), 1);

        stop(&mut child, how);

        let done = Shown::of(child.wait_with_output().unwrap());
        assert_eq!(
            (done.code, &*done.output),
            (130, &b""[..]),
            "{}",
            done.errors
        );
        let report: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
        assert_eq!(report["stop"]["reason"], "cancelled");
        assert_eq!(
            (&report["passed"], &report["notRun"]),
            (&1.into(), &5.into())
        );
        let cut = text(Code::SeriesCut, []);
        assert_eq!(report["entries"][1]["error"], Value::String(cut.clone()));
        assert!(done.errors.contains(&cut), "{}", done.errors);
        assert!(!done.errors.contains(&text(Code::CliCancelled, [])));
        assert!(bench.read("r.xml").ends_with("</testsuites>\n"));
        // Fermée par la commande : une fin ou une coupure, jamais une attente.
        let _ = stream.read_to_end(&mut Vec::new());
        assert_eq!(bench.temporary_files(), 0, "{how}");
    }
}

/// Ni un long délai entre deux requêtes, ni un script qui attend sa réponse ne retiennent la commande.
#[test]
fn an_interruption_does_not_wait_for_a_delay_or_a_script() {
    let (port, waiting) = slow();
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}");
    let call = format!("await bru.sendRequest('{url}/lente')");
    let script =
        format!("runtime:\n  scripts:\n    - type: before-request\n      code: {call:?}\n");
    bench.request("a.yml", "GET", &format!("{url}/vite"), "");
    bench.request("b.yml", "GET", &format!("{url}/vite"), &script);
    bench.request("c.yml", "GET", &format!("{url}/lente"), "");
    for args in [
        &["a.yml", "c.yml", "--delay", "60000"][..],
        &["a.yml", "--iteration-count", "2", "--delay", "60000"],
        &["b.yml", "--scripts", "--iteration-count", "2"],
    ] {
        let mut child = start(&bench, args, STOPS[0]);
        let started = Instant::now();
        let mut errors = child.stderr.take().unwrap();
        let _held = match args.contains(&"--scripts") {
            true => Some(waiting.recv().unwrap()),
            false => {
                read_until(&mut errors, " ms\n");
                None
            }
        };
        stop(&mut child, STOPS[0]);
        let mut rest = String::new();
        errors.read_to_string(&mut rest).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(130), "{rest}");
        assert!(started.elapsed() < Duration::from_secs(20), "{args:?}");
        assert!(!rest.contains('✗'), "{args:?} : {rest}");
    }
}
