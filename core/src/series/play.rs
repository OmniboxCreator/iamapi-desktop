//! Le moteur : quelle requête joue ensuite, dans quelle file, et jusqu'où.
//!
//! Aucune tâche n'est lancée : les files avancent dans le futur de [`play`]. Fini ou abandonné, il n'en reste rien.

use super::{Entry, Flow, Item, MAX_JUMPS, MAX_LANES, Next, Outcome, Plan, Report, Stop, Turn};
use crate::error::{Code, Error, Result};
use crate::run::file_of;
use crate::vault::MASK;
use std::collections::{BTreeMap, BTreeSet};
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime};
use tokio_util::sync::CancellationToken;

/// Requêtes des itérations jamais commencées que liste un bilan, au plus : arrêtée tôt, une série de 10 000 itérations d'un gros dossier en
/// laisse des millions. [`Report::unlisted`] compte les autres.
const MAX_NOT_RUN: usize = 100_000;

/// Ce que l'application ou la commande apporte : envoyer une requête, avec ses accords, et montrer où l'on en est.
pub trait Player: Sync {
    /// Cookies et variables d'une file.
    type Lane: Send;

    /// À neuf : ni cookies, ni variables.
    fn lane(&self) -> Self::Lane;

    /// Jamais d'erreur : un échec est une [`Entry`]. L'abandonner arrête l'envoi.
    ///
    /// Pour chaque requête, même sans script (`series/whole.rs` en est un exemple) :
    /// 1. [`crate::run::Session::begin`] sur la session de la file, puis [`crate::run::Context::resume`] ;
    /// 2. un [`crate::run::Runs`] neuf : il garde la suite demandée, et rejouerait celle de la requête d'avant ;
    /// 3. `turn` dans [`crate::run::Outside`], pour cette requête et pour celles que ses scripts appellent ;
    /// 4. à la fin, même en échec : reprendre la session prêtée par `Outside::session`, et `Runs::flow`.
    fn play(
        &self,
        lane: &mut Self::Lane,
        item: &Item,
        turn: &Turn,
    ) -> impl Future<Output = Played> + Send;

    /// Dès qu'une requête est finie, dans n'importe quel ordre entre files. À la fin d'une série arrêtée, aussi ce que les itérations
    /// commencées n'ont pas joué. Les itérations jamais commencées ne sont que dans le bilan.
    fn tell(&self, entry: &Entry);

    /// Ce que le moteur refuse de lui-même, dans la langue de l'utilisateur, et masqué : un script a pu y mettre un secret.
    fn text(&self, error: &Error) -> String;
}

/// Ce qu'a donné une requête.
pub struct Played {
    pub entry: Entry,
    /// Voir [`crate::run::Runs::flow`].
    pub flow: Flow,
    /// Un accord a manqué : toute la série s'arrête. Déjà masqué.
    pub refusal: Option<String>,
}

/// Joue le plan jusqu'au bout, ou jusqu'à ce qui l'arrête. `stop` : l'utilisateur renonce, ce qui est en vol est abandonné. Tout autre
/// arrêt laisse finir les requêtes en vol des autres files.
///
/// [`Report::environment`] reste à écrire par l'appelant : le plan ne le dit pas.
pub async fn play<P: Player>(
    plan: &Plan,
    player: &P,
    stop: impl Future<Output = ()> + Send,
) -> Report {
    let (started_at, clock) = (SystemTime::now(), Instant::now());
    let iterations = match plan.rows.len() {
        0 => plan.iterations,
        rows => rows,
    };
    let series = Series {
        plan,
        player,
        iterations,
        halted: CancellationToken::new(),
        state: Mutex::default(),
    };
    let lanes = plan.lanes.clamp(1, MAX_LANES).min(iterations);
    let lanes = (0..lanes).map(|_| Box::pin(series.lane())).collect();
    tokio::select! {
        biased;
        () = stop => series.halt(Stop::Cancelled),
        () = all(lanes) => {}
    }
    series.report(started_at, clock)
}

/// Mène ces files de front, jusqu'à la fin de la dernière.
async fn all<F: Future<Output = ()>>(mut lanes: Vec<Pin<Box<F>>>) {
    poll_fn(|cx| {
        lanes.retain_mut(|lane| lane.as_mut().poll(cx).is_pending());
        match lanes.is_empty() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    })
    .await;
}

struct Series<'s, P> {
    plan: &'s Plan,
    player: &'s P,
    iterations: usize,
    /// Plus rien ne commence.
    halted: CancellationToken,
    state: Mutex<State>,
}

/// Hors des files : un arrêt les abandonne, et le bilan dit quand même où chacune en était.
#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    stop: Option<Stop>,
    /// Itérations commencées, finies ou non.
    begun: usize,
    /// Files dans leur délai, avant d'en commencer une autre.
    waiting: usize,
    open: BTreeMap<usize, Open>,
}

/// Une itération commencée, pas finie.
#[derive(Default)]
struct Open {
    /// Rang de la requête en vol, sinon de la prochaine.
    at: usize,
    is_flying: bool,
    played: BTreeSet<usize>,
}

impl<P: Player> Series<'_, P> {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// La première raison reste : les suivantes n'en sont que la suite. Sauf celles qui disent plus qu'elle : l'arrêt demandé par un script
    /// est une réussite, et l'utilisateur qui renonce coupe ce que les deux autres auraient laissé finir.
    fn halt(&self, stop: Stop) {
        let mut state = self.state();
        let is_news = matches!(
            (&state.stop, &stop),
            (None, _)
                | (Some(Stop::Script), Stop::Refused(_))
                | (Some(Stop::Script | Stop::Bail), Stop::Cancelled)
        );
        if is_news {
            state.stop = Some(stop);
        }
        drop(state);
        self.halted.cancel();
    }

    /// Une itération après l'autre. Seule, la file garde son état de l'une à l'autre.
    async fn lane(&self) {
        let mut kept = None;
        let mut next = self.begin();
        while let Some(iteration) = next {
            let mut lane = kept.take().unwrap_or_else(|| self.player.lane());
            self.iterate(&mut lane, iteration).await;
            kept = (self.plan.lanes <= 1).then_some(lane);
            next = self.follow().await;
        }
    }

    /// L'itération d'après, une fois le délai passé. Elle ne commence qu'ensuite : un arrêt d'ici là la laisse entière. Aucun délai si les
    /// files qui attendent déjà joueront tout ce qui reste.
    async fn follow(&self) -> Option<usize> {
        {
            let mut state = self.state();
            if state.begun + state.waiting >= self.iterations {
                return None;
            }
            state.waiting += 1;
        }
        self.wait().await;
        self.state().waiting -= 1;
        self.begin()
    }

    fn begin(&self) -> Option<usize> {
        let mut state = self.state();
        let iteration = state.begun;
        if self.halted.is_cancelled() || iteration == self.iterations {
            return None;
        }
        state.begun += 1;
        state.open.insert(iteration, Open::default());
        Some(iteration)
    }

    async fn iterate(&self, lane: &mut P::Lane, iteration: usize) {
        let row = self.plan.rows.get(iteration);
        let turn = Turn {
            iteration,
            iterations: self.iterations,
            row: row.cloned().unwrap_or_default(),
        };
        let (mut at, mut jumps) = (0, 0);
        let mut is_first = true;
        while let Some(item) = self.plan.items.get(at) {
            if !std::mem::take(&mut is_first) {
                self.wait().await;
            }
            if self.halted.is_cancelled() {
                return;
            }
            self.mark(iteration, |open| open.is_flying = true);
            let played = self.player.play(lane, item, &turn).await;
            at = self.settle(played, (iteration, at), &mut jumps);
        }
        self.state().open.remove(&iteration);
    }

    fn mark(&self, iteration: usize, change: impl FnOnce(&mut Open)) {
        self.state().open.entry(iteration).and_modify(change);
    }

    /// Entre deux requêtes d'une file. Rend toujours la main, pour qu'un arrêt se voie ; un arrêt écourte le délai. Une série sans requête
    /// n'a rien à espacer.
    async fn wait(&self) {
        tokio::task::yield_now().await;
        if !self.plan.delay.is_zero() && !self.plan.items.is_empty() {
            let _ = tokio::time::timeout(self.plan.delay, self.halted.cancelled()).await;
        }
    }

    /// Range une requête finie, et rend le rang de la suivante.
    fn settle(&self, played: Played, (iteration, at): (usize, usize), jumps: &mut usize) -> usize {
        let Played {
            mut entry,
            flow,
            refusal,
        } = played;
        entry.iteration = iteration;
        self.player.tell(&entry);
        let is_failure = entry.outcome == Outcome::Failed && self.plan.bail;
        let next = self.next(&flow, at, jumps);
        let lost = next.as_ref().err().map(|error| self.player.text(error));
        let next = next.unwrap_or(at + 1);
        self.state().entries.push(entry);
        self.mark(iteration, |open| {
            open.played.insert(at);
            (open.at, open.is_flying) = (next, false);
        });
        let stop = refusal
            .map(Stop::Refused)
            .or(is_failure.then_some(Stop::Bail))
            .or(flow.stop.then_some(Stop::Script))
            .or(lost.map(Stop::Refused));
        if let Some(stop) = stop {
            self.halt(stop);
        }
        next
    }

    fn next(&self, flow: &Flow, at: usize, jumps: &mut usize) -> Result<usize> {
        let name = match &flow.next {
            None => return Ok(at + 1),
            Some(Next::End) => return Ok(self.plan.items.len()),
            Some(Next::Request(name)) => name,
        };
        *jumps += 1;
        if *jumps > MAX_JUMPS {
            let max = [("max", MAX_JUMPS.to_string())];
            return Err(Error::new(Code::SeriesJumps, max));
        }
        let file = file_of(name).ok();
        let by_path = self.find(at, |item| Some(&item.path) == file.as_ref());
        let found = by_path.or_else(|| self.find(at, |item| item.name == *name));
        let cited = match flow.is_hidden {
            true => MASK.to_owned(),
            false => crate::script::cited(name),
        };
        let absent = || Error::new(Code::SeriesStep, [("name", cited)]);
        found.ok_or_else(absent)
    }

    /// La première après celle qui joue, sinon la première.
    fn find(&self, at: usize, is_it: impl Fn(&Item) -> bool) -> Option<usize> {
        let items = &self.plan.items;
        let mut ranks = (at + 1..items.len()).chain(0..=at);
        ranks.find(|rank| items.get(*rank).is_some_and(&is_it))
    }

    fn report(self, started_at: SystemTime, clock: Instant) -> Report {
        let mut entries = std::mem::take(&mut self.state().entries);
        let stop = self.state().stop.take();
        let mut unlisted = 0;
        if stop.is_some() {
            let left = self.left();
            left.iter().for_each(|entry| self.player.tell(entry));
            entries.extend(left);
            let others = (self.state().begun..self.iterations).flat_map(|iteration| {
                let items = self.plan.items.iter();
                items.map(move |item| unplayed(item, iteration, None))
            });
            let listed = entries.len();
            entries.extend(others.take(MAX_NOT_RUN));
            let count = (self.iterations - self.state().begun) * self.plan.items.len();
            unlisted = count - (entries.len() - listed);
        }
        // Stable : dans une itération, l'ordre où elles ont joué.
        entries.sort_by_key(|entry| entry.iteration);
        Report {
            name: self.plan.name.clone(),
            environment: None,
            started_at,
            duration: clock.elapsed(),
            iterations: self.iterations,
            entries,
            unlisted,
            stop,
        }
    }

    /// Ce que l'arrêt a empêché dans les itérations commencées. Sauter une requête, ou finir l'itération plus tôt, était la volonté d'un
    /// script : elle n'y est pas.
    fn left(&self) -> Vec<Entry> {
        let open = std::mem::take(&mut self.state().open);
        let left = open.into_iter().flat_map(|(iteration, open)| {
            let items = self.plan.items.iter().enumerate().skip(open.at);
            items.filter_map(move |(rank, item)| {
                let is_cut = open.is_flying && rank == open.at;
                if !is_cut && open.played.contains(&rank) {
                    return None;
                }
                let cut = is_cut.then(|| Error::new(Code::SeriesCut, []));
                let error = cut.map(|error| self.player.text(&error));
                Some(unplayed(item, iteration, error))
            })
        });
        left.collect()
    }
}

fn unplayed(item: &Item, iteration: usize, error: Option<String>) -> Entry {
    Entry {
        path: item.path.to_string(),
        name: item.name.clone(),
        iteration,
        outcome: Outcome::NotRun,
        method: item.method.clone(),
        address: String::new(),
        status: None,
        duration: Duration::ZERO,
        size: 0,
        checks: Vec::new(),
        error,
        details: None,
    }
}

#[cfg(test)]
mod tests;
