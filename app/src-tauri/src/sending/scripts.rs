//! Les scripts d'un envoi : les jouer, garder ce qu'ils écrivent, et montrer leurs tests, leurs erreurs et leur journal, masqués.
use super::called::{Sort, Told};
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
    checks: Vec<(Sort, Check)>,
    journal: Vec<ConsoleLine>,
    has_failed: bool,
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
        let Journey { stage, session, .. } = &*self.loan.asking.journey;
        // Celles d'une série restent dans sa file.
        let fits = if stage.is_some() {
            self.hooks.keep(&mut hold(session))
        } else {
            let mut trust = space.trust();
            let session = trust.session(self.granted.id, &self.environment);
            session.is_none_or(|session| self.hooks.keep(session))
        };
        if !fits {
            let text = i18n::text(
                self.results.lang,
                "ui.scripts.runtime_limit",
                &BTreeMap::<String, _>::new(),
            );
            let name = "bru.setVar".into();
            self.results.fault(Check {
                name,
                failure: text,
            });
        }
        let Loan { asking, .. } = &self.loan;
        if asking.journey.stage.is_none() {
            asking.tell();
        }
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
    ) -> Result<Told, Failure> {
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
            self.results.fault(Check {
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

/// Comme la commande : le message, toute la pile, puis les lignes autour de l'erreur. Son niveau d'abord : le nom du fichier le laisserait
/// deviner.
fn detail(lang: Lang, failure: &script::Failure) -> String {
    let origin = match failure.origin {
        script::Origin::Collection => "ui.scripts.of_collection",
        script::Origin::Folder => "ui.scripts.of_folder",
        script::Origin::Request => "ui.scripts.of_request",
    };
    let message = match &*failure.message {
        "" => i18n::message(lang, &failure.error),
        message => message.to_owned(),
    };
    // Une vérification sans code n'a pas de script, donc pas de pile.
    let is_script = !failure.trace.is_empty() || failure.error.code != Code::ScriptException;
    let origin = i18n::text(lang, origin, &BTreeMap::<String, _>::new()).filter(|_| is_script);
    let calls = failure.trace.iter();
    let calls = calls.map(|frame| format!("    {}:{}:{}", frame.file, frame.line, frame.column));
    let excerpt = failure.excerpt.iter();
    let excerpt = excerpt.map(|(line, code)| format!("{line:>6} | {code}"));
    let lines = [message].into_iter().chain(origin).chain(calls);
    lines.chain(excerpt).collect::<Vec<_>>().join("\n")
}

impl Results {
    fn new(lang: Lang) -> Self {
        Self {
            lang,
            checks: Vec::new(),
            journal: Vec::new(),
            has_failed: false,
            bytes: 0,
            page: None,
        }
    }

    /// Sautée après un échec d'une requête appelée : c'est lui qu'il faut lire. Une appelée, elle, laisse l'envoi le montrer.
    fn is_hidden_by(&self, passed: &CoreResult<bool>) -> bool {
        let is_skipped = matches!(passed, Err(error) if error.code == Code::ScriptSkipped);
        is_skipped && self.checks.iter().any(|(_, check)| check.failure.is_some())
    }

    /// Ce qui a arrêté l'envoi : la première vérification en échec, et la fin du journal, qui dit souvent pourquoi.
    fn failure(&mut self) -> Failure {
        const LINES: usize = 20;
        let checks = std::mem::take(&mut self.checks);
        let told = checks.into_iter().find_map(|(_, check)| {
            let detail = check.failure?;
            Some(format!("{}\n{detail}", check.name))
        });
        let journal = std::mem::take(&mut self.journal).into_iter();
        let last = journal.rev().take(LINES).map(|line| line.text);
        let mut told: Vec<_> = last.chain([told.unwrap_or_default()]).collect();
        told.reverse();
        Failure::ui("ui.scripts.failed").with("message", told.join("\n"))
    }

    fn add(&mut self, sort: Sort, check: Check) {
        if self.reserve(check.name.len() + check.failure.as_ref().map_or(0, String::len)) {
            self.checks.push((sort, check));
        }
    }

    fn fault(&mut self, check: Check) {
        self.has_failed = true;
        self.add(Sort::Fault, check);
    }

    fn reserve(&mut self, bytes: usize) -> bool {
        const LIMIT: usize = 1 << 20;
        if self.bytes > LIMIT {
            return false;
        }
        self.bytes += bytes;
        if self.checks.len() + self.journal.len() >= 1000 || self.bytes > LIMIT {
            self.bytes = LIMIT + 1;
            let text = i18n::text(self.lang, "ui.scripts.limit", &BTreeMap::<String, _>::new());
            let check = Check {
                name: "…".into(),
                failure: text,
            };
            self.checks.push((Sort::Cut, check));
            return false;
        }
        true
    }

    fn record(&mut self, outcome: &Outcome) {
        if let Some(page) = &outcome.page {
            self.page = Some(page.clone());
        }
        let lang = self.lang;
        self.has_failed |= outcome.has_failed();
        let detail = |failure: &script::Failure| detail(lang, failure);
        for test in &outcome.tests {
            let check = Check {
                name: test.name.clone(),
                failure: test.failure.as_ref().map(detail),
            };
            self.add(Sort::Test, check);
        }
        for failure in outcome.failure.iter().chain(&outcome.rejections) {
            self.fault(Check {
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
    fn join(&mut self, told: Told) {
        self.has_failed |= told.has_failed;
        let checks = told.checks.into_iter();
        checks.for_each(|(sort, check)| self.add(sort, check));
        for line in told.journal {
            if !self.reserve(line.text.len()) {
                break;
            }
            self.journal.push(line);
        }
    }

    fn copied(&self, redactor: &Redactor) -> Told {
        let (mut checks, mut journal) = (self.checks.clone(), self.journal.clone());
        for (_, check) in &mut checks {
            check.name = redactor.redact(&check.name).into_owned();
            if let Some(text) = &mut check.failure {
                *text = redactor.redact(text).into_owned();
            }
        }
        for line in &mut journal {
            line.text = redactor.redact(&line.text).into_owned();
        }
        Told {
            checks,
            journal,
            has_failed: self.has_failed,
        }
    }
}

#[test]
fn results_are_bounded_across_scripts() {
    let mut results = Results::new(Lang::Fr);
    for _ in 0..4 {
        let name = "x".repeat(1 << 19);
        results.add(
            Sort::Test,
            Check {
                name,
                failure: None,
            },
        );
    }
    assert_eq!(results.checks.len(), 3);
    // Ce n'est pas un échec : la même requête réussirait par la commande, qui montre tout.
    assert_eq!(results.checks[2].0, Sort::Cut);
    assert!(results.checks[2].1.failure.is_some() && !results.has_failed);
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
        checks: vec![(
            Sort::Test,
            Check {
                name: "jeton-secret lu".to_owned(),
                failure: Some("attendu jeton-secret".to_owned()),
            },
        )],
        journal: vec![line("voici jeton-secret")],
        has_failed: true,
        bytes: 0,
        page: None,
    };
    let secrets = [iamapi_core::vault::Secret::new("jeton-secret")];
    let told = results.copied(&Redactor::new(&secrets));
    assert_eq!(told.checks[0].1.name, "••• lu");
    assert_eq!(told.checks[0].1.failure.as_deref(), Some("attendu •••"));
    assert_eq!(told.journal[0].text, "voici •••");
}
