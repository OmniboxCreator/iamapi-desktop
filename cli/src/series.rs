//! `iamapi run` sur un dossier, une collection, plusieurs requêtes, ou plusieurs fois la même. L'ordre, les sauts, l'arrêt et le bilan sont
//! au cœur ([`iamapi_core::series`]) ; ici, envoyer une requête comme si elle était seule, et dire où l'on en est.

mod details;
mod show;

use crate::args::{Format, Options};
use crate::command::{
    Engine, advice, defaults, depart, load, open_for_scripts, prepare, send, show_collection,
};
use crate::consent::{Allowed, Run, hold};
use crate::console::Console;
use crate::exit::{self, FAILED, PASSED, STOPPED};
use crate::external;
use crate::files::Files;
use crate::output::Output;
use crate::signals::stopped;
use details::Room;
use iamapi_core::cookies::Jar;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::files::{VAULT, data_dir};
use iamapi_core::run::{Outside, Runs, Session};
use iamapi_core::series::{
    self, Entry, Item, Outcome, Plan, Played, Player, Report, Stop, Turn, read_data, report,
};
use iamapi_core::store::RelPath;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// En-têtes et corps que les rapports gardent en tout : ils restent en mémoire jusqu'au bilan.
const MAX_DETAILS: usize = 128 << 20;

pub fn run(options: &Options, console: &Console) -> Result<u8> {
    check(options)?;
    let (mut files, plan, aside) = plan(options)?;
    if options.is_verbose {
        show_collection(&files, console);
    }
    unlock(options, &plan.items, &mut files, console)?;
    let engine = Engine::start()?;
    let outputs = Outputs::open(&options.series.reports)?;
    show::aside(&aside, console);
    let (report, code) = play(&plan, options, &files, &engine, console)?;
    match outputs.write(&report, console) {
        true => Ok(code),
        false => Ok(code.max(FAILED)),
    }
}

/// Une option qui ne ferait rien, ou qui attend une seule réponse.
fn check(options: &Options) -> Result<()> {
    let refused = |code, name: &str| Err(Error::new(code, [("name", name.to_owned())]));
    if options.output.is_some() {
        return refused(Code::CliOptionSingle, "--output");
    }
    let is_single = options.files.len() == 1 && options.files[0].is_file();
    match options.series.idle().filter(|_| is_single) {
        Some(name) => refused(Code::CliOptionSeries, name),
        None => Ok(()),
    }
}

/// Lit tout ce qui peut être refusé avant le premier envoi. En dernier : ce que ces dossiers contiennent et qui ne jouera pas.
fn plan(options: &Options) -> Result<(Files, Plan, Vec<RelPath>)> {
    let asked = &options.series;
    let (mut files, roots) = Files::open_series(&options.files)?;
    let tree = files.tree()?;
    if let Some(name) = &options.environment {
        files.choose(&tree, name)?;
    }
    // La collection, l'environnement et ceux qu'il étend, les clés du `.env` : aucune requête ne partirait sans eux.
    load(options, &files)?;
    let rows = asked.data.as_deref().map(read_data).transpose()?;
    let (items, aside) = series::items(&files, &tree, &roots, !asked.is_flat, &asked.filter)?;
    let name = match &*roots {
        [root] if !root.as_str().is_empty() && root.as_str() != tree.name => {
            let path = root.as_str();
            format!("{} / {}", tree.name, show::stem(path))
        }
        _ => tree.name,
    };
    let plan = Plan {
        name,
        items,
        rows: rows.unwrap_or_default(),
        iterations: asked.iterations.unwrap_or(1),
        delay: asked.delay,
        bail: asked.bail,
        lanes: asked.lanes.unwrap_or(1),
    };
    Ok((files, plan, aside))
}

/// Demande la phrase de passe du coffre avant la première requête, si l'une d'elles en aura besoin. Ensuite Ctrl+C n'arrête plus la
/// commande d'un coup : le terminal garderait caché ce qu'on y tape.
fn unlock(options: &Options, items: &[Item], files: &mut Files, console: &Console) -> Result<()> {
    if !options.allowed_vaults.is_empty() {
        external::vaults(options, files, console)?;
    }
    if !data_dir().is_some_and(|folder| folder.join(VAULT).exists()) {
        return Ok(());
    }
    let reopening = files.reopening();
    for item in items {
        if files.is_open() {
            break;
        }
        // Illisible, elle échouera à son tour.
        let Ok(mut one) = reopening.item(&item.path) else {
            continue;
        };
        one.is_called = false;
        let Ok(mut context) = load(options, &one) else {
            continue;
        };
        let tried = open_for_scripts(&mut context, &mut one, options, console);
        let tried = tried.and_then(|()| prepare(&mut context, options, &mut one, console));
        match tried {
            Err(error) if exit::of(error.code) == exit::REFUSED => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn play(
    plan: &Plan,
    options: &Options,
    files: &Files,
    engine: &Engine,
    console: &Console,
) -> Result<(Report, u8)> {
    let defaults = defaults(files.root.clone(), options);
    let run = Run::new(options, files, &engine.client, &defaults);
    let troupe = Troupe {
        run: &run,
        console,
        iterations: plan.rows.len().max(plan.iterations),
        worst: AtomicU8::new(FAILED),
        room: Room::new(MAX_DETAILS),
    };
    let stop = async {
        if stopped().await.is_err() {
            std::future::pending().await
        }
    };
    let mut report = engine.run(async { Ok(series::play(plan, &troupe, stop).await) })?;
    report.environment.clone_from(&options.environment);
    show::report(&report, &run, console);
    let code = match report.stop {
        _ if report.has_passed() => PASSED,
        Some(Stop::Cancelled) => STOPPED,
        _ => troupe.worst.load(Ordering::Relaxed),
    };
    Ok((report, code))
}

/// Celle qui joue les requêtes de la série, chacune comme la commande l'enverrait seule.
struct Troupe<'a> {
    run: &'a Run<'a>,
    console: &'a Console,
    iterations: usize,
    /// Code de sortie que valent les échecs, le plus grand l'emporte.
    worst: AtomicU8,
    room: Room,
}

impl Player for Troupe<'_> {
    type Lane = (Session, Jar);

    fn lane(&self) -> Self::Lane {
        Self::Lane::default()
    }

    async fn play(&self, (session, jar): &mut Self::Lane, item: &Item, turn: &Turn) -> Played {
        session.begin(turn);
        let shared = Mutex::new(std::mem::take(session));
        let runs = Runs::default();
        let path = show::stem(item.path.as_str());
        let label = format!("{}{path} › ", show::rank(turn.iteration, self.iterations));
        let console = self.console.of_request(label);
        let consent = Allowed::new(self.run, &console, jar, Some(turn));
        let entry = self.entry(item, &consent.outside(&shared, &runs)).await;
        *session = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
        let refusal = consent.refusal().map(|error| console.text(error));
        Played {
            entry,
            flow: runs.flow(),
            refusal: refusal.map(|text| console.masked(&text)),
        }
    }

    fn tell(&self, entry: &Entry) {
        show::entry(entry, self.iterations, self.console);
    }

    fn text(&self, error: &Error) -> String {
        self.console.text(error)
    }
}

impl Troupe<'_> {
    async fn entry(&self, item: &Item, outside: &Outside<'_, Allowed<'_>>) -> Entry {
        let (consent, console) = (outside.consent, outside.consent.console);
        let mut entry = Entry {
            path: item.path.to_string(),
            name: item.name.clone(),
            // Le moteur la sait.
            iteration: 0,
            outcome: Outcome::Failed,
            method: item.method.clone(),
            address: String::new(),
            status: None,
            duration: Duration::ZERO,
            size: 0,
            checks: Vec::new(),
            error: None,
            details: None,
        };
        let done = self.exchange(item, outside, &mut entry).await;
        let own = match done {
            Err(code) if exit::of(code) == exit::REFUSED => exit::REFUSED,
            _ => FAILED,
        };
        entry.outcome = match done {
            _ if consent.is_lost() => Outcome::Failed,
            Ok(true) => Outcome::Passed,
            Err(Code::ScriptSkipped) => Outcome::Skipped,
            Ok(false) | Err(_) => Outcome::Failed,
        };
        let noted = std::mem::take(&mut *hold(&consent.noted));
        let errors = noted.errors.iter().map(|error| console.masked(error));
        if entry.outcome == Outcome::Failed {
            self.worst
                .fetch_max(own.max(consent.failure()), Ordering::Relaxed);
            entry.error = Some(errors.collect::<Vec<_>>().join("\n")).filter(|all| !all.is_empty());
        } else {
            // Un script a fait sans ce qui manquait à celle qu'il appelait.
            errors.for_each(|error| console.say(&error));
        }
        entry.address = console.masked(&entry.address);
        entry.checks = noted.checks;
        for check in &mut entry.checks {
            check.name = console.masked(&check.name);
            check.failure = check.failure.take().map(|failure| console.masked(&failure));
        }
        entry
    }

    /// Le chemin d'une requête seule. Vrai : rien n'a échoué. Une erreur est déjà expliquée, seul son code reste à lire.
    async fn exchange(
        &self,
        item: &Item,
        outside: &Outside<'_, Allowed<'_>>,
        entry: &mut Entry,
    ) -> std::result::Result<bool, Code> {
        let (run, consent) = (self.run, outside.consent);
        let explained = |error: Error| {
            // Le coffre fermé ou un accord qui manque valent pour toutes. Un jeton que sa requête interdit de demander n'est qu'à elle, comme
            // un secret sans valeur.
            let is_shared = matches!(exit::of(error.code), exit::REFUSED | STOPPED);
            if is_shared && error.code != Code::OauthTokenNeeded {
                consent.refuse(error.clone());
            }
            if error.code != Code::ScriptSkipped {
                [Some(error.clone()), advice(&error)]
                    .iter()
                    .flatten()
                    .for_each(|error| consent.blame(error));
            }
            error.code
        };
        let opened = run.reopening.item(&item.path);
        let mut files = opened.map_err(explained)?;
        let departed = depart(&mut files, outside).await;
        let Some((mut prepared, mut hooks)) = departed.map_err(explained)? else {
            return Ok(false);
        };
        let sent = send(&mut prepared, hooks.as_mut(), outside).await;
        entry.method.clone_from(&prepared.resolved.method);
        let sent = sent.map_err(|error| {
            // Ce que le réseau refuse est parti, ou a essayé.
            if error.code.as_str().starts_with("net.") {
                entry.address.clone_from(&prepared.resolved.url);
            }
            explained(error)
        })?;
        let response = &sent.exchange.response;
        entry.status = Some(response.head.status);
        entry.duration = sent.elapsed;
        entry.size = response.body.size;
        // Celle que la requête a demandée, avant toute redirection.
        if let Some(first) = sent.exchange.hops.first() {
            entry.method.clone_from(&first.request.method);
            entry.address.clone_from(&first.request.url);
        }
        if run.options.series.has_details {
            let details = || details::of(&prepared.resolved.body, &sent.exchange, consent.console);
            entry.details = Some(self.room.hold(details));
        }
        // Dix mille réponses rempliraient le disque.
        let _ = std::fs::remove_file(&response.body.path);
        if run.options.fails_on_status && response.head.status >= 400 {
            let status = ("status", response.head.status.to_string());
            consent.blame(&Error::new(Code::SeriesStatus, [status]));
            return Ok(false);
        }
        Ok(sent.passed)
    }
}

/// Fichiers des rapports, ouverts avant le premier envoi : une faute de frappe ne doit pas coûter une série entière.
struct Outputs<'a>(Vec<(Format, &'a Path, Output)>);

impl<'a> Outputs<'a> {
    fn open(reports: &'a [(Format, PathBuf)]) -> Result<Self> {
        let mut opened = Self(Vec::new());
        let mut known = HashSet::new();
        for (format, path) in reports {
            let output = Output::open(path).and_then(|output| {
                // `/dev/null` en reçoit autant qu'on veut.
                let place = path.canonicalize().ok().filter(|place| place.is_file());
                let is_new = place.is_none_or(|place| known.insert(place));
                let same = || [("path", path.display().to_string())];
                is_new
                    .then_some(output)
                    .ok_or_else(|| Error::new(Code::CliOptionSameFile, same()))
            });
            match output {
                Ok(output) => opened.0.push((*format, path, output)),
                Err(error) => {
                    opened
                        .0
                        .into_iter()
                        .for_each(|(.., output)| output.abandon());
                    return Err(error);
                }
            }
        }
        Ok(opened)
    }

    /// Chacun à son tour, même si un autre n'a pas pu s'écrire. Vrai : tous le sont.
    fn write(self, done: &Report, console: &Console) -> bool {
        let lang = console.lang();
        let mut is_whole = true;
        for (format, path, output) in self.0 {
            let text = match format {
                Format::Json => report::json(done),
                Format::Junit => Ok(report::junit(done, lang)),
                Format::Html => Ok(report::html(done, lang)),
            };
            let written = text.and_then(|text| output.write(&text, path));
            if let Err(error) = written {
                console.tell(&error);
                output.abandon();
                is_whole = false;
            }
        }
        is_whole
    }
}
