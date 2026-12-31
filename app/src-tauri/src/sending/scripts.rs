//! Les scripts d'un envoi : les jouer, garder ce qu'ils écrivent, et montrer leurs tests, leurs erreurs et leur journal, masqués.
use super::called::Told;
use super::consent::Loan;
use super::*;
use crate::page::Page;
use crate::trust::Granted;
use iamapi_core::i18n::{self, Lang};
use iamapi_core::run::Hooks;
use iamapi_core::script::{self, Outcome, Runner};
use iamapi_core::vault::Redactor;
use std::collections::BTreeMap;

pub(super) struct Scripts {
    hooks: Hooks,
    loan: Loan,
    granted: Granted,
    environment: Option<RelPath>,
    results: Results,
}

struct Results {
    lang: Lang,
    checks: Vec<Check>,
    journal: Vec<ConsoleLine>,
    bytes: usize,
    /// La dernière qu'un script a préparée, ou retirée.
    page: Option<script::Page>,
}

/// Le harnais de rustc ne passe pas par `main` : dans les essais, la commande sert d'enfant.
fn runner() -> CoreResult<Runner> {
    #[cfg(test)]
    return Ok(Runner::with_program(crate::tests::child()));
    #[cfg(not(test))]
    Runner::new()
}

impl Scripts {
    pub fn before(
        outgoing: &mut Outgoing,
        lang: Lang,
        ticket: &Ticket,
        granted: Granted,
        loan: Loan,
    ) -> Result<Option<Self>, Failure> {
        let mode = script::ExecutionMode::Standalone;
        let Some(mut hooks) = outgoing.context.hooks_with_mode(lang, mode)? else {
            return Ok(None);
        };
        if let Some(root) = loan.asking.space.root.as_ref().filter(|_| granted.modules) {
            hooks.allow_modules(root);
        }
        let environment = outgoing.subject.environment.as_ref();
        let mut scripts = Self {
            hooks,
            loan,
            granted,
            environment: environment.map(|one| one.path.clone()),
            results: Results::new(lang),
        };
        let Self {
            hooks,
            loan,
            results,
            ..
        } = &mut scripts;
        let outside = loan.outside();
        let note = |outcome: &_| {
            results.join(mem::take(&mut *hold(&loan.asking.journey.told)));
            results.record(outcome);
        };
        let before = hooks.before(&mut outgoing.context, runner()?, &outside, note);
        let passed = tokio::runtime::Handle::current().block_on(ticket.or_stopped(before))?;
        let refusal = loan.asking.refusal();
        // Dès maintenant : le jeton qu'un script vient d'obtenir vaut encore si le suivant échoue, ou si le serveur ne répond pas.
        scripts.keep();
        let is_whole = refusal.is_none() && matches!(passed, Ok(true));
        if !is_whole {
            // Pour l'envoi qui a appelé cette requête : il montre ce qu'elle a dit avant de s'arrêter.
            let told = scripts.results.copied(&outgoing.prepared.redactor());
            *hold(&scripts.loan.asking.journey.told) = told;
        }
        // Le refus d'abord : c'est lui qui a fait échouer le script.
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        let is_hidden = !ticket.is_called && scripts.results.is_hidden_by(&passed);
        if is_hidden || !passed? {
            let failure = scripts.results.failure();
            return Err(masked(failure, &outgoing.prepared.redactor()));
        }
        outgoing.prepare_again()?;
        Ok(Some(scripts))
    }

    /// Range ce que les scripts ont écrit, pour les envois suivants, et le fait relire aux écrans. Retient aussi les modules joués.
    fn keep(&mut self) {
        let space = &self.loan.asking.space;
        space.trust().played(self.granted.id, self.hooks.modules());
        if !self.hooks.wrote() {
            return;
        }
        let fits = match space.trust().session(self.granted.id, &self.environment) {
            Some(session) => self.hooks.keep(session),
            None => true,
        };
        if !fits {
            let text = i18n::text(
                self.results.lang,
                "ui.scripts.runtime_limit",
                &BTreeMap::<String, _>::new(),
            );
            self.results.add(Check {
                name: "bru.setVar".into(),
                failure: text,
            });
        }
        self.loan.asking.tell();
    }

    /// À garder avec la réponse.
    pub fn page(&self, redactor: &Redactor) -> Option<Page> {
        let Loan {
            asking, defaults, ..
        } = &self.loan;
        Page::new(
            self.results.page.as_ref()?,
            redactor,
            &asking.space,
            defaults,
        )
    }

    pub fn into_hooks(self) -> Hooks {
        self.hooks
    }

    pub fn after(
        &mut self,
        ready: &Ready,
        kept: &Kept,
        total: Duration,
        ticket: &Ticket,
    ) -> Result<(Vec<Check>, Vec<ConsoleLine>), Failure> {
        // L'accord retiré pendant l'envoi : rien d'autre ne joue.
        if !self.loan.asking.space.trust().holds(self.granted.id) {
            return Ok(self.results.copied(&kept.redactor));
        }
        let done = {
            let Self {
                hooks,
                loan,
                results,
                ..
            } = &mut *self;
            let outside = loan.outside();
            let received = (&ready.prepared.resolved, &kept.exchange, total);
            let note = |outcome: &_| {
                results.join(mem::take(&mut *hold(&loan.asking.journey.told)));
                results.record(outcome);
            };
            let after = hooks.after(received, runner()?, &outside, note);
            tokio::runtime::Handle::current().block_on(ticket.or_stopped(after))?
        };
        if let Err(error) = done {
            let failure = Some(i18n::message(self.results.lang, &error));
            self.results.add(Check {
                name: error.code.as_str().into(),
                failure,
            });
        }
        // Un test qui échoue n'annule pas la connexion que ce script vient de lire.
        self.keep();
        Ok(self.results.copied(&kept.redactor))
    }
}

fn level(level: script::Level) -> ConsoleLevel {
    match level {
        script::Level::Log => ConsoleLevel::Log,
        script::Level::Info => ConsoleLevel::Info,
        script::Level::Debug => ConsoleLevel::Debug,
        script::Level::Warn => ConsoleLevel::Warn,
        script::Level::Error => ConsoleLevel::Error,
        script::Level::Table => ConsoleLevel::Table,
    }
}

impl Results {
    fn new(lang: Lang) -> Self {
        Self {
            lang,
            checks: Vec::new(),
            journal: Vec::new(),
            bytes: 0,
            page: None,
        }
    }

    /// Sautée après un échec d'une requête appelée : c'est lui qu'il faut lire. Une appelée, elle, laisse l'envoi le montrer.
    fn is_hidden_by(&self, passed: &CoreResult<bool>) -> bool {
        let is_skipped = matches!(passed, Err(error) if error.code == Code::ScriptSkipped);
        is_skipped && self.checks.iter().any(|check| check.failure.is_some())
    }

    /// Ce qui a arrêté l'envoi : la première vérification en échec, et la fin du journal, qui dit souvent pourquoi.
    fn failure(&mut self) -> Failure {
        const LINES: usize = 20;
        let checks = std::mem::take(&mut self.checks);
        let told = checks.into_iter().find_map(|check| {
            let detail = check.failure?;
            Some(format!("{}\n{detail}", check.name))
        });
        let journal = std::mem::take(&mut self.journal).into_iter();
        let last = journal.rev().take(LINES).map(|line| line.text);
        let mut told: Vec<_> = last.chain([told.unwrap_or_default()]).collect();
        told.reverse();
        Failure::ui("ui.scripts.failed").with("message", told.join("\n"))
    }

    fn add(&mut self, check: Check) {
        if self.reserve(check.name.len() + check.failure.as_ref().map_or(0, String::len)) {
            self.checks.push(check);
        }
    }

    fn reserve(&mut self, bytes: usize) -> bool {
        const LIMIT: usize = 1 << 20;
        if self.bytes > LIMIT {
            return false;
        }
        self.bytes += bytes;
        if self.checks.len() + self.journal.len() >= 1000 || self.bytes > LIMIT {
            self.bytes = LIMIT + 1;
            self.checks.push(Check {
                name: "…".into(),
                failure: i18n::text(self.lang, "ui.scripts.limit", &BTreeMap::<String, _>::new()),
            });
            return false;
        }
        true
    }

    fn record(&mut self, outcome: &Outcome) {
        if let Some(page) = &outcome.page {
            self.page = Some(page.clone());
        }
        let lang = self.lang;
        let detail = |failure: &script::Failure| {
            let mut text = if failure.message.is_empty() {
                i18n::message(lang, &failure.error)
            } else {
                failure.message.clone()
            };
            if let Some(frame) = failure.trace.first() {
                text.push_str(&format!(
                    "\n{}:{}:{}",
                    frame.file.as_str(),
                    frame.line,
                    frame.column
                ));
            }
            for (line, code) in &failure.excerpt {
                text.push_str(&format!("\n{line}  {code}"));
            }
            text
        };
        for test in &outcome.tests {
            self.add(Check {
                name: test.name.clone(),
                failure: test.failure.as_ref().map(detail),
            });
        }
        for failure in outcome.failure.iter().chain(&outcome.rejections) {
            self.add(Check {
                name: failure.error.code.as_str().into(),
                failure: Some(detail(failure)),
            });
        }
        for line in &outcome.journal {
            if !self.reserve(line.text.len()) {
                break;
            }
            self.journal.push(ConsoleLine {
                level: level(line.level),
                text: line.text.clone(),
            });
        }
    }

    /// Ceux d'une requête appelée, déjà masqués.
    fn join(&mut self, (checks, journal): Told) {
        checks.into_iter().for_each(|check| self.add(check));
        for line in journal {
            if !self.reserve(line.text.len()) {
                break;
            }
            self.journal.push(line);
        }
    }

    fn copied(&self, redactor: &Redactor) -> Told {
        let (mut checks, mut journal) = (self.checks.clone(), self.journal.clone());
        for check in &mut checks {
            check.name = redactor.redact(&check.name).into_owned();
            if let Some(text) = &mut check.failure {
                *text = redactor.redact(text).into_owned();
            }
        }
        for line in &mut journal {
            line.text = redactor.redact(&line.text).into_owned();
        }
        (checks, journal)
    }
}

#[test]
fn results_are_bounded_across_scripts() {
    let mut results = Results::new(Lang::Fr);
    for _ in 0..4 {
        results.add(Check {
            name: "x".repeat(1 << 19),
            failure: None,
        });
    }
    assert_eq!(results.checks.len(), 3);
    assert!(results.checks[2].failure.is_some());
}

/// Un script d'après peut lire un secret que l'enfant ne connaissait pas : celui d'un jeton OAuth 2.0 reçu pendant l'envoi.
#[test]
fn results_are_masked_with_what_the_exchange_revealed() {
    let line = |text: &str| ConsoleLine {
        level: ConsoleLevel::Log,
        text: text.to_owned(),
    };
    let results = Results {
        lang: Lang::Fr,
        checks: vec![Check {
            name: "jeton-secret lu".to_owned(),
            failure: Some("attendu jeton-secret".to_owned()),
        }],
        journal: vec![line("voici jeton-secret")],
        bytes: 0,
        page: None,
    };
    let secrets = [iamapi_core::vault::Secret::new("jeton-secret")];
    let (checks, journal) = results.copied(&Redactor::new(&secrets));
    assert_eq!(checks[0].name, "••• lu");
    assert_eq!(checks[0].failure.as_deref(), Some("attendu •••"));
    assert_eq!(journal[0].text, "voici •••");
}
