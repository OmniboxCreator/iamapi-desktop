//! Identité de la collection : `iamapi.json`, à la racine, `{"id": "<uuid>"}`.
//!
//! Les secrets de l'utilisateur en dépendent (D-SEC-05). Un fichier illisible est donc une erreur, jamais une
//! absence : le remplacer couperait la collection de ses secrets. Et s'il disparaît pendant la session, c'est le
//! même qui revient : Git l'enlève en passant à une branche qui ne l'a pas. Git ne remplace pas pour autant le dossier de la
//! collection : un autre mis à sa place n'a pas droit à cette identité.

use super::path::{Root, locate, reach};
use super::{Collection, RelPath, disk};
use crate::error::{Code, Error, Result};
use crate::files::{self, FolderId};
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};
use uuid::Uuid;

pub(super) const FILE: &str = "iamapi.json";

/// Bien plus que nécessaire : le fichier tient en une ligne.
const MAX_BYTES: u64 = 64 << 10;

/// Le dossier `root` porte-t-il cet UUID ? Pour [`Vault::attach`](crate::vault::Vault::attach).
///
/// Toute erreur est rendue telle quelle, « fichier absent » compris : un faux « non » donnerait les secrets à
/// une copie. Un `iamapi.json` illisible est une erreur aussi, comme un dossier qui ne répond pas.
pub fn holds(root: &Path, id: Uuid) -> io::Result<bool> {
    let found = reach(root, |root| read(&root))?;
    Ok(found.id == id)
}

/// Contenu lisible de `iamapi.json`.
#[derive(Clone)]
pub(super) struct Identity {
    pub id: Uuid,
    fields: Map<String, Value>,
    pub text: Vec<u8>,
}

/// Identité de la session, et le dossier où elle est. `None` : ce disque ne permet pas de le reconnaître.
pub(super) struct Known {
    identity: Identity,
    folder: Option<FolderId>,
}

impl Known {
    pub fn read(root: &Root) -> io::Result<Self> {
        // Avant de lire : l'identité lue ne doit pas passer à un dossier qui prendrait sa place entre-temps.
        let folder = FolderId::of(root.path()).ok();
        let identity = read(root)?;
        Ok(Self { identity, folder })
    }
}

impl Identity {
    fn new(id: Uuid, mut fields: Map<String, Value>) -> Self {
        fields.insert("id".to_owned(), id.to_string().into());
        let text = format!("{:#}\n", Value::Object(fields.clone())).into_bytes();
        Self { id, fields, text }
    }
}

impl Collection {
    /// Identité de la collection. `None` : pas de fichier, par exemple dans une copie faite par Bruno. S'il
    /// disparaît pendant la session, c'est encore l'identité connue, sauf si un autre dossier a pris la place.
    pub fn id(&self) -> Result<Option<Uuid>> {
        Ok(self.identity()?.map(|identity| identity.id))
    }

    /// Identité de la collection, créée si elle manque. Deux processus au même instant ont la même. Un fichier
    /// disparu pendant la session est remis à l'octet près : sur deux branches, Git n'y voit pas de conflit.
    pub fn ensure_id(&self) -> Result<Uuid> {
        if let Some(identity) = self.on_disk()? {
            return Ok(identity.id);
        }
        let known = self.remembered();
        let identity = known.map_or_else(|| Ok(Identity::new(new_id()?, Map::new())), Ok)?;
        let created = place(&self.root)
            .and_then(|file| files::stage(&file, &identity.text))
            .and_then(files::Staged::create);
        match created {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(unwritable(error)),
            // Relu : un autre processus a pu le créer au même instant.
            _ => {
                let created = self.on_disk()?.map(|identity| identity.id);
                created.ok_or_else(|| unreadable(ErrorKind::NotFound.into()))
            }
        }
    }

    /// Donne à la collection une identité neuve : l'utilisateur répond que c'est une copie. Les autres
    /// champs du fichier sont gardés.
    pub fn renew_id(&self) -> Result<Uuid> {
        let fields = self.identity()?.map(|identity| identity.fields);
        let identity = Identity::new(new_id()?, fields.unwrap_or_default());
        let folder = FolderId::of(self.root.path()).ok();
        place(&self.root)
            .and_then(|file| files::write_atomic(&file, &identity.text))
            .map_err(unwritable)?;
        let id = identity.id;
        *self.known() = Some(Known { identity, folder });
        Ok(id)
    }

    /// Celle du disque ou, si le fichier a disparu, celle de la session.
    fn identity(&self) -> Result<Option<Identity>> {
        Ok(self.on_disk()?.or_else(|| self.remembered()))
    }

    /// Celle de la session, sauf si un autre dossier a pris la place de celui où elle était. Absent ou vide, il est sans doute
    /// sur un disque débranché : il n'y a rien là qui se servirait de cette identité.
    fn remembered(&self) -> Option<Identity> {
        let known = self.known();
        let Known { identity, folder } = known.as_ref()?;
        let root = self.root.path();
        let is_empty = || fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_none());
        let is_ours = match FolderId::of(root) {
            Ok(now) => folder.as_ref() == Some(&now) || is_empty(),
            Err(error) => error.kind() == ErrorKind::NotFound,
        };
        is_ours.then(|| identity.clone())
    }

    /// Lit `iamapi.json` et le retient pour la session.
    fn on_disk(&self) -> Result<Option<Identity>> {
        if !self.root.still_holds(self.root.path()) {
            return Err(RelPath::default().child(FILE).refused(Code::StoreOutside));
        }
        match Known::read(&self.root) {
            Ok(known) => {
                let identity = known.identity.clone();
                *self.known() = Some(known);
                Ok(Some(identity))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(unreadable(error)),
        }
    }

    fn known(&self) -> MutexGuard<'_, Option<Known>> {
        self.identity.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Identité et champs du fichier. Sans UUID lisible, c'est une erreur.
pub(super) fn read(root: &Root) -> io::Result<Identity> {
    let text = disk::bytes(&place(root)?, MAX_BYTES)?;
    let fields: Map<String, Value> = serde_json::from_slice(&text)?;
    let id = fields.get("id").and_then(Value::as_str);
    let id = id.and_then(|id| Uuid::parse_str(id).ok());
    let id = id.ok_or(ErrorKind::InvalidData)?;
    Ok(Identity { id, fields, text })
}

/// Un lien est refusé : il donnerait l'identité d'une autre collection, ou ferait créer le fichier qu'il désigne.
fn place(root: &Root) -> io::Result<PathBuf> {
    let file = locate(root, &RelPath::default().child(FILE)).map_err(io::Error::other)?;
    if file != root.path().join(FILE) {
        return Err(io::Error::other("iamapi.json est un lien"));
    }
    Ok(file)
}

fn new_id() -> Result<Uuid> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| unwritable(io::Error::other(error)))?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}

fn unreadable(error: io::Error) -> Error {
    Error::new(Code::StoreIdentity, []).caused_by(error)
}

fn unwritable(error: io::Error) -> Error {
    Error::new(Code::StoreWrite, [("path", FILE.to_owned())]).caused_by(error)
}
