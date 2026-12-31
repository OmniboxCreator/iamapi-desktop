//! Le coffre : un fichier chiffré, plusieurs processus, des secrets rattachés à une collection.
//!
//! **Rien n'est gardé en clair entre deux appels.** Chaque accès relit le fichier : une valeur
//! enregistrée par la CLI est vue par l'application, et inversement. Une écriture prend un verrou,
//! relit, modifie, puis remplace le fichier.
//!
//! **Une erreur ne déclenche jamais d'écriture.** Coffre abîmé, trop récent, clé introuvable ou
//! trousseau verrouillé : le fichier reste tel quel. Une clé n'est créée que pour un coffre absent.

use super::format::{self, Cost, Derivation, Header, Unreadable};
use super::key::{Key, KeyStore};
use super::secret::Secret;
use crate::error::{Code, Error, Result};
use crate::files::{self, FolderId, RESPONSE_TIME};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;
use zeroize::Zeroizing;

mod servers;
mod several;

/// Attente du verrou avant `secrets.busy`. Une écriture prend quelques millisecondes.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// Un coffre plus gros est tenu pour piégé, car sa lecture épuiserait la mémoire. L'écriture s'arrête à la
/// même limite.
const MAX_SIZE: usize = 16 * 1024 * 1024;

/// shortcut: chaque accès déchiffre tout le fichier, garder le contenu en mémoire si un coffre
/// dépasse quelques Mo.
pub struct Vault {
    file: PathBuf,
    source: Source,
    /// Dernière clé vérifiée, avec l'en-tête qu'elle ouvre.
    unlocked: Mutex<Option<(Header, Key)>>,
    wait: Duration,
    /// [`look`], sauf pour l'essai d'un disque qui se tait.
    look: fn(&Path, &Path) -> Place,
}

enum Source {
    Keyring(Box<dyn KeyStore>),
    Passphrase { passphrase: Secret, cost: Cost },
}

/// Contenu déchiffré. `other` garde les champs d'une version future du programme.
#[derive(Default, Serialize, Deserialize)]
struct Content {
    #[serde(default)]
    owners: BTreeMap<Uuid, Owned>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Default, Serialize, Deserialize)]
struct Owned {
    /// Dossiers où l'utilisateur ouvre cette collection : un seul, sauf copies acceptées.
    paths: Vec<String>,
    /// Par emplacement, le dossier qui y était ([`FolderId::lasting`]) : l'UUID est public, lui seul dit si un dossier d'un
    /// autre nom est le même.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    folders: BTreeMap<String, String>,
    #[serde(default)]
    secrets: Vec<Entry>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    scope: String,
    name: String,
    value: Zeroizing<String>,
    /// Serveurs où l'utilisateur a accepté de l'envoyer depuis ce poste : voir [`Vault::accept`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    servers: Vec<String>,
    /// Retirer le dernier accord ne rend pas le privilège du premier envoi.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    revoked: bool,
    /// Un script a écrit sa valeur : voir [`Vault::rewrite`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    scripted: bool,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// Accès aux secrets d'une collection. Seuls [`Vault::attach`], [`Vault::peek`], [`Vault::share`] et
/// [`Vault::relocate`] en délivrent : sans contrôle de l'emplacement, il n'y a pas de quoi appeler
/// [`Vault::get`].
#[derive(Clone, Debug)]
pub struct Owner {
    id: Uuid,
    path: String,
    /// `None` : ce disque ne permet pas de le reconnaître.
    folder: Option<String>,
}

/// Ce que le coffre sait d'une collection ouverte à un emplacement donné.
#[must_use]
#[derive(Debug)]
pub enum Attachment {
    Known(Owner),
    /// Aucun secret pour cet UUID. L'emplacement sera retenu au premier enregistrement.
    New(Owner),
    /// De même, mais ce dossier a des secrets sous un autre UUID, celui de `former` : un collègue a pu le
    /// changer. Demander avant de les recopier ([`Vault::names`], [`Vault::reclaim`]) : une autre
    /// collection a aussi pu prendre la place de la première.
    Renewed {
        owner: Owner,
        former: Owner,
    },
    /// C'est l'ancien dossier, `from`, sous un autre nom : les secrets suivent.
    Moved {
        owner: Owner,
        from: PathBuf,
    },
    /// Un autre dossier porte déjà cet UUID, ou a pu le garder. Demander à l'utilisateur : les deux
    /// partagent leurs secrets ([`Vault::share`]), la copie reçoit un nouvel UUID, ou, si l'autre
    /// dossier n'a pas pu être relu, la collection a été déplacée ([`Vault::relocate`]).
    Copy(Copied),
}

/// À retenir pour `owner` : emplacements connus, et ceux qui les remplacent.
struct Move {
    owner: Owner,
    known: Vec<String>,
    paths: Vec<String>,
}

/// Ce qu'il y a maintenant à un emplacement connu.
enum Place {
    /// Le dossier ouvert. `is_real` : par un autre chemin réel, et non par un lien laissé à l'ancienne place.
    Here { is_real: bool },
    /// Un autre dossier.
    Other,
    /// Rien, dans un dossier parent qui a encore un contenu.
    Gone,
    /// Impossible à dire.
    Unknown,
}

/// Collection copiée, sans accès aux secrets.
#[derive(Debug)]
pub struct Copied {
    owner: Owner,
    /// Dossier déjà connu, à citer dans la question. De préférence un qui n'a pas pu être relu : lui seul
    /// a pu être déplacé. S'il y en a plusieurs, voir [`Copied::unverified`].
    pub original: PathBuf,
    /// Faux si ce dossier n'a pas pu être relu (disque débranché, accès refusé, dossier parent
    /// renommé) : la collection a peut-être été déplacée, et la question doit le proposer. Vrai si tous
    /// les dossiers connus portent encore la collection.
    pub verified: bool,
    unverified: Vec<PathBuf>,
    /// Emplacements connus au moment de la question.
    known: Vec<String>,
    /// Ceux d'entre eux qui ne portent plus la collection : la réponse les fait oublier.
    gone: Vec<String>,
}

impl Copied {
    /// Dossiers qui n'ont pas pu être relus, le plus probable d'abord. S'il y en a plusieurs, deux clones
    /// de même nom par exemple, rien ne dit lequel a été déplacé : demander à l'utilisateur, et mettre sa
    /// réponse dans [`Copied::original`] avant [`Vault::relocate`].
    pub fn unverified(&self) -> &[PathBuf] {
        &self.unverified
    }
}

impl Vault {
    /// Ouvre un coffre dont la clé est dans `keys`, ou en prépare un nouveau. Le fichier et la clé
    /// sont créés au premier enregistrement, pas ici.
    ///
    /// `secrets.passphrase_required` : ce coffre s'ouvre par [`Vault::open_with_passphrase`].
    pub fn open(file: &Path, keys: Box<dyn KeyStore>) -> Result<Self> {
        Self::new(file, Source::Keyring(keys))
    }

    /// Même chose avec une phrase de passe. À proposer dans deux cas : `secrets.passphrase_required`,
    /// ou `secrets.no_key` et `secrets.keyring` tant que le coffre n'existe pas (un serveur sans écran
    /// peut avoir un trousseau que personne ne peut déverrouiller).
    pub fn open_with_passphrase(file: &Path, passphrase: Secret) -> Result<Self> {
        let cost = Cost::DEFAULT;
        Self::new(file, Source::Passphrase { passphrase, cost })
    }

    fn new(file: &Path, source: Source) -> Result<Self> {
        let vault = Self {
            file: file.to_owned(),
            source,
            unlocked: Mutex::new(None),
            wait: LOCK_WAIT,
            look,
        };
        if vault.read()?.is_none()
            && let Source::Passphrase { passphrase, .. } = &vault.source
            && passphrase.expose().is_empty()
        {
            return Err(Error::new(Code::SecretsNoKey, []));
        }
        Ok(vault)
    }

    /// Contrôle l'emplacement d'une collection avant tout accès à ses secrets.
    ///
    /// `still_there` relit un dossier déjà connu et dit s'il porte encore cet UUID. Elle rend telle
    /// quelle toute erreur de lecture, « fichier absent » compris : la question est alors posée.
    ///
    /// shortcut: un déplacement s'enregistre dans le coffre. S'il est en lecture seule ou si le disque est
    /// plein, `secrets.file` : garder l'accord en mémoire si de tels coffres sont employés.
    pub fn attach(
        &mut self,
        id: Uuid,
        path: &Path,
        still_there: impl Fn(&Path) -> io::Result<bool>,
    ) -> Result<Attachment> {
        let (attachment, moved) = self.recognize(id, path, still_there)?;
        let recorded = moved.map_or(Ok(()), |moved| self.record_move(moved));
        match attachment {
            // Déjà connue, elle garde son accès : ne rien retenir coûtera une question le jour où elle change de nom.
            Attachment::Known(_) => {}
            _ => recorded?,
        }
        Ok(attachment)
    }

    /// Comme [`Vault::attach`], sans rien enregistrer : la commande laisse cela à l'application. Une collection
    /// déplacée y garde son ancien emplacement, par lequel ses secrets se lisent encore.
    pub fn peek(
        &self,
        id: Uuid,
        path: &Path,
        still_there: impl Fn(&Path) -> io::Result<bool>,
    ) -> Result<Attachment> {
        let (attachment, _) = self.recognize(id, path, still_there)?;
        let Attachment::Moved { from, .. } = attachment else {
            return Ok(attachment);
        };
        // Un emplacement retenu est toujours en Unicode : rien n'est perdu.
        let path = from.to_string_lossy().into_owned();
        let owner = Owner {
            id,
            path,
            folder: None,
        };
        Ok(Attachment::Moved { owner, from })
    }

    fn recognize(
        &self,
        id: Uuid,
        path: &Path,
        still_there: impl Fn(&Path) -> io::Result<bool>,
    ) -> Result<(Attachment, Option<Move>)> {
        let mut content = self.read()?.unwrap_or_default();
        let owner = owner_at(id, path).or_else(|error| content.known_as(id, path).ok_or(error))?;
        let Some(owned) = content.owners.remove(&id) else {
            return Ok((content.unknown(owner), None));
        };
        if !owned.paths.contains(&owner.path) {
            return Ok(self.recognize_elsewhere(owner, owned, still_there));
        }
        // Un autre dossier au même endroit, par exemple le même dépôt récupéré une seconde fois.
        // shortcut: il garde l'accès sans question, même s'il vient d'un dépôt hostile du même nom. La poser arrêterait aussi un
        // second clone légitime et, pour une collection en sous-dossier de son dépôt, chaque retour de branche : la poser si
        // l'utilisateur accepte ce prix.
        let is_replaced =
            owner.folder.is_some() && owned.folders.get(&owner.path) != owner.folder.as_ref();
        let moved = is_replaced.then(|| Move {
            owner: owner.clone(),
            paths: owned.paths.clone(),
            known: owned.paths,
        });
        Ok((Attachment::Known(owner), moved))
    }

    /// Même UUID, à un emplacement que le coffre ne connaît pas.
    fn recognize_elsewhere(
        &self,
        owner: Owner,
        owned: Owned,
        still_there: impl Fn(&Path) -> io::Result<bool>,
    ) -> (Attachment, Option<Move>) {
        let Owned {
            paths: known,
            folders,
            ..
        } = owned;
        let here = Path::new(&owner.path);
        let (mut kept, mut unverified, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        let mut same = None;
        for (old, place) in known.iter().zip(self.look_at(&known, here)) {
            if let Place::Here { .. } = place {
                same = same.or(Some(old));
            }
            match claim(Path::new(old), &place, &still_there) {
                Some(true) => kept.push(PathBuf::from(old)),
                Some(false) => unverified.push(PathBuf::from(old)),
                None => gone.push(old.clone()),
            }
        }
        // Renommer sur place ne pose pas de question. Une place vide ne prouve rien : la collection a pu être effacée, et ce
        // dossier-ci porter la copie de son UUID.
        let is_renamed = |old: &&String| {
            let is_in_place = Path::new(old).parent() == here.parent();
            is_in_place && owner.folder.is_some() && folders.get(*old) == owner.folder.as_ref()
        };
        let renamed = same.or(gone.iter().find(is_renamed)).map(PathBuf::from);
        if renamed.is_none() && kept.is_empty() && unverified.is_empty() {
            unverified = gone.drain(..).map(PathBuf::from).collect();
        }
        unverified.sort_by_key(|old| Reverse(common_end(old, here)));
        let original = unverified.first().or(kept.last());
        if let Some(original) = original.filter(|_| same.is_none()) {
            let copied = Copied {
                original: original.clone(),
                verified: unverified.is_empty(),
                unverified,
                known,
                gone,
                owner,
            };
            return (Attachment::Copy(copied), None);
        }
        let mut paths = known.clone();
        paths.retain(|old| !gone.contains(old));
        paths.push(owner.path.clone());
        let from = renamed.unwrap_or_default();
        let moved = Move {
            owner: owner.clone(),
            known,
            paths,
        };
        (Attachment::Moved { owner, from }, Some(moved))
    }

    /// Un partage perdu retiendrait le coffre, donc toutes les collections (D-PERF-05) : passé le délai, il est tenu pour
    /// impossible à vérifier.
    fn look_at(&self, known: &[String], here: &Path) -> Vec<Place> {
        let look = self.look;
        let looks = known.iter().map(|old| {
            let (old, here) = (PathBuf::from(old), here.to_owned());
            move || look(&old, &here)
        });
        let places = files::within_each(RESPONSE_TIME, looks).into_iter();
        places
            .map(|place| place.unwrap_or(Place::Unknown))
            .collect()
    }

    /// L'utilisateur confirme que la copie et l'original sont la même collection, par exemple deux
    /// clones du même dépôt. Les deux emplacements sont retenus.
    pub fn share(&mut self, copy: Copied) -> Result<Owner> {
        let Copied { owner, gone, .. } = copy;
        self.update(|content| {
            let Some(owned) = content.owners.get_mut(&owner.id) else {
                return Ok(false);
            };
            let before = owned.paths.clone();
            owned.paths.retain(|path| !gone.contains(path));
            if !owned.paths.contains(&owner.path) {
                owned.paths.push(owner.path.clone());
            }
            Ok(owned.remember(&owner) || owned.paths != before)
        })?;
        Ok(owner)
    }

    /// L'utilisateur répond qu'il a déplacé la collection. Le nouvel emplacement remplace
    /// [`Copied::original`], qui n'a plus accès aux secrets.
    ///
    /// `secrets.copy` si ce dossier n'est pas l'un des [`Copied::unverified`], car il porte alors encore
    /// la collection, ou si un autre processus a changé les emplacements connus : rappeler alors
    /// [`Vault::attach`].
    pub fn relocate(&mut self, copy: Copied) -> Result<Owner> {
        if !copy.unverified.contains(&copy.original) {
            return Err(Error::new(Code::SecretsCopy, []));
        }
        let mut paths = copy.known.clone();
        paths.retain(|old| copy.original != Path::new(old) && !copy.gone.contains(old));
        paths.push(copy.owner.path.clone());
        self.record_move(Move {
            owner: copy.owner.clone(),
            known: copy.known,
            paths,
        })?;
        Ok(copy.owner)
    }

    /// Remplace les emplacements connus, sauf si un autre processus les a changés.
    fn record_move(&self, moved: Move) -> Result<()> {
        let Move {
            owner,
            known,
            paths,
        } = moved;
        self.update(|content| match content.owners.get_mut(&owner.id) {
            // Déjà les nouveaux : un autre processus vient d'enregistrer ce même déplacement.
            Some(now) if now.paths == known || now.paths == paths => {
                let is_moved = now.paths != paths;
                now.paths = paths;
                Ok(now.remember(&owner) || is_moved)
            }
            // Il a enregistré autre chose : la réponse n'est plus sûre.
            _ => Err(Error::new(Code::SecretsCopy, [])),
        })
    }

    /// `scope` distingue les secrets de même nom d'une collection, par exemple par environnement.
    pub fn get(&self, owner: &Owner, scope: &str, name: &str) -> Result<Option<Secret>> {
        let content = self.read()?.unwrap_or_default();
        let mut entries = content.entries(owner)?.iter();
        let entry = entries.find(|entry| entry.is(scope, name));
        Ok(entry.map(|entry| Secret::new(entry.value.as_str())))
    }

    /// Portée, nom et valeur de chaque secret, dans l'ordre d'enregistrement. En une seule lecture du coffre : [`Vault::get`] le
    /// relit et le déchiffre en entier à chaque appel, ce qui se verrait à chaque frappe.
    pub fn all(&self, owner: &Owner) -> Result<Vec<(String, String, Secret)>> {
        let content = self.read()?.unwrap_or_default();
        let entries = content.entries(owner)?.iter();
        let read = |e: &Entry| {
            (
                e.scope.clone(),
                e.name.clone(),
                Secret::new(e.value.as_str()),
            )
        };
        Ok(entries.map(read).collect())
    }

    /// Portée et nom de chaque secret, dans l'ordre d'enregistrement.
    pub fn names(&self, owner: &Owner) -> Result<Vec<(String, String)>> {
        let content = self.read()?.unwrap_or_default();
        let entries = content.entries(owner)?.iter();
        Ok(entries.map(|e| (e.scope.clone(), e.name.clone())).collect())
    }

    pub fn set(&mut self, owner: &Owner, scope: &str, name: &str, value: Secret) -> Result<()> {
        self.set_all(owner, [((scope.to_owned(), name.to_owned()), value)])
    }

    /// Sans effet si le secret n'existe pas.
    pub fn delete(&mut self, owner: &Owner, scope: &str, name: &str) -> Result<()> {
        self.update(|content| {
            let before = content.entries(owner)?.len();
            let Some(owned) = content.owners.get_mut(&owner.id) else {
                return Ok(false);
            };
            owned.secrets.retain(|entry| !entry.is(scope, name));
            Ok(owned.secrets.len() != before)
        })
    }

    /// Contenu du coffre, `None` s'il n'existe pas.
    fn read(&self) -> Result<Option<Content>> {
        Ok(self.read_with_key()?.map(|(_, _, content)| content))
    }

    fn read_with_key(&self) -> Result<Option<(Header, Key, Content)>> {
        let failed = |error| about(&self.file, error);
        let Some(size) = size_of(fs::metadata(&self.file)).map_err(failed)? else {
            return Ok(None);
        };
        let damaged = || Error::new(Code::SecretsDamaged, [path_of(&self.file)]);
        if size > MAX_SIZE as u64 {
            return Err(damaged().caused_by(io::Error::from(io::ErrorKind::FileTooLarge)));
        }
        let bytes = fs::read(&self.file).map_err(failed)?;
        let sealed = format::parse(&bytes).map_err(|unreadable| match unreadable {
            Unreadable::Damaged => damaged(),
            Unreadable::Version => Error::new(Code::SecretsVersion, [path_of(&self.file)]),
        })?;
        let key = self.key(&sealed.header)?;
        let plain = sealed.open(&key).ok_or_else(damaged)?;
        // Le message de serde_json peut citer le contenu : il n'est pas joint.
        let content = serde_json::from_slice(&plain).map_err(|_| damaged())?;
        Ok(Some((sealed.header, key, content)))
    }

    /// Clé qui ouvre `header` : celle déjà vérifiée, sinon la source est interrogée.
    fn key(&self, header: &Header) -> Result<Key> {
        let mut unlocked = self.unlocked.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, key)) = unlocked.as_ref().filter(|(known, _)| known == header) {
            return Ok(key.clone());
        }
        let key = self.source.find(header, &self.file)?;
        *unlocked = Some((header.clone(), key.clone()));
        Ok(key)
    }

    /// Verrou, relecture, modification, remplacement. `change` rend `false` s'il n'y a rien à écrire.
    fn update(&self, change: impl FnOnce(&mut Content) -> Result<bool>) -> Result<()> {
        let _lock = self.lock()?;
        let (known, mut content) = match self.read_with_key()? {
            Some((header, key, content)) => (Some((header, key)), content),
            None => (None, Content::default()),
        };
        if !change(&mut content)? {
            return Ok(());
        }
        let (header, key) = match known {
            Some(known) => known,
            None => self.source.create(&self.file)?,
        };
        // shortcut: les tampons internes de serde_json ne sont pas effacés de la mémoire, à revoir
        // si la lecture de la mémoire du processus entre dans les menaces retenues.
        let failed = |error| about(&self.file, error);
        let sealed = serde_json::to_vec(&content)
            .map(Zeroizing::new)
            .map_err(io::Error::from)
            .and_then(|plain| format::seal(&header, &key, &plain));
        let bytes = sealed.map_err(failed)?;
        if bytes.len() > MAX_SIZE {
            let mib = (MAX_SIZE >> 20).to_string();
            return Err(Error::new(Code::SecretsTooLarge, [("mib", mib)]));
        }
        files::write_private(&self.file, &bytes).map_err(failed)?;
        let mut unlocked = self.unlocked.lock().unwrap_or_else(PoisonError::into_inner);
        *unlocked = Some((header, key));
        Ok(())
    }

    /// Verrou entre processus, libéré avec le fichier rendu, même si le programme est tué. Il porte
    /// sur un fichier voisin, jamais supprimé : le coffre, lui, est remplacé à chaque écriture.
    fn lock(&self) -> Result<File> {
        let mut name = self.file.clone().into_os_string();
        name.push(".lock");
        let path = PathBuf::from(name);
        let file = files::create_private_dir(files::parent(&path))
            .and_then(|()| size_of(fs::symlink_metadata(&path)))
            .and_then(|_| files::creation(true).create(true).open(&path))
            .map_err(|error| about(&path, error))?;
        let deadline = Instant::now() + self.wait;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(error)) => return Err(about(&path, error)),
                Err(TryLockError::WouldBlock) if Instant::now() >= deadline => {
                    return Err(Error::new(Code::SecretsBusy, []));
                }
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

impl Source {
    /// Clé d'un coffre existant. Aucune n'est créée ici.
    fn find(&self, header: &Header, file: &Path) -> Result<Key> {
        let (keys, mismatch) = match (self, &header.derivation) {
            (Self::Keyring(keys), None) => {
                let missing = Error::new(Code::SecretsKeyMissing, [path_of(file)]);
                let keys = keys.load().map_err(|error| match error.code {
                    // Une phrase de passe n'y changerait rien : ce coffre dépend du trousseau.
                    Code::SecretsNoKey => Error::new(Code::SecretsKeyring, []).caused_by(error),
                    _ => error,
                })?;
                (keys, missing)
            }
            (Self::Passphrase { passphrase, .. }, Some(_)) if passphrase.expose().is_empty() => {
                return Err(Error::new(Code::SecretsPassphraseRequired, []));
            }
            (Self::Passphrase { passphrase, .. }, Some(derivation)) => {
                let key = derivation.key(passphrase.expose());
                let key = key.map_err(|error| about(file, error))?;
                (vec![key], Error::new(Code::SecretsPassphraseWrong, []))
            }
            (Self::Keyring(_), Some(_)) => {
                return Err(Error::new(Code::SecretsPassphraseRequired, []));
            }
            (Self::Passphrase { .. }, None) => {
                return Err(Error::new(Code::SecretsPassphraseUnused, []));
            }
        };
        let own = keys.into_iter().find(|key| key.id() == header.key_id);
        own.ok_or(mismatch)
    }

    /// Clé d'un coffre absent, à appeler sous le verrou.
    fn create(&self, file: &Path) -> Result<(Header, Key)> {
        let (key, derivation) = match self {
            Self::Keyring(keys) => (keyring_key(&**keys, file)?, None),
            Self::Passphrase { passphrase, cost } => {
                let salt = format::random().map_err(|error| about(file, error))?;
                let derivation = Derivation { salt, cost: *cost };
                let key = derivation.key(passphrase.expose());
                (key.map_err(|error| about(file, error))?, Some(derivation))
            }
        };
        let key_id = key.id();
        Ok((Header { key_id, derivation }, key))
    }
}

/// Clé déjà dans le trousseau, laissée par un coffre retiré ou voisin ; sinon une neuve, relue avant
/// usage : un coffre dont la clé n'a pas été gardée serait perdu à la fin de la session.
fn keyring_key(keys: &dyn KeyStore, file: &Path) -> Result<Key> {
    if let Some(key) = keys.load()?.into_iter().next() {
        return Ok(key);
    }
    let key = Key::random().map_err(|error| about(file, error))?;
    keys.store(&key)?;
    let kept = keys.load()?.into_iter().find(|kept| kept.id() == key.id());
    kept.ok_or_else(|| Error::new(Code::SecretsKeyring, []))
}

impl Content {
    /// Collection sans secret sous son UUID. Si plusieurs autres en ont ici, la mieux fournie est sans doute la
    /// dernière : reprendre des secrets les recopie tous.
    fn unknown(&self, owner: Owner) -> Attachment {
        let here = self.owners.iter();
        let here =
            here.filter(|(_, one)| one.paths.contains(&owner.path) && !one.secrets.is_empty());
        let Some((&id, _)) = here.max_by_key(|(_, one)| one.secrets.len()) else {
            return Attachment::New(owner);
        };
        let former = Owner {
            id,
            ..owner.clone()
        };
        Attachment::Renewed { owner, former }
    }

    /// Un dossier effacé ou débranché depuis, sous l'emplacement qu'on lui connaissait. Il garde l'accès qu'il avait : une
    /// copie, elle, existe.
    fn known_as(&self, id: Uuid, path: &Path) -> Option<Owner> {
        let mut known = self.owners.get(&id)?.paths.iter();
        let path = known.find(|known| plain(known) == path)?.clone();
        let folder = None;
        Some(Owner { id, path, folder })
    }

    /// Secrets de `owner`. Une copie ouverte avant le premier enregistrement est refusée ici : son
    /// dossier n'est pas parmi ceux du propriétaire.
    fn entries(&self, owner: &Owner) -> Result<&[Entry]> {
        match self.owners.get(&owner.id) {
            None => Ok(&[]),
            Some(owned) if owned.paths.contains(&owner.path) => Ok(&owned.secrets),
            Some(_) => Err(Error::new(Code::SecretsCopy, [])),
        }
    }
}

impl Owned {
    /// Retient quel dossier est à cet emplacement, et oublie ceux des emplacements qui ne sont plus connus. Faux si rien n'a
    /// changé.
    fn remember(&mut self, owner: &Owner) -> bool {
        let before = self.folders.clone();
        if let Some(folder) = &owner.folder {
            self.folders.insert(owner.path.clone(), folder.clone());
        }
        let paths = &self.paths;
        self.folders.retain(|path, _| paths.contains(path));
        self.folders != before
    }
}

impl Entry {
    fn is(&self, scope: &str, name: &str) -> bool {
        self.scope == scope && self.name == name
    }
}

/// Celui qui ouvre maintenant le dossier `path`.
fn owner_at(id: Uuid, path: &Path) -> Result<Owner> {
    let asked = path.to_owned();
    let found = files::within(RESPONSE_TIME, move || {
        let path = canonical(&asked)?;
        let folder = FolderId::of(Path::new(&path)).ok();
        let folder = folder.and_then(|folder| folder.lasting());
        Ok(Owner { id, path, folder })
    });
    found.unwrap_or_else(|| Err(about(path, io::ErrorKind::TimedOut.into())))
}

/// `old`, où il y a `place`, porte-t-il encore la collection ? `None` : non. `Some(false)` : impossible à vérifier.
///
/// Quand `old` mène au dossier ouvert : un lien laissé à l'ancienne place est oublié ; un autre chemin réel du même
/// dossier (montage lié) reste connu, car un autre processus s'en sert peut-être.
///
/// Un dossier toujours là a gardé la collection, sauf s'il porte un autre UUID : un déplacement emporte le
/// dossier entier, alors qu'une branche Git peut n'en retirer que l'UUID.
fn claim(
    old: &Path,
    place: &Place,
    still_there: impl Fn(&Path) -> io::Result<bool>,
) -> Option<bool> {
    match place {
        Place::Here { is_real } => is_real.then_some(true),
        Place::Other => still_there(old).map_or(Some(false), |there| there.then_some(true)),
        Place::Gone => None,
        Place::Unknown => Some(false),
    }
}

/// Ce qu'il y a maintenant à l'emplacement connu `old`. `here` : le dossier ouvert.
///
/// Un dossier introuvable n'est parti que si son nom a disparu d'un dossier parent qui a encore un contenu.
/// Absent, vide ou illisible, ce parent peut être celui d'un disque débranché ou d'un partage démonté ; un
/// lien mort peut mener à un tel disque.
fn look(old: &Path, here: &Path) -> Place {
    if same_folder(old, here) {
        let is_real = canonical(old).is_ok_and(|real| Path::new(&real) == old);
        return Place::Here { is_real };
    }
    if fs::metadata(old).is_ok() {
        return Place::Other;
    }
    let absent = |error: io::Error| error.kind() == io::ErrorKind::NotFound;
    let occupied = |dir: &Path| {
        fs::read_dir(dir).is_ok_and(|mut entries| matches!(entries.next(), Some(Ok(_))))
    };
    let gone = fs::symlink_metadata(old).is_err_and(absent) && old.parent().is_some_and(occupied);
    if gone { Place::Gone } else { Place::Unknown }
}

/// Nombre de noms communs à la fin des deux chemins : renommer un dossier ne change pas ce qui le suit.
fn common_end(a: &Path, b: &Path) -> usize {
    let pairs = a.components().rev().zip(b.components().rev());
    pairs.take_while(|(a, b)| a == b).count()
}

/// Par l'identité du dossier : sous Linux, un montage lié ou un disque insensible à la casse donne à un
/// seul dossier plusieurs chemins réels.
#[cfg(unix)]
fn same_folder(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let identity = |path| fs::metadata(path).map(|found| (found.dev(), found.ino()));
    matches!((identity(a), identity(b)), (Ok(a), Ok(b)) if a == b)
}

/// Le système rend un seul chemin réel par dossier, avec la casse du disque.
#[cfg(not(unix))]
fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((canonical(a), canonical(b)), (Ok(a), Ok(b)) if a == b)
}

/// Chemin réel : un même dossier atteint par un lien n'est pas une copie.
fn canonical(path: &Path) -> Result<String> {
    let real = fs::canonicalize(path).map_err(|error| about(path, error))?;
    let text = real.into_os_string().into_string();
    text.map_err(|_| Error::new(Code::SecretsFolderName, [path_of(path)]))
}

/// Sous Windows, un chemin réel commence par `\\?\`.
fn plain(path: &str) -> &Path {
    Path::new(path.strip_prefix(r"\\?\").unwrap_or(path))
}

/// Taille d'un fichier ordinaire, `None` s'il est absent. Refuse le reste : ouvrir un tube attendrait sans
/// fin, un périphérique n'a pas de taille, et un lien ferait écrire ailleurs.
fn size_of(found: io::Result<fs::Metadata>) -> io::Result<Option<u64>> {
    match found {
        Ok(found) if found.is_file() => Ok(Some(found.len())),
        Ok(_) => Err(io::Error::other("ce n'est pas un fichier ordinaire")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn about(path: &Path, error: io::Error) -> Error {
    Error::new(Code::SecretsFile, [path_of(path)]).caused_by(error)
}

fn path_of(path: &Path) -> (&'static str, String) {
    ("path", path.display().to_string())
}

#[cfg(test)]
mod tests;
