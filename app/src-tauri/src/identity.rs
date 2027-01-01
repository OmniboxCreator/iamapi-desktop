//! À qui est cette collection : reconnaître un dossier renommé, une copie, et le propriétaire de ses secrets (docs/06,
//! « Copie ou déplacement »).
//!
//! Le coffre s'appelle toujours sans tenir la collection : il peut attendre l'utilisateur, et ce qu'il tape pendant ce
//! temps doit être gardé.

use crate::api::*;
use crate::collections::Space;
use crate::data;
use crate::db::{Change, Choices, DocumentRow};
use crate::document::Document;
use crate::documents::{check_there, meet};
use crate::gestures::{follow_allowed, real};
use crate::renewed;
use crate::shell::{Shell, hold};
use iamapi_core::error::Code;
use iamapi_core::files::plain;
use iamapi_core::store;
use iamapi_core::vault::{Attachment, Copied, Owner};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, mem, ptr, thread};
use uuid::Uuid;

/// Propriétaire du mot de passe du proxy et des requêtes sans collection. Il suit le dossier de données, où est le
/// coffre lui-même : aucune copie de l'un sans l'autre.
pub const OWN: Uuid = Uuid::from_u128(0x6961_6d61_7069_4000_8000_0000_0000_0001);

/// Ce qui suit une collection dans son nouveau dossier.
struct Left {
    root: PathBuf,
    choices: Choices,
    docs: BTreeMap<DocId, Document>,
    waiting: BTreeMap<DocId, DocumentRow>,
    /// Ce que SQLite doit garder de l'ancien dossier, une fois vidé.
    emptied: Option<rusqlite::Result<Change>>,
}

impl Left {
    /// Un autre dossier que le sien n'obtient aucun accord : voir [`Choices::forget_personal`]. Chaque document en garde un aussi.
    fn kept(mut self, is_folder: bool) -> Self {
        if is_folder {
            return self;
        }
        self.choices.forget_personal();
        self.docs.values_mut().for_each(|doc| doc.unchecked.clear());
        self.waiting
            .values_mut()
            .for_each(|row| row.unchecked.clear());
        self
    }
}

impl Shell {
    /// Le même dossier sous un autre nom : ses choix et ses brouillons suivent sans question, qu'il ait un secret, un
    /// `iamapi.json`, ou rien de tout cela.
    pub(crate) fn recognize(&self, space: &Space) {
        let Some(root) = &space.root else { return };
        let Some(folder) = data::identity(root) else {
            return;
        };
        self.follow(space, true, |choices, old| {
            // Encore là, c'est ce même dossier atteint par deux chemins : il garde les siens.
            choices.folder.as_ref() == Some(&folder)
                && data::identity(old).as_ref() != Some(&folder)
        });
        // Se garde comme un texte.
        let now = Some(real(root)).filter(|real| real.to_str().is_some());
        let mut inside = space.lock();
        let choices = &mut inside.choices;
        let is_same = choices.folder.as_ref() == Some(&folder);
        if is_same && choices.real == now {
            return;
        }
        // Ouvert par un lien ou un lecteur réseau, qui mène ailleurs depuis.
        let before = choices.real.take().filter(|_| is_same);
        if let Some(before) = &before {
            follow_allowed(choices, before, root);
        }
        (choices.folder, choices.real) = (Some(folder), now);
        self.keep_collection(space, &inside);
        if !is_same {
            self.emit(AppEvent::CollectionChanged {
                collection: space.describe(&inside),
            });
        }
        drop(inside);
        if before.is_some() {
            self.tell_agreement(space, true);
        }
    }

    /// Demande au coffre l'accès aux secrets de cette collection, puis finit ceux que des gestes ont laissés derrière eux.
    pub(crate) fn attach(&self, space: &Space) {
        self.find_owner(space);
        self.settle_or_tell();
    }

    /// Rien ne dit plus à qui est cette collection : le redemander au coffre. Ses anciens secrets restent proposés en attendant : la
    /// réponse donnée à cet instant vaut, et [`Shell::collection_reclaim`] la vérifie contre l'identité du moment.
    fn attach_again(&self, space: &Space) {
        let was_asked = {
            let mut inside = space.lock();
            inside.owner = None;
            inside.copied = None;
            let was_asked = matches!(
                inside.state,
                CollectionState::Copied { .. } | CollectionState::Renewed { .. }
            );
            if let CollectionState::Copied { .. } = inside.state {
                inside.state = CollectionState::Ready;
            }
            was_asked
        };
        if !self.find_owner(space) {
            space.lock().unask();
        }
        self.settle_or_tell();
        if was_asked {
            let collection = space.describe(&space.lock());
            self.emit(AppEvent::CollectionChanged { collection });
        }
        if let Some(collection) = space.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
    }

    /// `iamapi.json` porte cet UUID. Un autre que le dernier connu est celui d'un collègue, ou le nôtre qui revient : ce sont
    /// d'autres secrets. Sur un fil à part, car le coffre peut attendre l'utilisateur.
    pub(crate) fn identity_seen(&self, space: &Space, id: Uuid) {
        let is_known = move |space: &Space| space.lock().choices.uuid == Some(id);
        let (Some(shell), Some(space)) = (self.me.upgrade(), space.me.upgrade()) else {
            return;
        };
        if !is_known(&space) {
            thread::spawn(move || {
                // Vue deux fois, par la surveillance et par une relecture.
                let _alone = hold(&space.identifying);
                if !is_known(&space) {
                    shell.attach_again(&space);
                }
            });
        }
    }

    /// Faux : le coffre n'a pas répondu, ou il n'y avait rien à lui demander.
    fn find_owner(&self, space: &Space) -> bool {
        let Some(root) = &space.root else {
            return false;
        };
        let store = space.lock().store.clone();
        // Sans identité, aucun secret n'a pu être gardé : elle se crée avec le premier.
        let Some(uuid) = store.as_deref().and_then(uuid_of) else {
            return false;
        };
        let asked = space.lock().asked_about(uuid);
        let found = self.vault(|vault| renewed::attach(vault, uuid, root, asked));
        let mut inside = space.lock();
        if inside.choices.uuid.replace(uuid) != Some(uuid) {
            self.keep_collection(space, &inside);
            self.emit(AppEvent::CollectionChanged {
                collection: space.describe(&inside),
            });
        }
        let Ok((found, former)) = found else {
            // L'état du coffre le dit déjà. La demande sera refaite au premier secret, ou à son ouverture.
            return false;
        };
        match found {
            Attachment::Known(owner)
            | Attachment::New(owner)
            | Attachment::Renewed { owner, .. } => {
                self.owned(space, &mut inside, (uuid, owner), former);
            }
            Attachment::Moved { owner, .. } => {
                inside.owner = Some(owner);
                inside.unask();
                drop(inside);
                self.follow_uuid(space, uuid, None);
            }
            Attachment::Copy(copied) => {
                let shown = |path: &PathBuf| path.display().to_string();
                inside.state = CollectionState::Copied {
                    original: shown(&copied.original),
                    verified: copied.verified,
                    candidates: copied.unverified().iter().map(shown).collect(),
                };
                inside.former = None;
                inside.copied = Some(copied);
                let collection = space.describe(&inside);
                self.emit(AppEvent::CollectionChanged { collection });
            }
        }
        true
    }

    pub fn collection_identify(
        &self,
        collection: CollectionId,
        answer: CopyAnswer,
    ) -> Result<Collection, Failure> {
        let space = self.space(&collection)?;
        // Une annonce de la surveillance la fait peut-être reposer en ce moment : elle est retirée d'ici là.
        let _alone = hold(&space.identifying);
        let (store, copied, asked) = {
            let mut inside = space.lock();
            let store = Arc::clone(inside.store()?);
            let copied = inside.copied.take();
            let unasked = || Failure::internal("aucune question en attente");
            (store, copied.ok_or_else(unasked)?, inside.choices.uuid)
        };
        let (owner, moved) = match self.answer(&space, &store, (copied, asked), answer) {
            Ok(answered) => answered,
            Err(failure) => {
                // La réponse a consommé la question : la reposer. `secrets.copy` : elle a changé entre-temps.
                self.attach_again(&space);
                return match failure.code == Code::SecretsCopy.as_str() {
                    true => Ok(space.describe(&space.lock())),
                    false => Err(failure),
                };
            }
        };
        let uuid = uuid_of(&store);
        {
            let mut inside = space.lock();
            inside.state = CollectionState::Ready;
            inside.owner = Some(owner);
            inside.choices.uuid = uuid;
            self.keep_collection(&space, &inside);
        }
        if let (Some(uuid), Some(original)) = (uuid, moved) {
            self.follow_uuid(&space, uuid, Some(&original));
        }
        self.settle_or_tell();
        let described = space.describe(&space.lock());
        self.emit(AppEvent::CollectionChanged {
            collection: described.clone(),
        });
        self.emit(AppEvent::VariablesChanged { collection });
        Ok(described)
    }

    /// Rend aussi le dossier que l'utilisateur dit avoir déplacé. `asked` : identité sur laquelle portait la question. Si ce
    /// dossier ne l'a plus, y répondre lui donnerait les secrets d'une autre collection.
    fn answer(
        &self,
        space: &Space,
        store: &store::Collection,
        (mut copied, asked): (Copied, Option<Uuid>),
        answer: CopyAnswer,
    ) -> Result<(Owner, Option<PathBuf>), Failure> {
        if uuid_of(store) != asked {
            return Err(Failure::ui(Code::SecretsCopy.as_str()));
        }
        match answer {
            CopyAnswer::Share => Ok((self.vault(|vault| vault.share(copied))?, None)),
            CopyAnswer::Copy => {
                check_there(store)?;
                let uuid = store.renew_id()?;
                let root = space.root.clone().unwrap_or_default();
                // Ce qui était destiné à cette copie suit sa nouvelle identité. Coupé avant d'être gardé, `routes::landing` la
                // retrouve.
                self.rehome(Vec::new(), |home| {
                    if Some(home.uuid) == asked && home.root == root {
                        home.uuid = uuid;
                    }
                });
                let still_there = |old: &Path| store::holds(old, uuid);
                let attached = self.vault(|vault| vault.attach(uuid, &root, still_there))?;
                Ok((owner_of(attached)?, None))
            }
            CopyAnswer::Moved { from } => {
                let from = copied.unverified().get(usize::from(from)).cloned();
                let from = from.ok_or_else(|| Failure::internal("ce dossier n'est pas proposé"))?;
                copied.original.clone_from(&from);
                Ok((self.vault(|vault| vault.relocate(copied))?, Some(from)))
            }
        }
    }

    /// Propriétaire des secrets de cette collection. Le premier secret crée son identité. Ceux que des gestes ont laissés
    /// derrière eux passent d'abord : une valeur rangée avant eux serait remplacée par l'ancienne.
    pub(crate) fn owner(&self, space: &Space) -> Result<Owner, Failure> {
        // Avant de donner une identité à la collection : refusé, un premier secret n'en laisse pas dans son dépôt.
        self.settle()?;
        self.any_owner(space)
    }

    /// Le même, pour y ranger une valeur.
    pub(crate) fn owner_to_fill(&self, space: &Space) -> Result<Owner, Failure> {
        let owner = self.owner(space)?;
        self.before_a_secret(space, &owner)?;
        Ok(owner)
    }

    /// Avec le premier secret d'une collection, `.env` sort de Git (F-SEC-03) : on y met les mêmes valeurs, en clair. Refusé, cela se
    /// dit, et le secret se range quand même.
    pub(crate) fn before_a_secret(&self, space: &Space, owner: &Owner) -> Result<(), Failure> {
        if space.root.is_none() || !self.vault(|vault| vault.names(owner))?.is_empty() {
            return Ok(());
        }
        let store = Arc::clone(space.lock().store()?);
        if let Err(error) = store.protect_dotenv() {
            self.fail(error.into());
        }
        Ok(())
    }

    /// Le même, pour seulement lire. Un secret en route se lirait à son ancienne place, il faut donc l'attendre ; mais une base
    /// qui refuse d'écrire, disque plein par exemple, n'empêche pas d'envoyer.
    pub(crate) fn owner_to_read(&self, space: &Space) -> Result<Owner, Failure> {
        if !hold(&self.routes).is_empty() {
            self.settle()?;
        }
        self.any_owner(space)
    }

    fn any_owner(&self, space: &Space) -> Result<Owner, Failure> {
        let Some(root) = &space.root else {
            return self.own_owner();
        };
        let store = {
            let inside = space.lock();
            if let CollectionState::Copied { .. } = inside.state {
                return Err(Failure::ui(Code::SecretsCopy.as_str()));
            }
            if let Some(owner) = &inside.owner {
                return Ok(owner.clone());
            }
            Arc::clone(inside.store()?)
        };
        check_there(&store)?;
        if uuid_of(&store).is_none() {
            self.try_vault()?;
        }
        let uuid = match store.ensure_id()? {
            OWN => store.renew_id()?,
            uuid => uuid,
        };
        let asked = space.lock().asked_about(uuid);
        let (attached, former) = self.vault(|vault| renewed::attach(vault, uuid, root, asked))?;
        let owner = owner_of(attached)?;
        self.owned(space, &mut space.lock(), (uuid, owner.clone()), former);
        Ok(owner)
    }

    // ---- Suivre un dossier

    /// `original` : dossier que l'utilisateur a désigné. Sinon, seul celui dont on sait qu'il n'est plus là : un disque
    /// débranché garde ses brouillons.
    fn follow_uuid(&self, space: &Space, uuid: Uuid, original: Option<&Path>) {
        // L'UUID est dans le dépôt : un autre dossier peut le porter. Il n'hérite pas de l'accord pour la session.
        self.follow(space, false, |choices, old| {
            let is_left = || is_gone(old) || original.is_some_and(|path| plain(path) == plain(old));
            choices.uuid == Some(uuid) && is_left() && !matches!(store::holds(old, uuid), Ok(true))
        });
    }

    /// Choix, documents et brouillons de l'ancien dossier, celui qu'`is_old` reconnaît, passent au nouveau.
    fn follow(&self, space: &Space, is_folder: bool, is_old: impl Fn(&Choices, &Path) -> bool) {
        let left = self.leave(space, is_old);
        let Some(left) = left.map(|left| left.kept(is_folder)) else {
            return;
        };
        let here = hold(&self.spaces).clone();
        let here = here.iter().find(|other| ptr::eq(&***other, space));
        let mut inside = space.lock();
        inside.choices = Choices {
            uuid: inside.choices.uuid,
            folder: inside.choices.folder.take(),
            real: inside.choices.real.take(),
            ..left.choices
        };
        // Un fichier caché de la collection a suivi son dossier.
        if let Some(root) = &space.root {
            let before = left.choices.real.as_deref().unwrap_or(&left.root);
            follow_allowed(&mut inside.choices, before, root);
        }
        inside.protect();
        // D'un seul tenant : à moitié fait, l'ancien dossier serait reconnu une seconde fois, avec un geste coupé déjà fini ici.
        let mut lines = Vec::from_iter(left.emptied);
        lines.extend(space.line(&inside));
        lines.extend(left.docs.values().map(|doc| self.line_of(space, doc)));
        let mut waiting = left.waiting;
        for row in waiting.values_mut() {
            row.root.clone_from(&space.root);
            lines.push(Change::document(row));
        }
        self.rehome(lines, |home| {
            if let Some(root) = space.root.as_ref().filter(|_| home.root == left.root) {
                home.root.clone_from(root);
            }
        });
        let ids: Vec<_> = left.docs.keys().chain(waiting.keys()).cloned().collect();
        inside.docs.extend(left.docs);
        inside.waiting.extend(waiting);
        for id in ids {
            if let Some(here) = here {
                hold(&self.places).insert(id.clone(), Arc::clone(here));
            }
            let store = inside.store().cloned();
            if let Ok(doc) = self.opened(&mut inside, &id) {
                // Son contenu vient de l'ancien dossier.
                let _ = store.and_then(|store| meet(&store, doc));
                self.tell(space, doc);
            }
        }
        // Déplacé aussitôt après un arrêt brutal : sa note arrive avec ses choix.
        self.finish_gesture(space, &mut inside);
        let collection = space.describe(&inside);
        drop(inside);
        self.emit(AppEvent::CollectionChanged { collection });
    }

    /// Prend à l'ancien dossier, encore ouvert ou déjà fermé, ce qui doit suivre la collection.
    fn leave(&self, new: &Space, is_old: impl Fn(&Choices, &Path) -> bool) -> Option<Left> {
        let spaces = hold(&self.spaces).clone();
        for other in spaces.iter().filter(|other| !ptr::eq(&***other, new)) {
            // Un dossier qui ne répond plus n'a pas été renommé.
            let Some(mut old) = other.lock_soon() else {
                continue;
            };
            let root = other.root.clone();
            if let Some(root) = root.filter(|root| is_old(&old.choices, root)) {
                let choices = mem::take(&mut old.choices);
                return Some(Left {
                    choices,
                    docs: mem::take(&mut old.docs),
                    waiting: mem::take(&mut old.waiting),
                    emptied: other.line(&old),
                    root,
                });
            }
        }
        let mut closed = hold(&self.closed);
        let at = closed
            .iter()
            .position(|row| is_old(&row.choices, &row.root))?;
        let row = closed.remove(at);
        Some(Left {
            emptied: Some(Ok(Change::no_collection(&row.root))),
            root: row.root,
            choices: row.choices,
            docs: BTreeMap::new(),
            waiting: BTreeMap::new(),
        })
    }
}

/// Identité de la collection. Celle que l'application se réserve ne peut pas venir d'un fichier : elle donnerait accès au
/// mot de passe du proxy.
pub(crate) fn uuid_of(store: &store::Collection) -> Option<Uuid> {
    store.id().ok().flatten().filter(|uuid| *uuid != OWN)
}

/// Le propriétaire, si le coffre n'a pas de question.
fn owner_of(attachment: Attachment) -> Result<Owner, Failure> {
    match attachment {
        Attachment::Known(owner)
        | Attachment::New(owner)
        | Attachment::Renewed { owner, .. }
        | Attachment::Moved { owner, .. } => Ok(owner),
        Attachment::Copy(_) => Err(Failure::ui(Code::SecretsCopy.as_str())),
    }
}

/// Ce dossier a-t-il disparu d'un dossier parent qui a encore un contenu ? Absent ou vide, ce parent peut être celui d'un
/// disque débranché. Même règle que `vault::attach`.
fn is_gone(root: &Path) -> bool {
    let is_absent =
        fs::symlink_metadata(root).is_err_and(|error| error.kind() == ErrorKind::NotFound);
    let occupied = |dir: &Path| fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some());
    is_absent && root.parent().is_some_and(occupied)
}
