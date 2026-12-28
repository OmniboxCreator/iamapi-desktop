//! Ce que l'enfant raconte d'un script, contrôlé, puis masqué.

use super::place::Places;
use super::wire::{Done, Thrown, Written};
use super::{
    Change, Content, Job, Level, Line, MAX_BODY, MAX_JOURNAL, MAX_LINES, Outcome, Scope, Test, json,
};
use crate::error::{Code, Error, Result};
use crate::store::RelPath;
use crate::vault::{Redactor, Secret};
use serde_json::Value;
use std::collections::HashSet;

/// Octets des valeurs secrètes écrites par un script. Préparer leur masquage a un coût, voir `MAX_COOKIES` de `net` : au-delà, plus rien de
/// ce qu'il dit n'est montré.
const MAX_SECRETS: usize = 64 << 10;
/// Octets de toutes les erreurs de tests. Au-delà, un test en échec l'est toujours, mais sans dire pourquoi.
const MAX_FAILURES: usize = 8 << 20;
/// Fonctions que le prélude surveille : tout autre nom ne vient pas de lui.
const LOCALIZED: [&str; 4] = [
    "toLocaleString",
    "toLocaleDateString",
    "toLocaleTimeString",
    "localeCompare",
];

/// Rempli au fil de l'eau : un script tué garde son journal et ses tests.
pub(super) struct Report<'j> {
    job: &'j Job,
    credentials: Vec<Secret>,
    credential_bytes: usize,
    placeholders: HashSet<String>,
    journal: Vec<Line>,
    is_full: bool,
    /// Octets du journal, ligne de trop comprise.
    told: usize,
    tests: Vec<(String, Verdict)>,
    /// Octets de leurs noms.
    names: usize,
    /// Octets des erreurs de tests.
    failed: usize,
    /// Modules remis au script, pour situer leurs erreurs.
    modules: Vec<(RelPath, String)>,
    done: Done,
    stopped: Option<Error>,
}

enum Verdict {
    /// Commencé, sans suite : un test qui ne finit pas n'a pas réussi.
    Running,
    Passed,
    Failed(Thrown),
}

impl<'j> Report<'j> {
    pub fn new(job: &'j Job) -> Self {
        Self {
            job,
            credentials: Vec::new(),
            credential_bytes: 0,
            placeholders: HashSet::new(),
            journal: Vec::new(),
            is_full: false,
            told: 0,
            tests: Vec::new(),
            names: 0,
            failed: 0,
            modules: Vec::new(),
            done: Done::default(),
            stopped: None,
        }
    }

    /// Au-delà de la limite, la ligne n'est pas gardée.
    pub fn log(&mut self, level: Level, text: String) {
        self.told = self.told.saturating_add(text.len());
        match self.journal.len() < MAX_LINES && self.told <= MAX_JOURNAL {
            true => self.journal.push(Line { level, text }),
            false => self.is_full = true,
        }
    }

    pub fn begin_test(&mut self, name: String) -> Result<()> {
        self.names = self.names.saturating_add(name.len());
        if self.tests.len() >= MAX_LINES || self.names > MAX_JOURNAL {
            return Err(protocol());
        }
        self.tests.push((name, Verdict::Running));
        Ok(())
    }

    pub fn end_test(&mut self, rank: usize, mut failure: Option<Thrown>) -> Result<()> {
        if let Some(thrown) = &mut failure {
            let size = thrown.name.len() + thrown.message.len() + thrown.stack.len();
            self.failed = self.failed.saturating_add(size);
            if self.failed > MAX_FAILURES {
                thrown.name = "…".to_owned();
                (thrown.message, thrown.stack) = Default::default();
            }
        }
        match self.tests.get_mut(rank) {
            Some((_, verdict @ Verdict::Running)) => {
                *verdict = failure.map_or(Verdict::Passed, Verdict::Failed);
                Ok(())
            }
            _ => Err(protocol()),
        }
    }

    /// Au-delà de [`MAX_BODY`] en tout, ses erreurs seront dites sans leur place : une collection peut contenir des Gio de modules.
    pub fn module(&mut self, path: &RelPath, text: &str) {
        let kept: usize = self.modules.iter().map(|(_, text)| text.len()).sum();
        let is_new = self.modules.iter().all(|(known, _)| known != path);
        if is_new && kept + text.len() <= MAX_BODY {
            self.modules.push((path.clone(), text.to_owned()));
        }
    }

    pub fn end(&mut self, done: Done) -> Result<()> {
        if !done.variables.iter().all(is_plausible) {
            return Err(protocol());
        }
        self.done = done;
        Ok(())
    }

    /// Arrêté par le parent, ou enfant perdu.
    pub fn stop(&mut self, error: Error) {
        self.stopped = Some(error);
    }

    /// Avant même la décision de l'hôte, car le journal ou l'extrait peuvent
    /// répéter un identifiant d'un envoi refusé. Budget partagé entre tous les envois.
    pub fn credentials<'a>(&mut self, headers: impl Iterator<Item = (&'a str, &'a str)>) {
        for (name, value) in headers {
            if !crate::request::is_credential(name.trim()) && !name.contains("{{") {
                continue;
            }
            if self.credential_bytes > MAX_SECRETS {
                return;
            }
            self.credential_bytes += value.len();
            if self.credential_bytes > MAX_SECRETS {
                return;
            }
            // bru.cookies.get renvoie la valeur seule, sans le nom du cookie.
            if name.trim().eq_ignore_ascii_case("cookie") {
                let pairs = value.split(';').filter_map(|pair| pair.split_once('='));
                self.credentials
                    .extend(pairs.map(|(_, text)| Secret::new(text.trim())));
            }
            let mut rest = value;
            while let Some((_, key, after)) = crate::vars::next_placeholder(rest) {
                let name = key.trim();
                self.placeholders.insert(name.to_owned());
                if let Some(root) = crate::vars::keys(name).first() {
                    self.placeholders.insert(root.to_string());
                }
                rest = after;
            }
            self.credentials
                .extend(crate::request::credentials(std::iter::once((name, value))));
        }
    }

    pub fn cookie(&mut self, value: &str) {
        if self.credential_bytes <= MAX_SECRETS && !value.is_empty() {
            self.credential_bytes += value.len();
            self.credentials.push(Secret::new(value));
        }
    }

    pub fn outcome(mut self) -> Outcome {
        let done = std::mem::take(&mut self.done);
        let variables = self.changes(done.variables);
        let job = self.job;
        self.credentials(
            job.request
                .headers
                .iter()
                .map(|(n, v)| (n.as_str(), v.as_str())),
        );
        self.credentials(
            done.left
                .request
                .headers
                .iter()
                .filter_map(|(name, v)| Some((name.as_str(), v.as_deref()?))),
        );
        let secrets = self.secrets(&variables);
        let mut notices = self.notices(done.locale);
        if secrets.is_none() {
            let kib = ("kib", (MAX_SECRETS >> 10).to_string());
            notices.push(Error::new(Code::ScriptSecrets, [kib]));
        }
        let redactor = secrets.as_ref().map(Redactor::new);
        let places = Places::new(&self.job.script, &self.modules, redactor);
        let stopped = self.stopped.take().map(|error| places.limit(error));
        let tests = self.tests.iter().map(|(name, verdict)| Test {
            name: places.show(name),
            failure: match verdict {
                Verdict::Passed => None,
                Verdict::Failed(thrown) => Some(places.failure(thrown)),
                Verdict::Running => Some(places.limit(Error::new(Code::ScriptTestUnfinished, []))),
            },
        });
        let journal = self.journal.iter().map(|line| Line {
            level: line.level,
            text: places.show(&line.text),
        });
        let rejections = done.rejections.iter().map(|one| places.failure(one));
        Outcome {
            failure: stopped.or(done.failure.as_ref().map(|one| places.failure(one))),
            rejections: rejections.collect(),
            tests: tests.collect(),
            journal: journal.collect(),
            notices,
            variables,
            protected: secrets,
            request: done.left.request,
            body: done.left.body,
        }
    }

    fn notices(&self, locale: Option<String>) -> Vec<Error> {
        let mut notices = Vec::new();
        if self.is_full {
            let mib = ("mib", (MAX_JOURNAL >> 20).to_string());
            let max = ("max", MAX_LINES.to_string());
            notices.push(Error::new(Code::ScriptJournal, [mib, max]));
        }
        if let Some(name) = locale.filter(|name| LOCALIZED.contains(&&**name)) {
            notices.push(Error::new(Code::ScriptLocale, [("name", name)]));
        }
        notices
    }

    /// Le nom décide s'il est secret, à quelque niveau qu'il soit déclaré, comme dans [`crate::run::Context::define`]. L'enfant n'est pas
    /// consulté.
    fn changes(&self, written: Vec<Written>) -> Vec<Change> {
        let known = self.job.variables.iter();
        let known = known.filter(|one| matches!(one.value, Content::Secret(..) | Content::Missing));
        let secrets: HashSet<_> = known.map(|one| &*one.name).collect();
        let changes = written.into_iter().map(|one| Change {
            secret: secrets.contains(&*one.name)
                || one
                    .name
                    .match_indices('.')
                    .take_while(|(i, _)| *i <= 255)
                    .any(|(i, _)| secrets.contains(&one.name[..i])),
            scope: one.scope,
            name: one.name,
            value: one.value,
        });
        changes.collect()
    }

    /// Ceux que le script a reçus, et ceux qu'il a écrits. `None` : il en a trop écrit pour les masquer.
    fn secrets(&mut self, variables: &[Change]) -> Option<Vec<Secret>> {
        if self.credential_bytes > MAX_SECRETS {
            return None;
        }
        let mut written = std::mem::take(&mut self.credentials);
        for value in variables
            .iter()
            .filter(|one| one.secret || self.placeholders.contains(&one.name))
        {
            hide(value.value.as_ref().unwrap_or(&Value::Null), &mut written);
        }
        for one in &self.job.variables {
            if !self.placeholders.contains(&one.name) {
                continue;
            }
            match &one.value {
                Content::Literal(value) => hide(value, &mut written),
                Content::Template(text, kind) => {
                    written.push(Secret::new(text));
                    if *kind == Some(crate::model::ValueType::Object)
                        && let Ok(value) = json::read(text)
                    {
                        hide(&value, &mut written);
                    }
                }
                Content::Missing | Content::Secret(..) => {}
            }
        }
        let size: usize = written.iter().map(|secret| secret.expose().len()).sum();
        if size > MAX_SECRETS {
            return None;
        }
        written.extend_from_slice(&self.job.secrets);
        for one in &self.job.variables {
            if let Content::Secret(secret, _) = &one.value {
                let parts = json::read(secret.expose()).unwrap_or(Value::Null);
                hide(&parts, &mut written);
                written.push(secret.clone());
            }
        }
        written.retain(|secret| !secret.expose().is_empty());
        Some(written)
    }
}

/// Seules ces portées s'écrivent, et sous ces seuls noms.
fn is_plausible(one: &Written) -> bool {
    let is_writable = !matches!(one.scope, Scope::Folder | Scope::Request);
    let is_deleted = one.value.is_none();
    // Un nom venu d'un fichier peut contenir autre chose : un script peut le supprimer, pas l'écrire.
    is_writable && (is_deleted || super::valid_name(&one.name))
}

/// Chaque texte et chaque nombre.
fn hide(value: &Value, secrets: &mut Vec<Secret>) {
    match value {
        Value::Null | Value::Bool(_) => {}
        Value::String(text) => secrets.push(Secret::new(text.as_str())),
        // JavaScript écrit `1e5` 100000, et arrondit les plus longs. Au-delà de 1e21 ou sous 1e-6, il écrit comme `serde_json`.
        Value::Number(number) => {
            secrets.push(Secret::new(number.to_string()));
            secrets.extend(number.as_f64().map(|one| Secret::new(one.to_string())));
        }
        Value::Array(items) => items.iter().for_each(|item| hide(item, secrets)),
        Value::Object(fields) => fields.values().for_each(|field| hide(field, secrets)),
    }
}

pub(super) fn protocol() -> Error {
    Error::new(Code::ScriptProtocol, [])
}

pub(super) fn too_many_tests() -> Error {
    Error::new(Code::ScriptTests, [("max", MAX_LINES.to_string())])
}

pub(super) fn too_large() -> Error {
    let mib = ("mib", (super::wire::FROM_CHILD >> 20).to_string());
    Error::new(Code::ScriptTooLarge, [mib])
}
