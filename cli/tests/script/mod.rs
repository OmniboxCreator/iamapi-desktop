//! Scripts joués par un vrai enfant : la commande construite, relancée par `core::script`.

mod command;
mod dates;
mod examples;
mod hostile;
mod limits;
mod relay;
mod series;

use crate::bench::Bench;
use iamapi_core::error::Result;
use iamapi_core::i18n::Lang;
use iamapi_core::script::{
    Host, Incoming, Job, MAX_BODY, Origin, Outcome, Outgoing, Request, Response, Runner, Script,
};
use iamapi_core::store::RelPath;
use std::process::Command;
use std::time::Duration;

/// Bien au-delà du nécessaire : ne sert qu'à faire échouer un essai au lieu de le bloquer.
const PATIENCE: Duration = Duration::from_secs(60);

fn job(code: &str) -> Job {
    Job {
        script: Script {
            origin: Origin::Request,
            file: RelPath::new("requete.yml").unwrap(),
            code: code.to_owned(),
        },
        root: None,
        collection: "Essai".to_owned(),
        environment: None,
        variables: Vec::new(),
        request: Request::default(),
        response: None,
        secrets: Vec::new(),
        timeout: PATIENCE,
        lang: Lang::Fr,
    }
}

/// Répond l'adresse demandée.
struct Echo;

impl Host for Echo {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        Ok(Incoming {
            status: 200,
            reason: "OK".to_owned(),
            headers: Vec::new(),
            body: request.url,
            ..Incoming::default()
        })
    }
}

/// Journal, une ligne par appel. Un script en échec fait échouer l'essai.
fn journal(outcome: &Outcome) -> String {
    if let Some(failure) = &outcome.failure {
        panic!("{} {}", failure.error, failure.message);
    }
    let lines: Vec<_> = outcome.journal.iter().map(|line| &*line.text).collect();
    lines.join("\n")
}

/// Tue ce seul processus, sans ménagement.
fn kill(id: u32) {
    let id = id.to_string();
    let done = match cfg!(windows) {
        true => Command::new("taskkill").args(["/F", "/PID", &id]).output(),
        false => Command::new("kill").args(["-9", &id]).output(),
    };
    assert!(done.unwrap().status.success());
}
