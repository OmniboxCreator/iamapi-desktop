//! Commande `iamapi` : envoie une requête d'une collection, ou les joue en série, sans l'application.
//!
//! La sortie standard ne porte que le corps de la réponse d'une requête seule, octet pour octet. Tout le reste va sur la sortie
//! d'erreur, secrets masqués.
//!
//! shortcut: les rapports de plantage de Windows ne sont coupés que pour l'enfant qui joue les scripts, `SetErrorMode` demande du code
//! `unsafe` ; à faire quand un module de `core` pourra le porter.

mod args;
mod browser;
mod command;
mod consent;
mod console;
mod exit;
mod external;
mod files;
mod launch;
mod output;
mod script;
mod series;
mod signals;

use args::Command;
use console::Console;
use iamapi_core::i18n::{Lang, message};
use std::io::{self, Write};
use std::panic::resume_unwind;
use std::process::ExitCode;
use std::thread::{self, Builder};

/// Des requêtes qui s'appellent l'une l'autre (`bru.runRequest`) dépassent la pile que Windows donne au fil principal, 1 Mio.
const STACK: usize = 16 << 20;

fn main() -> ExitCode {
    iamapi_core::script::serve_if_child();
    let console = Console::new(Lang::system());
    let code = thread::scope(|scope| {
        let thread = Builder::new().stack_size(STACK);
        match thread.spawn_scoped(scope, || play(&console)) {
            Ok(thread) => thread.join().unwrap_or_else(|panic| resume_unwind(panic)),
            Err(_) => play(&console),
        }
    });
    ExitCode::from(code)
}

fn play(console: &Console) -> u8 {
    match args::parse(std::env::args_os().skip(1)) {
        Ok(Command::Run(options)) => command::run(&options, console),
        Ok(Command::Script(options)) => script::run(&options, console),
        Ok(Command::Help) => {
            let usage = message(console.lang(), &args::usage());
            let _ = writeln!(io::stdout(), "{usage}");
            exit::PASSED
        }
        Err(error) => {
            console.tell(&error);
            exit::MISUSED
        }
    }
}
