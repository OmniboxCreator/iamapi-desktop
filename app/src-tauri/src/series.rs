//! Exécuter un dossier ou une collection (docs/06, section 7). Le moteur est `iamapi_core::series` ; ici, ce que l'application lui
//! apporte : la liste ([`items`]), chaque requête ([`player`]), et ce qui en reste à lire ([`past`]).

mod items;
mod past;
mod player;

use crate::agreements::listed;
use crate::api::*;
use crate::collections::{Space, active};
use crate::flights::Ticket;
use crate::reading::{Called, Cited, Part};
use crate::sending::in_background;
use crate::shell::{Shell, hold};
use crate::shown::MASK;
use crate::writes::SAFE;
use iamapi_core::convert::is_telling;
use iamapi_core::run::Session;
use iamapi_core::series::{
    self, Item, MAX_ITERATIONS, MAX_LANES, Outcome, Plan, Report, Row, Stop, Turn,
};
use iamapi_core::store::RelPath as StorePath;
use player::{CANCELLED, Playing};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::pending;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::timeout;

#[cfg(test)]
pub use past::MAX_BYTES;
pub use past::Past;

/// Lignes montrées d'un fichier de données.
const SAMPLE: usize = 5;
/// Requêtes que cite la question d'un environnement protégé.
const CITED: usize = 10;
/// Attente des fils d'une série arrêtée. Un seul peut dépasser : celui qui attend la réponse à une question déjà posée.
const LANDING: Duration = Duration::from_secs(2);

/// Une série que plus rien n'empêche de commencer.
struct Begun {
    plan: Plan,
    playing: Playing,
    /// La question d'un environnement protégé a été refusée.
    refusal: Option<Failure>,
    /// Se ferme quand plus aucun fil ne travaille pour elle.
    landed: mpsc::Receiver<()>,
}

impl Shell {
    // ---- Données

    /// Ce qui est lu ici jouera, même si le fichier change ensuite.
    pub fn series_data_pick(&self, doc: DocId) -> Result<Option<SeriesData>, Failure> {
        let title = self.say("ui.series.data_pick_title");
        let Some(file) = self.host.pick_files(&title, false).pop() else {
            return Ok(None);
        };
        let rows = series::read_data(&file)?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let data = self.sample(&doc, name.into_owned(), &rows);
        // Fermé pendant le dialogue, il n'a plus rien à jouer.
        self.place(&doc)?;
        hold(&self.series).entry(doc).or_default().rows = Some(rows);
        Ok(Some(data))
    }

    fn sample(&self, doc: &DocId, name: String, rows: &[Row]) -> SeriesData {
        let mut columns: Vec<String> = Vec::new();
        let mut known = HashSet::new();
        for column in rows.iter().flat_map(|row| row.keys()) {
            if known.insert(column) {
                columns.push(column.clone());
            }
        }
        // Une colonne qui remplit une variable secrète, ou que son nom désigne, ne se montre pas : la série la masquera aussi. Dans le doute,
        // aucune.
        let variables = self.variables_list(doc.clone());
        let is_hidden = |column: &String| {
            let is_secret =
                |all: &Vec<Variable>| all.iter().any(|one| one.secret && one.name == *column);
            is_telling(column) || variables.as_ref().map_or(true, is_secret)
        };
        let hidden: Vec<_> = columns.iter().map(is_hidden).collect();
        let shown = |row: &Row| {
            let cells = columns.iter().zip(&hidden);
            let cells = cells.map(|(column, is_hidden)| match row.get(column) {
                None => String::new(),
                Some(_) if *is_hidden => MASK.to_owned(),
                Some(Value::String(text)) => text.clone(),
                Some(value) => value.to_string(),
            });
            cells.collect()
        };
        SeriesData {
            name,
            rows: rows.len(),
            sample: rows.iter().take(SAMPLE).map(shown).collect(),
            columns,
        }
    }

    pub fn series_data_forget(&self, doc: DocId) -> Result<(), Failure> {
        if let Some(past) = hold(&self.series).get_mut(&doc) {
            past.rows = None;
        }
        Ok(())
    }

    // ---- Jouer

    pub async fn series_start(
        self: Arc<Self>,
        doc: DocId,
        environment: Option<RelPath>,
        send: SendId,
        order: SeriesOrder,
    ) -> Result<SeriesSummary, Failure> {
        let ticket = Arc::new(self.board(send, &doc)?);
        let (shell, own, id) = (Arc::clone(&self), Arc::clone(&ticket), doc.clone());
        let checked = in_background(move || shell.check_series(id, environment, &order, own));
        let begun = ticket.or_stopped(checked).await??;
        ticket.depart()?;
        let Begun {
            plan,
            playing,
            refusal,
            mut landed,
        } = begun;
        self.begin_run(&doc)?;
        // Ses questions sont posées : c'est d'ici que l'écran compte sa durée.
        self.emit(AppEvent::SendProgress {
            send: ticket.id.clone(),
            phase: Phase::Send,
            at: 0.0,
        });
        let stop = async {
            // Refusée, elle s'arrête avant sa première requête, et son bilan le dit.
            if refusal.is_none() {
                let _ = ticket.or_stopped(pending::<()>()).await;
            }
        };
        let mut report = series::play(&plan, &playing, stop).await;
        report.environment = playing.environment.as_ref().map(|one| one.name.clone());
        let failures = playing.land();
        // Ce qui était en vol finit de s'arrêter : rien n'arrive après le bilan.
        let _ = timeout(LANDING, landed.recv()).await;
        let stop = self.stop_of(&mut report, refusal, failures);
        let summary = summary(&report, stop);
        self.end_run(&doc, report);
        Ok(summary)
    }

    /// Tout ce qui refuse une série avant la première requête.
    fn check_series(
        self: &Arc<Self>,
        doc: DocId,
        shown: Option<RelPath>,
        order: &SeriesOrder,
        ticket: Arc<Ticket>,
    ) -> Result<Begun, Failure> {
        let space = self.place(&doc)?;
        let (root, name) = self.series_root(&space, &doc)?;
        let environment = active(&*self.ready(&space)?).cloned();
        if environment.as_ref().map(|one| &one.path) != shown.as_ref() {
            return Err(Failure::ui("ui.environment_changed"));
        }
        if order.scripts != self.granted(&space)?.is_some() {
            return Err(Failure::ui("ui.doc_stale"));
        }
        let plan = Plan {
            name,
            items: self.ordered(&space, &root, &order.items)?,
            rows: self.rows(&doc, order.data)?,
            iterations: order.iterations.min(MAX_ITERATIONS),
            delay: Duration::from_millis(order.delay),
            bail: order.bail,
            lanes: order.lanes.min(MAX_LANES),
        };
        self.need_vault(&space, &plan.items, environment.as_ref(), order.scripts)?;
        let is_protected = environment.as_ref().is_some_and(|one| one.protected);
        let writing = plan.items.iter().filter(|_| is_protected);
        let writing: Vec<_> = writing.filter(is_writing).collect();
        let cited = self.cited(&space, &writing, environment.as_ref(), order.scripts, &plan);
        let is_agreed = match &environment {
            Some(own) if !writing.is_empty() => self.agree_series(&space, own, &writing)?,
            _ => true,
        };
        let refusal = (!is_agreed).then(|| Failure::ui("ui.environment_protected"));
        let (flying, landed) = mpsc::channel(1);
        let playing = Playing {
            shell: Arc::clone(self),
            cited,
            space,
            doc,
            ticket,
            environment,
            shared: Arc::default(),
            has_scripts: order.scripts,
            fails_on_status: order.fail_on_status,
            failures: Default::default(),
            flying,
        };
        Ok(Begun {
            plan,
            playing,
            refusal,
            landed,
        })
    }

    /// Les requêtes demandées, telles que l'arbre les a maintenant. Disparue depuis, l'une d'elles échouera en le disant.
    fn ordered(
        &self,
        space: &Space,
        root: &StorePath,
        wanted: &[RelPath],
    ) -> Result<Vec<Item>, Failure> {
        let (known, _) = self.playable(space, root)?;
        let known = known
            .into_iter()
            .map(|(item, _)| (item.path.to_string(), item));
        let known: HashMap<_, _> = known.collect();
        let item = |path: &RelPath| match known.get(&path.0) {
            Some(item) => Ok(item.clone()),
            None => {
                let path = StorePath::new(&path.0)?;
                let name = path.name();
                Ok(Item {
                    name: name.strip_suffix(".yml").unwrap_or(name).to_owned(),
                    path,
                    method: String::new(),
                    tags: Vec::new(),
                    is_tested: false,
                })
            }
        };
        wanted.iter().map(item).collect()
    }

    fn rows(&self, doc: &DocId, is_wanted: bool) -> Result<Vec<Row>, Failure> {
        if !is_wanted {
            return Ok(Vec::new());
        }
        let all = hold(&self.series);
        let rows = all.get(doc).and_then(|past| past.rows.clone());
        rows.ok_or_else(|| Failure::internal("aucun fichier de données choisi"))
    }

    /// Un coffre fermé qui manquerait en route se demande avant la première requête : une série à moitié jouée ne se reprend pas.
    fn need_vault(
        &self,
        space: &Space,
        items: &[Item],
        environment: Option<&Environment>,
        has_scripts: bool,
    ) -> Result<(), Failure> {
        let Err(refusal) = self.reader(space) else {
            return Ok(());
        };
        let granted = self.granted(space)?;
        let modules = space.root.as_deref();
        let modules = modules.filter(|_| granted.is_some_and(|one| one.modules));
        let part = part(has_scripts);
        for item in items {
            let called = Called {
                path: item.path.clone(),
                environment: environment.cloned(),
                session: Session::default(),
            };
            let cited = Cited {
                called: Some(called),
                ..Cited::default()
            };
            let doc = DocId(uuid::Uuid::new_v4().to_string());
            match self.outgoing_now(space, &doc, &cited, part) {
                Err(failure) if failure.code.starts_with("secrets.") => return Err(failure),
                // Celle qu'elle appelle a peut-être des secrets qu'elle n'a pas.
                Ok(one) if has_scripts && one.context.calls_requests(modules) => {
                    return Err(refusal);
                }
                // Une autre erreur est celle de cette requête : elle la dira en jouant.
                _ => {}
            }
        }
        Ok(())
    }

    /// Ce que ces requêtes écrivent d'après leurs fichiers, avant que la question les cite. Illisible, l'une d'elles redemandera en jouant.
    fn cited(
        &self,
        space: &Space,
        writing: &[&Item],
        environment: Option<&Environment>,
        has_scripts: bool,
        plan: &Plan,
    ) -> HashMap<StorePath, Write> {
        let part = part(has_scripts);
        let turn = Turn {
            iteration: 0,
            iterations: 1,
            row: plan.rows.first().cloned().unwrap_or_default(),
        };
        let own = |item: &&Item| {
            let environment = environment.cloned();
            let write = self.written_write(space, &item.path, environment, &turn, part);
            Some((item.path.clone(), write.ok()??))
        };
        writing.iter().filter_map(own).collect()
    }

    fn agree_series(
        &self,
        space: &Space,
        environment: &Environment,
        writing: &[&Item],
    ) -> Result<bool, Failure> {
        let first = writing.iter().take(CITED);
        let first = first.map(|item| format!("{} {}", item.method, item.name));
        let more = (writing.len() > CITED).then(|| "…".to_owned());
        let requests = listed(first.chain(more));
        let count = writing.len().to_string();
        let about = [
            ("environment", &*environment.name),
            ("count", &*count),
            ("requests", &*requests),
        ];
        self.agree_in(space, "ui.series.question", &about)
    }

    // ---- Bilan

    /// Pourquoi elle s'est arrêtée, tel que la webview peut le dire. Le moteur n'en garde que le texte.
    fn stop_of(
        &self,
        report: &mut Report,
        refusal: Option<Failure>,
        mut failures: HashMap<String, Failure>,
    ) -> Option<SeriesStop> {
        if let Some(failure) = refusal {
            report.stop = Some(Stop::Refused(self.text_of(&failure)));
            return Some(SeriesStop::Refused { failure });
        }
        Some(match report.stop.as_ref()? {
            Stop::Bail => SeriesStop::Bail,
            Stop::Script => SeriesStop::Script,
            Stop::Cancelled => SeriesStop::Cancelled,
            Stop::Refused(text) => {
                let failure = failures.remove(text);
                let failure = failure.unwrap_or_else(|| Failure::internal(text));
                // Renoncer à une valeur demandée, c'est arrêter.
                if failure.code == CANCELLED {
                    report.stop = Some(Stop::Cancelled);
                    return Some(SeriesStop::Cancelled);
                }
                SeriesStop::Refused { failure }
            }
        })
    }
}

/// D'après la méthode que dit son fichier.
fn is_writing(item: &&Item) -> bool {
    let method = item.method.to_ascii_uppercase();
    !method.is_empty() && !SAFE.contains(&&*method)
}

/// Ce que l'on prépare d'une requête, selon que ses scripts jouent ou non.
fn part(has_scripts: bool) -> Part {
    match has_scripts {
        true => Part::Scripted,
        false => Part::Whole,
    }
}

fn summary(report: &Report, stop: Option<SeriesStop>) -> SeriesSummary {
    SeriesSummary {
        passed: report.count(Outcome::Passed),
        failed: report.count(Outcome::Failed),
        skipped: report.count(Outcome::Skipped),
        not_run: report.count(Outcome::NotRun),
        unchecked: report.unchecked(),
        duration: millis(report.duration),
        success: report.has_passed(),
        stop,
    }
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}
