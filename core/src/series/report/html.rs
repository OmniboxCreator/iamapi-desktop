//! Bilan à lire et à envoyer : un seul fichier, sans script ni ressource extérieure. La page se l'interdit elle-même, au cas où un texte
//! échapperait à [`escaped`].
//!
//! Jenkins montre les pages qu'il garde sans leur style : l'ordre du texte et `<details>` suffisent alors à la lire.

use super::*;
use std::time::Duration;
use time::OffsetDateTime;

const STYLE: &str = include_str!("html.css");

pub fn html(report: &Report, lang: Lang) -> String {
    let (class, verdict) = match report.has_passed() {
        true => ("passed", "report.success"),
        false => ("failed", "report.failure"),
    };
    let verdict = text(lang, verdict);
    let code = match lang {
        Lang::Fr => "fr",
        Lang::En => "en",
    };
    let failed = report.count(Outcome::Failed);
    let filter = (0 < failed && failed < report.entries.len()).then(|| {
        let label = text(lang, "report.only_failures");
        format!("<input type=\"checkbox\" id=\"only\"><label for=\"only\">{label}</label>\n")
    });
    let iterations = report.entries.chunk_by(|a, b| a.iteration == b.iteration);
    let iterations: String = iterations
        .map(|entries| iteration(report, entries, lang))
        .collect();
    let name = escaped(&report.name);
    format!(
        "<!doctype html>\n<html lang=\"{code}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{verdict} · {name}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n\
         <header>\n<h1>{name}</h1>\n<p class=\"verdict {class}\">{verdict}</p>\n{}{}</header>\n{}<main>\n{iterations}</main>\n</body>\n</html>\n",
        warnings(report, lang),
        facts(report, lang),
        filter.unwrap_or_default(),
    )
}

/// Un texte du catalogue.
fn text(lang: Lang, key: &str) -> String {
    escaped(&say(lang, key))
}

fn warnings(report: &Report, lang: Lang) -> String {
    let count = report.unchecked();
    let unchecked = (count > 0).then(|| say_with(lang, "report.unchecked", [("count", count)]));
    let all = reasons(report, lang).into_iter().chain(unchecked);
    let all = all.chain(unlisted(report, lang));
    all.map(|one| format!("<p class=\"warning\">{}</p>\n", escaped(&one)))
        .collect()
}

fn facts(report: &Report, lang: Lang) -> String {
    let started = OffsetDateTime::from(report.started_at);
    let (hour, minute, second) = started.to_hms();
    let started = format!("{} {hour:02}:{minute:02}:{second:02} UTC", started.date());
    let counts = [
        ("report.passed", Outcome::Passed),
        ("report.failed", Outcome::Failed),
        ("report.skipped", Outcome::Skipped),
        ("report.not_run", Outcome::NotRun),
    ];
    let counts = counts.map(|(key, outcome)| (key, report.count(outcome)));
    let is_told = |(key, count): &(&str, usize)| *count > 0 || *key == "report.passed";
    let counts = counts.into_iter().filter(is_told);
    let counts = counts.map(|(key, count)| (key, count.to_string()));
    let environment = report.environment.clone();
    let others = [
        ("report.iterations", report.iterations.to_string()),
        ("report.duration", span(report.duration, lang)),
        ("report.started", started),
    ];
    let facts = counts
        .chain(environment.map(|name| ("report.environment", name)))
        .chain(others);
    let facts: String = facts
        .map(|(key, value)| {
            let (label, value) = (text(lang, key), escaped(&value));
            format!("<div><dt>{label}</dt> <dd>{value}</dd></div>\n")
        })
        .collect();
    format!("<dl>\n{facts}</dl>\n")
}

/// Seule, une itération n'a pas de titre.
fn iteration(report: &Report, entries: &[Entry], lang: Lang) -> String {
    let rows: String = entries.iter().map(|one| row(one, lang)).collect();
    let is_open = entries.iter().any(is_open);
    let has_failed = entries.iter().any(|one| one.outcome == Outcome::Failed);
    let class = if has_failed { " failed" } else { "" };
    if report.iterations < 2 {
        return format!("<section class=\"iteration{class}\">\n{rows}</section>\n");
    }
    let rank = [("rank", entries[0].iteration + 1)];
    let title = escaped(&say_with(lang, "report.iteration", rank));
    let passed = |one: &&Entry| one.outcome == Outcome::Passed;
    let passed = entries.iter().filter(passed).count();
    format!(
        "<details class=\"iteration{class}\"{}>\n<summary><h2>{title}</h2> <span>{passed}/{}</span></summary>\n{rows}</details>\n",
        opened(is_open),
        entries.len(),
    )
}

/// Ce qu'il faut regarder se montre sans un geste.
fn is_open(entry: &Entry) -> bool {
    entry.outcome == Outcome::Failed || entry.is_unchecked()
}

fn opened(is_open: bool) -> &'static str {
    if is_open { " open" } else { "" }
}

fn row(entry: &Entry, lang: Lang) -> String {
    let (class, outcome) = match entry.outcome {
        Outcome::Passed => ("passed", "report.one_passed"),
        Outcome::Failed => ("failed", "report.one_failed"),
        Outcome::Skipped => ("skipped", "report.one_skipped"),
        Outcome::NotRun => ("skipped", "report.one_not_run"),
    };
    // La couleur vient d'ici, jamais du texte de la méthode.
    let method = match entry.method.to_ascii_uppercase().as_str() {
        "GET" => "get",
        "POST" => "post",
        "PUT" | "PATCH" => "put",
        "DELETE" => "delete",
        _ => "",
    };
    let status = entry.status.map(|status| {
        let class = if status >= 400 { "warn" } else { "" };
        let duration = span(entry.duration, lang);
        format!(" <span class=\"{class}\">{status}</span> <span>{duration}</span>")
    });
    let tests = (!entry.checks.is_empty()).then(|| {
        let passed = |check: &&Check| check.failure.is_none();
        let passed = entry.checks.iter().filter(passed).count();
        let params = [("passed", passed), ("total", entry.checks.len())];
        let tests = escaped(&say_with(lang, "report.tests", params));
        format!(" <span>{tests}</span>")
    });
    format!(
        "<details class=\"entry {class}\"{}>\n<summary><span class=\"outcome\">{}</span> <span class=\"method {method}\">{}</span> \
         <bdi class=\"name\">{}</bdi> <bdi class=\"path\">{}</bdi><span class=\"end\">{}{}</span></summary>\n{}</details>\n",
        opened(is_open(entry)),
        text(lang, outcome),
        escaped(&entry.method),
        escaped(&entry.name),
        escaped(&entry.path),
        tests.unwrap_or_default(),
        status.unwrap_or_default(),
        more(entry, lang),
    )
}

fn more(entry: &Entry, lang: Lang) -> String {
    let mut more = String::new();
    if !entry.address.is_empty() {
        more += &format!("<p class=\"address\">{}</p>\n", escaped(&entry.address));
    }
    if let Some(why) = problem(entry, lang) {
        more += &format!("<pre class=\"why\">\n{}</pre>\n", escaped(&why));
    }
    if entry.is_unchecked() {
        more += &format!(
            "<p class=\"warn\">{}</p>\n",
            text(lang, "report.unchecked_why")
        );
    }
    let checks = entry.checks.iter().map(|check| {
        let (class, mark, outcome) = match check.failure {
            None => ("passed", "✓", "report.test_passed"),
            Some(_) => ("failed", "✗", "report.test_failed"),
        };
        let outcome = text(lang, outcome);
        let name = escaped(&check.name);
        let why = check.failure.as_deref().map(escaped);
        let why = why.map(|why| format!("<pre class=\"why\">\n{why}</pre>"));
        format!(
            "<li class=\"{class}\"><span title=\"{outcome}\" role=\"img\" aria-label=\"{outcome}\">{mark}</span> <bdi>{name}</bdi>{}</li>\n",
            why.unwrap_or_default()
        )
    });
    let checks: String = checks.collect();
    if !checks.is_empty() {
        more += &format!("<ul>\n{checks}</ul>\n");
    }
    more + &exchanged(entry, lang)
}

/// En-têtes et corps, si le bilan les porte.
fn exchanged(entry: &Entry, lang: Lang) -> String {
    let Some(details) = &entry.details else {
        return String::new();
    };
    let table = |key: &str, headers: &[(String, String)]| {
        let rows = headers.iter().map(|(name, value)| {
            let (name, value) = (escaped(name), escaped(value));
            format!("<tr><th scope=\"row\">{name}</th><td>{value}</td></tr>\n")
        });
        let rows: String = rows.collect();
        let title = text(lang, key);
        match rows.is_empty() {
            true => String::new(),
            false => format!("<table>\n<caption>{title}</caption>\n{rows}</table>\n"),
        }
    };
    let body = |key: &str, body: &str| {
        let (title, body) = (text(lang, key), escaped(body));
        match body.is_empty() {
            true => String::new(),
            false => {
                format!("<figure><figcaption>{title}</figcaption><pre>\n{body}</pre></figure>\n")
            }
        }
    };
    let binary = say(lang, "report.binary");
    let received = match (&details.body, entry.status) {
        (Some(text), _) => text,
        (None, Some(_)) if entry.size > 0 => &binary,
        _ => "",
    };
    let cut = lack(details).map(|lack| text(lang, lack));
    let cut = cut.map(|cut| format!("<p class=\"warn\">{cut}</p>\n"));
    [
        table("report.sent_headers", &details.sent_headers),
        body(
            "report.sent_body",
            details.sent_body.as_deref().unwrap_or_default(),
        ),
        table("report.headers", &details.headers),
        body("report.body", received),
        cut.unwrap_or_default(),
    ]
    .concat()
}

/// Espace insécable entre un nombre et son unité.
pub(super) fn span(duration: Duration, lang: Lang) -> String {
    let millis = duration.as_millis();
    let tenths = (millis + 50) / 100;
    let mark = match lang {
        Lang::Fr => ',',
        Lang::En => '.',
    };
    match tenths {
        _ if millis < 1000 => format!("{millis}\u{a0}ms"),
        ..600 => format!("{}{mark}{}\u{a0}s", tenths / 10, tenths % 10),
        _ => {
            let seconds = (millis + 500) / 1000;
            format!("{}\u{a0}min\u{a0}{:02}\u{a0}s", seconds / 60, seconds % 60)
        }
    }
}
