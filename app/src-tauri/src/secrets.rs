//! Le coffre, et tout ce qui y entre depuis l'interface (docs/06, section 4).
//!
//! Il s'ouvre hors du fil principal : le trousseau peut attendre l'utilisateur. Rien d'autre ne l'attend.

use crate::api::*;
use crate::collections::{Inside, Space, missing, still};
use crate::document::blank;
use crate::documents::{file_of, find, read_file};
use crate::identity::{OWN, uuid_of};
use crate::shell::{Shell, hold, hold_soon};
use iamapi_core::error::{Code, Result as CoreResult};
use iamapi_core::files::VAULT;
use iamapi_core::run::{self, ScopeKind};
use iamapi_core::sensitive;
use iamapi_core::store::{Hash, RelPath as StorePath, Saved};
use iamapi_core::vault::{Attachment, Owner, Redactor, Secret, Vault as CoreVault};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

const PROXY: (&str, &str) = ("proxy", "password");

pub enum Safe {
    Opening,
    Open(CoreVault),
    /// Une phrase de passe l'ouvre.
    Locked,
    Unavailable {
        failure: Failure,
        can_create: bool,
    },
}

impl Safe {
    fn status(&self) -> Vault {
        match self {
            Self::Opening => Vault::Opening,
            Self::Open(_) => Vault::Ready,
            Self::Locked => Vault::Locked,
            Self::Unavailable {
                failure,
                can_create,
            } => Vault::Unavailable {
                failure: failure.clone(),
                can_create: *can_create,
            },
        }
    }
}

impl Shell {
    pub(crate) fn vault_file(&self) -> PathBuf {
        self.data.join(VAULT)
    }

    /// Emploie le coffre, ouvert s'il ne l'est pas. Un trousseau en panne est redemandé à chaque fois : l'utilisateur a pu
    /// le déverrouiller. Tout changement d'état est annoncé.
    pub(crate) fn vault<T>(
        &self,
        work: impl FnOnce(&mut CoreVault) -> CoreResult<T>,
    ) -> Result<T, Failure> {
        let mut safe = hold(&self.safe);
        let before = safe.status();
        if matches!(*safe, Safe::Opening | Safe::Unavailable { .. }) {
            let keys = (self.keys)();
            // Un coffre qui n'existe pas s'ouvre toujours : après un refus, seul le trousseau dit s'il répond enfin.
            let is_refused =
                matches!(*safe, Safe::Unavailable { .. }) && !self.vault_file().exists();
            let answers = if is_refused {
                keys.load().map(drop)
            } else {
                Ok(())
            };
            let opened = answers.and_then(|()| CoreVault::open(&self.vault_file(), keys));
            *safe = match opened {
                Ok(vault) => Safe::Open(vault),
                Err(error) if error.code == Code::SecretsPassphraseRequired => Safe::Locked,
                Err(error) => self.unavailable(error.code, error.into()),
            };
        }
        let done = match &mut *safe {
            Safe::Open(vault) => work(vault).map_err(|error| (error.code, Failure::from(error))),
            Safe::Unavailable { failure, .. } => {
                let refused = Err(failure.clone());
                return self.announce(&before, &safe, refused);
            }
            Safe::Locked | Safe::Opening => {
                let locked = Failure::ui(Code::SecretsPassphraseRequired.as_str());
                return self.announce(&before, &safe, Err(locked));
            }
        };
        // Un coffre neuf ne demande sa clé qu'au premier secret : c'est là que l'absence de trousseau se voit.
        let done = done.map_err(|(code, failure)| {
            if matches!(code, Code::SecretsNoKey | Code::SecretsKeyring) {
                *safe = self.unavailable(code, failure.clone());
            }
            failure
        });
        self.announce(&before, &safe, done)
    }

    /// Une phrase de passe ne remplace le trousseau que pour un coffre qui n'existe pas encore.
    fn unavailable(&self, code: Code, failure: Failure) -> Safe {
        let has_no_key = matches!(code, Code::SecretsNoKey | Code::SecretsKeyring);
        Safe::Unavailable {
            failure,
            can_create: has_no_key && !self.vault_file().exists(),
        }
    }

    fn announce<T>(
        &self,
        before: &Vault,
        safe: &Safe,
        done: Result<T, Failure>,
    ) -> Result<T, Failure> {
        let vault = safe.status();
        if vault != *before {
            self.emit(AppEvent::VaultChanged { vault });
        }
        done
    }

    pub fn vault_unlock(self: &Arc<Self>, passphrase: String) -> Result<(), Failure> {
        let passphrase = Secret::new(passphrase);
        let (is_settled, may_create) = match &*hold(&self.safe) {
            Safe::Open(_) | Safe::Locked => (true, false),
            Safe::Opening => (false, true),
            // Vrai : l'écran a proposé de créer un coffre.
            Safe::Unavailable { can_create, .. } => (false, *can_create),
        };
        // Le trousseau passe d'abord : une phrase de passe choisirait sinon la clé du coffre à sa place. En panne tout à l'heure,
        // il répond peut-être maintenant.
        if !is_settled {
            let _ = self.vault(|_| Ok(()));
        }
        {
            let mut safe = hold(&self.safe);
            match &*safe {
                Safe::Open(_) => return Ok(()),
                Safe::Locked => {}
                Safe::Unavailable {
                    can_create: true, ..
                } if may_create => {}
                Safe::Unavailable { failure, .. } => return Err(failure.clone()),
                Safe::Opening => return Err(Failure::internal("coffre pas encore demandé")),
            }
            *safe = Safe::Open(CoreVault::open_with_passphrase(
                &self.vault_file(),
                passphrase,
            )?);
            self.emit(AppEvent::VaultChanged {
                vault: safe.status(),
            });
        }
        // Les collections déjà ouvertes attendaient le coffre pour savoir à qui elles sont.
        let spaces = hold(&self.spaces).clone();
        let shell = Arc::clone(self);
        thread::spawn(move || {
            shell.settle_or_tell();
            for space in spaces {
                let is_unknown = space.lock().owner.is_none();
                if is_unknown {
                    shell.attach(&space);
                }
                if let Some(collection) = space.id.clone() {
                    shell.emit(AppEvent::VariablesChanged { collection });
                }
            }
        });
        Ok(())
    }

    // ---- À qui est un secret

    pub(crate) fn own_owner(&self) -> Result<Owner, Failure> {
        self.vault(|vault| own(vault, self.data.path()))
    }

    /// Un coffre neuf s'ouvre sans clé : seul un secret dit s'il pourra les garder. À essayer avant de donner une identité à
    /// une collection, sinon un secret refusé laisserait `iamapi.json` dans son dépôt.
    pub(crate) fn try_vault(&self) -> Result<(), Failure> {
        const TRIAL: &str = "essai";
        self.vault(|vault| {
            let owner = own(vault, self.data.path())?;
            vault.set(&owner, TRIAL, TRIAL, Secret::new(TRIAL))?;
            vault.delete(&owner, TRIAL, TRIAL)
        })
    }

    /// Le coffre prêt à servir, clé comprise : le trousseau a répondu, il ne demandera plus rien à l'utilisateur.
    fn wake_vault(&self) -> Result<(), Failure> {
        match self.vault_file().exists() {
            true => self.own_owner().map(drop),
            false => self.try_vault(),
        }
    }

    // ---- Commandes

    /// `target` absent : la webview écrit elle-même la déclaration dans son brouillon, seul le coffre change ici.
    pub fn variable_save(
        self: &Arc<Self>,
        id: DocId,
        target: VariableTarget,
        name: String,
        value: String,
        secret: bool,
        field: Option<String>,
    ) -> Result<(), Failure> {
        let space = self.place(&id)?;
        let typed = (&*name, secret, field.as_deref());
        let is_secret = {
            let _unmoved = still(&space.moving);
            self.aim(&space, &id, target.clone(), typed)?.2
        };
        if is_secret {
            // Avant de retenir les gestes : personne ne sait quand l'utilisateur répondra au trousseau.
            self.wake_vault()?;
        }
        let unmoved = still(&space.moving);
        let saved = self.store_variable(&space, &id, target, &value, typed);
        if let Err(failure) = saved {
            self.ask_again(&space, &failure);
            return Err(failure);
        }
        if let Some(collection) = space.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
        drop(unmoved);
        // La cible est peut-être ouverte dans un autre onglet, et l'environnement montré dans le menu.
        self.reread_later(space);
        Ok(())
    }

    /// Une autre fenêtre ou la commande a changé à qui est cette collection : reposer la question.
    pub(crate) fn ask_again(&self, space: &Space, refusal: &Failure) {
        let is_copy = refusal.code == Code::SecretsCopy.as_str();
        if is_copy && space.lock().owner.take().is_some() {
            self.attach(space);
        }
    }

    /// Où va cette variable, et si c'est un secret. Ce qui se refuse d'avance l'est ici, avant tout le reste.
    fn aim(
        &self,
        space: &Space,
        id: &DocId,
        target: VariableTarget,
        (name, secret, field): (&str, bool, Option<&str>),
    ) -> Result<(String, Option<Parent>, bool), Failure> {
        let mut inside = self.ready(space)?;
        let mut chain = self.chain(space, &mut inside, id)?;
        let is_imposed = field.is_some_and(|field| sensitive::is_sensitive(&chain.value, field));
        let is_secret = secret || is_imposed || chain.secrets.contains(name);
        let is_own_taken = field.is_some() && is_taken(lines(chain.kind, &chain.value), name);
        let (scope, target) = chain.aim(target, id)?;
        match &target {
            Some(target) => {
                self.declared(&mut inside, target, name, (!is_secret).then_some(""))?;
            }
            // « Remplacer », sur sa ligne décochée, n'a pas de champ : c'est bien sa valeur qui change.
            None if is_secret && is_own_taken => return Err(name_taken(name)),
            None => {}
        }
        Ok((scope, target, is_secret))
    }

    /// Le coffre d'abord, le fichier ensuite : un coffre qui refuse ne laisse pas une déclaration sans valeur, et un
    /// fichier qui refuse rend au coffre ce qu'il avait.
    fn store_variable(
        &self,
        space: &Space,
        id: &DocId,
        target: VariableTarget,
        value: &str,
        typed: (&str, bool, Option<&str>),
    ) -> Result<(), Failure> {
        let (name, ..) = typed;
        let (scope, target, is_secret) = self.aim(space, id, target, typed)?;
        let Some(target) = &target else {
            return match is_secret {
                true => self.put_own(space, id, &scope, name, value),
                false => Ok(()),
            };
        };
        let mut before = None;
        if is_secret {
            before = Some(self.put(space, &scope, name, Some(Secret::new(value)))?);
        }
        let shown = (!is_secret).then_some(value);
        let declared = self
            .ready(space)
            .and_then(|mut inside| self.declare(&mut inside, target, name, shown));
        if let (Err(_), Some(before)) = (&declared, before) {
            // Un coffre qui refuse ici garde une valeur sans déclaration : elle ne sert à rien, et ne gêne rien.
            let _ = self.put(space, &scope, name, before);
        }
        declared
    }

    /// Valeur d'une variable du document lui-même, dont le brouillon a pu changer les noms.
    fn put_own(
        &self,
        space: &Space,
        id: &DocId,
        scope: &str,
        name: &str,
        value: &str,
    ) -> Result<(), Failure> {
        let twice = || Failure::ui("ui.variables.secret_twice").with("name", name);
        // Dit à sa ligne avant : le nom peut changer pendant que le coffre écrit.
        let place = {
            let mut inside = self.ready(space)?;
            let doc = self.opened(&mut inside, id)?;
            doc.place_secret(name).ok_or_else(twice)?
        };
        let put = self.put(space, scope, &place.0, Some(Secret::new(value)));
        self.placed(space, id, name, &place, put.map(drop))
    }

    /// Le coffre a répondu, et le document a pu changer pendant ce temps.
    pub(crate) fn placed(
        &self,
        space: &Space,
        id: &DocId,
        name: &str,
        place: &(String, Option<String>),
        put: Result<(), Failure>,
    ) -> Result<(), Failure> {
        let mut inside = self.ready(space)?;
        let doc = self.opened(&mut inside, id)?;
        match put {
            Ok(_) => doc.secret_placed(&place.0, name),
            Err(_) => doc.unplace_secret(place),
        }
        self.keep_document(space, doc);
        if self.follow_drafts(space, &mut inside) {
            drop(inside);
            self.settle_or_tell();
        }
        put
    }

    pub fn secret_forget(
        &self,
        id: DocId,
        target: VariableTarget,
        name: String,
    ) -> Result<(), Failure> {
        // Avant de retenir les gestes, comme pour en ranger un. Sans coffre, rien à effacer, donc rien à demander.
        self.own_owner()?;
        let space = self.place(&id)?;
        let _unmoved = still(&space.moving);
        let (scope, names) = {
            let mut inside = self.ready(&space)?;
            let (scope, _) = self.chain(&space, &mut inside, &id)?.aim(target, &id)?;
            // Sans identité, la collection n'a aucun secret. Lui en donner une ajouterait un fichier au dépôt.
            if space.root.is_some() && uuid_of(inside.store()?).is_none() {
                return Ok(());
            }
            let mut docs = inside.docs.values();
            let own = docs.find(|doc| self::scope(doc.kind, doc.path.as_ref(), &doc.id) == scope);
            let names = own.map(|doc| doc.places_of(&name));
            (scope, names.unwrap_or_else(|| vec![name]))
        };
        for name in names {
            self.put(&space, &scope, &name, None)?;
        }
        if let Some(collection) = space.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
        Ok(())
    }

    /// Range ou efface une valeur. Rend celle d'avant.
    pub(crate) fn put(
        &self,
        space: &Space,
        scope: &str,
        name: &str,
        value: Option<Secret>,
    ) -> Result<Option<Secret>, Failure> {
        let owner = self.owner(space)?;
        self.vault(|vault| {
            let before = vault.get(&owner, scope, name)?;
            match value {
                Some(value) => vault.set(&owner, scope, name, value)?,
                None => vault.delete(&owner, scope, name)?,
            }
            Ok(before)
        })
    }

    /// Vide : l'oublier. Rend vrai s'il en reste un.
    pub(crate) fn set_proxy_password(&self, password: String) -> Result<bool, Failure> {
        let (owner, (scope, name)) = (self.own_owner()?, PROXY);
        let is_kept = !password.is_empty();
        self.vault(|vault| match is_kept {
            true => vault.set(&owner, scope, name, Secret::new(password)),
            false => vault.delete(&owner, scope, name),
        })?;
        Ok(is_kept)
    }

    pub(crate) fn proxy_password(&self) -> Result<Option<Secret>, Failure> {
        let (owner, (scope, name)) = (self.own_owner()?, PROXY);
        self.vault(|vault| vault.get(&owner, scope, name))
    }

    // ---- D'où viennent les variables d'un document

    /// Le document et ce dont il hérite : dossiers, environnement actif et ses parents, collection.
    ///
    /// `run::Context` fait foi pour les valeurs. Ici, seulement de quoi dire où une variable peut s'écrire.
    fn chain(&self, space: &Space, inside: &mut Inside, id: &DocId) -> Result<Chain, Failure> {
        let doc = self.opened(inside, id)?;
        let value = doc.value().unwrap_or_default();
        let (kind, path) = (doc.kind, doc.path.clone());
        let mut chain = Chain {
            secrets: declared_secret(kind, &value),
            kind,
            value: Arc::unwrap_or_clone(value),
            path: path.clone(),
            parents: Vec::new(),
        };
        if space.root.is_none() {
            return Ok(chain);
        }
        let mut wanted = Vec::new();
        let mut folder = path.unwrap_or_default().parent();
        while !folder.as_str().is_empty() && kind != DocKind::Environment {
            wanted.push((DocKind::Folder, folder.clone()));
            folder = folder.parent();
        }
        wanted.push((DocKind::Collection, StorePath::default()));
        let chosen = inside.choices.environment.clone().unwrap_or_default();
        wanted.extend(environments(&StorePath::new(&chosen)?));
        let mut seen = HashSet::new();
        while let Some((kind, path)) = wanted.pop() {
            if !seen.insert(path.to_string()) {
                continue;
            }
            let Some(value) = self.current(inside, kind, &path)? else {
                continue;
            };
            if kind == DocKind::Environment {
                let parents = model_parents(&value, &path)?;
                wanted.extend(parents.iter().flat_map(environments));
            }
            chain.secrets.extend(declared_secret(kind, &value));
            chain.parents.push(Parent { kind, path });
        }
        Ok(chain)
    }

    /// Version courante d'un élément : son brouillon, sinon son fichier. `None` : il n'existe pas, ou ne se lit pas.
    fn current(
        &self,
        inside: &mut Inside,
        kind: DocKind,
        path: &StorePath,
    ) -> Result<Option<Arc<Value>>, Failure> {
        if let Some(id) = self.opened_at(inside, path.as_str()) {
            return Ok(inside.docs.get(&id).and_then(|doc| doc.value()));
        }
        let (_, disk) = read_file(inside.store()?, &file_of(kind, path)?)?;
        let folder = kind == DocKind::Folder && disk.is_none();
        let value = disk
            .and_then(|disk| disk.value().ok().cloned())
            .map(Arc::new);
        // Un dossier sans `folder.yml` est une cible possible, même vide.
        Ok(value.or_else(|| folder.then(Arc::default)))
    }

    /// Écrit la déclaration dans le fichier de la cible, tout de suite. `value` absente : c'est un secret.
    fn declare(
        &self,
        inside: &mut Inside,
        target: &Parent,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), Failure> {
        let (file, hash, wanted) = self.declared(inside, target, name, value)?;
        inside.parents.clear();
        match inside.store()?.save(&file, hash, &wanted)? {
            Saved::Conflict { .. } => Err(Failure::ui("ui.doc_stale")),
            Saved::Unchanged | Saved::Written(_) => Ok(()),
        }
    }

    /// Fichier de la cible, sa version s'il existe, et son contenu une fois la variable déclarée. N'écrit rien.
    fn declared(
        &self,
        inside: &mut Inside,
        target: &Parent,
        name: &str,
        value: Option<&str>,
    ) -> Result<(StorePath, Option<Hash>, Value), Failure> {
        if let Some(id) = self.opened_at(inside, target.path.as_str())
            && inside
                .docs
                .get(&id)
                .is_some_and(|doc| doc.state() != DocState::Saved)
        {
            return Err(Failure::ui("ui.doc_draft_open"));
        }
        let store = inside.store()?;
        let file = file_of(target.kind, &target.path)?;
        let (hash, disk) = read_file(store, &file)?;
        let mut wanted = match (disk, find(inside, target.path.as_str())) {
            (Some(disk), _) => disk.value().map_err(Clone::clone)?.clone(),
            // Sans `folder.yml`, un dossier transmet ce qu'il hérite : celui qui naît ici le dit aussi.
            (None, Some((DocKind::Folder, name))) => blank(DocKind::Folder, &name),
            (None, _) => return Err(missing(file.as_str())),
        };
        let variables = reach(&mut wanted, list_of(target.kind)).ok_or_else(|| {
            let pointer = list_at(target.kind);
            Failure::ui(Code::ModelList.as_str())
                .with("path", &pointer)
                .on(pointer)
        })?;
        if value.is_none() && is_taken(variables, name) {
            return Err(name_taken(name));
        }
        set(variables, name, value);
        Ok((file, hash, wanted))
    }

    // ---- Secrets connus

    /// Valeurs qu'aucun texte ne doit montrer : celles des documents ouverts, et du coffre s'il est ouvert et libre. Faux :
    /// une collection ne répond pas, il en manque peut-être.
    pub(crate) fn known_secrets(&self) -> (Vec<Secret>, bool) {
        let mut spaces = hold(&self.spaces).clone();
        spaces.push(Arc::clone(&self.loose));
        let mut secrets = Vec::new();
        let mut owners = Vec::new();
        let mut is_complete = true;
        for space in spaces {
            let Some(inside) = space.lock_soon() else {
                is_complete = false;
                continue;
            };
            owners.extend(inside.owner.clone());
            let values = inside.docs.values().flat_map(|doc| doc.clear_values());
            secrets.extend(values.map(|value| match value {
                Value::String(text) => Secret::new(text),
                other => Secret::new(other.to_string()),
            }));
        }
        let kept = self.if_open(|vault| {
            owners.extend(own(vault, self.data.path()).ok());
            let read = |owner| vault.all(owner).unwrap_or_default().into_iter();
            let kept = owners.iter().flat_map(read);
            kept.map(|(_, _, value)| value).collect::<Vec<_>>()
        });
        is_complete &= kept.is_some() || !self.vault_file().exists();
        secrets.extend(kept.unwrap_or_default());
        // Un jeton se copie sans son type, un cookie sans son nom.
        let pieces = secrets
            .iter()
            .flat_map(|secret| sensitive::pieces(secret.expose()));
        let pieces: Vec<_> = pieces.map(Secret::new).collect();
        secrets.extend(pieces);
        (secrets, is_complete)
    }

    /// `None` : fermé, ou un trousseau attend l'utilisateur.
    pub(crate) fn if_open<T>(&self, work: impl FnOnce(&mut CoreVault) -> T) -> Option<T> {
        match &mut *hold_soon(&self.safe)? {
            Safe::Open(vault) => Some(work(vault)),
            _ => None,
        }
    }

    /// Dans le doute, oui : un coffre fermé en contient peut-être un.
    pub(crate) fn holds_secret(&self, text: &str) -> bool {
        let (secrets, is_complete) = self.known_secrets();
        // Sans garder le texte masqué : une réponse copiée a jusqu'à 64 Mio.
        let redactor = Redactor::new(&secrets);
        let mut masking = redactor.redact_to(io::sink());
        let masked = masking.write_all(text.as_bytes());
        let masked = masked.and_then(|()| masking.finish());
        !is_complete || masked.map_or(true, |(_, is_masked)| is_masked)
    }
}

struct Chain {
    kind: DocKind,
    /// Contenu courant du document lui-même.
    value: Value,
    path: Option<StorePath>,
    parents: Vec<Parent>,
    /// Noms déclarés secrets, à un niveau ou un autre.
    secrets: HashSet<String>,
}

impl Chain {
    /// Portée d'un secret chez cette cible, et le parent à modifier. Absente : le document lui-même.
    fn aim(
        &mut self,
        target: VariableTarget,
        id: &DocId,
    ) -> Result<(String, Option<Parent>), Failure> {
        let Some(target) = target.0 else {
            return Ok((scope(self.kind, self.path.as_ref(), id), None));
        };
        let at = self
            .parents
            .iter()
            .position(|parent| parent.path.as_str() == target.0);
        let at = at.ok_or_else(|| Failure::internal("cible étrangère à ce document"))?;
        let parent = self.parents.swap_remove(at);
        Ok((scope(parent.kind, Some(&parent.path), id), Some(parent)))
    }
}

struct Parent {
    kind: DocKind,
    path: StorePath,
}

/// Portée d'un secret dans le coffre (docs/06, section 3). Un document jamais enregistré a la sienne.
pub fn scope(kind: DocKind, path: Option<&StorePath>, id: &DocId) -> String {
    match path {
        Some(path) => scope_of(kind, path),
        None => format!("draft/{}", id.0),
    }
}

pub fn scope_of(kind: DocKind, path: &StorePath) -> String {
    let kind = match kind {
        DocKind::Collection => ScopeKind::Collection,
        DocKind::Folder => ScopeKind::Folder,
        DocKind::Request => ScopeKind::Request,
        DocKind::Environment => ScopeKind::Environment,
    };
    run::scope(kind, path)
}

/// Le coffre est dans le dossier de données : où que soit ce dossier maintenant, c'est le bon.
pub fn own(vault: &mut CoreVault, data: &Path) -> CoreResult<Owner> {
    match vault.attach(OWN, data, |_| Err(io::ErrorKind::NotFound.into()))? {
        Attachment::Copy(copied) => vault.relocate(copied),
        Attachment::Known(owner)
        | Attachment::New(owner)
        | Attachment::Renewed { owner, .. }
        | Attachment::Moved { owner, .. } => Ok(owner),
    }
}

fn environments(path: &StorePath) -> Option<(DocKind, StorePath)> {
    (!path.as_str().is_empty()).then(|| (DocKind::Environment, path.clone()))
}

/// `extends` cite des noms de fichier sans extension, du même dossier.
fn model_parents(value: &Value, path: &StorePath) -> Result<Vec<StorePath>, Failure> {
    let extends = iamapi_core::model::Environment::from_value(value)
        .value
        .extends;
    let parents = extends
        .iter()
        .map(|name| path.parent().join(&format!("{}.yml", &**name)));
    Ok(parents.collect::<CoreResult<_>>()?)
}

/// Où chaque type de fichier range ses variables.
fn list_of(kind: DocKind) -> &'static [&'static str] {
    match kind {
        DocKind::Environment => &["variables"],
        DocKind::Request => &["runtime", "variables"],
        DocKind::Folder | DocKind::Collection => &["request", "variables"],
    }
}

/// Pointeur de cette liste.
pub fn list_at(kind: DocKind) -> String {
    list_of(kind).iter().map(|key| format!("/{key}")).collect()
}

/// Liste au bout de ce chemin, créée s'il manque. `None` : le fichier porte autre chose à cet endroit.
fn reach<'v>(file: &'v mut Value, keys: &[&str]) -> Option<&'v mut Vec<Value>> {
    let mut at = file;
    for key in keys {
        let fields = at.as_object_mut()?;
        at = fields.entry(*key).or_insert(Value::Null);
        if at.is_null() {
            *at = match *key {
                "variables" => json!([]),
                _ => Value::Object(Map::new()),
            };
        }
    }
    at.as_array_mut()
}

/// Lignes de variables d'un fichier de cette sorte.
pub fn lines(kind: DocKind, value: &Value) -> &[Value] {
    let variables = value.pointer(&list_at(kind)).and_then(Value::as_array);
    variables.map_or(&[], Vec::as_slice)
}

/// Rang de la ligne que le cœur emploie sous ce nom (`Scopes::add`) : active, la dernière secrète, sinon la dernière. Même
/// règle qu'`employedAt`, dans `lib/variables.ts`. Une ligne décochée garde souvent une valeur à reprendre : ce n'est pas elle.
pub fn employed_at(variables: &[Value], name: &str) -> Option<usize> {
    let mut named = (0..variables.len()).filter(|&at| {
        let line = &variables[at];
        line["name"] == name && line["disabled"] != true
    });
    let last = named.clone().next_back();
    named
        .rfind(|&at| sensitive::is_secret(&variables[at]))
        .or(last)
}

/// Ce nom n'est qu'à des lignes décochées, dont une secrète. Le coffre n'a qu'une valeur par nom : un autre secret rangé là
/// remplacerait la sienne.
fn is_taken(variables: &[Value], name: &str) -> bool {
    let mut named = variables.iter().filter(|line| line["name"] == name);
    named.any(sensitive::is_secret) && employed_at(variables, name).is_none()
}

fn name_taken(name: &str) -> Failure {
    Failure::ui("ui.name_taken").with("name", name)
}

/// Noms qu'une ligne active déclare secrets.
fn declared_secret(kind: DocKind, value: &Value) -> HashSet<String> {
    let secret = lines(kind, value)
        .iter()
        .filter(|line| sensitive::is_secret(line) && line["disabled"] != true);
    secret
        .filter_map(|line| line["name"].as_str().map(str::to_owned))
        .collect()
}

/// Change la ligne que le cœur emploie sous ce nom, ou en ajoute une. Ses autres champs restent : type, description.
fn set(variables: &mut Vec<Value>, name: &str, value: Option<&str>) {
    let employed = employed_at(variables, name);
    let Some(variable) = employed.and_then(|at| variables.get_mut(at)) else {
        variables.push(match value {
            None => json!({ "secret": true, "name": name }),
            Some(value) => json!({ "name": name, "value": value }),
        });
        return;
    };
    let Some(fields) = variable.as_object_mut() else {
        return;
    };
    let Some(value) = value else {
        // Le type de la valeur suit : `model` le lit à côté de `secret`.
        let kind = fields
            .get("value")
            .and_then(|value| value.get("type"))
            .cloned();
        fields.shift_remove("value");
        fields.insert("secret".to_owned(), true.into());
        if let Some(kind) = kind {
            fields.insert("type".to_owned(), kind);
        }
        return;
    };
    let field = fields.entry("value").or_insert(Value::Null);
    let place = place_of_text(field);
    if let Some(text) = field.pointer_mut(&place) {
        *text = value.into();
    }
}

/// Texte de chaque variable ordinaire de ces lignes, tel qu'écrit. Même règle qu'[`employed_at`], en une seule passe.
pub fn employed_texts(variables: &[Value]) -> HashMap<String, String> {
    let is_plain = |line: &&Value| line["disabled"] != true && !sensitive::is_secret(line);
    let named = variables.iter().filter(is_plain);
    let named = named.filter_map(|line| Some((line["name"].as_str()?, text_of(&line["value"]))));
    named.map(|(name, text)| (name.to_owned(), text)).collect()
}

/// Texte d'une valeur, sans son type ni ses autres variantes.
pub fn text_of(value: &Value) -> String {
    match value.pointer(&place_of_text(value)) {
        Some(Value::String(text)) => text.clone(),
        None | Some(Value::Null) => String::new(),
        Some(other) => other.to_string(),
    }
}

/// Pointeur du texte d'une valeur seule, typée ou à variantes : la variante choisie, sinon la première.
fn place_of_text(value: &Value) -> String {
    let variants = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let is_chosen = |variant: &Value| variant["selected"] == true;
    let rank = variants.iter().position(is_chosen).unwrap_or_default();
    let places = [
        format!("/{rank}/value/data"),
        format!("/{rank}/value"),
        "/data".to_owned(),
    ];
    let mut places = places.into_iter();
    places
        .find(|place| value.pointer(place).is_some())
        .unwrap_or_default()
}
