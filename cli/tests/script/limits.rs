//! Ce que l'enfant s'impose à lui-même, vu de l'extérieur.

use super::*;

/// La réponse la plus grande tient dans le moteur, même quand un seul caractère double la place de tout le texte.
#[tokio::test]
async fn the_largest_body_is_read() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let item = "{\"id\":12345,\"nom\":\"Ada\",\"actif\":true},";
    let count = MAX_BODY / item.len() - 1;
    let body = item.repeat(count).replacen("Ada", "A€", 1);
    let body = format!("[{}]", body.trim_end_matches(','));
    let response = Response {
        body,
        ..Response::default()
    };
    let large = Job {
        response: Some(response),
        ..job("console.log(res.body.length)")
    };
    let outcome = runner.run(&large, &Echo).await.unwrap();
    assert_eq!(journal(&outcome), count.to_string());
}

/// À la place de l'enfant, un programme qui écrit les variables d'environnement qu'il a reçues.
#[tokio::test]
async fn the_child_receives_no_environment_variable() {
    let bench = Bench::new();
    let (name, code) = match cfg!(windows) {
        true => ("enfant.bat", "@set > \"%~dp0recu.txt\"\r\n"),
        false => ("enfant.sh", "#!/bin/sh\nenv > \"${0%/*}/recu.txt\"\n"),
    };
    bench.write(name, code);
    let program = bench.root().join(name);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut runner = Runner::with_program(program);
    let outcome = runner.run(&job(""), &Echo).await.unwrap();
    assert_eq!(outcome.failure.unwrap().error.to_string(), "script.crashed");
    let received = bench.read("recu.txt");
    let names = received.lines().filter_map(|line| line.split_once('='));
    // Celles que l'interpréteur se donne à lui-même.
    let own = [
        "PWD", "SHLVL", "_", "OLDPWD", "COMSPEC", "PATHEXT", "PROMPT",
    ];
    let inherited: Vec<_> = names
        .map(|(name, _)| name)
        .filter(|name| !own.contains(&&*name.to_uppercase()))
        .collect();
    assert_eq!(inherited, Vec::<&str>::new());
    assert!(!received.is_empty());
}

/// Rien de ce poste ne lui est donné, et rien de ce qu'il garde ne se lit de l'extérieur.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_child_inherits_nothing() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    runner.run(&job(""), &Echo).await.unwrap();
    let id = runner.child_id().unwrap();
    let arguments = std::fs::read_to_string(format!("/proc/{id}/cmdline")).unwrap();
    assert_eq!(
        arguments.split('\0').skip(1).collect::<Vec<_>>(),
        ["--iamapi-script-child", ""]
    );
    // Les autres programmes de cet utilisateur ne lisent ni sa mémoire ni son environnement.
    for private in ["environ", "mem", "maps"] {
        let read = std::fs::File::open(format!("/proc/{id}/{private}"));
        assert!(read.is_err(), "{private} se lit");
    }
    let limits = std::fs::read_to_string(format!("/proc/{id}/limits")).unwrap();
    let line = limits
        .lines()
        .find(|line| line.starts_with("Max address space"))
        .unwrap();
    assert!(line.contains("805306368"), "{line}");
}

/// Ce que Rust garde pour le script échappe à la limite du moteur : celle du processus prend le relais.
#[tokio::test]
async fn the_process_has_its_own_memory_limit() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let filling = Job {
        timeout: Duration::from_secs(300),
        ..job(
            "const s = 'x'.repeat(40 * 2 ** 20); for (let i = 0; ; i++) { bru.setVar('v' + i, s); console.log(i) }",
        )
    };
    let outcome = runner.run(&filling, &Echo).await.unwrap();
    assert_eq!(outcome.failure.unwrap().error.to_string(), "script.crashed");
    // 40 Mio à chaque tour : ni tout de suite, ni bien plus loin que la limite.
    let kept = outcome.journal.len();
    assert!((3..20).contains(&kept), "{kept} valeurs gardées");
    let next = runner
        .run(&job("console.log('sain')"), &Echo)
        .await
        .unwrap();
    assert_eq!(journal(&next), "sain");
}

fn lines(program: &str, args: &[&str]) -> Vec<u32> {
    let output = Command::new(program).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

/// Processus lancés par celui-ci, ou lui-même s'il vit encore.
fn processes(field: &str, id: u32) -> Vec<u32> {
    if cfg!(windows) {
        let query = format!("(Get-CimInstance Win32_Process -Filter '{field}={id}').ProcessId");
        return lines("powershell", &["-NoProfile", "-Command", &query]);
    }
    let field = if field == "ProcessId" {
        "--pid"
    } else {
        "--ppid"
    };
    lines("ps", &["-o", "pid=", field, &id.to_string()])
}

/// Fini, même si son parent ne l'a pas encore relevé. `Zl` : il lui reste des fils, et son parent le croit encore vivant.
pub fn is_gone(id: u32) -> bool {
    if cfg!(windows) {
        return processes("ProcessId", id).is_empty();
    }
    let state = Command::new("ps")
        .args(["-o", "stat=", "--pid", &id.to_string()])
        .output();
    let state = String::from_utf8(state.unwrap().stdout).unwrap();
    state.is_empty() || state.starts_with('Z') && !state.contains('l')
}

pub async fn wait_for<T>(mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(std::time::Instant::now() < deadline, "toujours rien");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// L'enfant part avec son parent, même au milieu d'une fonction qui ne rend jamais la main.
#[tokio::test]
async fn the_child_leaves_with_its_parent() {
    let bench = Bench::new();
    bench.write(
        "sans-fin.js",
        "console.log('parti'); new Array(2 ** 32 - 1).join('')",
    );
    let mut parent = Command::new(bench.program())
        .args(["script", "sans-fin.js", "--timeout", "600"])
        .current_dir(bench.root())
        .spawn()
        .unwrap();
    let id = parent.id();
    let child = wait_for(|| processes("ParentProcessId", id).first().copied()).await;
    kill(parent.id());
    parent.wait().unwrap();
    wait_for(|| is_gone(child).then_some(())).await;
}
