//! `bru.runRequest` pendant un envoi : l'autre requête joue en entier, comme si l'utilisateur l'envoyait, avec ses scripts, son
//! authentification et ses propres accords.
//!
//! C'est donc à l'appelant de la jouer ([`Consent::play`]) : lui seul sait poser les questions. Ici, ce qui passe d'une requête à
//! l'autre : les variables que les scripts ont écrites ([`Session`]), et les secrets que la réponse peut répéter.
//!
//! Mieux que Bruno 4.4.0, qui perd les tests de la requête appelée, et qu'une requête qui s'appelle elle-même arrête sans un mot.

use super::*;
use crate::i18n::message;
use crate::script::{Answered, Change, Incoming, Ran};
use crate::series::{Flow, Next};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// Requêtes en cours les unes dans les autres. Chacune a son propre moteur de scripts.
const MAX_DEPTH: usize = 10;
/// Requêtes appelées en tout pendant un envoi : leur temps ne compte pas dans le délai du script, qui pourrait en appeler sans fin.
const MAX_CALLS: usize = 100;

pub(super) fn hold<T>(one: &Mutex<T>) -> MutexGuard<'_, T> {
    one.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Requêtes en cours, de celle que l'utilisateur envoie à celle qui joue, et le compte de toutes.
#[derive(Clone, Default)]
pub struct Runs {
    chain: Vec<RelPath>,
    count: Arc<AtomicUsize>,
    flow: Arc<Mutex<Flow>>,
}

impl Runs {
    /// Ce que les scripts de la requête ont décidé de la suite, même si l'un d'eux l'a sautée ou a échoué, ou si l'envoi a échoué. Ce
    /// que décident ceux d'une requête appelée ne compte pas, comme dans Bruno.
    pub fn flow(&self) -> Flow {
        hold(&self.flow).clone()
    }

    pub(super) fn decide(&self, outcome: &Outcome) {
        let mut flow = hold(&self.flow);
        flow.stop |= outcome.request.stop_execution;
        if let Some(next) = &outcome.request.next_request {
            flow.is_hidden = matches!(next, Next::Request(name) if holds_secret(name, outcome));
            flow.next = Some(next.clone());
        }
    }

    fn enter(&self, file: &RelPath) -> Result<Self> {
        let mut next = self.clone();
        next.flow = Arc::default();
        next.chain.push(file.clone());
        if next.chain.len() > MAX_DEPTH {
            let names = next.chain.iter().map(stem_of);
            let chain = ("chain", names.collect::<Vec<_>>().join(" → "));
            let max = ("max", MAX_DEPTH.to_string());
            return Err(Error::new(Code::ScriptCallDepth, [max, chain]));
        }
        if self.count.fetch_add(1, Ordering::Relaxed) >= MAX_CALLS {
            let max = ("max", MAX_CALLS.to_string());
            return Err(Error::new(Code::ScriptCalls, [max]));
        }
        Ok(next)
    }
}

/// Une suite introuvable est citée dans le bilan : un secret n'y passe pas, même court ou encodé.
fn holds_secret(name: &str, outcome: &Outcome) -> bool {
    let known = outcome.protected.as_ref();
    known.is_none_or(|known| Redactor::new(known).redact(name) != name)
}

/// Une requête de la collection qu'un script demande de jouer.
pub struct Errand {
    pub file: RelPath,
    /// Ce que les scripts ont écrit jusqu'ici, à lui faire reprendre par [`Context::resume`].
    pub session: Session,
    pub runs: Runs,
}

/// Ce qu'elle a donné. Pas de `Debug`.
pub struct Played {
    /// `None` : un de ses scripts l'a sautée. Une erreur est un texte déjà masqué, dans la langue du script.
    pub answer: std::result::Result<Option<Incoming>, String>,
    /// Celle de [`Errand`], complétée par ses scripts, même s'ils ont échoué ensuite : elle dit aussi les secrets qu'ils ont pu lire.
    pub session: Session,
    /// Ceux que sa réponse peut répéter en plus.
    pub secrets: Vec<Secret>,
}

impl Played {
    /// Sa réponse, telle que ses scripts l'ont laissée, et tout ce qu'elle peut répéter. `session` : après [`Hooks::keep`].
    pub fn received(
        (resolved, exchange): (&Resolved, &Exchange),
        hooks: Option<&Hooks>,
        session: Session,
        lang: Lang,
    ) -> Self {
        let mut secrets = resolved.secrets.clone();
        secrets.extend(exchange.cookies());
        let mut answer = Incoming::read(resolved, exchange).map_err(|error| message(lang, &error));
        let last = hooks.and_then(|hooks| hooks.job.response.as_ref());
        if let (Ok(answer), Some(last)) = (&mut answer, last) {
            answer.body.clone_from(&last.body);
            answer.bytes.clone_from(&last.bytes);
        }
        if let Ok(answer) = &mut answer {
            let sent = || resolved.url.clone();
            answer.moved_to.get_or_insert_with(sent);
        }
        Self {
            answer: answer.map(Some),
            session,
            secrets: request::distinct(secrets),
        }
    }
}

/// Requêtes qu'un script a appelées, une à la fois : deux questions ne se croisent pas, et ce que l'une écrit, l'autre le lit.
#[derive(Default)]
pub(super) struct Calls {
    turn: tokio::sync::Mutex<()>,
    clock: Mutex<(Duration, Option<Instant>)>,
    pub learned: Mutex<Learned>,
}

/// Ce que la suite de l'envoi doit savoir des requêtes appelées et des cookies vus.
#[derive(Default)]
pub(super) struct Learned {
    pub changes: Vec<Change>,
    pub secrets: Vec<Secret>,
    /// Ceux des cookies, triés, qui sont aussi dans `secrets`.
    pub cookies: Vec<Secret>,
    /// Secrets changés au coffre.
    pub kept: Vec<Kept>,
}

/// Le temps d'une requête appelée. Abandonnée, elle rend aussi la main.
struct Playing<'c>(&'c Calls);

impl<'c> Playing<'c> {
    fn new(calls: &'c Calls) -> Self {
        hold(&calls.clock).1 = Some(Instant::now());
        Self(calls)
    }
}

impl Drop for Playing<'_> {
    fn drop(&mut self) {
        let mut clock = hold(&self.0.clock);
        if let Some(since) = clock.1.take() {
            clock.0 += since.elapsed();
        }
    }
}

impl Calls {
    pub fn waited(&self) -> Duration {
        let (past, since) = *hold(&self.clock);
        past + since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    pub fn into_learned(self) -> Learned {
        self.learned
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Fichier que nomme `bru.runRequest` ou `setNextRequest`, depuis la racine de la collection, avec ou sans `.yml`.
pub(crate) fn file_of(path: &str) -> Result<RelPath> {
    let path = path.trim_start_matches("./").trim_start_matches('/');
    let name = path.strip_suffix(".yml").unwrap_or(path);
    RelPath::new(&format!("{name}.yml"))
}

fn stem_of(file: &RelPath) -> &str {
    let file = file.as_str();
    file.strip_suffix(".yml").unwrap_or(file)
}

impl<C: Consent> Network<'_, C> {
    pub(super) async fn call(&self, path: &str, written: Vec<Change>) -> Ran {
        let _turn = self.calls.turn.lock().await;
        let errand = match self.errand(path, written) {
            Ok(errand) => errand,
            Err(error) => return Err(error).into(),
        };
        let before = errand.session.clone();
        let file = errand.file.clone();
        let played = {
            let _playing = Playing::new(&self.calls);
            self.outside.consent.play(errand).await
        };
        let mut changes = self.hooks.changes_between(&before, &played.session);
        let mut secrets = played.secrets;
        secrets.extend_from_slice(&played.session.known);
        let mut session = played.session;
        session.is_chosen = false;
        let rewritten = std::mem::take(&mut session.rewritten);
        {
            let mut own = hold(self.outside.session);
            session.rewritten = std::mem::take(&mut own.rewritten);
            *own = session;
        }
        {
            let mut learned = hold(&self.calls.learned);
            learned.changes.extend_from_slice(&changes);
            learned.secrets.extend_from_slice(&secrets);
        }
        // Après les variables que la requête appelée a écrites : le coffre l'emporte.
        changes.extend(self.learn_kept(rewritten));
        let answered = |answer: Option<_>| answer.map_or(Answered::Skipped, Answered::Response);
        Ran {
            answer: played.answer.map(answered).map_err(|problem| {
                let path = ("path", stem_of(&file).to_owned());
                Error::new(Code::ScriptCalled, [path, ("problem", problem)])
            }),
            changes,
            secrets,
        }
    }

    fn errand(&self, path: &str, written: Vec<Change>) -> Result<Errand> {
        let file = file_of(path)?;
        let runs = self.outside.runs.enter(&file)?;
        let is_chosen = self.has_seen_secret();
        let mut session = hold(self.outside.session).clone();
        session.is_chosen = is_chosen;
        session.rewritten.clear();
        // Le script choisit ce qu'il donne à cette requête et ce qu'il fera de sa réponse, sans que l'utilisateur le voie. Un cookie, une
        // session ou le réseau suffisent à rendre une réponse confidentielle : ce qu'il écrit ne part que vers un serveur accepté.
        session.saw_secret = true;
        session
            .known
            .extend_from_slice(&hold(&self.calls.learned).secrets);
        // Une appelée sans tout ce que les scripts ont écrit ferait autre chose que ce qu'ils demandent.
        if self.hooks.is_full || !self.hooks.add(&mut session, written) {
            return Err(Error::new(Code::ScriptSession, []));
        }
        Ok(Errand {
            file,
            session,
            runs,
        })
    }
}
