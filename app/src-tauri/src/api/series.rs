//! Ce que la webview et Rust se disent d'une série (docs/06, « Exécuter un dossier ou une collection »).

use super::*;

wire! {
pub struct SeriesContent {
    pub items: Vec<SeriesItem>,
    /// Ce que ces dossiers contiennent aussi, et qui ne s'envoie pas : pages, scripts seuls.
    pub aside: Vec<RelPath>,
}

/// Une requête du dossier ou de la collection, dans l'ordre de l'arbre.
pub struct SeriesItem {
    pub path: RelPath,
    pub name: String,
    /// Vide si le fichier est illisible : `failure` dit pourquoi.
    pub method: String,
    pub tags: Vec<String>,
    pub tested: bool,
    /// Elle, un de ses dossiers ou la collection a de quoi ne jouer qu'avec l'accord des scripts : scripts, vérifications, extractions.
    pub scripted: bool,
    pub failure: Option<Failure>,
}

pub struct SeriesData {
    pub name: String,
    pub rows: usize,
    pub columns: Vec<String>,
    pub sample: Vec<Vec<String>>,
}

pub struct SeriesOrder {
    pub items: Vec<RelPath>,
    pub iterations: usize,
    pub data: bool,
    pub delay: u64,
    pub lanes: usize,
    pub bail: bool,
    pub fail_on_status: bool,
    pub scripts: bool,
}

#[derive(Copy, Eq)]
pub enum SeriesOutcome { Passed, Failed, Skipped, NotRun }

pub struct SeriesEntry {
    pub rank: u32,
    pub iteration: usize,
    pub path: RelPath,
    pub name: String,
    pub outcome: SeriesOutcome,
    pub method: String,
    pub address: String,
    pub status: Option<u16>,
    pub duration: u64,
    pub size: u64,
    pub checks: Vec<Check>,
    pub journal: Vec<ConsoleLine>,
    pub error: Option<String>,
    pub kept: bool,
}

#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum SeriesStop {
    Bail,
    Script,
    Cancelled,
    Refused { failure: Failure },
}

pub struct SeriesSummary {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub not_run: usize,
    pub unchecked: usize,
    pub duration: u64,
    pub success: bool,
    pub stop: Option<SeriesStop>,
}

#[derive(Copy, Eq)]
pub enum ReportFormat { Html, Json, Junit }
}
