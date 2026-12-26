//! Défaire un geste qui échoue en route.
//!
//! Qui reçoit une erreur croit que rien n'a changé : il garde les chemins et les empreintes qu'il connaît, et ce qui s'y
//! rattache, brouillons et secrets compris. Chaque étape se note donc avec de quoi revenir en arrière.
//!
//! Une étape peut refuser de se défaire : un autre programme vient d'y toucher, par exemple. Elle cesse alors d'être à
//! nous, et la surveillance l'annonce comme l'œuvre d'un autre.

use super::save::Saved;
use super::{Collection, Hash, RelPath, Writes};
use crate::error::{Error, Result};
use std::mem;
use std::path::{Path, PathBuf};

pub(super) enum Step {
    Created {
        path: RelPath,
        file: PathBuf,
        bytes: Vec<u8>,
    },
    Rewrote {
        path: RelPath,
        file: PathBuf,
        before: String,
        after: String,
    },
    /// Dossier, ou fichier dont la casse seule a changé.
    Moved {
        from: RelPath,
        to: RelPath,
        old: PathBuf,
        new: PathBuf,
    },
}

impl Collection {
    /// Joue un geste en entier, ou pas du tout.
    pub(super) fn whole<T>(&self, gesture: impl FnOnce(&mut Writes) -> Result<T>) -> Result<T> {
        let mut writes = self.lock();
        let done = gesture(&mut writes);
        let steps = mem::take(&mut writes.steps).into_iter().rev();
        match done {
            Ok(done) => {
                // Voir `write` : une identité impossible à créer sera signalée à qui la demandera. Un geste sans effet n'en
                // demande pas.
                if steps.len() > 0 {
                    let _ = self.ensure_id();
                }
                Ok(done)
            }
            Err(error) => Err(steps.fold(error, |error, step| self.undo(&mut writes, step, error))),
        }
    }

    /// Rend l'erreur du geste, dont le chemin suit l'élément qui revient.
    pub(super) fn undo(&self, writes: &mut Writes, step: Step, error: Error) -> Error {
        match step {
            Step::Created { path, file, bytes } => match self.remove_moved(&path, &file, &bytes) {
                Ok(()) => writes.leave(&file, None),
                Err(_) => writes.disown(&file),
            },
            Step::Rewrote {
                path,
                file,
                before,
                after,
            } => {
                let hash = Hash::of(&before);
                let saved = self.write(&path, &file, &after, before);
                match writes.originals.get_mut(&file) {
                    Some(known) if matches!(saved, Ok(Saved::Written(_))) => known.written = hash,
                    _ => writes.disown(&file),
                }
            }
            Step::Moved { from, to, old, new } => {
                if self.rename_to_free(&to, &new, &old).is_err() {
                    writes.disown(&new);
                    return error;
                }
                writes.leave(&new, Some(&old));
                return moved_back(error, &from, &to);
            }
        }
        error
    }
}

fn moved_back(mut error: Error, from: &RelPath, to: &RelPath) -> Error {
    if let Some(path) = error.params.get_mut("path")
        && let Some(rest) = path.strip_prefix(to.as_str())
        && (rest.is_empty() || rest.starts_with('/'))
    {
        *path = format!("{from}{rest}");
    }
    error
}

impl Writes {
    /// Élément parti de `old`, avec tout ce qu'il contient. `new` : où il est, s'il n'a pas changé.
    pub fn leave(&mut self, old: &Path, new: Option<&Path>) {
        let is_inside = |file: &PathBuf| file.starts_with(old);
        let inside: Vec<_> = self
            .originals
            .extract_if(|file, _| is_inside(file))
            .collect();
        for (file, original) in inside {
            let place = new.and_then(|new| follow(&file, old, new));
            self.originals.extend(place.map(|place| (place, original)));
        }
        let new = new.map(Path::to_owned);
        self.moved.push((Some(old.to_owned()), new));
    }

    pub fn moved(&mut self, (from, to): (&RelPath, &RelPath), (old, new): (&Path, &Path)) {
        self.leave(old, Some(new));
        self.steps.push(Step::Moved {
            from: from.clone(),
            to: to.clone(),
            old: old.to_owned(),
            new: new.to_owned(),
        });
    }

    fn disown(&mut self, place: &Path) {
        self.originals.retain(|file, _| !file.starts_with(place));
        self.moved.retain(|(_, new)| new.as_deref() != Some(place));
    }
}

/// Où est `file` une fois `old` devenu `new`. `None` : il n'est pas dans `old`.
pub(super) fn follow(file: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = file.strip_prefix(old).ok()?;
    // `join` d'un chemin vide ajouterait une barre à la fin.
    let is_itself = rest.as_os_str().is_empty();
    Some(if is_itself {
        new.to_owned()
    } else {
        new.join(rest)
    })
}
