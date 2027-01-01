//! `iamapi script` : banc d'essai du moteur de scripts. Joue un fichier avec une requête et une réponse factices, sans ouvrir le coffre.
//! `require` cherche dans le dossier de ce fichier, si c'est celui d'une collection.

use crate::args::ScriptOptions;
use crate::command::{MAX_REDIRECTS, TIMEOUT};
use crate::console::Console;
use crate::exit::{self, FAILED, PASSED};
use crate::signals::stopped;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::net::{Client, ClientOptions};
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::script::{
    Change, Content, DEFAULT_TIMEOUT, Failure, Frame, Host, Incoming, Job, Origin, Outcome,
    Outgoing, Ran, Request, Response, Runner, Scope, Script, Variable,
};
use iamapi_core::store::RelPath;
use iamapi_core::vault::Secret;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Fichier de `--with`. Un texte de `variables` est un gabarit, toute autre valeur est littérale.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Setting {
    collection: String,
    environment: Option<String>,
    variables: BTreeMap<Scope, Map<String, Value>>,
    /// `null` : déclaré, sans valeur sur ce poste.
    secrets: BTreeMap<Scope, Map<String, Value>>,
    request: Request,
    response: Option<Response>,
}

pub fn run(options: &ScriptOptions, console: &Console) -> u8 {
    let job = match job(options, console) {
        Ok(job) => job,
        Err(error) => {
            console.tell(&error);
            return exit::of(error.code);
        }
    };
    match play(&job) {
        Ok(outcome) => report(&outcome, console),
        Err(error) => {
            console.tell(&error);
            exit::of(error.code)
        }
    }
}

fn job(options: &ScriptOptions, console: &Console) -> Result<Job> {
    let read = |path: &Path| {
        let name = ("path", path.display().to_string());
        fs::read_to_string(path)
            .map_err(|cause| Error::new(Code::StoreRead, [name]).caused_by(cause))
    };
    let code = read(&options.file)?;
    let setting = match &options.setting {
        None => Setting::default(),
        Some(path) => serde_json::from_str(&read(path)?).map_err(|cause| {
            let option = ("name", "--with".to_owned());
            Error::new(Code::CliOptionValue, [option]).caused_by(cause)
        })?,
    };
    let name = options.file.file_name().unwrap_or_default();
    let folder = options
        .file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    Ok(Job {
        script: Script {
            origin: Origin::Request,
            file: RelPath::new(&name.to_string_lossy())?,
            code,
        },
        root: Some(folder.map_or_else(|| PathBuf::from("."), Path::to_owned)),
        variables: variables(&setting),
        collection: setting.collection,
        environment: setting.environment,
        request: setting.request,
        response: setting.response,
        secrets: Vec::new(),
        timeout: options.timeout.unwrap_or(DEFAULT_TIMEOUT),
        lang: console.lang(),
    })
}

fn variables(setting: &Setting) -> Vec<Variable> {
    let mut variables = Vec::new();
    for (scope, named) in &setting.variables {
        variables.extend(named.iter().map(|(name, value)| Variable {
            scope: *scope,
            name: name.clone(),
            value: match value {
                Value::String(text) => Content::Template(text.clone(), None),
                value => Content::Literal(value.clone()),
            },
        }));
    }
    for (scope, named) in &setting.secrets {
        variables.extend(named.iter().map(|(name, value)| Variable {
            scope: *scope,
            name: name.clone(),
            value: match value.as_str() {
                Some(secret) => Content::Secret(Secret::new(secret), None),
                None => Content::Missing,
            },
        }));
    }
    variables
}

fn play(job: &Job) -> Result<Outcome> {
    let local = |error: io::Error| Error::new(Code::NetStore, []).caused_by(error);
    let folder = tempfile::tempdir().map_err(local)?;
    let host = Network {
        root: job.root.clone(),
        named: tokio::sync::Semaphore::new(4),
        client: Client::new(ClientOptions::new(folder.path()))?,
        defaults: std::sync::Arc::new(Defaults {
            root: PathBuf::new(),
            allowed_files: Vec::new(),
            allowed_certificates: Vec::new(),
            allowed_sessions: Vec::new(),
            timeout: Some(TIMEOUT),
            follow_redirects: true,
            max_redirects: MAX_REDIRECTS,
            verify_tls: true,
            proxy: Proxy::System,
        }),
    };
    let mut runner = Runner::new()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(local)?;
    let done = runtime.block_on(async {
        tokio::select! {
            biased;
            Ok(()) = stopped() => Err(Error::new(Code::CliCancelled, [])),
            done = runner.run(job, &host) => done,
        }
    });
    runtime.shutdown_background();
    done
}

/// Envoie pour de vrai, avec les réglages d'une collection qui n'en dit rien.
struct Network {
    root: Option<PathBuf>,
    named: tokio::sync::Semaphore,
    client: Client,
    defaults: std::sync::Arc<Defaults>,
}

impl Host for Network {
    async fn run_request(&self, path: String, _: Vec<Change>) -> Ran {
        self.named_request(path).await.into()
    }

    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        let resolved = request.resolve(&self.defaults)?;
        Incoming::send(&self.client, &resolved, None, &|_| {}).await
    }
}

impl Network {
    async fn named_request(&self, path: String) -> Result<Incoming> {
        // Une requête de quelques octets peut faire charger plusieurs Mio de YAML.
        let _slot = self
            .named
            .acquire()
            .await
            .map_err(|_| Error::new(Code::ScriptEngine, []))?;
        let root = self
            .root
            .clone()
            .ok_or_else(|| Error::new(Code::ScriptRestricted, []))?;
        let defaults = std::sync::Arc::clone(&self.defaults);
        let resolved =
            tokio::task::spawn_blocking(move || Outgoing::named(&root, &path, &defaults))
                .await
                .map_err(|_| Error::new(Code::ScriptEngine, []))??;
        Incoming::send(&self.client, &resolved, None, &|_| {}).await
    }
}

/// Le journal du script va à la sortie standard, le reste à la sortie d'erreur.
fn report(outcome: &Outcome, console: &Console) -> u8 {
    let mut output = io::stdout().lock();
    for line in &outcome.journal {
        // Une réponse affichée par le script peut contenir de quoi commander le terminal.
        for line in line.text.split('\n') {
            let _ = writeln!(output, "{}", console.clean(line));
        }
    }
    notices(outcome, console);
    results(outcome, console)
}

pub fn trace(outcome: &Outcome, console: &Console) {
    journal(outcome, console);
    results(outcome, console);
}

/// Ce que le script écrit, et ce qu'il faut savoir de lui, tests et erreurs exceptés.
pub fn journal(outcome: &Outcome, console: &Console) {
    for line in &outcome.journal {
        if line.level == iamapi_core::script::Level::Table {
            for row in console.masked(&line.text).lines() {
                console.say(&format!("│ {row}"));
            }
        } else {
            console.say(&line.text);
        }
    }
    notices(outcome, console);
}

fn notices(outcome: &Outcome, console: &Console) {
    if outcome
        .page
        .as_ref()
        .is_some_and(|page| !page.template.is_empty())
    {
        console.tell(&Error::new(Code::CliPage, []));
    }
    for notice in &outcome.notices {
        console.tell(notice);
    }
}

fn results(outcome: &Outcome, console: &Console) -> u8 {
    for test in &outcome.tests {
        match &test.failure {
            None => console.say(&format!("✓ {}", test.name)),
            Some(failure) => {
                console.say(&format!("✗ {}", test.name));
                explain(failure, console);
            }
        }
    }
    let failures = outcome.rejections.iter().chain(&outcome.failure);
    failures.for_each(|failure| explain(failure, console));
    if outcome.has_failed() { FAILED } else { PASSED }
}

/// Un échec sur une ligne, pour un bilan : ce que dit l'exception, et où.
pub fn reason(failure: &Failure, console: &Console) -> String {
    let text = match failure.message.is_empty() {
        true => console.text(&failure.error),
        false => failure.message.clone(),
    };
    match failure.trace.first() {
        Some(Frame { file, line, column }) => format!("{text} ({file}:{line}:{column})"),
        None => text,
    }
}

fn explain(failure: &Failure, console: &Console) {
    console.tell(&failure.error);
    if !failure.message.is_empty() {
        console.say(&failure.message);
    }
    for frame in &failure.trace {
        console.say(&format!(
            "    {}:{}:{}",
            frame.file, frame.line, frame.column
        ));
    }
    for (line, text) in &failure.excerpt {
        console.say(&format!("{line:>6} | {text}"));
    }
}

/// Durée en secondes, `0.5` compris.
pub fn seconds(written: &str) -> Option<Duration> {
    let seconds = written.parse().ok().filter(|seconds| *seconds > 0.0)?;
    Duration::try_from_secs_f64(seconds).ok()
}
