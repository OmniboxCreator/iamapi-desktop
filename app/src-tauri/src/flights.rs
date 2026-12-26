//! Envois et demandes de jeton en cours. La webview choisit leur identifiant, et peut les annuler avant que Rust ne le connaisse.
//!
//! Un identifiant refusé avant d'être parti se réemploie : après la question du coffre, la webview refait la même commande. Parti,
//! jamais : la même requête s'exécuterait deux fois.

use crate::api::{DocId, Failure, SendId};
use crate::shell::{Shell, hold};
use iamapi_core::vault::Secret;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

/// Annulés avant d'être connus : les deux commandes se sont croisées de peu, ou la première a été refusée.
const MAX_CANCELLED: usize = 100;

#[derive(Default)]
pub struct Flights(Mutex<Board>);

#[derive(Default)]
struct Board {
    flying: HashMap<SendId, Flight>,
    cancelled: VecDeque<SendId>,
    gone: HashSet<SendId>,
}

struct Flight {
    doc: DocId,
    stop: watch::Sender<bool>,
    /// Ouverte dans le navigateur, tant que l'accord de l'utilisateur est attendu. Elle porte de quoi répondre à sa place.
    address: Option<Secret>,
}

/// Un envoi en cours. L'abandonner le raye.
pub struct Ticket {
    shell: Arc<Shell>,
    pub id: SendId,
    stopped: watch::Receiver<bool>,
}

pub fn cancelled() -> Failure {
    Failure::ui("ui.cancelled")
}

impl Shell {
    pub(crate) fn board(self: &Arc<Self>, id: SendId, doc: &DocId) -> Result<Ticket, Failure> {
        let mut board = hold(&self.flights.0);
        if let Some(at) = board.cancelled.iter().position(|other| *other == id) {
            board.cancelled.remove(at);
            return Err(cancelled());
        }
        if board.gone.contains(&id) || board.flying.contains_key(&id) {
            return Err(Failure::internal("envoi déjà parti"));
        }
        let (stop, stopped) = watch::channel(false);
        let flight = Flight {
            doc: doc.clone(),
            stop,
            address: None,
        };
        board.flying.insert(id.clone(), flight);
        let shell = Arc::clone(self);
        Ok(Ticket { shell, id, stopped })
    }

    pub fn send_cancel(&self, send: SendId) -> Result<(), Failure> {
        let mut board = hold(&self.flights.0);
        if let Some(flight) = board.flying.get(&send) {
            flight.stop.send_replace(true);
        } else if !board.gone.contains(&send) {
            board.cancelled.push_back(send);
            if board.cancelled.len() > MAX_CANCELLED {
                board.cancelled.pop_front();
            }
        }
        Ok(())
    }

    /// Ce document se ferme : personne ne lira ce qu'il attend encore.
    pub(crate) fn stop_sends(&self, doc: &DocId) {
        self.stop_where(|flight| flight.doc == *doc);
    }

    /// L'application se ferme. N'attend pas qu'ils soient arrêtés.
    pub(crate) fn stop_all(&self) {
        self.stop_where(|_| true);
    }

    fn stop_where(&self, is_it: impl Fn(&Flight) -> bool) {
        let board = hold(&self.flights.0);
        for flight in board.flying.values().filter(|flight| is_it(flight)) {
            flight.stop.send_replace(true);
        }
    }

    /// Met au presse-papiers l'adresse ouverte dans le navigateur, sans qu'elle passe par la webview.
    pub fn authorization_copy(&self, send: SendId) -> Result<(), Failure> {
        let address = {
            let board = hold(&self.flights.0);
            let flight = board.flying.get(&send);
            flight.and_then(|flight| flight.address.clone())
        };
        let address = address.ok_or_else(cancelled)?;
        match self.host.copy(address.expose(), true) {
            true => Ok(()),
            false => Err(Failure::ui("ui.clipboard")),
        }
    }
}

impl Ticket {
    /// À appeler juste avant de contacter quelqu'un.
    pub fn depart(&self) -> Result<(), Failure> {
        let mut board = hold(&self.shell.flights.0);
        if self.is_stopped() {
            return Err(cancelled());
        }
        board.gone.insert(self.id.clone());
        Ok(())
    }

    /// Annulé, ou son document fermé.
    pub fn is_stopped(&self) -> bool {
        *self.stopped.borrow()
    }

    /// Abandonne `work` dès que l'envoi est annulé : ses connexions se ferment, et sa réponse incomplète s'efface.
    pub async fn or_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, Failure> {
        let mut stopped = self.stopped.clone();
        tokio::select! {
            biased;
            _ = stopped.wait_for(|is_stopped| *is_stopped) => Err(cancelled()),
            done = work => Ok(done),
        }
    }

    /// Adresse que le navigateur montre. `None` : l'accord n'est plus attendu.
    pub fn browsing(&self, address: Option<&str>) {
        let mut board = hold(&self.shell.flights.0);
        if let Some(flight) = board.flying.get_mut(&self.id) {
            flight.address = address.map(Secret::new);
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        hold(&self.shell.flights.0).flying.remove(&self.id);
    }
}
