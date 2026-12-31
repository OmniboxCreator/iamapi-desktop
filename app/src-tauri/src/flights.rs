//! Envois et demandes de jeton en cours. La webview choisit leur identifiant, et peut les annuler avant que Rust ne le connaisse.
//!
//! Un identifiant refusé avant d'être parti se réemploie : après la question du coffre, la webview refait la même commande. Parti,
//! jamais : la même requête s'exécuterait deux fois.

use crate::api::{AppEvent, DocId, Failure, SendId};
use crate::shell::{Shell, hold};
use iamapi_core::store::RelPath as StorePath;
use iamapi_core::vault::Secret;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::sync::{oneshot, watch};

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
    /// Réponse attendue de la webview. Voir [`Ticket::ask`].
    asking: Option<oneshot::Sender<Option<Vec<String>>>>,
}

/// Un envoi en cours. L'abandonner le raye.
pub struct Ticket {
    shell: Arc<Shell>,
    pub id: SendId,
    stopped: watch::Receiver<bool>,
    /// Celui d'une requête qu'un script de cet envoi appelle : l'envoi continue après elle.
    pub is_called: bool,
}

/// Abandonné, il arrête la requête appelée.
pub struct Leash(watch::Sender<bool>);

impl Drop for Leash {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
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
            asking: None,
        };
        board.flying.insert(id.clone(), flight);
        let shell = Arc::clone(self);
        Ok(Ticket {
            shell,
            id,
            stopped,
            is_called: false,
        })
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

    /// Réponse à `sendQuestion`. `None` : l'utilisateur renonce à tout l'envoi. Trop tard, elle ne sert à personne.
    pub fn send_answer(&self, send: SendId, values: Option<Vec<String>>) -> Result<(), Failure> {
        let mut board = hold(&self.flights.0);
        let flight = board.flying.get_mut(&send);
        if let Some(asking) = flight.and_then(|flight| flight.asking.take()) {
            let _ = asking.send(values);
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
    /// Pour une requête appelée. L'annulation de l'envoi doit abandonner la laisse.
    pub fn called(&self) -> (Self, Leash) {
        let (stop, stopped) = watch::channel(false);
        let ticket = Self {
            shell: Arc::clone(&self.shell),
            id: self.id.clone(),
            stopped,
            is_called: true,
        };
        (ticket, Leash(stop))
    }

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

    /// Demande une valeur pour chacun de ces noms, que cite la requête appelée `path`. Attend l'utilisateur.
    pub async fn ask(&self, path: &StorePath, names: &[String]) -> Result<Vec<String>, Failure> {
        let (asking, answer) = oneshot::channel();
        {
            let mut board = hold(&self.shell.flights.0);
            let flight = board.flying.get_mut(&self.id).ok_or_else(cancelled)?;
            flight.asking = Some(asking);
        }
        let path = path.as_str();
        self.shell.emit(AppEvent::SendQuestion {
            send: self.id.clone(),
            request: path.strip_suffix(".yml").unwrap_or(path).to_owned(),
            names: names.to_vec(),
        });
        let values = self.or_stopped(answer).await?.ok().flatten();
        let values = values.filter(|values| values.len() == names.len());
        values.ok_or_else(cancelled)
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
        if !self.is_called {
            hold(&self.shell.flights.0).flying.remove(&self.id);
        }
    }
}
