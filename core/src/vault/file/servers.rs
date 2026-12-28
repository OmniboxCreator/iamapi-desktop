//! Serveurs où l'utilisateur a accepté d'envoyer chaque secret (D-SEC-07). Rangés avec sa valeur : ils la suivent quand elle change de
//! place, et aucun fichier d'une collection ne peut les changer.

use super::several::Place;
use super::{Owner, Vault};
use crate::error::Result;

impl Vault {
    /// Place de chaque secret, et ses serveurs.
    pub fn servers(&self, owner: &Owner) -> Result<Vec<(Place, Vec<String>)>> {
        Ok(self
            .server_rules(owner)?
            .into_iter()
            .map(|(place, servers, _)| (place, servers))
            .collect())
    }

    /// Retire aussi tout accord HTTP qui continuerait à autoriser la destination HTTPS.
    pub fn revoke(&mut self, owner: &Owner, place: &Place, server: &str) -> Result<()> {
        self.update(|content| {
            content.entries(owner)?;
            let Some(entry) = content.owners.get_mut(&owner.id).and_then(|owned| {
                owned
                    .secrets
                    .iter_mut()
                    .find(|one| one.is(&place.0, &place.1))
            }) else {
                return Ok(false);
            };
            if !entry.servers.iter().any(|one| one == server) {
                return Ok(false);
            }
            entry.servers.retain(|one| !crate::net::covers(one, server));
            entry.revoked = true;
            Ok(true)
        })
    }

    /// Le dernier champ indique si un accord a déjà été retiré.
    pub fn server_rules(&self, owner: &Owner) -> Result<Vec<(Place, Vec<String>, bool)>> {
        let content = self.read()?.unwrap_or_default();
        let entries = content.entries(owner)?.iter();
        let read = |one: &super::Entry| {
            let place = (one.scope.clone(), one.name.clone());
            (place, one.servers.clone(), one.revoked)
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
