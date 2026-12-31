//! `bru.setSecretVar` : un secret que la collection déclare, rangé au coffre de ce poste par un de ses scripts.
//!
//! Aucun fichier de la collection n'est écrit : un nom qu'elle ne déclare pas secret est refusé. L'utilisateur accepte chaque secret une
//! fois, puisque sa valeur d'avant est perdue. La valeur neuve peut répéter un autre secret : ses serveurs sont ceux des scripts, voir
//! [`crate::vault::Vault::rewrite`].

use super::*;
use crate::script::{Answered, Change, MAX_SECRETS, Ran};

/// Secret qu'un script veut remplacer, ou effacer. Pas de `Debug`.
pub struct Rewrite {
    /// Sa place, telle que [`Source::secret`] la reçoit.
    pub scope: String,
    pub name: String,
    pub value: Option<Secret>,
}

/// Un secret changé, à la portée où les scripts de cette requête le voient.
pub(super) struct Kept {
    pub place: (Scope, String),
    pub value: Option<Secret>,
}

impl Hooks {
    /// Celui que `bru.getSecretVar` lit, ou lirait s'il avait une valeur.
    fn at(&self, name: &str) -> Option<&str> {
        let mut named = self.places.iter().filter(|((_, one), _)| one == name);
        named.next().map(|(_, one)| &*one.at)
    }

    /// Ce que ces changements du coffre font aux variables de cette requête : celle qui les a faits peut être d'un autre dossier.
    pub(super) fn seen(&self, rewritten: &BTreeMap<(String, String), Option<Secret>>) -> Vec<Kept> {
        let places = self.places.iter();
        let found = places.filter_map(|(place, one)| {
            let value = rewritten.get(&(one.at.clone(), place.1.clone()))?;
            Some(Kept {
                place: place.clone(),
                value: value.clone(),
            })
        });
        found.collect()
    }

    /// Les mêmes, pour le script qui tourne.
    pub(super) fn shown(&self, kept: &[Kept]) -> Vec<Change> {
        let shown = kept.iter().map(|Kept { place, value }| {
            let kind = self.places.get(place).and_then(|one| one.kind);
            let read = |value: &Secret| typed(value.expose(), kind);
            Change {
                scope: place.0,
                name: place.1.clone(),
                value: value.as_ref().map(read),
                secret: true,
            }
        });
        shown.collect()
    }
}

/// Un nombre, un booléen ou un objet déclaré comme tel se relit ainsi. Mal écrit, il reste un texte.
fn typed(text: &str, kind: Option<ValueType>) -> Value {
    let read = kind.filter(|kind| *kind != ValueType::String);
    let read = read.and_then(|_| crate::json::read(text).ok());
    read.unwrap_or_else(|| text.into())
}

impl<C: Consent> Network<'_, C> {
    pub(super) async fn rewrite(&self, name: String, value: Option<Secret>) -> Ran {
        let secrets: Vec<_> = value.iter().cloned().collect();
        let changes = match self.keep_secret(name, value).await {
            Ok(changes) => changes,
            Err(error) => {
                return Ran {
                    answer: Err(error),
                    changes: Vec::new(),
                    secrets,
                };
            }
        };
        Ran {
            answer: Ok(Answered::Kept),
            changes,
            secrets,
        }
    }

    async fn keep_secret(&self, name: String, value: Option<Secret>) -> Result<Vec<Change>> {
        if value
            .as_ref()
            .is_some_and(|one| one.expose().len() > MAX_SECRETS)
        {
            let kib = ("kib", (MAX_SECRETS >> 10).to_string());
            return Err(Error::new(Code::ScriptSecrets, [kib]));
        }
        let Some(at) = self.hooks.at(&name) else {
            let name = ("name", script::cited(&name));
            return Err(Error::new(Code::ScriptSecretUnknown, [name]));
        };
        let one = Rewrite {
            scope: at.to_owned(),
            name,
            value,
        };
        let place = (one.scope.clone(), one.name.clone());
        let written = one.value.clone();
        self.outside.consent.rewrite(one).await?;
        let rewritten = BTreeMap::from([(place, written)]);
        Ok(self.learn_kept(rewritten))
    }

    /// Pour la suite de cet envoi, et pour la requête qui a appelé celle-ci. Rend ce que le script en cours doit relire.
    pub(super) fn learn_kept(
        &self,
        rewritten: BTreeMap<(String, String), Option<Secret>>,
    ) -> Vec<Change> {
        let kept = self.hooks.seen(&rewritten);
        let changes = self.hooks.shown(&kept);
        let mut learned = hold(&self.calls.learned);
        learned
            .secrets
            .extend(rewritten.values().flatten().cloned());
        let mut session = hold(self.outside.session);
        self.hooks
            .uncover(&mut session, kept.iter().map(|one| &one.place));
        session.rewritten.extend(rewritten);
        learned.kept.extend(kept);
        changes
    }
}
