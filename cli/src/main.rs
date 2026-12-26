//! Commande `iamapi` : envoie une requête d'une collection, sans l'application.
//!
//! La sortie standard ne porte que le corps de la réponse, octet pour octet. Tout le reste va sur la sortie
//! d'erreur, secrets masqués.
//!
//! shortcut: les rapports de plantage de Windows ne sont coupés que pour l'enfant qui joue les scripts, `SetErrorMode` demande du code
//! `unsafe` ; à faire quand un module de `core` pourra le porter.

mod args;
mod browser;
mod command;
mod console;
mod external;
mod files;
mod launch;
mod output;
mod script;
mod signals;

use args::Command;
use console::Console;
use iamapi_core::error::{Code, Error};
use iamapi_core::i18n::{Lang, message};
use std::io::{self, Write};
use std::process::ExitCode;

/// La commande elle-même ne convient pas : option, fichier ou environnement.
const MISUSED: u8 = 2;

fn main() -> ExitCode {
    iamapi_core::script::serve_if_child();
    let lang = Lang::system();
    let console = Console::new(lang);
    let code = match args::parse(std::env::args_os().skip(1)) {
        Ok(Command::Run(options)) => command::run(&options, &console),
        Ok(Command::Script(options)) => script::run(&options, &console),
        Ok(Command::Help) => {
            let usage = message(lang, &Error::new(Code::CliUsage, []));
            let _ = writeln!(io::stdout(), "{usage}");
            0
        }
        Err(error) => {
            console.tell(&error);
            MISUSED
        }
    };
    ExitCode::from(code)
}
