//! Le bilan d'une série, en fichier : JSON pour un programme, JUnit pour un outil d'intégration continue, HTML pour quelqu'un.
//!
//! Les trois disent la même chose, et d'abord si la série a réussi : [`Report::has_passed`] seul en décide. Les secrets y sont déjà masqués,
//! voir [`Entry`]. En-têtes et corps n'y figurent que si le bilan les porte.

mod html;
mod junit;
#[cfg(test)]
mod tests;

pub use html::html;
pub use junit::junit;

use super::{Check, Details, Entry, Outcome, Report, Stop};
use crate::error::{Code, Error, Result};
use crate::i18n::{self, Lang};
use serde::Serialize;
use std::collections::BTreeMap;

pub fn json(report: &Report) -> Result<String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Whole<'a> {
        success: bool,
        passed: usize,
        failed: usize,
        skipped: usize,
        not_run: usize,
        unchecked: usize,
        #[serde(flatten)]
        report: &'a Report,
    }
    let whole = Whole {
        success: report.has_passed(),
        passed: report.count(Outcome::Passed),
        failed: report.count(Outcome::Failed),
        skipped: report.count(Outcome::Skipped),
        not_run: report.count(Outcome::NotRun),
        unchecked: report.unchecked(),
        report,
    };
    let text = serde_json::to_string_pretty(&whole);
    let text = text.map_err(|error| Error::new(Code::SeriesReport, []).caused_by(error))?;
    Ok(text + "\n")
}

/// Pourquoi la série n'est pas allée au bout, ou n'a rien prouvé.
fn reasons(report: &Report, lang: Lang) -> Vec<String> {
    let stop = report.stop.as_ref().map(|stop| match stop {
        Stop::Bail => say(lang, "report.bail"),
        Stop::Script => say(lang, "report.script"),
        Stop::Cancelled => say(lang, "report.cancelled"),
        Stop::Refused(message) => message.clone(),
    });
    let has_played = report.count(Outcome::Passed) + report.count(Outcome::Failed) > 0;
    let nothing = (!has_played).then(|| say(lang, "report.nothing"));
    stop.into_iter().chain(nothing).collect()
}

/// La liste des pas jouées a une fin, leur nombre non.
fn unlisted(report: &Report, lang: Lang) -> Option<String> {
    let count = [("count", report.unlisted)];
    (report.unlisted > 0).then(|| say_with(lang, "report.unlisted", count))
}

/// Pourquoi cette requête n'a pas réussi, hors de ses tests.
fn problem(entry: &Entry, lang: Lang) -> Option<String> {
    let has_failed_check = entry.checks.iter().any(|check| check.failure.is_some());
    let usual = match entry.outcome {
        Outcome::Skipped => Some("report.skipped_why"),
        Outcome::NotRun => Some("report.not_run_why"),
        Outcome::Failed if !has_failed_check => Some("report.failed_why"),
        Outcome::Failed | Outcome::Passed => None,
    };
    let told = entry.error.clone();
    told.or_else(|| usual.map(|key| say(lang, key)))
}

/// Ce qui manque à des en-têtes et à des corps, à dire sous ce qui en reste. Un envoi a toujours des en-têtes : sans aucun, rien n'a été gardé.
fn lack(details: &Details) -> Option<&'static str> {
    let is_empty = details.sent_headers.is_empty() && details.headers.is_empty();
    match (details.is_cut, is_empty) {
        (false, _) => None,
        (true, false) => Some("report.cut"),
        (true, true) => Some("report.unkept"),
    }
}

/// À la place d'un corps que le disque n'a pas rendu.
pub fn unread(lang: Lang) -> String {
    say(lang, "report.unread")
}

fn say(lang: Lang, key: &str) -> String {
    say_with(lang, key, [])
}

fn say_with<const N: usize>(lang: Lang, key: &str, params: [(&'static str, usize); N]) -> String {
    let params = params.map(|(name, value)| (name, value.to_string()));
    let text = i18n::text(lang, key, &BTreeMap::from(params));
    text.unwrap_or_else(|| key.to_owned())
}

/// Un texte de la série, sûr entre deux balises comme entre deux guillemets, en HTML comme en XML. XML refuse la plupart des caractères de
/// contrôle, même échappés : ils sont retirés.
fn escaped(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for one in text.chars() {
        match one {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            '\r' => safe.push_str("&#13;"),
            '\t' | '\n' | ' '..='\u{fffd}' | '\u{10000}'.. => safe.push(one),
            _ => {}
        }
    }
    safe
}
