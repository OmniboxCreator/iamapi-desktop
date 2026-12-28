//! Une collection dont `iamapi.json` a changé d'UUID (docs/06, « Identité changée ») : ses secrets sont au coffre sous l'ancienne
//! identité. Un collègue a pu la changer, une autre collection a pu prendre la place : seul l'utilisateur le sait.
//!
//! La question se garde dans SQLite. Le premier secret saisi sous la nouvelle identité ferait sinon oublier l'ancienne : le coffre
//! ne cherche plus d'où vient un dossier qu'il connaît.

use crate::api::*;
use crate::collections::{Inside, Space, still};
use crate::shell::Shell;
use iamapi_core::error::Result as CoreResult;
use iamapi_core::store;
use iamapi_core::vault::{Attachment, Owner, Vault};
use std::io::ErrorKind;
use std::path::Path;
use uuid::Uuid;

/// Propriétaire d'avant, avec la portée et le nom de chacun de ses secrets.
pub(crate) type Former = (Owner, Vec<(String, String)>);

/// Ce que le coffre sait d'une collection, et les secrets qu'elle avait sous une autre identité. `asked` : cette autre, si la
/// question est déjà posée.
pub(crate) fn attach(
    vault: &mut Vault,
    uuid: Uuid,
    root: &Path,
    asked: Option<Uuid>,
) -> CoreResult<(Attachment, Option<Former>)> {
    let found = vault.attach(uuid, root, |old| store::holds(old, uuid))?;
    let former = match (&found, asked) {
        (Attachment::Renewed { former, .. }, _) => Some(former.clone()),
        (Attachment::Known(_), Some(asked)) => {
            // Ce dossier y est connu : rien n'est à relire ailleurs.
            let elsewhere = |_: &Path| Err(ErrorKind::NotFound.into());
            match vault.peek(asked, root, elsewhere)? {
                Attachment::Known(former) => Some(former),
                _ => None,
            }
        }
        _ => None,
    };
    let names = former.map(|former| Ok((vault.names(&former)?, former)));
    let former = names.transpose()?.map(|(names, former)| (former, names));
    Ok((found, former))
}

impl Inside {
    /// Ancienne identité dont la question attend une réponse, pour celle-ci.
    pub(crate) fn asked_about(&self, uuid: Uuid) -> Option<Uuid> {
        let asked = self.choices.renewed.filter(|(now, _)| *now == uuid);
        asked.map(|(_, former)| former)
    }

    /// Pose la question, ou la retire. Tout marche déjà, sauf ces secrets-là.
    pub(crate) fn ask_about(&mut self, uuid: Uuid, former: Option<Former>) {
        let former = former.filter(|(owner, names)| {
            let is_refused = self.choices.kept_apart.contains(&uuid);
            !names.is_empty() && !is_refused && owner.id() != uuid
        });
        self.choices.renewed = former.as_ref().map(|(owner, _)| (uuid, owner.id()));
        match former {
            Some((owner, names)) => {
                let secrets = names.into_iter();
                let secrets = secrets.map(|(scope, name)| SecretPlace { name, scope });
                self.state = CollectionState::Renewed {
                    secrets: secrets.collect(),
                };
                self.former = Some(owner);
            }
            None => self.unask(),
        }
    }

    pub(crate) fn unask(&mut self) {
        self.former = None;
        if matches!(self.state, CollectionState::Renewed { .. }) {
            self.state = CollectionState::Ready;
        }
    }
}

impl Shell {
    /// Refusés, ces secrets restent au coffre, et ce poste ne repose plus la question pour cette identité.
    pub fn collection_reclaim(
        &self,
        collection: CollectionId,
        take: bool,
    ) -> Result<Collection, Failure> {
        let space = self.space(&collection)?;
        let unasked = || Failure::internal("aucune question en attente");
        let (former, uuid) = {
            let inside = space.lock();
            let uuid = inside.choices.renewed.map(|(now, _)| now);
            (inside.former.clone().ok_or_else(unasked)?, uuid)
        };
        if take {
            // `iamapi.json` a pu changer pendant la question : elle ne porte alors plus sur cette collection.
            let owner = self.owner(&space)?;
            if Some(owner.id()) != uuid {
                return Ok(space.describe(&space.lock()));
            }
            // Leurs portées citent des chemins : aucun geste n'en change un pendant ce temps.
            let _unmoved = still(&space.moving);
            self.vault(|vault| vault.reclaim(&former, &owner))?;
        }
        let described = {
            let mut inside = space.lock();
            inside.choices.renewed = None;
            // Repris aussi : un secret oublié plus tard ne doit pas ramener la question.
            inside.choices.kept_apart.extend(uuid);
            inside.unask();
            self.keep_collection(&space, &inside);
            space.describe(&inside)
        };
        self.emit(AppEvent::CollectionChanged {
            collection: described.clone(),
        });
        self.emit(AppEvent::VariablesChanged { collection });
        Ok(described)
    }

    /// Cette collection est à `owner`. Pose la question si elle a encore des secrets sous une autre identité, et l'annonce.
    pub(crate) fn owned(
        &self,
        space: &Space,
        inside: &mut Inside,
        (uuid, owner): (Uuid, Owner),
        former: Option<Former>,
    ) {
        let before = inside.state.clone();
        inside.owner = Some(owner);
        let changed = inside.choices.uuid.replace(uuid) != Some(uuid);
        inside.ask_about(uuid, former);
        self.keep_collection(space, inside);
        if changed || inside.state != before {
            let collection = space.describe(inside);
            self.emit(AppEvent::CollectionChanged { collection });
        }
    }
}
