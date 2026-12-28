//! Côté application : lancer l'enfant, lui répondre, le tuer.

use super::report::{Report, protocol};
use super::wire::{self, Frames, FromChild, Input, Known, Numbered, Reply, Task, ToChild};
use super::{Content, Host, Incoming, Job, MAX_BODY, MAX_PENDING, Outcome, cited, modules, relay};
use crate::error::{Code, Error, Result};
use crate::i18n::{Lang, message};
use crate::model::ValueType;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::process::{Child, Command};

/// Sans fenêtre de console, même lancé par l'application.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Lance les scripts l'un après l'autre. L'enfant sert à plusieurs tant qu'il va bien.
pub struct Runner {
    program: PathBuf,
    child: Option<Process>,
    runs: u32,
}

pub(super) struct Process {
    /// Tué dès qu'il est abandonné, sans être attendu. `None` dans les essais, où c'est un fil.
    pub child: Option<Child>,
    pub link: Link<Writing, Reading>,
}

pub(super) type Writing = Box<dyn AsyncWrite + std::marker::Send + Unpin>;
pub(super) type Reading = Box<dyn AsyncRead + std::marker::Send + Unpin>;

pub(super) struct Link<W, R> {
    pub input: W,
    pub output: Frames<R>,
}

impl<W, R: AsyncRead + Unpin> Link<W, R> {
    pub fn new(input: W, output: R) -> Self {
        let output = Frames::new(output);
        Self { input, output }
    }
}

impl Runner {
    /// L'enfant sera ce même exécutable, dont `main` doit commencer par [`super::serve_if_child`].
    pub fn new() -> Result<Self> {
        // Sous Linux, vaut encore si l'exécutable a été remplacé par une mise à jour, et reste alors de la même version que nous.
        let program = match cfg!(target_os = "linux") {
            true => PathBuf::from("/proc/self/exe"),
            false => std::env::current_exe().map_err(engine)?,
        };
        Ok(Self::with_program(program))
    }

    /// Un autre exécutable, pour les essais.
    pub fn with_program(program: PathBuf) -> Self {
        Self {
            program,
            child: None,
            runs: 0,
        }
    }

    /// Numéro du processus de l'enfant, entre deux scripts. `None` : le prochain script en lancera un.
    pub fn child_id(&self) -> Option<u32> {
        self.child.as_ref()?.child.as_ref()?.id()
    }

    /// Joue un script. Une erreur ne vient que du lancement de l'enfant : tout ce qui arrive au script est dans [`Outcome`].
    ///
    /// Abandonner ce futur arrête tout : envois en cours et enfant.
    pub async fn run(&mut self, job: &Job, host: &impl Host) -> Result<Outcome> {
        let (mut process, _) = self.take()?;
        let run = self.next();
        let (outcome, is_sound) = play(&mut process.link, run, job, host).await;
        if is_sound {
            self.keep(process);
        }
        Ok(outcome)
    }

    /// L'enfant gardé ou, s'il n'y en a plus, un neuf : second, vrai. Hors de `self` jusqu'à [`Runner::keep`] : abandonné en route, il est
    /// tué. Mort pendant qu'il ne faisait rien, il est remplacé.
    pub(super) fn take(&mut self) -> Result<(Process, bool)> {
        #[cfg(test)]
        use super::tests::start;
        let is_alive = |one: &mut Process| {
            let child = one.child.as_mut();
            child.is_none_or(|child| matches!(child.try_wait(), Ok(None)))
        };
        let kept = self.child.take();
        match kept.and_then(|mut one| is_alive(&mut one).then_some(one)) {
            Some(process) => Ok((process, false)),
            None => Ok((start(&self.program)?, true)),
        }
    }

    pub(super) fn keep(&mut self, process: Process) {
        self.child = Some(process);
    }

    /// Numéro du prochain échange.
    pub(super) fn next(&mut self) -> u32 {
        self.runs = self.runs.wrapping_add(1);
        self.runs
    }
}

/// Joue un script dans l'enfant au bout de `link`. Second : cet enfant peut-il en jouer un autre ?
pub(super) async fn play<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    link: &mut Link<W, R>,
    run: u32,
    job: &Job,
    host: &impl Host,
) -> (Outcome, bool) {
    let mut report = Report::new(job);
    let ended = tokio::time::timeout(job.timeout, conduct(link, run, job, host, &mut report));
    let ended = ended.await.unwrap_or_else(|_| {
        let seconds = ("seconds", job.timeout.as_secs_f32().to_string());
        Err(Error::new(Code::ScriptTimeout, [seconds]))
    });
    let is_answering = ended.is_ok();
    if let Err(error) = ended {
        report.stop(error);
    }
    let outcome = report.outcome();
    // Un moteur qui a rempli sa mémoire la rend en miettes : le suivant repart d'un processus neuf.
    let failure = outcome.failure.as_ref();
    let is_worn = failure.is_some_and(|failure| failure.error.code == Code::ScriptMemory);
    (outcome, is_answering && !is_worn)
}

#[cfg_attr(
    test,
    expect(dead_code, reason = "le vrai enfant s'essaie dans cli/tests")
)]
fn start(program: &PathBuf) -> Result<Process> {
    let mut command = Command::new(program);
    // Environnement vidé : même un défaut du moteur n'y trouverait pas les secrets du poste.
    command
        .arg(super::child::ARGUMENT)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command.spawn().map_err(engine)?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(engine(io::ErrorKind::BrokenPipe.into()));
    };
    Ok(Process {
        child: Some(child),
        link: Link::new(Box::new(input), Box::new(output)),
    })
}

fn engine(cause: io::Error) -> Error {
    Error::new(Code::ScriptEngine, []).caused_by(cause)
}

/// Un échange avec l'enfant, du script à son état final. Une erreur le condamne.
async fn conduct<W: AsyncWrite + Unpin, R: AsyncRead + Unpin>(
    link: &mut Link<W, R>,
    run: u32,
    job: &Job,
    host: &impl Host,
    report: &mut Report<'_>,
) -> Result<()> {
    tell(&mut link.input, run, &ToChild::Run(Box::new(task(job)))).await?;
    let mut sends = Sends::default();
    loop {
        let message = tokio::select! {
            message = link.output.next() => message.map_err(gone)?,
            (id, answer) = sends.next() => {
                let reply = reply(answer, job.lang);
                tell(&mut link.input, run, &ToChild::Answer { id, reply }).await?;
                continue;
            }
        };
        let Numbered { run: from, message } = message;
        if from != run {
            return Err(protocol());
        }
        match message {
            FromChild::Cookie(value) => report.cookie(&value),
            FromChild::Log { level, text } => report.log(level, text),
            FromChild::Test { name } => report.begin_test(name)?,
            FromChild::Verdict { rank, failure } => report.end_test(rank, failure)?,
            FromChild::RunRequest { id, path } => {
                let size = path.len();
                if !sends.has_room(id, size) {
                    return Err(protocol());
                }
                sends.0.push((id, size, Box::pin(host.run_request(path))));
            }
            FromChild::Send { id, request } => {
                let size = request.size();
                if !sends.has_room(id, size) {
                    return Err(protocol());
                }
                report.credentials(
                    request
                        .headers
                        .iter()
                        .map(|(n, v)| (n.as_str(), v.as_str())),
                );
                sends.0.push((id, size, Box::pin(host.send(request))));
            }
            FromChild::Module { id, from, name } => {
                let reply = module(job, from, name, report).await;
                tell(&mut link.input, run, &ToChild::Answer { id, reply }).await?;
            }
            FromChild::Done(done) => return report.end(*done),
            // Celles d'un script PAC, voir `chooser`.
            FromChild::Lookup { .. } | FromChild::Chosen { .. } => return Err(protocol()),
        }
    }
}

/// Le script attend pendant ce temps : ses envois aussi.
async fn module(job: &Job, from: String, name: String, report: &mut Report<'_>) -> Reply {
    let Some(root) = job.root.clone() else {
        let name = ("name", cited(&name));
        return refused(&Error::new(Code::ScriptModuleMissing, [name]), job.lang);
    };
    let loaded = tokio::task::spawn_blocking(move || modules::load(&root, &from, &name)).await;
    match loaded.unwrap_or_else(|_| Err(protocol())) {
        Ok(module) => {
            report.module(&module.path, &module.text);
            Reply::Module {
                path: module.path.to_string(),
                text: module.text,
            }
        }
        Err(error) => refused(&error, job.lang),
    }
}

fn task(job: &Job) -> Task {
    let variables = job.variables.iter().map(|one| Known {
        scope: one.scope,
        name: one.name.clone(),
        content: content(&one.value),
    });
    let mut response = job.response.clone();
    let too_large = response
        .as_mut()
        .filter(|response| response.body.len() > MAX_BODY || response.body_size > MAX_BODY as u64);
    let is_body_too_large = too_large.map(|response| response.body.clear()).is_some();
    let mut request = job.request.clone();
    let body = request.body.take();
    Task {
        file: job.script.file.to_string(),
        code: job.script.code.clone(),
        is_french: job.lang == Lang::Fr,
        modules: job.root.is_some(),
        variables: variables.collect(),
        input: Input {
            collection: job.collection.clone(),
            environment: job.environment.clone(),
            request,
            body,
            response,
            is_body_too_large,
        },
    }
}

fn content(value: &Content) -> wire::Content {
    let written = |kind: &Option<ValueType>| kind.map(|kind| kind.as_str().to_owned());
    match value {
        Content::Template(text, kind) => wire::Content::Template {
            text: text.clone(),
            kind: written(kind),
        },
        Content::Literal(value) => wire::Content::Literal(value.clone()),
        Content::Secret(secret, kind) => wire::Content::Secret {
            text: secret.expose().to_owned(),
            kind: written(kind),
        },
        Content::Missing => wire::Content::Missing,
    }
}

/// L'enfant est mort, ou ne parle pas notre langue.
pub(super) fn gone(cause: io::Error) -> Error {
    match cause.kind() {
        io::ErrorKind::InvalidData => protocol().caused_by(cause),
        _ => Error::new(Code::ScriptCrashed, []).caused_by(cause),
    }
}

pub(super) async fn tell(
    input: &mut (impl AsyncWrite + Unpin),
    run: u32,
    message: &ToChild,
) -> Result<()> {
    let frame = wire::encode(run, message, wire::TO_CHILD).ok_or_else(relay::too_large)?;
    // Un enfant mort ne lit plus, mais ce qu'il a dit avant reste à lire : c'est la lecture qui constatera sa mort.
    if input.write_all(&frame).await.is_ok() {
        let _ = input.flush().await;
    }
    Ok(())
}

fn reply(answer: Result<Incoming>, lang: Lang) -> Reply {
    match answer {
        Ok(response) if response.body.len() > MAX_BODY => refused(&relay::too_large(), lang),
        Ok(response) => Reply::Response(response),
        Err(error) => refused(&error, lang),
    }
}

fn refused(error: &Error, lang: Lang) -> Reply {
    Reply::Refused {
        code: error.code.as_str().to_owned(),
        text: message(lang, error),
    }
}

type Send<'h> = Pin<Box<dyn Future<Output = Result<Incoming>> + std::marker::Send + 'h>>;

/// Envois en cours : numéro, taille. Ils vivent dans le futur du script : l'abandonner les arrête tous.
#[derive(Default)]
struct Sends<'h>(Vec<(u32, usize, Send<'h>)>);

impl Sends<'_> {
    /// L'enfant s'impose les mêmes limites : seul un enfant qui ment les dépasse.
    fn has_room(&self, id: u32, size: usize) -> bool {
        let pending: usize = self.0.iter().map(|(_, size, _)| size).sum();
        self.0.len() < MAX_PENDING
            && pending.saturating_add(size) <= wire::FROM_CHILD
            && self.0.iter().all(|(known, ..)| *known != id)
    }

    /// Le premier fini. Ne répond jamais s'il n'y en a aucun.
    async fn next(&mut self) -> (u32, Result<Incoming>) {
        std::future::poll_fn(|context| {
            for (rank, (id, _, send)) in self.0.iter_mut().enumerate() {
                if let Poll::Ready(answer) = send.as_mut().poll(context) {
                    let id = *id;
                    drop(self.0.swap_remove(rank));
                    return Poll::Ready((id, answer));
                }
            }
            Poll::Pending
        })
        .await
    }
}
