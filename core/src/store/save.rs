//! Enregistrer un fichier : retoucher le texte du disque, sans jamais écraser celui d'un autre.

use super::{Collection, Hash, RelPath, Snapshot, Writes, disk, path};
use crate::error::{Code, Error, Result};
use crate::{files, yaml};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{MutexGuard, PoisonError};

/// Issue d'un enregistrement. `T` : [`Snapshot`], ou le texte brut et son empreinte.
pub enum Saved<T = Snapshot> {
    /// Le fichier n'aurait pas changé d'un octet : il n'a pas été touché.
    Unchanged,
    Written(T),
    /// Le fichier n'est pas celui dont l'appelant est parti. Rien n'est écrit : à lui de comparer.
    Conflict {
        /// `None` : le fichier a disparu.
        disk: Option<T>,
    },
}

/// Sans le contenu, qui peut porter un secret.
impl<T> fmt::Debug for Saved<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unchanged => "Unchanged",
            Self::Written(_) => "Written(..)",
            Self::Conflict { .. } => "Conflict { .. }",
        })
    }
}

impl<T> Saved<T> {
    fn map<U>(self, with: impl Fn(T) -> Result<U>) -> Result<Saved<U>> {
        Ok(match self {
            Self::Unchanged => Saved::Unchanged,
            Self::Written(now) => Saved::Written(with(now)?),
            Self::Conflict { disk } => Saved::Conflict {
                disk: disk.map(with).transpose()?,
            },
        })
    }
}

/// Texte de chaque fichier avant nos modifications de la session, par emplacement réel.
pub(super) type Originals = HashMap<PathBuf, Original>;

pub(super) struct Original {
    pub text: String,
    /// Dernier contenu que nous avons écrit. Un autre sur le disque vient d'un autre programme : `text` ne vaut
    /// alors plus rien.
    pub written: Hash,
    /// Un geste a écrit par-dessus le changement d'un autre programme, avant que la surveillance ne l'annonce.
    pub is_news: bool,
}

impl Original {
    /// Texte tapé, ou fichier neuf : c'est à lui qu'on revient.
    pub fn of(text: String) -> Self {
        Self {
            written: Hash::of(&text),
            text,
            is_news: false,
        }
    }
}

/// Contenu voulu.
#[derive(Clone, Copy)]
pub(super) enum Wanted<'w> {
    Value(&'w Value),
    Text(&'w str),
}

impl Collection {
    /// Enregistre `wanted` à la place de l'objet lu avec l'empreinte `base`. Seules les lignes concernées
    /// changent ; un objet qui redevient celui d'avant nos modifications rend le texte d'avant, à l'octet
    /// près.
    ///
    /// `base` absente : le fichier ne doit pas exister, il est créé.
    ///
    /// Un fichier changé entre-temps et devenu illisible donne son erreur de lecture, pas un conflit.
    pub fn save(&self, path: &RelPath, base: Option<Hash>, wanted: &Value) -> Result<Saved> {
        let saved = self.store(&mut self.lock(), path, base, Wanted::Value(wanted))?;
        saved.map(|text| Snapshot::of(&text))
    }

    /// Enregistre un texte brut, même s'il n'est pas du YAML valide : c'est ainsi qu'on répare un fichier.
    /// Rend un texte et son empreinte, comme [`Collection::read_text`]. Ce texte devient celui auquel
    /// [`Collection::save`] sait revenir.
    pub fn save_text(
        &self,
        path: &RelPath,
        base: Option<Hash>,
        text: &str,
    ) -> Result<Saved<(String, Hash)>> {
        if text.len() > yaml::MAX_BYTES {
            return Err(yaml::too_large());
        }
        let saved = self.store(&mut self.lock(), path, base, Wanted::Text(text))?;
        saved.map(|text| {
            let hash = Hash::of(&text);
            Ok((text, hash))
        })
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Writes> {
        let mut writes = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        writes.turn += 1;
        writes
    }

    pub(super) fn store(
        &self,
        writes: &mut Writes,
        path: &RelPath,
        base: Option<Hash>,
        wanted: Wanted,
    ) -> Result<Saved<String>> {
        let Some(base) = base else {
            return self.store_new(writes, path, wanted);
        };
        let (file, disk) = match self.load(path) {
            Err(error) if error.code == Code::StoreMissing => {
                return Ok(Saved::Conflict { disk: None });
            }
            loaded => loaded?,
        };
        let hash = Hash::of(&disk);
        if hash != base {
            return Ok(Saved::Conflict { disk: Some(disk) });
        }
        let original = writes.originals.get(&file);
        let original = original.filter(|known| known.written == hash);
        let original = original.map(|known| known.text.clone());
        let text = match wanted {
            Wanted::Value(value) => edit(&disk, original.as_deref(), value)?,
            Wanted::Text(text) => text.to_owned(),
        };
        let saved = self.write(path, &file, &disk, text)?;
        if let Saved::Written(text) = &saved {
            let known = match wanted {
                Wanted::Value(_) => Original {
                    text: original.unwrap_or(disk),
                    written: Hash::of(text),
                    is_news: false,
                },
                Wanted::Text(_) => Original::of(text.clone()),
            };
            writes.originals.insert(file, known);
        }
        Ok(saved)
    }

    fn store_new(
        &self,
        writes: &mut Writes,
        path: &RelPath,
        wanted: Wanted,
    ) -> Result<Saved<String>> {
        let text = match wanted {
            Wanted::Value(value) => yaml::emit(value)?,
            Wanted::Text(text) => text.to_owned(),
        };
        let file = path::locate(&self.root, path)?;
        if !files::parent(&file).is_dir() {
            return Err(path.parent().refused(Code::StoreParentMissing));
        }
        let created = match self.current(&file, path)? {
            Some(disk) => return Ok(Saved::Conflict { disk: Some(disk) }),
            None => self.create_new(path, &file, text.as_bytes(), None),
        };
        match created {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let disk = self.current(&file, path)?;
                Ok(Saved::Conflict { disk })
            }
            Err(error) => Err(refused(path, error)),
            Ok(()) => {
                writes.originals.insert(file, Original::of(text.clone()));
                // Voir `write`.
                let _ = self.ensure_id();
                Ok(Saved::Written(text))
            }
        }
    }

    /// Texte du disque. `None` : le fichier n'existe pas, ou plus.
    fn current(&self, file: &Path, path: &RelPath) -> Result<Option<String>> {
        match disk::text(&self.root, file, path) {
            Err(error) if error.code == Code::StoreMissing => Ok(None),
            text => text.map(Some),
        }
    }

    /// Crée `file`. `AlreadyExists` s'il existe. `like` : fichier dont il reprend les droits.
    pub(super) fn create_new(
        &self,
        path: &RelPath,
        file: &Path,
        bytes: &[u8],
        like: Option<&Path>,
    ) -> io::Result<()> {
        create_checked(file, bytes, like, || {
            self.check_holds(path, file).map_err(io::Error::other)
        })
    }

    /// À demander juste avant d'écrire à cet emplacement : un `git checkout` a pu en faire un lien.
    pub(super) fn check_holds(&self, path: &RelPath, place: &Path) -> Result<()> {
        match self.root.still_holds(place) {
            true => Ok(()),
            false => Err(path.refused(Code::StoreOutside)),
        }
    }

    /// Remplace `disk`, le contenu lu à l'instant, par `text`. Le verrou couvre la dernière relecture et le
    /// renommage : entre l'application et la commande, le second voit un conflit.
    ///
    /// shortcut: Bruno, Git ou un éditeur ignorent ce verrou. Ce qu'ils écrivent pendant cette fenêtre, de
    /// 60 µs sous Linux et 1 ms sous Windows (9 ms une fois sur cent), est écrasé : aucun des deux systèmes ne
    /// remplace un fichier sous condition. Garder une copie de l'ancien contenu si le cas se présente.
    pub(super) fn write(
        &self,
        path: &RelPath,
        file: &Path,
        disk: &str,
        text: String,
    ) -> Result<Saved<String>> {
        if text == disk {
            return Ok(Saved::Unchanged);
        }
        match self.replace(path, file, disk, &text) {
            // Le fichier est enregistré : une identité impossible à créer sera signalée à qui la demandera.
            Ok(true) => {
                let _ = self.ensure_id();
                Ok(Saved::Written(text))
            }
            Ok(false) => {
                let disk = self.current(file, path)?;
                Ok(Saved::Conflict { disk })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Saved::Conflict { disk: None })
            }
            Err(error) => Err(refused(path, error)),
        }
    }

    /// Faux : le fichier n'est plus `disk`.
    fn replace(&self, path: &RelPath, file: &Path, disk: &str, text: &str) -> io::Result<bool> {
        // Avant d'écrire dans ce dossier, puis avant de renommer. Plus tard encore, le temporaire resté dans
        // l'ancien dossier ferait échouer le renommage.
        let check = || self.check_holds(path, file).map_err(io::Error::other);
        check()?;
        let staged = files::stage(file, text.as_bytes())?;
        let _lock = files::lock_dir(files::parent(file))?;
        staged.replace_if(|| {
            check()?;
            Ok(disk::bytes(file, yaml::MAX_BYTES as u64)? == disk.as_bytes())
        })
    }
}

/// `check` refuse un emplacement où mène un lien : avant d'écrire dans ce dossier, puis avant de donner son nom au fichier.
pub(super) fn create_checked(
    file: &Path,
    bytes: &[u8],
    like: Option<&Path>,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    check()?;
    let staged = files::stage_like(file, bytes, like)?;
    check()?;
    staged.create()
}

/// Notre propre erreur telle quelle ; toute autre est celle d'une écriture impossible.
pub(super) fn refused(path: &RelPath, error: io::Error) -> Error {
    match error.downcast::<Error>() {
        Ok(error) => error,
        Err(error) => path.refused(Code::StoreWrite).caused_by(error),
    }
}

/// Texte à écrire pour obtenir `wanted`. `original` : celui d'avant nos modifications de la session.
pub(super) fn edit(disk: &str, original: Option<&str>, wanted: &Value) -> Result<String> {
    let is_wanted = |text: &str| Ok(yaml::same(&yaml::parse(text)?, wanted));
    if is_wanted(disk)? {
        return Ok(disk.to_owned());
    }
    match original {
        Some(text) if is_wanted(text)? => Ok(text.to_owned()),
        _ => yaml::patch(disk, wanted),
    }
}
