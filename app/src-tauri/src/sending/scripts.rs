//! Tests, erreurs et tableaux de texte masqués.
use super::*;
use iamapi_core::i18n::{self, Lang};
use iamapi_core::run::Hooks;
use iamapi_core::script::{self, Outcome, Runner};
use iamapi_core::vault::Redactor;

pub(super) struct Scripts {
    hooks: Hooks,
    key: (String, Option<RelPath>),
    results: Results,
}

struct Results {
    lang: Lang,
    checks: Vec<Check>,
    tables: Vec<String>,
    bytes: usize,
}

fn runner() -> CoreResult<Runner> {
    // Le harnais de rustc ne passe pas par main. La CLI sert le même protocole enfant.
    #[cfg(test)]
    if let Some(program) = std::env::var_os("IAMAPI_TEST_CHILD") {
        return Ok(Runner::with_program(program.into()));
    }
    Runner::new()
}

impl Scripts {
    pub fn restore(
        space: &Space,
        outgoing: &mut Outgoing,
        scope: String,
    ) -> ((String, Option<RelPath>), bool) {
        let key = (
            scope,
            outgoing
                .subject
                .environment
                .as_ref()
                .map(|env| env.path.clone()),
        );
        let restored = {
            let mut session = hold(&space.runtime);
            if session.key != key {
                session.key.clone_from(&key);
                session.values.clear();
            }
            outgoing.context.restore_runtime(&session.values);
            !session.values.is_empty()
        };
        (key, restored)
    }

    pub fn before(
        outgoing: &mut Outgoing,
        lang: Lang,
        ticket: &Ticket,
        modules: Option<&std::path::Path>,
        key: (String, Option<RelPath>),
    ) -> Result<Option<Self>, Failure> {
        let Some(mut hooks) = outgoing
            .context
            .hooks_with_mode(lang, script::ExecutionMode::Standalone)?
        else {
            return Ok(None);
        };
        if let Some(root) = modules {
            hooks.allow_modules(root);
        }
        let mut results = Results {
            lang,
            checks: Vec::new(),
            tables: Vec::new(),
            bytes: 0,
        };
        let before = hooks.before(&mut outgoing.context, runner()?, |outcome| {
            results.record(outcome)
        });
        let passed = tokio::runtime::Handle::current().block_on(ticket.or_stopped(before))??;
        if !passed {
            let message = results
                .checks
                .into_iter()
                .find_map(|check| {
                    check
                        .failure
                        .map(|detail| format!("{}\n{detail}", check.name))
                })
                .unwrap_or_default();
            let failure = Failure::ui("ui.scripts.failed").with("message", message);
            return Err(masked(failure, &outgoing.prepared.redactor()));
        }
        outgoing.prepare_again()?;
        Ok(Some(Self {
            hooks,
            results,
            key,
        }))
    }

    pub fn after(
        mut self,
        ready: &Ready,
        kept: &Kept,
        total: Duration,
        ticket: &Ticket,
    ) -> Result<(Vec<Check>, Vec<String>), Failure> {
        let after = async {
            self.hooks
                .after(
                    &ready.prepared.resolved,
                    &kept.exchange,
                    total,
                    runner()?,
                    |outcome| self.results.record(outcome),
                )
                .await
        };
        match tokio::runtime::Handle::current().block_on(ticket.or_stopped(after))? {
            Ok(true) => {
                let mut session = hold(&ready.space.runtime);
                if session.key == self.key
                    && !self.hooks.save_runtime(&mut session.values, &kept.redactor)
                {
                    self.results.add(Check {
                        name: "bru.setVar".into(),
                        failure: i18n::text(
                            self.results.lang,
                            "ui.scripts.runtime_limit",
                            &Default::default(),
                        ),
                    });
                }
            }
            Ok(false) => {}
            Err(error) => self.results.add(Check {
                name: error.code.as_str().into(),
                failure: Some(i18n::message(self.results.lang, &error)),
            }),
        }
        Ok(self.results.masked(&kept.redactor))
    }
}

impl Results {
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
        if self.checks.len() + self.tables.len() >= 1000 || self.bytes > LIMIT {
            self.bytes = LIMIT + 1;
            self.checks.push(Check {
                name: "…".into(),
                failure: i18n::text(self.lang, "ui.scripts.limit", &Default::default()),
            });
            return false;
        }
        true
    }

    fn record(&mut self, outcome: &Outcome) {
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
            if line.level == script::Level::Table && self.reserve(line.text.len()) {
                self.tables.push(line.text.clone());
            }
        }
    }

    fn masked(mut self, redactor: &Redactor) -> (Vec<Check>, Vec<String>) {
        for check in &mut self.checks {
            check.name = redactor.redact(&check.name).into_owned();
            if let Some(text) = &mut check.failure {
                *text = redactor.redact(text).into_owned();
            }
        }
        for table in &mut self.tables {
            *table = redactor.redact(table).into_owned();
        }
        (self.checks, self.tables)
    }
}

#[test]
fn results_are_bounded_across_scripts() {
    let mut results = Results {
        lang: Lang::Fr,
        checks: Vec::new(),
        tables: Vec::new(),
        bytes: 0,
    };
    for _ in 0..4 {
        results.add(Check {
            name: "x".repeat(1 << 19),
            failure: None,
        });
    }
    assert_eq!(results.checks.len(), 3);
    assert!(results.checks[2].failure.is_some());
}
