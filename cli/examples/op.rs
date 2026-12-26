//! Faux programme `op` de 1Password, pour les essais (`cli/tests/external`). `cargo test` le construit avec eux.
//!
//! Il répond ce que dit `reponses.txt`, dans son dossier : `référence<TAB>code<TAB>texte`, le texte allant à la sortie standard si le code
//! est 0, à la sortie d'erreur sinon. Il note dans `journal.txt` ce qu'il a reçu.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::exit;
use std::time::Duration;

/// Variables dont les essais contrôlent la présence.
const NOTED: [&str; 9] = [
    "IAMAPI_PASSPHRASE",
    "OP_ACCOUNT",
    "OP_CACHE",
    "OP_CONNECT_HOST",
    "OP_CONNECT_TOKEN",
    "OP_DEBUG",
    "OP_FORMAT",
    "OP_SERVICE_ACCOUNT_TOKEN",
    "VAULT_TOKEN",
];

fn main() -> io::Result<()> {
    let program = std::env::current_exe()?;
    let folder = program.parent().unwrap_or(Path::new("."));
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let received = NOTED
        .iter()
        .filter_map(|name| Some(format!("{name}={}", std::env::var(name).ok()?)));
    let received: Vec<_> = received.collect();
    let line = format!("{} | {}\n", arguments.join(" "), received.join(" "));
    let mut journal = OpenOptions::new();
    let mut journal = journal
        .create(true)
        .append(true)
        .open(folder.join("journal.txt"))?;
    journal.write_all(line.as_bytes())?;

    let reference = arguments.last().cloned().unwrap_or_default();
    let answers = fs::read_to_string(folder.join("reponses.txt"))?;
    let mut answers = answers.lines().map(|line| line.splitn(3, '\t'));
    let answer = answers.find(|answer| answer.clone().next() == Some(&reference));
    let mut answer = answer.into_iter().flatten().skip(1);
    let (code, text) = (
        answer.next().unwrap_or("9"),
        answer.next().unwrap_or_default(),
    );
    match code {
        "sans fin" => wait(text)?,
        "énorme" => io::stdout().write_all(&vec![b'x'; 3 << 20])?,
        "octets" => io::stdout().write_all(&[0xff, 0xfe])?,
        "0" => write!(io::stdout(), "{text}")?,
        code => {
            writeln!(io::stderr(), "{text}")?;
            exit(code.parse().unwrap_or(9));
        }
    }
    Ok(())
}

/// Garde ouverte une connexion à ce port, que seule sa mort ferme : c'est à cela que l'essai la voit.
fn wait(port: &str) -> io::Result<()> {
    let mut link = TcpStream::connect(format!("127.0.0.1:{port}"))?;
    link.write_all(b"x")?;
    // Bien plus que l'essai n'attend, sans survivre à un essai manqué.
    std::thread::sleep(Duration::from_secs(120));
    Ok(())
}
