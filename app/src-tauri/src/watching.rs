//! Ce que d'autres programmes font dans le dossier d'une collection, tel que `store` l'annonce (docs/06, section 6).
//!
//! Chaque collection ouverte a sa surveillance, sur le fil de `store`. Rien n'y est lu : l'annonce demande une relecture, sur
//! un autre fil, qui ne dit à la webview que ce qui a changé pour elle.

use crate::api::*;
use crate::collections::Space;
use crate::shell::{Shell, hold};
use iamapi_core::error::Result as CoreResult;
use iamapi_core::store::{self, Change};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

/// Entre deux essais, quand le dossier a disparu : disque débranché, dossier renommé.
const RETRY: Duration = Duration::from_secs(5);

impl Shell {
    /// Surveille le dossier jusqu'à ce que [`Space::watcher`] soit vidé, ou remplacé.
    pub(crate) fn watch(&self, space: &Space, store: &store::Collection) -> CoreResult<()> {
        // Sans les tenir : sinon ni la fermeture d'une collection, ni celle de l'application ne l'arrêteraient.
        let (shell, watched) = (Weak::clone(&self.me), Weak::clone(&space.me));
        let watcher = store.watch(move |change| {
            if let (Some(shell), Some(space)) = (shell.upgrade(), watched.upgrade()) {
                shell.changed(&space, change);
            }
        })?;
        *hold(&space.watcher) = Some(watcher);
        Ok(())
    }

    fn changed(self: &Arc<Self>, space: &Arc<Space>, change: Change) {
        match change {
            Change::Tree => self.reread_later(Arc::clone(space)),
            // Jamais sans `Tree`, dont la relecture prend aussi les documents ouverts.
            Change::Files(_) => {}
            Change::Identity { new_id: None } => {}
            Change::Identity { new_id: Some(id) } => self.identity_seen(space, id),
            Change::Slowed(error) => self.fail(error.into()),
            Change::Stopped(error) => {
                self.log(&format!("surveillance arrêtée : {}", error.code.as_str()));
                *hold(&space.watcher) = None;
                let name = space.lock().collection_name().to_owned();
                self.fail(Failure::ui("ui.watch_stopped").with("name", name));
                self.watch_when_back(space);
            }
        }
    }

    /// Reprend une surveillance arrêtée. Vrai si le dossier est de retour.
    pub(crate) fn watch_again(self: &Arc<Self>, space: &Arc<Space>) -> bool {
        let Some(store) = space.lock().store.clone() else {
            return false;
        };
        let is_back = self.watch(space, &store).is_ok();
        if is_back {
            self.reread_later(Arc::clone(space));
        }
        is_back
    }

    /// Personne n'annonce le retour d'un dossier : il se redemande, tant que la collection reste ouverte.
    fn watch_when_back(&self, space: &Space) {
        let (shell, space) = (Weak::clone(&self.me), Weak::clone(&space.me));
        thread::spawn(move || {
            loop {
                thread::sleep(RETRY);
                let (Some(shell), Some(space)) = (shell.upgrade(), space.upgrade()) else {
                    return;
                };
                let is_open = (hold(&shell.spaces).iter()).any(|open| Arc::ptr_eq(open, &space));
                if !is_open || hold(&space.watcher).is_some() || shell.watch_again(&space) {
                    return;
                }
            }
        });
    }
}
