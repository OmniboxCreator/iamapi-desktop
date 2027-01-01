//! `bru.runRequest` : une requête que des scripts appellent, jouée comme si l'utilisateur l'envoyait, avec les mêmes accords. Elle n'ouvre
//! pas d'onglet et ne va pas dans « Derniers envois » : ses tests et son journal vont avec ceux de l'envoi.

use super::consent::Asking;
use super::stage::DECLINED;
use super::*;
use iamapi_core::run::{Errand, Played, Runs, Session};

/// Ce qu'un envoi partage avec les requêtes que ses scripts appellent.
pub struct Journey {
    pub session: Mutex<Session>,
    pub runs: Runs,
    /// Résultats de ces requêtes, pas encore rangés avec les siens.
    pub told: Mutex<Told>,
    /// Ce que l'utilisateur a refusé, dans l'une ou l'autre : tout l'envoi s'arrête là, même si le script l'a tu.
    pub refusal: Arc<Mutex<Option<Failure>>>,
    /// `None` : un envoi seul.
    pub stage: Option<Stage>,
}

/// Résultats de scripts, masqués.
#[derive(Default)]
pub struct Told {
    pub checks: Vec<(Sort, Check)>,
    pub journal: Vec<ConsoleLine>,
    /// Un script ou un test a échoué, même au-delà de ce qui se montre.
    pub has_failed: bool,
}

/// L'onglet Résultats les mêle ; le bilan d'une série, non.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Test,
    /// Un script s'est arrêté, ou n'a pas pu garder ce qu'il écrivait.
    Fault,
    /// Le reste ne se montre pas.
    Cut,
}

impl Journey {
    pub fn new(session: Session, stage: Option<Stage>) -> Self {
        Self {
            session: Mutex::new(session),
            runs: Runs::default(),
            told: Mutex::default(),
            refusal: Arc::default(),
            stage,
        }
    }

    /// Ajoute les résultats de la requête `name`.
    fn tell(&self, name: &str, mut new: Told) {
        for (_, check) in &mut new.checks {
            check.name = format!("{name} › {}", check.name);
        }
        for line in &mut new.journal {
            // Un tableau reste lisible par la webview.
            if line.level != ConsoleLevel::Table {
                line.text = format!("{name} › {}", line.text);
            }
        }
        let mut told = hold(&self.told);
        told.checks.append(&mut new.checks);
        told.journal.append(&mut new.journal);
        told.has_failed |= new.has_failed;
    }
}

/// Ce que l'utilisateur, ou son poste, n'a pas accordé : l'envoi du script appelant s'arrête aussi, même s'il tait l'erreur.
const REFUSALS: [&str; 10] = [
    "ui.cancelled",
    "ui.proxy_unconfirmed",
    "ui.server_refused",
    "ui.token.server_refused",
    "ui.session_refused",
    "ui.profile_refused",
    "ui.scripts.server_refused",
    "ui.scripts.secret_refused",
    "ui.doc_stale",
    DECLINED,
];
const CORE_REFUSALS: [Code; 5] = [
    Code::SecretsPassphraseRequired,
    Code::SecretsCopy,
    Code::LoginSessionUnconfirmed,
    Code::SignaturesAwsUnconfirmed,
    Code::NetRedirectSecret,
];

pub fn is_refusal(code: &str) -> bool {
    REFUSALS.contains(&code) || CORE_REFUSALS.iter().any(|one| one.as_str() == code)
}

impl Asking {
    /// Le future abandonné, la requête s'arrête au prochain pas.
    pub(super) async fn call(&self, errand: Errand) -> Played {
        let name = errand.file.as_str();
        let name = name.strip_suffix(".yml").unwrap_or(name).to_owned();
        let journey = Arc::new(Journey {
            session: Mutex::new(errand.session),
            runs: errand.runs,
            told: Mutex::default(),
            refusal: Arc::clone(&self.journey.refusal),
            stage: self.journey.stage.clone().map(|stage| Stage {
                cited: None,
                ..stage
            }),
        });
        let (ticket, _leash) = self.ticket.called();
        let called = Called {
            path: errand.file,
            environment: self.environment.clone(),
            session: hold(&journey.session).clone(),
        };
        let work = {
            let (shell, space) = (Arc::clone(&self.shell), Arc::clone(&self.space));
            let journey = Arc::clone(&journey);
            move || shell.play_called(&space, called, &Arc::new(ticket), &journey)
        };
        // Refusé une fois, plus rien ne part, même une requête qui n'a rien à demander.
        let done = match self.closed() {
            Some(refusal) => Err(refusal),
            None => in_background(work).await,
        };
        self.journey
            .tell(&name, mem::take(&mut *hold(&journey.told)));
        let answer = match done {
            Ok(played) => return played,
            Err(failure) if failure.code == Code::ScriptSkipped.as_str() => Ok(None),
            Err(failure) => {
                let text = self.shell.text_of(&failure);
                if is_refusal(&failure.code) {
                    self.refuse(failure);
                }
                Err(text)
            }
        };
        Played {
            answer,
            session: hold(&journey.session).clone(),
            secrets: Vec::new(),
        }
    }
}

impl Shell {
    fn play_called(
        self: &Arc<Self>,
        space: &Arc<Space>,
        called: Called,
        ticket: &Arc<Ticket>,
        journey: &Arc<Journey>,
    ) -> Result<Played, Failure> {
        let trip = self.depart(space, called, ticket, journey)?;
        let Arrived {
            ready,
            kept,
            told,
            scripts,
            ..
        } = self.arrive(trip, ticket)?;
        *hold(&journey.told) = told;
        let hooks = scripts.map(Scripts::into_hooks);
        let received = (&ready.prepared.resolved, &kept.exchange);
        let session = hold(&journey.session).clone();
        Ok(Played::received(
            received,
            hooks.as_ref(),
            session,
            self.lang(),
        ))
    }
}
