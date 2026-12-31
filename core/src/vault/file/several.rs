//! Plusieurs secrets d'un coup : un import en apporte des milliers, et chaque écriture chiffre le coffre entier. **Tous changent,
//! ou aucun** : coupé en route, il n'y a jamais une moitié à retrouver.

use super::{Entry, Owned, Owner, Vault};
use crate::error::Result;
use crate::vault::Secret;
use serde_json::Map;
use std::collections::HashMap;
use std::mem;
use uuid::Uuid;
use zeroize::Zeroizing;

/// Où est un secret chez son propriétaire : sa portée, puis son nom.
pub type Place = (String, String);

/// Serveurs acceptés d'une place dont la valeur change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Servers {
    /// Saisie de nouveau, un jeton renouvelé par exemple : elle va où allait l'ancienne.
    Kept,
    /// Venue d'une autre place, ou d'un script, avec les siens : ceux d'ici ont été acceptés pour une autre valeur.
    Followed,
}

impl Owner {
    /// Identité de sa collection.
    pub fn id(&self) -> Uuid {
        self.id
    }
}

impl Vault {
    /// Range ces valeurs, chacune à sa place, en remplaçant celles qui y sont.
    pub fn set_all(
        &mut self,
        owner: &Owner,
        secrets: impl IntoIterator<Item = (Place, Secret)>,
    ) -> Result<()> {
        let entry = |((scope, name), value): (Place, Secret)| Entry {
            scope,
            name,
            value: Zeroizing::new(value.expose().to_owned()),
            servers: Vec::new(),
            revoked: false,
            scripted: false,
            other: Map::new(),
        };
        self.update(|content| {
            content.entries(owner)?;
            let owned = content.owners.entry(owner.id);
            let owned = owned.or_insert_with(|| Owned::at(owner));
            Ok(owned.put(secrets.into_iter().map(entry), Servers::Kept))
        })
    }

    /// Range la valeur qu'un script donne à ce secret. Il a pu la prendre dans un autre : seuls restent acceptés, à chaque écriture, les
    /// serveurs qui le sont aussi pour les scripts, `trusted`. [`Rule::is_scripted`] dit ensuite quelle question poser.
    pub fn rewrite(
        &mut self,
        owner: &Owner,
        (scope, name): Place,
        value: Secret,
        trusted: &[String],
    ) -> Result<()> {
        self.update(|content| {
            let known = content.entries(owner)?.iter();
            let known = known.clone().find(|entry| entry.is(&scope, &name));
            let servers = known.map(|entry| entry.servers.clone()).unwrap_or_default();
            let is_trusted = |server: &String| {
                let mut trusted = trusted.iter();
                trusted.any(|one| crate::net::covers(one, server))
            };
            let entry = Entry {
                value: Zeroizing::new(value.expose().to_owned()),
                servers: servers.into_iter().filter(is_trusted).collect(),
                // Sans ce privilège du premier envoi, sa première destination se demande.
                revoked: true,
                scripted: true,
                other: known.map(|entry| entry.other.clone()).unwrap_or_default(),
                scope,
                name,
            };
            let owned = content.owners.entry(owner.id);
            let owned = owned.or_insert_with(|| Owned::at(owner));
            Ok(owned.put([entry], Servers::Followed))
        })
    }

    /// Emporte chez `to` les secrets de `from` à qui `place` donne une nouvelle portée et un nouveau nom. Les autres restent. `to`
    /// absent : les efface.
    pub fn transfer(
        &mut self,
        from: &Owner,
        to: Option<&Owner>,
        place: impl Fn(&str, &str) -> Option<Place>,
    ) -> Result<()> {
        self.update(|content| {
            content.entries(from)?;
            to.map(|to| content.entries(to)).transpose()?;
            let Some(source) = content.owners.get_mut(&from.id) else {
                return Ok(false);
            };
            let (mut kept, mut moved) = (Vec::new(), Vec::new());
            for entry in mem::take(&mut source.secrets) {
                match place(&entry.scope, &entry.name) {
                    Some((scope, name)) => moved.push(Entry {
                        scope,
                        name,
                        ..entry
                    }),
                    None => kept.push(entry),
                }
            }
            source.secrets = kept;
            let is_changed = !moved.is_empty();
            if let Some(to) = to.filter(|_| is_changed) {
                let target = content.owners.entry(to.id);
                let target = target.or_insert_with(|| Owned::at(to));
                target.put(moved, Servers::Followed);
            }
            Ok(is_changed)
        })
    }

    /// Recopie chez `owner` les secrets de `former`, l'identité que ce dossier avait avant. Ceux qu'il a déjà ne changent pas :
    /// ils ont été saisis depuis. Ceux de `former` restent.
    pub fn reclaim(&mut self, former: &Owner, owner: &Owner) -> Result<()> {
        self.update(|content| {
            let copy = |entry: &Entry| Entry {
                scope: entry.scope.clone(),
                name: entry.name.clone(),
                value: entry.value.clone(),
                servers: entry.servers.clone(),
                revoked: entry.revoked,
                scripted: entry.scripted,
                other: entry.other.clone(),
            };
            let known = content.entries(owner)?;
            let entries = content.entries(former)?.iter();
            let missing = entries.filter(|old| !known.iter().any(|e| e.is(&old.scope, &old.name)));
            let missing: Vec<_> = missing.map(copy).collect();
            let owned = content.owners.entry(owner.id);
            let owned = owned.or_insert_with(|| Owned::at(owner));
            Ok(owned.put(missing, Servers::Followed))
        })
    }
}

impl Owned {
    /// Premiers secrets de ce propriétaire. Son dossier se retient avec eux : sans lui, le renommer poserait une question.
    fn at(owner: &Owner) -> Self {
        let mut owned = Self {
            paths: vec![owner.path.clone()],
            ..Self::default()
        };
        owned.remember(owner);
        owned
    }

    /// Faux : tout y était déjà.
    fn put(&mut self, entries: impl IntoIterator<Item = Entry>, servers: Servers) -> bool {
        let place = |entry: &Entry| (entry.scope.clone(), entry.name.clone());
        let known = self.secrets.iter().enumerate();
        let mut known: HashMap<_, _> = known.map(|(at, entry)| (place(entry), at)).collect();
        let mut is_changed = false;
        for entry in entries {
            match known.get(&place(&entry)) {
                Some(&at) if self.secrets[at].value == entry.value => continue,
                Some(&at) => {
                    let known = &mut self.secrets[at];
                    known.value = entry.value;
                    known.scripted = entry.scripted;
                    if servers == Servers::Followed {
                        known.servers = entry.servers;
                        known.revoked = entry.revoked;
                    }
                }
                None => {
                    known.insert(place(&entry), self.secrets.len());
                    self.secrets.push(entry);
                }
            }
            is_changed = true;
        }
        is_changed
    }
}
