//! Ce que les fonctions offertes au script se partagent : variables, attentes, journal, et le passage vers le parent.

use super::super::report::{protocol, too_large, too_many_tests};
use super::super::wire::{Answer, FROM_CHILD, FromChild, Reply, Task, Thrown, Written};
use super::super::{Cookie, CookieCall, Level, MAX_JOURNAL, MAX_LINES, MAX_PENDING, Outgoing};
use super::engine::thrown;
use super::variables::Variables;
use super::{Event, Link};
use crate::error::{Code, Error};
use crate::i18n::{Lang, message};
use rquickjs::{Ctx, Exception, Persistent, Result, Value};
use std::cell::{Cell, RefCell, RefMut};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Une journée : au-delà, l'horloge pourrait déborder.
const MAX_SLEEP: f64 = 86_400_000.0;
/// Promesses rejetées dont on garde la trace.
const MAX_REJECTIONS: usize = 100;

pub(super) struct Bridge {
    run: u32,
    pub task: Task,
    link: Rc<Link>,
    lang: Lang,
    variables: RefCell<Variables>,
    waits: RefCell<Waits>,
    /// Lignes et octets déjà envoyés au journal.
    told: Cell<(usize, usize)>,
    /// Tests commencés, et ceux d'entre eux qui ne sont pas finis.
    tests: Cell<(usize, usize)>,
    /// Octets de leurs noms.
    names: Cell<usize>,
    /// Un test au moins a été refusé.
    pub has_refused_test: Cell<bool>,
    pub locale: RefCell<Option<String>>,
}

#[derive(Default)]
struct Waits {
    last: u32,
    timers: BinaryHeap<Reverse<(Instant, u32)>>,
    /// Envois sans réponse, et leur taille.
    sends: HashMap<u32, usize>,
}

impl Bridge {
    pub fn new(run: u32, mut task: Task, link: Rc<Link>) -> Self {
        Self {
            run,
            lang: task.lang(),
            variables: RefCell::new(Variables::new(std::mem::take(&mut task.variables))),
            task,
            link,
            waits: RefCell::default(),
            told: Cell::default(),
            tests: Cell::default(),
            names: Cell::default(),
            has_refused_test: Cell::default(),
            locale: RefCell::default(),
        }
    }

    pub fn variables(&self) -> RefMut<'_, Variables> {
        self.variables.borrow_mut()
    }

    pub fn changes(&self) -> Vec<Written> {
        self.variables().changes()
    }

    /// Exception dont le message est le texte de cette erreur, dans la langue du script.
    pub fn refuse(&self, ctx: &Ctx<'_>, error: &Error) -> rquickjs::Error {
        Exception::throw_message(ctx, &message(self.lang, error))
    }

    /// Ce qui dépasse la limite n'est pas envoyé, sauf la première ligne de trop, qui le dit au parent.
    pub fn log(&self, level: Level, mut text: String) {
        let (lines, bytes) = self.told.get();
        if lines > MAX_LINES || bytes > MAX_JOURNAL {
            return;
        }
        // Jamais ramenée dans la limite : le parent la garderait, coupée.
        text.truncate(text.ceil_char_boundary(MAX_JOURNAL + 1));
        self.told.set((lines + 1, bytes + text.len()));
        self.link.tell(self.run, &FromChild::Log { level, text });
    }

    /// Un test qui ne serait pas rapporté passerait pour absent : au-delà de la limite, `test` est refusé, et le script a échoué, même s'il
    /// étouffe ce refus.
    pub fn begin_test(&self, ctx: &Ctx<'_>, name: String) -> Result<usize> {
        let (begun, running) = self.tests.get();
        let names = self.names.get() + name.len();
        if begun >= MAX_LINES || names > MAX_JOURNAL {
            self.has_refused_test.set(true);
            return Err(self.refuse(ctx, &too_many_tests()));
        }
        self.names.set(names);
        self.link.tell(self.run, &FromChild::Test { name });
        self.tests.set((begun + 1, running + 1));
        Ok(begun)
    }

    pub fn end_test(&self, rank: usize, failure: Option<Thrown>) {
        let (begun, running) = self.tests.get();
        self.tests.set((begun, running.saturating_sub(1)));
        self.link
            .tell(self.run, &FromChild::Verdict { rank, failure });
    }

    pub fn has_running_tests(&self) -> bool {
        self.tests.get().1 > 0
    }

    /// Numéro d'une nouvelle attente. Le refus est immédiat : un moteur occupé par une boucle n'en termine aucune.
    fn open(&self, ctx: &Ctx<'_>) -> Result<u32> {
        let waits = &mut *self.waits.borrow_mut();
        if waits.timers.len() + waits.sends.len() >= MAX_PENDING {
            let max = ("max", MAX_PENDING.to_string());
            return Err(self.refuse(ctx, &Error::new(Code::ScriptPending, [max])));
        }
        waits.last += 1;
        Ok(waits.last)
    }

    pub fn sleep(&self, ctx: &Ctx<'_>, ms: f64) -> Result<u32> {
        let id = self.open(ctx)?;
        // Un nombre négatif ou NaN vaut zéro.
        let ms = if ms > 0.0 { ms.min(MAX_SLEEP) } else { 0.0 };
        let at = Instant::now() + Duration::from_secs_f64(ms / 1000.0);
        self.waits.borrow_mut().timers.push(Reverse((at, id)));
        Ok(id)
    }

    /// L'échéance `id` ne viendra plus : personne ne l'attend.
    pub fn cancel(&self, id: u32) {
        let mut waits = self.waits.borrow_mut();
        waits.timers.retain(|Reverse((_, one))| *one != id);
    }

    pub fn send(&self, ctx: &Ctx<'_>, request: Outgoing) -> Result<u32> {
        self.enqueue(ctx, request.size(), |id| FromChild::Send { id, request })
    }

    pub fn run_request(&self, ctx: &Ctx<'_>, path: String) -> Result<u32> {
        let written = self.changes();
        let size = path.len() + written.iter().map(Written::size).sum::<usize>();
        self.enqueue(ctx, size, |id| FromChild::RunRequest { id, path, written })
    }

    fn enqueue(
        &self,
        ctx: &Ctx<'_>,
        size: usize,
        message: impl FnOnce(u32) -> FromChild,
    ) -> Result<u32> {
        let id = self.open(ctx)?;
        self.check_room(ctx, size)?;
        self.tell(ctx, &message(id))?;
        self.waits.borrow_mut().sends.insert(id, size);
        Ok(id)
    }

    fn check_room(&self, ctx: &Ctx<'_>, size: usize) -> Result<()> {
        let pending: usize = self.waits.borrow().sends.values().sum();
        match pending + size <= FROM_CHILD {
            true => Ok(()),
            false => Err(self.refuse(ctx, &too_large())),
        }
    }

    fn tell(&self, ctx: &Ctx<'_>, message: &FromChild) -> Result<()> {
        match self.link.tell(self.run, message) {
            true => Ok(()),
            false => Err(self.refuse(ctx, &too_large())),
        }
    }

    /// Module de la collection, attendu sans rendre la main au script : `require` est synchrone.
    pub fn module(&self, ctx: &Ctx<'_>, from: String, name: String) -> Result<(String, String)> {
        let id = self.open(ctx)?;
        match self.ask(ctx, id, &FromChild::Module { id, from, name })? {
            Reply::Module { path, text } => Ok((path, text)),
            _ => Err(self.refuse(ctx, &protocol())),
        }
    }

    /// Le bocal, attendu de même : une lecture est synchrone chez Bruno, et ce qui vient d'être écrit s'y voit aussitôt.
    pub fn cookies(&self, ctx: &Ctx<'_>, call: CookieCall) -> Result<Vec<Cookie>> {
        let id = self.open(ctx)?;
        self.check_room(ctx, call.size())?;
        match self.ask(ctx, id, &FromChild::Cookies { id, call })? {
            Reply::Cookies(cookies) => Ok(cookies),
            _ => Err(self.refuse(ctx, &protocol())),
        }
    }

    /// Le secret est rangé quand cette fonction rend la main, et se lit aussitôt.
    pub fn keep(&self, ctx: &Ctx<'_>, name: String, value: Option<String>) -> Result<()> {
        let id = self.open(ctx)?;
        self.check_room(ctx, name.len() + value.as_ref().map_or(0, String::len))?;
        match self.ask(ctx, id, &FromChild::Keep { id, name, value })? {
            Reply::Kept => Ok(()),
            _ => Err(self.refuse(ctx, &protocol())),
        }
    }

    /// Réponse à cette demande, attendue sur place. Un refus devient une exception.
    fn ask(&self, ctx: &Ctx<'_>, id: u32, question: &FromChild) -> Result<Reply> {
        self.tell(ctx, question)?;
        let Some(answer) = self.link.answer(self.run, id) else {
            return Err(self.refuse(ctx, &protocol()));
        };
        self.variables().receive(answer.variables);
        match answer.reply {
            Reply::Refused { text, .. } => Err(Exception::throw_message(ctx, &text)),
            reply => Ok(reply),
        }
    }

    /// Prochaine attente finie ; sans réponse, c'est une échéance. `None` : il n'y en a plus, ou le parent est parti.
    pub fn next(&self) -> Option<(u32, Option<Reply>)> {
        loop {
            let due = {
                let waits = self.waits.borrow();
                let due = waits.timers.peek().map(|Reverse((at, _))| *at);
                if due.is_none() && waits.sends.is_empty() {
                    return None;
                }
                due
            };
            let event = self.link.wait(self.run, due);
            let waits = &mut *self.waits.borrow_mut();
            match event {
                Event::Gone => return None,
                Event::Due => {
                    let Reverse((_, id)) = waits.timers.pop()?;
                    return Some((id, None));
                }
                Event::Answer(answer) if waits.sends.remove(&answer.id).is_some() => {
                    let Answer {
                        id,
                        reply,
                        variables,
                    } = answer;
                    self.variables().receive(variables);
                    return Some((id, Some(reply)));
                }
                Event::Answer(..) => {}
            }
        }
    }
}

/// Promesses rejetées sans personne pour les attendre, à cet instant.
#[derive(Default)]
pub(super) struct Rejections(RefCell<Vec<(Persistent<Value<'static>>, Thrown)>>);

impl Rejections {
    /// Appelée par QuickJS à chaque rejet, puis de nouveau si quelqu'un s'y intéresse enfin.
    pub fn track<'js>(
        &self,
        ctx: &Ctx<'js>,
        promise: Value<'js>,
        reason: &Value<'js>,
        is_handled: bool,
    ) {
        if is_handled {
            self.0
                .borrow_mut()
                .retain(|(one, _)| !is_same(ctx, one, &promise));
        } else if self.0.borrow().len() < MAX_REJECTIONS {
            // Lire la raison peut rejeter une autre promesse : rien n'est emprunté pendant ce temps.
            let reason = thrown(reason);
            let promise = Persistent::save(ctx, promise);
            self.0.borrow_mut().push((promise, reason));
        }
    }

    /// Toutes, sauf la promesse du script lui-même, dont l'échec est rapporté autrement.
    pub fn take<'js>(&self, ctx: &Ctx<'js>, script: Option<Value<'js>>) -> Vec<Thrown> {
        let mut all = self.0.take();
        if let Some(script) = script {
            all.retain(|(one, _)| !is_same(ctx, one, &script));
        }
        all.into_iter().map(|(_, reason)| reason).collect()
    }
}

fn is_same<'js>(ctx: &Ctx<'js>, one: &Persistent<Value<'static>>, other: &Value<'js>) -> bool {
    let one = one.clone().restore(ctx);
    one.is_ok_and(|one| one.strict_eq(other))
}
