//! Côté enfant : un fil lit les messages du parent, un autre joue les scripts.

mod bridge;
mod engine;
mod jwt;
mod library;
mod limits;
mod natives;
mod pac;
mod variables;

pub(super) use engine::{MODULE_HEAD, SCRIPT_HEAD};

use super::wire::{self, FromChild, Numbered, Reply, ToChild};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::process::exit;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Instant;

/// Seul argument de l'enfant. Rien d'autre n'y passe : la ligne de commande d'un processus se lit de l'extérieur.
pub(super) const ARGUMENT: &str = "--iamapi-script-child";

/// Bien au-dessus de celle accordée à JavaScript : les fonctions C du moteur la débordent un peu.
const THREAD_STACK: usize = 8 << 20;

/// À appeler tout au début de `main`. Si ce processus est un enfant de [`super::Runner`], joue ses scripts et ne revient pas.
pub fn serve_if_child() {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_none_or(|first| first != ARGUMENT) {
        return;
    }
    if limits::apply().is_err() {
        exit(1);
    }
    let (sender, inbox) = channel();
    let reader = move || {
        listen(&mut io::stdin().lock(), &sender);
        // Le parent est parti ou nous abandonne. Le script, lui, peut être dans une fonction sans fin.
        exit(0);
    };
    let engine = move || serve(inbox, Box::new(io::stdout()));
    let engine = thread::Builder::new()
        .stack_size(THREAD_STACK)
        .spawn(engine);
    let started = engine.and_then(|engine| {
        thread::Builder::new().spawn(reader)?;
        Ok(engine)
    });
    let ended = started.is_ok_and(|engine| engine.join().is_ok());
    exit(i32::from(!ended))
}

pub(super) fn listen(input: &mut impl Read, sender: &Sender<Numbered<ToChild>>) {
    while let Ok(message) = wire::read(input) {
        if sender.send(message).is_err() {
            return;
        }
    }
}

/// Joue chaque script reçu, dans un moteur neuf, jusqu'au départ du parent.
pub(super) fn serve(inbox: Receiver<Numbered<ToChild>>, out: Box<dyn Write>) {
    let link = Rc::new(Link {
        inbox,
        out: RefCell::new(out),
        early: RefCell::default(),
    });
    let libraries = Rc::default();
    let mut chooser = None;
    while let Ok(Numbered { run, message }) = link.inbox.recv() {
        match message {
            ToChild::Run(task) => {
                link.early.borrow_mut().clear();
                engine::run(run, *task, &link, &libraries);
            }
            ToChild::Choose(question) => {
                pac::answer(run, *question, &link, &libraries, &mut chooser);
            }
            // Une réponse à un script terminé n'intéresse plus personne.
            ToChild::Answer { .. } => {}
        }
    }
}

/// Seul passage vers le parent.
struct Link {
    inbox: Receiver<Numbered<ToChild>>,
    out: RefCell<Box<dyn Write>>,
    /// Réponses arrivées pendant l'attente d'une autre.
    early: RefCell<VecDeque<(u32, Reply)>>,
}

enum Event {
    Answer(u32, Reply),
    /// L'heure demandée est venue.
    Due,
    /// Le parent est parti.
    Gone,
}

impl Link {
    /// `false` : trop long, ou parent parti.
    fn tell(&self, run: u32, message: &FromChild) -> bool {
        let frame = wire::encode(run, message, wire::FROM_CHILD);
        frame.is_some_and(|frame| wire::write(&mut *self.out.borrow_mut(), &frame).is_ok())
    }

    /// Réponse à la demande `wanted` ; celles qui arrivent avant elle attendent leur tour. `None` : parent parti.
    fn answer(&self, run: u32, wanted: u32) -> Option<Reply> {
        loop {
            let Numbered { run: to, message } = self.inbox.recv().ok()?;
            match message {
                ToChild::Answer { id, reply } if to == run => {
                    if id == wanted {
                        return Some(reply);
                    }
                    self.early.borrow_mut().push_back((id, reply));
                }
                _ => {}
            }
        }
    }

    /// Prochaine réponse au script `run`, ou l'heure `due`.
    fn wait(&self, run: u32, due: Option<Instant>) -> Event {
        if let Some((id, reply)) = self.early.borrow_mut().pop_front() {
            return Event::Answer(id, reply);
        }
        loop {
            let received = match due {
                None => self
                    .inbox
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
                Some(due) => {
                    let left = due.saturating_duration_since(Instant::now());
                    self.inbox.recv_timeout(left)
                }
            };
            match received {
                Err(RecvTimeoutError::Timeout) => return Event::Due,
                Err(RecvTimeoutError::Disconnected) => return Event::Gone,
                Ok(Numbered { run: to, message }) if to == run => {
                    if let ToChild::Answer { id, reply } = message {
                        return Event::Answer(id, reply);
                    }
                }
                Ok(_) => {}
            }
        }
    }
}
