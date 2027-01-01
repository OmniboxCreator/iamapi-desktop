//! Ce que la série montre : une ligne par requête finie, ses échecs dessous, puis le bilan. Ni couleur, ni ligne qui se récrit : le même
//! texte se lit dans un terminal, dans un fichier et dans le journal d'une intégration continue.

use crate::command::warning;
use crate::consent::{Run, hold};
use crate::console::Console;
use iamapi_core::error::{Code, Error};
use iamapi_core::i18n::{self, Lang};
use iamapi_core::series::{Entry, Outcome, Report, Stop};
use iamapi_core::store::RelPath;
use std::collections::BTreeMap;

/// Chemin sans `.yml`, comme l'écrit `bru.runner.setNextRequest`.
pub fn stem(path: &str) -> &str {
    path.strip_suffix(".yml").unwrap_or(path)
}

/// `[2/3] `, dès qu'il y a plusieurs itérations. `iteration` : à partir de 0.
pub fn rank(iteration: usize, iterations: usize) -> String {
    match iterations {
        0 | 1 => String::new(),
        _ => format!("[{}/{iterations}] ", iteration + 1),
    }
}

pub fn entry(entry: &Entry, iterations: usize, console: &Console) {
    for line in lines(entry, iterations, console.lang()) {
        console.say(&line);
    }
}

fn lines(entry: &Entry, iterations: usize, lang: Lang) -> Vec<String> {
    let mark = match entry.outcome {
        // Le bilan les compte ; seule celle que l'arrêt a coupée a quelque chose à dire.
        Outcome::NotRun if entry.error.is_none() => return Vec::new(),
        Outcome::Passed => "✓",
        Outcome::Failed => "✗",
        Outcome::Skipped | Outcome::NotRun => "–",
    };
    let request = [mark, &entry.method, stem(&entry.path)];
    let request = request.into_iter().filter(|part| !part.is_empty());
    let request = request.collect::<Vec<_>>().join(" ");
    let status = entry.status.map(|status| status.to_string());
    let duration = entry
        .status
        .map(|_| format!("{} ms", entry.duration.as_millis()));
    let passed = entry.checks.iter().filter(|check| check.failure.is_none());
    let tests = (!entry.checks.is_empty()).then(|| tests(passed.count(), entry.checks.len(), lang));
    let outcome = match entry.outcome {
        Outcome::Skipped => Some(text(lang, "report.one_skipped")),
        Outcome::NotRun => Some(text(lang, "report.one_not_run")),
        Outcome::Passed | Outcome::Failed => None,
    };
    let parts = [Some(request), status, duration, tests, outcome];
    let parts = parts.into_iter().flatten().collect::<Vec<_>>();
    let mut lines = vec![rank(entry.iteration, iterations) + &parts.join(" · ")];
    for check in &entry.checks {
        if let Some(failure) = &check.failure {
            lines.push(format!("    ✗ {}", check.name));
            lines.extend(failure.lines().map(|line| format!("      {line}")));
        }
    }
    let error = entry.error.iter().flat_map(|error| error.lines());
    lines.extend(error.map(|line| format!("    {line}")));
    lines
}

pub fn report(report: &Report, run: &Run<'_>, console: &Console) {
    console.say("");
    for line in summary(report, console.lang()) {
        console.say(&line);
    }
    let unchecked = report.unchecked();
    if unchecked > 0 {
        let count = [("count", unchecked.to_string())];
        let known = i18n::text(console.lang(), "report.unchecked", &BTreeMap::from(count));
        let how = console.text(&Error::new(Code::CliUnchecked, []));
        console.say(&format!("{} {how}", known.unwrap_or_default()));
    }
    for ignored in &*hold(&run.ignored) {
        console.tell(&warning(*ignored));
    }
}

/// Ce que la série ne jouera pas, et que son bilan ne peut pas savoir.
pub fn aside(paths: &[RelPath], console: &Console) {
    const MAX: usize = 10;
    if paths.is_empty() {
        return;
    }
    let shown = paths.iter().take(MAX).map(|path| stem(path.as_str()));
    let mut shown = shown.collect::<Vec<_>>().join(", ");
    if paths.len() > MAX {
        shown.push('…');
    }
    let count = ("count", paths.len().to_string());
    console.tell(&Error::new(Code::CliAside, [count, ("paths", shown)]));
}

fn summary(report: &Report, lang: Lang) -> Vec<String> {
    let verdict = match report.has_passed() {
        true => "report.success",
        false => "report.failure",
    };
    let title = [Some(text(lang, verdict)), Some(report.name.clone())];
    let title = title.into_iter().chain([report.environment.clone()]);
    let mut lines = vec![title.flatten().collect::<Vec<_>>().join(" · ")];
    lines.extend(report.stop.as_ref().map(|stop| match stop {
        Stop::Bail => text(lang, "report.bail"),
        Stop::Script => text(lang, "report.script"),
        Stop::Cancelled => text(lang, "report.cancelled"),
        Stop::Refused(message) => message.clone(),
    }));
    if report.count(Outcome::Passed) + report.count(Outcome::Failed) == 0 {
        lines.push(text(lang, "report.nothing"));
    }
    let counts = [
        ("report.passed", Outcome::Passed),
        ("report.failed", Outcome::Failed),
        ("report.skipped", Outcome::Skipped),
        ("report.not_run", Outcome::NotRun),
    ];
    let counts =
        counts.map(|(key, outcome)| format!("{} {}", text(lang, key), report.count(outcome)));
    let checks = || report.entries.iter().flat_map(|entry| &entry.checks);
    let passed = checks().filter(|check| check.failure.is_none()).count();
    let iterations = format!("{} {}", text(lang, "report.iterations"), report.iterations);
    let rest = [
        Some(tests(passed, checks().count(), lang)),
        (report.iterations > 1).then_some(iterations),
        Some(format!("{} ms", report.duration.as_millis())),
    ];
    let counts = counts.into_iter().chain(rest.into_iter().flatten());
    lines.push(counts.collect::<Vec<_>>().join(" · "));
    lines
}

fn tests(passed: usize, total: usize, lang: Lang) -> String {
    let params = [("passed", passed), ("total", total)];
    let params = params.map(|(name, value)| (name, value.to_string()));
    i18n::text(lang, "report.tests", &BTreeMap::from(params)).unwrap_or_default()
}

fn text(lang: Lang, key: &str) -> String {
    i18n::text::<&str>(lang, key, &BTreeMap::new()).unwrap_or_else(|| key.to_owned())
}
