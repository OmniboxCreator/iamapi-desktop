//! Jouer une requête de la série : la même chose que l'envoyer, avec les cookies et les variables de sa file (docs/05, « Jouer une requête »).

use super::past::{Reply, sent_body};
use crate::api::*;
use crate::collections::Space;
use crate::flights::Ticket;
use crate::kept::Kept;
use crate::reading::Called;
use crate::sending::stage::{Shared, Stage};
use crate::sending::{Journey, Sort, Told, in_background, is_refusal};
use crate::shell::{Shell, hold};
use iamapi_core::cookies::Jar;
use iamapi_core::error::{Code, Error};
use iamapi_core::run::Session;
use iamapi_core::series::{self, Entry, Item, Outcome, Played, Player, Turn};
use iamapi_core::store::RelPath as StorePath;
use std::collections::HashMap;
use std::mem;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// L'utilisateur renonce à répondre, ou arrête.
pub const CANCELLED: &str = "ui.cancelled";

pub struct Playing {
    pub shell: Arc<Shell>,
    pub space: Arc<Space>,
    /// Dossier ou collection que l'on exécute.
    pub doc: DocId,
    pub ticket: Arc<Ticket>,
    /// Celui du départ, même si l'écran en montre un autre depuis.
    pub environment: Option<Environment>,
    pub shared: Arc<Shared>,
    pub has_scripts: bool,
    pub fails_on_status: bool,
    /// Écritures que la question du départ a citées, par requête.
    pub cited: HashMap<StorePath, Write>,
    /// Refus et étapes introuvables : le moteur n'en garde que le texte.
    pub failures: Mutex<HashMap<String, Failure>>,
    pub flying: mpsc::Sender<()>,
}

/// Ce qu'a donné une requête.
struct Done {
    /// `None` : rien n'est parti.
    sent: Option<Write>,
    told: Told,
    answer: Result<(Reply, Kept), Failure>,
}

impl Playing {
    /// La série est finie. Rend ce que le moteur n'a pas retenu, et ne tient plus [`Self::flying`].
    pub fn land(self) -> HashMap<String, Failure> {
        mem::take(&mut *hold(&self.failures))
    }

    fn tell_entry(&self, entry: SeriesEntry) {
        let send = self.ticket.id.clone();
        self.shell.emit(AppEvent::SeriesEntry { send, entry });
    }

    /// Le moteur ne transmet qu'un texte : la webview, elle, veut le code.
    fn told_as(&self, failure: Failure) -> String {
        let text = self.shell.text_of(&failure);
        hold(&self.failures).insert(text.clone(), failure);
        text
    }
}

impl Player for Playing {
    type Lane = (Session, Arc<Jar>);

    fn lane(&self) -> Self::Lane {
        Self::Lane::default()
    }

    async fn play(&self, (session, jar): &mut Self::Lane, item: &Item, turn: &Turn) -> Played {
        session.begin(turn);
        let stage = Stage {
            series: Arc::clone(&self.shared),
            jar: Arc::clone(jar),
            turn: Arc::new(turn.clone()),
            has_scripts: self.has_scripts,
            cited: self.cited.get(&item.path).cloned(),
            flying: self.flying.clone(),
        };
        let called = Called {
            path: item.path.clone(),
            environment: self.environment.clone(),
            session: session.clone(),
        };
        let journey = Arc::new(Journey::new(mem::take(session), Some(stage)));
        // L'arrêt de la série abandonne ce futur, donc la laisse : le fil qui travaille s'arrête au prochain pas.
        let (ticket, _leash) = self.ticket.called();
        let work = {
            let (shell, space) = (Arc::clone(&self.shell), Arc::clone(&self.space));
            let journey = Arc::clone(&journey);
            move || Ok(shell.play_item(&space, called, &Arc::new(ticket), &journey))
        };
        let done = in_background(work).await.unwrap_or_else(|failure| Done {
            sent: None,
            told: Told::default(),
            answer: Err(failure),
        });
        session.clone_from(&hold(&journey.session));
        let lost = done.answer.as_ref().err();
        let lost = lost.filter(|failure| is_refusal(&failure.code));
        let own = hold(&journey.refusal).clone().or_else(|| lost.cloned());
        let entry = self.entry((item, turn), done, own.as_ref());
        // Arrêtée par le refus d'une autre file : c'est lui qui explique la série, même si celle-ci finit d'abord.
        let refusal = own.map(|own| match self.shared.refusal() {
            Some(first) if own.code == CANCELLED => first,
            _ => own,
        });
        Played {
            entry,
            flow: journey.runs.flow(),
            refusal: refusal.map(|failure| self.told_as(failure)),
        }
    }

    /// Une requête jouée est déjà annoncée, avec son journal et sa réponse.
    fn tell(&self, entry: &Entry) {
        if entry.outcome == Outcome::NotRun {
            let rank = self.shell.note_unplayed(&self.doc);
            self.tell_entry(shown(entry, (rank, false), Vec::new()));
        }
    }

    fn text(&self, error: &Error) -> String {
        self.told_as(error.into())
    }
}

impl Playing {
    /// Sa ligne du bilan, aussitôt annoncée à l'écran.
    fn entry(&self, (item, turn): (&Item, &Turn), done: Done, refusal: Option<&Failure>) -> Entry {
        let Done { sent, told, answer } = done;
        let mut entry = Entry {
            path: item.path.to_string(),
            name: item.name.clone(),
            iteration: turn.iteration,
            outcome: Outcome::Passed,
            method: item.method.clone(),
            address: String::new(),
            status: None,
            duration: Duration::ZERO,
            size: 0,
            checks: told.tests(),
            error: told.fault(),
            details: None,
        };
        if let Some(write) = sent {
            (entry.method, entry.address) = (write.method, write.address);
        }
        let reply = match answer {
            Ok((reply, kept)) => {
                let Exchange { status, size, .. } = reply.exchange;
                if told.has_failed {
                    entry.outcome = Outcome::Failed;
                }
                if self.fails_on_status && status >= 400 {
                    self.blame(&mut entry, status);
                }
                (entry.status, entry.size) = (Some(status), size);
                entry.duration = Duration::from_millis(reply.exchange.timings.total);
                Some((reply, kept))
            }
            Err(failure) => {
                self.fail(&mut entry, &failure, told.has_failed);
                None
            }
        };
        // Un script d'après la réponse a pu taire ce refus. Renoncer à une valeur, lui, n'est pas un échec.
        let refusal = refusal.filter(|failure| failure.code != CANCELLED);
        if let Some(refusal) = refusal.filter(|_| entry.outcome == Outcome::Passed) {
            self.fail(&mut entry, refusal, false);
        }
        if entry.outcome != Outcome::NotRun {
            let is_over = || self.ticket.is_stopped();
            let place = self
                .shell
                .note_played(&self.doc, turn.iteration, reply, is_over);
            self.tell_entry(shown(&entry, place, told.lines()));
        }
        entry
    }

    /// Un statut qui compte comme un échec se dit, même après une autre raison.
    fn blame(&self, entry: &mut Entry, status: u16) {
        let why = Error::new(Code::SeriesStatus, [("status", status.to_string())]);
        let reasons = [entry.error.take(), Some(self.shell.text_of(&why.into()))];
        entry.error = Some(reasons.into_iter().flatten().collect::<Vec<_>>().join("\n"));
        entry.outcome = Outcome::Failed;
    }

    fn fail(&self, entry: &mut Entry, failure: &Failure, has_failed: bool) {
        let is_skipped = failure.code == Code::ScriptSkipped.as_str();
        entry.outcome = match &*failure.code {
            // Sauf si un test d'une requête que son script appelait a échoué : la sauter ensuite ne l'efface pas.
            _ if is_skipped && !has_failed => Outcome::Skipped,
            // L'utilisateur a renoncé à répondre : rien n'est parti.
            CANCELLED => Outcome::NotRun,
            _ => Outcome::Failed,
        };
        let has_reason = match entry.outcome {
            // Ses tests, ou son script, disent déjà pourquoi.
            Outcome::Failed if is_skipped || failure.code == "ui.scripts.failed" => {
                let has_failed_test = entry.checks.iter().any(|check| check.failure.is_some());
                entry.error.is_some() || has_failed_test
            }
            Outcome::Failed => false,
            _ => true,
        };
        match entry.outcome {
            // Ce que son script a dit du refus d'une autre file n'apprendrait rien.
            Outcome::NotRun => entry.error = None,
            _ if !has_reason => entry.error = Some(self.shell.text_of(failure)),
            _ => {}
        }
    }
}

impl Shell {
    /// Bloquant.
    fn play_item(
        self: &Arc<Self>,
        space: &Arc<Space>,
        called: Called,
        ticket: &Arc<Ticket>,
        journey: &Arc<Journey>,
    ) -> Done {
        let trip = match self.depart(space, called, ticket, journey) {
            Ok(trip) => trip,
            Err(failure) => {
                return Done {
                    sent: None,
                    told: mem::take(&mut *hold(&journey.told)),
                    answer: Err(failure),
                };
            }
        };
        let sent = trip.sent();
        let (told, answer) = match self.arrive(trip, ticket) {
            Ok(arrived) => {
                let body = &arrived.ready.prepared.resolved.body;
                let reply = Reply {
                    sent_body: sent_body(body, &arrived.kept),
                    exchange: arrived.shown,
                };
                (arrived.told, Ok((reply, arrived.kept)))
            }
            Err(failure) => (Told::default(), Err(failure)),
        };
        Done { sent, told, answer }
    }
}

impl Told {
    fn tests(&self) -> Vec<series::Check> {
        let tests = self.checks.iter().filter(|(sort, _)| *sort == Sort::Test);
        let tests = tests.map(|(_, check)| series::Check {
            name: check.name.clone(),
            failure: check.failure.clone(),
        });
        tests.collect()
    }

    /// Ce qui l'a fait échouer, si aucun test montré ne le dit.
    fn fault(&self) -> Option<String> {
        let first = |wanted: Sort| {
            let mut all = self.checks.iter().filter(|(sort, _)| *sort == wanted);
            all.find_map(|(_, check)| check.failure.clone())
        };
        let is_hidden = self.has_failed && first(Sort::Test).is_none();
        first(Sort::Fault).or_else(|| first(Sort::Cut).filter(|_| is_hidden))
    }

    /// Le journal, et s'il a été coupé.
    fn lines(self) -> Vec<ConsoleLine> {
        let cut = self
            .checks
            .into_iter()
            .filter(|(sort, _)| *sort == Sort::Cut);
        let cut = cut.filter_map(|(_, check)| check.failure);
        let cut = cut.map(|text| ConsoleLine {
            level: ConsoleLevel::Warn,
            text,
        });
        self.journal.into_iter().chain(cut).collect()
    }
}

fn shown(entry: &Entry, (rank, kept): (u32, bool), journal: Vec<ConsoleLine>) -> SeriesEntry {
    let checks = entry.checks.iter().map(|check| Check {
        name: check.name.clone(),
        failure: check.failure.clone(),
    });
    SeriesEntry {
        rank,
        iteration: entry.iteration,
        path: RelPath(entry.path.clone()),
        name: entry.name.clone(),
        outcome: match entry.outcome {
            Outcome::Passed => SeriesOutcome::Passed,
            Outcome::Failed => SeriesOutcome::Failed,
            Outcome::Skipped => SeriesOutcome::Skipped,
            Outcome::NotRun => SeriesOutcome::NotRun,
        },
        method: entry.method.clone(),
        address: entry.address.clone(),
        status: entry.status,
        duration: super::millis(entry.duration),
        size: entry.size,
        checks: checks.collect(),
        journal,
        error: entry.error.clone(),
        kept,
    }
}
