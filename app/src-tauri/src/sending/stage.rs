//! Place d'une requête dans une série, et ce que toutes ses files partagent : chaque question s'y pose une fois, l'une après l'autre.

use super::called::{Journey, is_refusal};
use crate::api::*;
use crate::collections::Space;
use crate::flights::{Ticket, cancelled};
use crate::shell::hold;
use crate::shown::MASK;
use iamapi_core::cookies::Jar;
use iamapi_core::net::origin_of;
use iamapi_core::series::Turn;
use iamapi_core::store::RelPath as StorePath;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tokio::sync::{Mutex as Gate, mpsc};

/// La même pour les requêtes que ses scripts appellent.
#[derive(Clone)]
pub struct Stage {
    pub series: Arc<Shared>,
    /// Cookies de la file.
    pub jar: Arc<Jar>,
    pub turn: Arc<Turn>,
    /// Ce que montrait l'écran au départ : les scripts jouent, ou non.
    pub has_scripts: bool,
    /// Son écriture, telle que ses fichiers la disaient quand la question du départ l'a citée. Jamais pour une requête appelée.
    pub cited: Option<Write>,
    /// Tenu tant qu'un fil travaille pour elle : la série ne rend son bilan qu'ensuite.
    #[expect(dead_code, reason = "sa fin")]
    pub flying: mpsc::Sender<()>,
}

#[derive(Default)]
pub struct Shared {
    /// Une question à la fois.
    pub turn: Arc<Gate<()>>,
    /// Une demande de jeton à la fois : les autres files attendent le même, au lieu d'ouvrir chacune le navigateur.
    pub authorizing: Gate<()>,
    /// Le premier refus : plus rien ne se demande ensuite.
    refusal: Mutex<Option<Failure>>,
    /// Valeurs `{{?…}}` déjà données.
    answers: Mutex<HashMap<String, String>>,
    /// Serveurs où l'utilisateur a accepté une écriture que la question du départ ne citait pas.
    writes: Mutex<HashSet<String>>,
    /// L'arbre a déjà été relu pour une requête qui n'y était pas : mille disparues ne le relisent pas mille fois.
    pub is_reread: AtomicBool,
}

impl Journey {
    pub fn jar<'j>(&'j self, space: &'j Space) -> &'j Jar {
        self.stage.as_ref().map_or(&space.jar, |stage| &stage.jar)
    }

    /// Ce que vaut un refus : dans une série, renoncer à une question ne se confond pas avec l'arrêter.
    pub fn declined(&self) -> Failure {
        match self.stage {
            Some(_) => Failure::ui(DECLINED),
            None => cancelled(),
        }
    }
}

pub const DECLINED: &str = "ui.series.declined";

/// `work` peut poser des questions. Dans une série, une file à la fois, et plus aucune après un refus.
pub fn in_turn<T>(
    stage: Option<&Stage>,
    ticket: &Ticket,
    work: impl FnOnce() -> Result<T, Failure>,
) -> Result<T, Failure> {
    let Some(Stage { series, .. }) = stage else {
        return work();
    };
    let _turn = series.turn.blocking_lock();
    series.check(ticket)?;
    work().map_err(|failure| {
        let failure = match failure == cancelled() && !ticket.is_stopped() {
            true => Failure::ui(DECLINED),
            false => failure,
        };
        if is_refusal(&failure.code) && !ticket.is_stopped() {
            series.refuse(&failure);
        }
        failure
    })
}

impl Shared {
    /// Refusée par une autre file, celle-ci n'y est pour rien : pas encore partie, elle n'aura pas joué.
    fn check(&self, ticket: &Ticket) -> Result<(), Failure> {
        match ticket.is_stopped() || self.refusal().is_some() {
            true => Err(cancelled()),
            false => Ok(()),
        }
    }

    pub fn refusal(&self) -> Option<Failure> {
        hold(&self.refusal).clone()
    }

    pub fn refuse(&self, failure: &Failure) {
        hold(&self.refusal).get_or_insert_with(|| failure.clone());
    }

    /// Valeurs de ces `{{?…}}`. Chaque nom se demande une fois pour toute la série.
    pub async fn answers(
        &self,
        ticket: &Ticket,
        path: &StorePath,
        names: &[String],
    ) -> Result<Vec<String>, Failure> {
        let _turn = self.turn.lock().await;
        let mut new = names.to_vec();
        new.retain(|name| !hold(&self.answers).contains_key(name));
        if !new.is_empty() {
            self.check(ticket)?;
            let given = ticket.ask(path, &new).await;
            // Un script interrompu, lui, ne renonce à rien pour les autres.
            let given = given.inspect_err(|failure| {
                if !ticket.is_stopped() {
                    self.refuse(failure);
                }
            })?;
            hold(&self.answers).extend(new.into_iter().zip(given));
        }
        let known = hold(&self.answers);
        Ok(names
            .iter()
            .filter_map(|name| known.get(name).cloned())
            .collect())
    }

    /// Cette écriture a déjà son accord : par la question du départ, `cited`, ou pour son serveur.
    pub fn covers(&self, write: &Write, cited: &[Write]) -> bool {
        cited.iter().any(|one| is_alike(one, write))
            || hold(&self.writes).contains(&server_of(write))
    }

    /// Un serveur tiré d'un secret ne se retient pas : un autre se montrerait pareil.
    pub fn accept(&self, writes: &[&Write]) {
        let servers = writes.iter().map(|write| server_of(write));
        hold(&self.writes).extend(servers.filter(|server| !server.contains(MASK)));
    }
}

/// Même méthode, même serveur : l'adresse, elle, peut porter un numéro qui change.
pub fn is_alike(one: &Write, other: &Write) -> bool {
    one.method == other.method && server_of(one) == server_of(other)
}

fn server_of(write: &Write) -> String {
    origin_of(&write.address).unwrap_or_else(|| write.address.clone())
}
