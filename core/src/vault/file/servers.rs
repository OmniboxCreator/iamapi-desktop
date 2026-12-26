//! Serveurs où l'utilisateur a accepté d'envoyer chaque secret (D-SEC-07). Rangés avec sa valeur : ils la suivent quand elle change de
//! place, et aucun fichier d'une collection ne peut les changer.

use super::several::Place;
use super::{Owner, Vault};
use crate::error::Result;

impl Vault {
    /// Place de chaque secret, et ses serveurs. Aucun : il n'est encore jamais parti.
    pub fn servers(&self, owner: &Owner) -> Result<Vec<(Place, Vec<String>)>> {
        let content = self.read()?.unwrap_or_default();
        let entries = content.entries(owner)?.iter();
        let read = |one: &super::Entry| {
            let place = (one.scope.clone(), one.name.clone());
            (place, one.servers.clone())
        };
        Ok(entries.map(read).collect())
    }

    /// Chacun de ces secrets peut partir vers ce serveur. Sans effet pour celui qui n'existe plus.
    pub fn accept(&mut self, owner: &Owner, accepted: &[(Place, String)]) -> Result<()> {
        self.update(|content| {
            content.entries(owner)?;
            let Some(owned) = content.owners.get_mut(&owner.id) else {
                return Ok(false);
            };
            let mut is_changed = false;
            for ((scope, name), server) in accepted {
                let mut entries = owned.secrets.iter_mut();
                let entry = entries.find(|entry| entry.is(scope, name));
                if let Some(entry) = entry.filter(|entry| !entry.servers.contains(server)) {
                    entry.servers.push(server.clone());
                    is_changed = true;
                }
            }
            Ok(is_changed)
        })
    }
}
