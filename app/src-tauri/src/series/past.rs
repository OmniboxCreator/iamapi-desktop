//! Ce qu'une série laisse à lire : ses réponses, gardées à part des derniers envois, et son bilan, à enregistrer. Tout part à la série
//! suivante, à la fermeture de l'onglet et à celle de l'application.

use crate::api::*;
use crate::kept::{Kept, cut};
use crate::shell::{Shell, hold};
use iamapi_core::error::Result as CoreResult;
use iamapi_core::files;
use iamapi_core::series::{Details, Outcome, Report, Row, report};
use iamapi_core::store::file_stem;
use std::collections::BTreeMap;

/// Octets des réponses gardées par une série. Réduits dans les essais, qui n'écrivent pas 256 Mio.
pub const MAX_BYTES: u64 = if cfg!(test) { 2 << 20 } else { 256 << 20 };
/// Ce que prend une réponse vide : un fichier, et ce qui la décrit en mémoire.
const LEAST: u64 = 4 << 10;
/// Octets d'un corps joint au rapport.
pub const MAX_TEXT: usize = 64 << 10;

#[derive(Default)]
pub struct Past {
    /// Lignes du fichier de données, telles qu'elles ont été lues.
    pub rows: Option<Vec<Row>>,
    run: Option<Run>,
}

#[derive(Default)]
struct Run {
    /// Par rang. Les premières arrivées, tant qu'il reste de la place.
    replies: BTreeMap<u32, Reply>,
    bytes: u64,
    /// Rang de la prochaine requête finie.
    rank: u32,
    /// Itération et rang de chaque requête jouée, dans l'ordre d'arrivée.
    played: Vec<(usize, u32)>,
    /// `None` : elle joue encore.
    report: Option<Report>,
}

/// Une réponse de la série, telle que la webview la montre.
pub struct Reply {
    pub exchange: Exchange,
    /// Corps envoyé, masqué, et s'il est coupé. `None` : pas du texte.
    pub sent_body: Option<(String, bool)>,
}

impl Reply {
    /// Octets qu'elle prend, sur le disque et en mémoire.
    fn size(&self) -> u64 {
        let shown = serde_json::to_vec(&self.exchange).map_or(0, |text| text.len());
        let sent = self.sent_body.as_ref().map_or(0, |(text, _)| text.len());
        LEAST + self.exchange.size + (2 * shown + sent) as u64
    }
}

impl Shell {
    /// Oublie la précédente. Une à la fois : la webview n'en lance pas deux pour un même document.
    pub(super) fn begin_run(&self, doc: &DocId) -> Result<(), Failure> {
        {
            let mut all = hold(&self.series);
            let past = all.entry(doc.clone()).or_default();
            if past.run.as_ref().is_some_and(|run| run.report.is_none()) {
                return Err(Failure::internal("une série joue déjà pour ce document"));
            }
            past.run = Some(Run::default());
        }
        self.drop_apart(doc);
        Ok(())
    }

    /// `report` : à lire ensuite par [`Shell::series_report`]. Son onglet fermé, rien n'en reste.
    pub(super) fn end_run(&self, doc: &DocId, report: Report) {
        let mut all = hold(&self.series);
        if let Some(run) = all.get_mut(doc).and_then(|past| past.run.as_mut()) {
            run.report = Some(report);
        }
        drop(all);
        if self.place(doc).is_err() {
            self.drop_series(doc);
        }
    }

    pub(crate) fn drop_series(&self, doc: &DocId) {
        let past = hold(&self.series).remove(doc);
        drop(past);
        self.drop_apart(doc);
    }

    /// Rang de cette requête, et si sa réponse se relira. `is_over` : plus personne ne l'attend.
    pub(super) fn note_played(
        &self,
        doc: &DocId,
        iteration: usize,
        reply: Option<(Reply, Kept)>,
        is_over: impl FnOnce() -> bool,
    ) -> (u32, bool) {
        let mut all = hold(&self.series);
        let Some(run) = all.get_mut(doc).and_then(|past| past.run.as_mut()) else {
            return (0, false);
        };
        let rank = run.next_rank();
        run.played.push((iteration, rank));
        let Some((reply, kept)) = reply else {
            return (rank, false);
        };
        let bytes = run.bytes + reply.size();
        let id = reply.exchange.response.clone();
        let is_kept = bytes <= MAX_BYTES && self.keep_apart(&id, kept, doc, is_over);
        if is_kept {
            run.bytes = bytes;
            run.replies.insert(rank, reply);
        }
        (rank, is_kept)
    }

    /// Rang d'une requête qui n'a pas joué.
    pub(super) fn note_unplayed(&self, doc: &DocId) -> u32 {
        let mut all = hold(&self.series);
        let run = all.get_mut(doc).and_then(|past| past.run.as_mut());
        run.map_or(0, Run::next_rank)
    }

    pub fn series_exchange(&self, doc: DocId, rank: u32) -> Result<Option<Exchange>, Failure> {
        let all = hold(&self.series);
        let run = all.get(&doc).and_then(|past| past.run.as_ref());
        let reply = run.and_then(|run| run.replies.get(&rank));
        let exchange = reply.map(|reply| reply.exchange.clone());
        drop(all);
        Ok(exchange.filter(|exchange| self.kept(&exchange.response).is_ok()))
    }

    // ---- Rapport

    pub fn series_report(
        &self,
        doc: DocId,
        format: ReportFormat,
        details: bool,
    ) -> Result<bool, Failure> {
        let mut report = {
            let all = hold(&self.series);
            let run = all.get(&doc).and_then(|past| past.run.as_ref());
            let report = run.and_then(|run| run.report.clone());
            report.ok_or_else(|| Failure::internal("aucun bilan à enregistrer"))?
        };
        let params = BTreeMap::from([("name", report.name.clone())]);
        let name = file_stem(&self.say_with("ui.series.report_name", &params));
        let extension = match format {
            ReportFormat::Html => "html",
            ReportFormat::Json => "json",
            ReportFormat::Junit => "xml",
        };
        // Avant le dialogue : pendant qu'il attend, la série peut repartir, ou son onglet se fermer.
        if details {
            self.detail(&doc, &mut report)?;
        }
        let text = written(&report, format, self.lang())?;
        drop(report);
        let title = self.say("ui.series.report_title");
        let Some(path) = self.host.save_as(&title, &format!("{name}.{extension}")) else {
            return Ok(false);
        };
        // Fermer l'application l'attend.
        let _saving = hold(&self.held.saving);
        files::write_atomic(&path, text.as_bytes()).map_err(|error| {
            self.log(&format!("rapport pas enregistré : {:?}", error.kind()));
            Failure::ui("ui.series.report_unsaved")
        })?;
        Ok(true)
    }

    /// Joint en-têtes et corps des réponses encore gardées. Le bilan range les requêtes par itération, chacune dans son ordre d'arrivée.
    fn detail(&self, doc: &DocId, report: &mut Report) -> Result<(), Failure> {
        let mut ranks = {
            let all = hold(&self.series);
            let run = all.get(doc).and_then(|past| past.run.as_ref());
            run.map(|run| run.played.clone()).unwrap_or_default()
        };
        ranks.sort_by_key(|(iteration, _)| *iteration);
        let played = report.entries.iter_mut();
        let played = played.filter(|entry| entry.outcome != Outcome::NotRun);
        for (entry, (_, rank)) in played.zip(ranks) {
            let details = self.details(doc, rank)?;
            // Une réponse est arrivée, et n'a pas été gardée.
            entry.details = details.or_else(|| entry.status.map(|_| Details::unkept()));
        }
        Ok(())
    }

    fn details(&self, doc: &DocId, rank: u32) -> Result<Option<Details>, Failure> {
        let (exchange, sent_body) = {
            let all = hold(&self.series);
            let run = all.get(doc).and_then(|past| past.run.as_ref());
            let Some(reply) = run.and_then(|run| run.replies.get(&rank)) else {
                return Ok(None);
            };
            (reply.exchange.clone(), reply.sent_body.clone())
        };
        // Effacée depuis.
        let Ok(kept) = self.kept(&exchange.response) else {
            return Ok(None);
        };
        let body = self.start_of(&kept, MAX_TEXT)?;
        let headers = |all: Vec<Header>| all.into_iter().map(|one| (one.name, one.value)).collect();
        Ok(Some(Details {
            is_cut: [&sent_body, &body]
                .iter()
                .any(|one| matches!(one, Some((_, true)))),
            sent_headers: headers(exchange.sent),
            sent_body: sent_body.map(|(text, _)| text),
            headers: headers(exchange.headers),
            body: body.map(|(text, _)| text),
        }))
    }
}

impl Run {
    fn next_rank(&mut self) -> u32 {
        let rank = self.rank;
        self.rank += 1;
        rank
    }
}

fn written(
    report: &Report,
    format: ReportFormat,
    lang: iamapi_core::i18n::Lang,
) -> CoreResult<String> {
    match format {
        ReportFormat::Html => Ok(report::html(report, lang)),
        ReportFormat::Json => report::json(report),
        ReportFormat::Junit => Ok(report::junit(report, lang)),
    }
}

/// Corps envoyé, masqué puis coupé. `None` : rien, ou pas du texte.
pub fn sent_body(body: &iamapi_core::request::Body, kept: &Kept) -> Option<(String, bool)> {
    use iamapi_core::request::{Body, PartContent};
    let text = match body {
        Body::Empty => return None,
        Body::Bytes(bytes) => str::from_utf8(bytes).ok()?.to_owned(),
        // Le nom seul : un rapport se partage, et le chemin dit où ce poste range ses fichiers.
        Body::File(file) => {
            let name = file.path.file_name().unwrap_or_default();
            format!("@{}", name.to_string_lossy())
        }
        Body::Multipart { parts, .. } => {
            let lines = parts.iter().map(|part| match &part.content {
                PartContent::Text(text) => format!("{}={text}", part.name),
                PartContent::File { file_name, .. } => format!("{}=@{file_name}", part.name),
            });
            lines.collect::<Vec<_>>().join("\n")
        }
    };
    Some(cut(kept.redactor.redact(&text).into_owned(), MAX_TEXT))
}
