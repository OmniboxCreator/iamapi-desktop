//! Où une erreur s'est produite, dans le code tel que l'utilisateur l'a écrit (F-SCRIPT-16), et ce qui peut s'en montrer.
//!
//! La pile vient de l'enfant : elle ne sert qu'à choisir une ligne parmi celles que le parent connaît. Un script peut échouer dans des
//! milliers de tests : chaque fichier n'est découpé et masqué qu'une fois.

use super::child::{MODULE_HEAD, SCRIPT_HEAD};
use super::report::{too_large, too_many_tests};
use super::wire::{Thrown, ThrownKind};
use super::{Failure, Frame, Origin, Script};
use crate::error::{Code, Error};
use crate::store::RelPath;
use crate::vault::Redactor;
use std::cell::OnceCell;

/// Lignes montrées avant et après celle de l'erreur.
const BEFORE: usize = 3;
const AFTER: usize = 1;
/// Caractères gardés d'une ligne de l'extrait.
const WIDTH: usize = 200;
/// Appels gardés d'une pile.
const FRAMES: usize = 50;

pub(super) struct Places<'r> {
    origin: Origin,
    sources: Vec<Source<'r>>,
    /// `None` : rien ne peut être montré, voir `Report::outcome`.
    redactor: Option<Redactor>,
}

/// Fichier de l'utilisateur.
struct Source<'r> {
    file: &'r RelPath,
    code: &'r str,
    lines: Vec<&'r str>,
    /// Longueur de ce que l'enfant met devant la première ligne.
    head: usize,
    /// Masqué entier, avant d'être coupé en lignes : un secret coupé ne se reconnaît plus.
    shown: OnceCell<Vec<String>>,
}

/// Lignes d'un code, telles que l'utilisateur les voit. L'enfant les rejoint par `\n`, la seule fin de ligne que QuickJS compte partout :
/// dans un commentaire, `\r` ne lui dit rien. Sans la marque d'ordre des octets, qu'il compterait comme un caractère.
pub(super) fn lines(code: &str) -> impl Iterator<Item = &str> {
    let code = code.strip_prefix('\u{feff}').unwrap_or(code);
    let ended = |line| str::strip_suffix(line, '\r').unwrap_or(line);
    code.split('\n')
        .flat_map(move |line| ended(line).split('\r'))
}

impl<'r> Source<'r> {
    fn new(file: &'r RelPath, code: &'r str, head: usize) -> Self {
        Self {
            file,
            code,
            lines: lines(code).collect(),
            head,
            shown: OnceCell::new(),
        }
    }
}

impl<'r> Places<'r> {
    pub fn new(
        script: &'r Script,
        modules: &'r [(RelPath, String)],
        redactor: Option<Redactor>,
    ) -> Self {
        let modules = modules.iter();
        let modules = modules.map(|(path, text)| Source::new(path, text, MODULE_HEAD.len()));
        let own = Source::new(&script.file, &script.code, SCRIPT_HEAD.len());
        Self {
            origin: script.origin,
            sources: std::iter::once(own).chain(modules).collect(),
            redactor,
        }
    }

    /// Ce texte, sans secret.
    pub fn show(&self, text: &str) -> String {
        // Une clé PEM littérale peut couvrir plusieurs lignes du script ou du journal.
        if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") {
            return "•••".to_owned();
        }
        match &self.redactor {
            Some(redactor) => redactor.redact(text).into_owned(),
            None => "•••".to_owned(),
        }
    }

    /// Arrêt sans exception : rien à situer.
    pub fn limit(&self, error: Error) -> Failure {
        Failure {
            origin: self.origin,
            error,
            message: String::new(),
            trace: Vec::new(),
            excerpt: Vec::new(),
        }
    }

    pub fn failure(&self, thrown: &Thrown) -> Failure {
        let code = match thrown.kind {
            ThrownKind::Exception | ThrownKind::Null => Code::ScriptException,
            ThrownKind::Memory => Code::ScriptMemory,
            ThrownKind::Stack => Code::ScriptStack,
            ThrownKind::Stalled => Code::ScriptStalled,
            ThrownKind::TooLarge => return self.limit(too_large()),
            ThrownKind::Tests => return self.limit(too_many_tests()),
            ThrownKind::Unreadable => Code::ScriptUnreadable,
        };
        let message = match (&*thrown.name, &*thrown.message) {
            ("", message) => self.show(message),
            (name, "") => self.show(name),
            (name, message) => self.show(&format!("{name}: {message}")),
        };
        let trace = self.trace(&thrown.stack);
        let excerpt = trace.first().map(|frame| self.excerpt(frame));
        Failure {
            message,
            trace,
            excerpt: excerpt.unwrap_or_default(),
            ..self.limit(Error::new(code, []))
        }
    }

    /// Lignes `at nom (fichier:ligne:colonne)`. Celles d'un autre fichier, le prélude ou une bibliothèque, n'apprennent rien.
    fn trace(&self, stack: &str) -> Vec<Frame> {
        let located = stack.lines().take(FRAMES);
        let located = located.filter_map(|written| self.locate(written));
        let mut trace = Vec::new();
        let mut past = None;
        for (source, line, column) in located {
            let Some(text) = source.lines.get(line - 1) else {
                // La fin de l'enveloppe : une accolade de trop, ou l'appel du script.
                past.get_or_insert(source);
                continue;
            };
            let head = if line == 1 { source.head } else { 0 };
            trace.push(Frame {
                file: source.file.clone(),
                line: line as u32,
                column: character(text, column.saturating_sub(head)),
            });
        }
        if let (true, Some(source)) = (trace.is_empty(), past) {
            let last = source.lines.last().copied().unwrap_or_default();
            trace.push(Frame {
                file: source.file.clone(),
                line: source.lines.len() as u32,
                column: character(last, usize::MAX),
            });
        }
        trace
    }

    fn locate(&self, written: &str) -> Option<(&Source<'r>, usize, usize)> {
        let written = written.trim_end().trim_end_matches(')');
        let (written, column) = written.rsplit_once(':')?;
        let (written, line) = written.rsplit_once(':')?;
        let mut sources = self.sources.iter();
        let source = sources.find(|source| {
            let before = written.strip_suffix(source.file.as_str());
            before.is_some_and(|before| before.ends_with(['(', ' ']))
        })?;
        let line = line.parse().ok().filter(|line| *line > 0)?;
        Some((source, line, column.parse().ok()?))
    }

    fn excerpt(&self, frame: &Frame) -> Vec<(u32, String)> {
        let mut sources = self.sources.iter();
        let Some(source) = sources.find(|source| *source.file == frame.file) else {
            return Vec::new();
        };
        let shown = source
            .shown
            .get_or_init(|| lines(&self.show(source.code)).map(short).collect());
        let at = frame.line as usize;
        let lines = shown.iter().enumerate().take(at + AFTER);
        let lines = lines.skip(at.saturating_sub(BEFORE + 1));
        lines
            .map(|(rank, line)| (rank as u32 + 1, line.clone()))
            .collect()
    }
}

fn short(line: &str) -> String {
    match line.char_indices().nth(WIDTH) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// Colonne en caractères : QuickJS la compte en octets.
fn character(line: &str, column: usize) -> u32 {
    let before = line.char_indices().take_while(|(at, _)| at + 1 < column);
    before.count() as u32 + 1
}
