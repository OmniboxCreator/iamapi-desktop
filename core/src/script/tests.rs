//! L'enfant y est un fil de ce processus, relié par une connexion locale. Aucune limite de processus ne s'y applique : les scripts
//! hostiles, les vrais enfants et leur mort sont dans `cli/tests/script`.

mod api;
mod failures;
mod guard;
mod isolation;
mod libraries;
mod modules;
mod pac;
mod relay;

use super::child;
use super::parent::{Link, Process, play};
use super::*;
use crate::error::Code;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

/// Bien au-delà du nécessaire : ne sert qu'à faire échouer un essai au lieu de le bloquer.
const PATIENCE: Duration = Duration::from_secs(60);

struct Inside {
    link: Link<OwnedWriteHalf, OwnedReadHalf>,
    runs: u32,
}

/// Une connexion locale : son bout asynchrone, pour le parent, et l'autre.
async fn connection() -> (TcpStream, std::net::TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let near = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    near.set_nodelay(true).unwrap();
    let far = listener.accept().unwrap().0;
    far.set_nodelay(true).unwrap();
    (near, far)
}

fn link(near: TcpStream) -> Link<OwnedWriteHalf, OwnedReadHalf> {
    let (output, input) = near.into_split();
    Link::new(input, output)
}

/// L'enfant, dans deux fils de ce processus.
fn serve(far: std::net::TcpStream) {
    let (sender, inbox) = channel();
    let mut input = far.try_clone().unwrap();
    std::thread::spawn(move || child::listen(&mut input, &sender));
    let out: Box<dyn Write + Send> = Box::new(far);
    let engine = std::thread::Builder::new().stack_size(8 << 20);
    engine.spawn(move || child::serve(inbox, out)).unwrap();
}

/// À la place d'un vrai enfant, pour tout ce qui en lance un dans les essais du cœur.
pub(super) fn start(_: &Path) -> Result<Process> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let near = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let far = listener.accept().unwrap().0;
    for end in [&near, &far] {
        end.set_nodelay(true).unwrap();
    }
    serve(far);
    near.set_nonblocking(true).unwrap();
    let (output, input) = TcpStream::from_std(near).unwrap().into_split();
    let link = Link::new(Box::new(input) as _, Box::new(output) as _);
    Ok(Process { child: None, link })
}

impl Inside {
    async fn new() -> Self {
        let (near, far) = connection().await;
        serve(far);
        let link = link(near);
        Self { link, runs: 0 }
    }

    async fn run(&mut self, job: &Job, host: &impl Host) -> Outcome {
        self.runs += 1;
        play(&mut self.link, self.runs, job, host).await.0
    }
}

fn job(code: &str) -> Job {
    Job {
        script: Script {
            origin: Origin::Request,
            file: RelPath::new("dossier/requête (1).yml").unwrap(),
            code: code.to_owned(),
        },
        root: None,
        collection: "Essai".to_owned(),
        environment: None,
        variables: Vec::new(),
        request: Request {
            name: "r".to_owned(),
            method: "GET".to_owned(),
            url: "http://h/".to_owned(),
            ..Request::default()
        },
        response: None,
        secrets: Vec::new(),
        timeout: PATIENCE,
        lang: Lang::Fr,
    }
}

/// Refuse tout envoi.
struct Nobody;

impl Host for Nobody {
    async fn send(&self, _: Outgoing) -> Result<Incoming> {
        panic!("envoi imprévu")
    }
}

/// Joue ce script, qui doit aller à son terme, et rend une ligne par appel à `console`.
async fn shown(job: &Job) -> String {
    journal(&Inside::new().await.run(job, &Nobody).await)
}

fn journal(outcome: &Outcome) -> String {
    if let Some(failure) = &outcome.failure {
        panic!("{} {} {:?}", failure.error, failure.message, failure.trace);
    }
    let lines: Vec<_> = outcome.journal.iter().map(|line| &*line.text).collect();
    lines.join("\n")
}
