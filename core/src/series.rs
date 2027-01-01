//! Exécution en série : jouer les requêtes d'un dossier ou d'une collection, une ou plusieurs fois, et en rendre compte.
//!
//! L'application et la commande jouent la même série : elles n'apportent que la façon d'envoyer une requête et de montrer où l'on en
//! est. L'ordre, les sauts, les données, l'arrêt et le bilan sont ici, une seule fois (D-SCR-04).
//!
//! Mieux que Bruno 4.4.0 : une étape introuvable, un sous-dossier écarté ou une réponse en erreur que rien ne vérifie se lisent dans le
//! bilan, au lieu de laisser une série « réussie ».

#[cfg(test)]
mod corpus;
mod data;
mod items;
mod play;
pub mod report;
#[cfg(test)]
mod shop;
#[cfg(test)]
mod whole;

pub use data::read_data;
pub use items::items;
pub use play::{Played, Player, play};

use crate::store::RelPath;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::{Duration, SystemTime};

/// Itérations de front, au plus.
pub const MAX_LANES: usize = 20;
/// Lignes d'un fichier de données, ou itérations demandées, au plus.
pub const MAX_ITERATIONS: usize = 10_000;
/// `setNextRequest` pendant une itération, au plus : au-delà, elle ne finirait jamais.
pub const MAX_JUMPS: usize = 10_000;

/// Une requête à jouer, telle que l'arbre et ses fichiers la montrent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: RelPath,
    pub name: String,
    /// Vide si le fichier est illisible : la requête reste dans la série, et y échoue.
    pub method: String,
    /// Les siennes, puis celles de ses dossiers, sans doublon.
    pub tags: Vec<String>,
    /// Elle a des tests ou des vérifications actives.
    pub is_tested: bool,
}

/// Lesquelles jouer. Une étiquette de `without` l'emporte toujours ; de `tags`, il en suffit d'une. Vide : toutes.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub tags: Vec<String>,
    pub without: Vec<String>,
    pub tested_only: bool,
}

/// Une ligne de données : colonne, valeur. Un CSV n'a que des textes.
pub type Row = Map<String, Value>;

/// Ce qu'il faut jouer, et comment.
pub struct Plan {
    /// Collection ou dossier, pour le bilan.
    pub name: String,
    pub items: Vec<Item>,
    /// Une itération par ligne. Vide : `iterations` fait foi.
    pub rows: Vec<Row>,
    pub iterations: usize,
    /// Entre deux requêtes d'une même file, d'une itération à l'autre comprise : ni avant la première, ni après la dernière.
    pub delay: Duration,
    /// S'arrêter au premier échec.
    pub bail: bool,
    /// Itérations de front. Plus d'une : chacune part de l'état du départ, au lieu de reprendre celui de la précédente.
    pub lanes: usize,
}

/// Où en est la série quand une requête joue : `bru.runner` le lit.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// À partir de 0.
    pub iteration: usize,
    pub iterations: usize,
    pub row: Row,
}

/// Ce que les scripts d'une requête ont décidé de la suite, même s'ils ont sauté la requête ou échoué ensuite. Le dernier l'emporte.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub next: Option<Next>,
    /// Ce nom contient un secret : il se suit, mais ne se cite pas.
    pub is_hidden: bool,
    /// `bru.runner.stopExecution()` : plus rien ne joue, dans aucune itération.
    pub stop: bool,
}

/// Sa forme sérialisée est celle des messages de l'enfant de script.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Next {
    /// Chemin sans `.yml`, ou nom.
    Request(String),
    /// `setNextRequest(null)` : l'itération finit là, comme dans Postman.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Passed,
    Failed,
    /// Par un de ses scripts.
    Skipped,
    /// La série s'est arrêtée avant.
    NotRun,
}

/// Un test ou une vérification. `failure` : déjà masquée.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: String,
    pub failure: Option<String>,
}

/// Une requête jouée, ou qui aurait dû l'être. Tous ses textes sont déjà masqués.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: String,
    pub name: String,
    /// À partir de 0.
    pub iteration: usize,
    pub outcome: Outcome,
    pub method: String,
    /// Telle qu'envoyée. Vide si rien n'est parti.
    pub address: String,
    pub status: Option<u16>,
    /// De l'envoi, scripts exclus.
    #[serde(serialize_with = "millis")]
    pub duration: Duration,
    pub size: u64,
    pub checks: Vec<Check>,
    /// Pourquoi elle a échoué, si ce n'est pas un test.
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
}

impl Entry {
    fn is_unchecked(&self) -> bool {
        let is_error = self.status.is_some_and(|status| status >= 400);
        is_error && self.outcome == Outcome::Passed && self.checks.is_empty()
    }
}

/// Demandés à part : un bilan se range dans un outil d'intégration continue, où d'autres le lisent.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub sent_headers: Vec<(String, String)>,
    pub sent_body: Option<String>,
    pub headers: Vec<(String, String)>,
    /// `None` : pas du texte.
    pub body: Option<String>,
    /// Un des corps dépasse la place que le bilan lui laisse, ou rien n'a été gardé.
    pub is_cut: bool,
}

impl Details {
    /// D'une requête dont plus rien n'est là : trop de réponses avant elle, ou la série s'arrêtait.
    pub fn unkept() -> Self {
        Self {
            sent_headers: Vec::new(),
            sent_body: None,
            headers: Vec::new(),
            body: Some(String::new()),
            is_cut: true,
        }
    }
}

/// Ce qui a arrêté la série avant la fin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "reason", content = "message")]
pub enum Stop {
    /// Premier échec, avec `bail`.
    Bail,
    /// Un script l'a demandé.
    Script,
    /// L'utilisateur, ou un signal.
    Cancelled,
    /// Un accord a manqué, ou une étape demandée n'existe pas : la série entière est un échec.
    Refused(String),
}

/// Le bilan.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub name: String,
    /// À écrire par qui a demandé la série : [`play`] ne le connaît pas.
    pub environment: Option<String>,
    #[serde(serialize_with = "epoch")]
    pub started_at: SystemTime,
    #[serde(serialize_with = "millis")]
    pub duration: Duration,
    pub iterations: usize,
    /// Itération par itération, dans l'ordre où elles ont joué.
    pub entries: Vec<Entry>,
    /// Pas jouées, et trop nombreuses pour être dans `entries`. [`Report::count`] les compte.
    pub unlisted: usize,
    pub stop: Option<Stop>,
}

impl Report {
    pub fn count(&self, outcome: Outcome) -> usize {
        let is_one = |one: &&Entry| one.outcome == outcome;
        let unlisted = if outcome == Outcome::NotRun {
            self.unlisted
        } else {
            0
        };
        self.entries.iter().filter(is_one).count() + unlisted
    }

    /// Réponses 400 ou plus qu'aucun test n'a regardées : elles ne font rien échouer, le bilan le dit.
    pub fn unchecked(&self) -> usize {
        let is_unchecked = |one: &&Entry| one.is_unchecked();
        self.entries.iter().filter(is_unchecked).count()
    }

    /// Rien n'a joué, ou quelque chose a échoué ou manqué : ce n'est pas une réussite.
    pub fn has_passed(&self) -> bool {
        let is_whole = matches!(self.stop, None | Some(Stop::Script));
        is_whole && self.count(Outcome::Passed) > 0 && self.count(Outcome::Failed) == 0
    }
}

fn millis<S: serde::Serializer>(duration: &Duration, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_u64(duration.as_millis().try_into().unwrap_or(u64::MAX))
}

/// En millisecondes depuis 1970, comme `Date.now()`.
fn epoch<S: serde::Serializer>(at: &SystemTime, to: S) -> Result<S::Ok, S::Error> {
    let since = at.duration_since(SystemTime::UNIX_EPOCH);
    millis(&since.unwrap_or_default(), to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(outcome: Outcome, status: u16, checks: usize) -> Entry {
        let check = Check {
            name: "t".into(),
            failure: None,
        };
        Entry {
            path: "a.yml".into(),
            name: "a".into(),
            iteration: 0,
            outcome,
            method: "GET".into(),
            address: "http://localhost/".into(),
            status: Some(status),
            duration: Duration::from_millis(12),
            size: 0,
            checks: vec![check; checks],
            error: None,
            details: None,
        }
    }

    fn report(entries: Vec<Entry>, stop: Option<Stop>) -> Report {
        Report {
            name: "c".into(),
            environment: None,
            started_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1),
            duration: Duration::from_millis(40),
            iterations: 1,
            entries,
            unlisted: 0,
            stop,
        }
    }

    #[test]
    fn a_series_passes_only_if_something_played_and_nothing_failed() {
        let passed = || entry(Outcome::Passed, 200, 1);
        let cases = [
            (vec![passed()], None, true),
            (vec![passed(), entry(Outcome::Skipped, 0, 0)], None, true),
            (vec![passed()], Some(Stop::Script), true),
            (vec![], None, false),
            (vec![entry(Outcome::Skipped, 0, 0)], None, false),
            (vec![passed(), entry(Outcome::Failed, 200, 1)], None, false),
            (vec![passed()], Some(Stop::Cancelled), false),
            (vec![passed()], Some(Stop::Refused("x".into())), false),
        ];
        for (at, (entries, stop, expected)) in cases.into_iter().enumerate() {
            assert_eq!(report(entries, stop).has_passed(), expected, "cas {at}");
        }
    }

    #[test]
    fn an_error_status_nobody_checks_is_counted() {
        let entries = vec![
            entry(Outcome::Passed, 404, 0),
            entry(Outcome::Passed, 404, 1),
            entry(Outcome::Passed, 200, 0),
            entry(Outcome::Failed, 500, 0),
        ];
        assert_eq!(report(entries, None).unchecked(), 1);
    }

    #[test]
    fn a_report_reads_as_plain_json() {
        let report = report(vec![], Some(Stop::Refused("non".into())));
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            serde_json::json!({
                "name": "c", "environment": null, "startedAt": 1000, "duration": 40, "iterations": 1, "entries": [], "unlisted": 0,
                "stop": { "reason": "refused", "message": "non" }
            })
        );
    }
}
