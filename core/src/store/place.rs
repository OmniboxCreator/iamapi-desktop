//! Donner un nom et une place sur le disque, sans jamais remplacer ce qui s'y trouve.

use super::gesture::inherited;
use super::name::{file_stem, fold, is_reserved, numbered};
use super::save::{Original, Wanted, edit, refused};
use super::tree::{Kind, Level, Node};
use super::undo::Step;
use super::{Collection, Done, Hash, RelPath, Rewritten, SETTINGS, Writes, copy, disk, path};
use crate::error::{Code, Result};
use crate::{files, yaml};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Attente d'un fichier ou d'un dossier que Windows refuse de déplacer, car un programme le tient.
const HELD_WAIT: Duration = Duration::from_secs(1);

/// Où mettre un élément, et sous quel nom.
pub(super) struct Target<'t> {
    pub parent: &'t RelPath,
    pub level: &'t Level,
    pub stem: &'t str,
    /// Avec son point, ou vide.
    pub extension: &'t str,
    /// Premier numéro essayé : au-delà de 1 pour une copie.
    pub first: u32,
    /// Nom que l'élément quitte, dans ce même dossier.
    pub own: Option<&'t str>,
    /// Dossier qui vient ici avec tout son contenu.
    pub folder: Option<&'t RelPath>,
}

impl Collection {
    pub(super) fn bytes(&self, path: &RelPath, file: &Path) -> Result<Vec<u8>> {
        self.check_holds(path, file)?;
        disk::bytes(file, yaml::MAX_BYTES as u64).map_err(|error| disk::read_error(error, path))
    }

    /// Premier nom libre, et son numéro.
    pub(super) fn free_name(&self, target: &Target, first: u32) -> Result<(String, u32)> {
        self.check_holds(target.parent, &target.level.dir)?;
        let entries = fs::read_dir(&target.level.dir).and_then(|entries| {
            let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
            names.collect::<io::Result<Vec<_>>>()
        });
        let names = entries.map_err(|error| {
            let code = Code::StoreParentMissing;
            target.parent.refused(code).caused_by(error)
        })?;
        let others = names
            .iter()
            .filter(|name| Some(name.as_str()) != target.own);
        let taken: HashSet<_> = others.map(|name| fold(name)).collect();
        let is_free = |name: &str| {
            let path = target.parent.child(name);
            let is_shown = !is_reserved(name) && !target.level.ignored.contains(path.as_str());
            is_shown && !taken.contains(&fold(name)) && !self.hides(target, &path)
        };
        // Un nom venu d'ailleurs peut être déjà au plus long.
        let short = file_stem(target.stem);
        let stem = |n| if n == 1 { target.stem } else { &short };
        let names = (first..).map(|n| (numbered(stem(n), n) + target.extension, n));
        let mut free = names.filter(|(name, _)| is_free(name));
        free.next()
            .ok_or_else(|| target.parent.refused(Code::StoreWrite))
    }

    /// Venu à `path`, le dossier verrait-il disparaître de l'arbre une partie de son contenu, à cause de
    /// `extensions.bruno.ignore` ?
    fn hides(&self, target: &Target, path: &RelPath) -> bool {
        let ignored = &target.level.ignored;
        let inside = ignored
            .iter()
            .filter_map(|ignored| ignored.strip_prefix(path.as_str())?.strip_prefix('/'));
        let mut inside = inside.filter_map(|rest| Some(target.folder?.child(rest)));
        inside.any(|inside| {
            let place = path::locate(&self.root, &inside);
            let is_there = place.is_ok_and(|place| fs::symlink_metadata(place).is_ok());
            is_there && !ignored.contains(inside.as_str())
        })
    }

    /// Crée un fichier dont `content` donne les octets, d'après son nom sans extension et son numéro. Rend aussi son
    /// empreinte.
    pub(super) fn add_file(
        &self,
        writes: &mut Writes,
        target: &Target,
        like: Option<&Path>,
        content: impl Fn(&str, u32) -> Result<Vec<u8>>,
    ) -> Result<(RelPath, Hash)> {
        let mut first = target.first;
        loop {
            // Entre l'application et la commande, deux noms qui ne diffèrent que par la casse seraient tous deux libres.
            let _lock = self.reserve(target)?;
            let (name, n) = self.free_name(target, first)?;
            let path = target.parent.join(&name)?;
            let file = target.level.dir.join(&name);
            let bytes = content(split_extension(&name, false).0, n)?;
            match self.create_new(&path, &file, &bytes, like) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => first = n + 1,
                Err(error) => return Err(refused(&path, error)),
                Ok(()) => {
                    let hash = Hash::of(&bytes);
                    writes.arrive(&path, file, bytes);
                    return Ok((path, hash));
                }
            }
        }
    }

    pub(super) fn add_folder(
        &self,
        writes: &mut Writes,
        target: &Target,
        settings: &str,
    ) -> Result<RelPath> {
        let mut first = target.first;
        loop {
            let lock = self.reserve(target)?;
            let (name, n) = self.free_name(target, first)?;
            let path = target.parent.join(&name)?;
            let dir = target.level.dir.join(&name);
            self.check_holds(&path, &dir)?;
            match fs::create_dir(&dir) {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => first = n + 1,
                Err(error) => return Err(refused(&path, error)),
                Ok(()) => {
                    drop(lock);
                    let file = path.child(SETTINGS);
                    let saved = self.store(writes, &file, None, Wanted::Text(settings));
                    if saved.is_err() {
                        // Encore vide : seul un dossier vide est retiré.
                        let _ = fs::remove_dir(&dir);
                    }
                    return saved.map(|_| path);
                }
            }
        }
    }

    /// Met un fichier sous un autre nom ou dans un autre dossier, et change son contenu au passage, sauf s'il est
    /// illisible. `change` reçoit son nouveau nom, sans extension.
    pub(super) fn move_file(
        &self,
        writes: &mut Writes,
        node: &Node,
        target: &Target,
        change: impl Fn(&mut Value, &str) -> Result<()>,
    ) -> Result<Done> {
        let from = &node.path;
        let old = disk::exact(path::locate(&self.root, from)?);
        let bytes = self.bytes(from, &old)?;
        let before = Hash::of(&bytes);
        let is_news = writes.is_news(&old, before);
        let (name, _) = self.free_name(target, target.first)?;
        let new = target.level.dir.join(&name);
        if old == new || is_same(&old, &new) {
            return self.rename_in_place(writes, node, target, (&old, &new), &name, change);
        }
        let is_readable = node.error.is_none();
        let content = |stem: &str, _| changed(&bytes, is_readable, |value| change(value, stem));
        let (path, after) = self.add_file(writes, target, Some(&old), content)?;
        writes.set_news(&target.level.dir.join(path.name()), is_news);
        let mut rewritten = Vec::new();
        if before != after {
            rewritten.push(Rewritten {
                path: path.clone(),
                before: Some(before),
                after,
            });
        }
        if matches!(node.kind, Kind::Environment) {
            // Avant de retirer l'ancien : coupé ici, tout ce qui est cité existe encore.
            rewritten.append(&mut self.cite(writes, from, &path)?);
        }
        self.remove_moved(from, &old, &bytes)
            .map_err(|error| refused(from, error))?;
        writes.leave(&old, None);
        Ok(Done { path, rewritten })
    }

    /// Même fichier pour ce disque, qui ne distingue pas la casse ou l'écriture des accents : il change de nom d'un coup.
    fn rename_in_place(
        &self,
        writes: &mut Writes,
        node: &Node,
        target: &Target,
        (old, new): (&Path, &Path),
        name: &str,
        change: impl Fn(&mut Value, &str) -> Result<()>,
    ) -> Result<Done> {
        let path = target.parent.join(name)?;
        if old != new {
            let _lock = self.reserve(target)?;
            self.rename_to_free(&node.path, old, new)?;
            writes.moved((&node.path, &path), (old, new));
        }
        let stem = split_extension(name, false).0;
        let mut rewritten = Vec::new();
        if node.error.is_none() {
            rewritten.extend(self.retouch(writes, &path, None, |value| change(value, stem))?);
        }
        if matches!(node.kind, Kind::Environment) {
            rewritten.append(&mut self.cite(writes, &node.path, &path)?);
        }
        Ok(Done { path, rewritten })
    }

    /// Retire l'ancien fichier, s'il est toujours celui qui a été recopié.
    ///
    /// shortcut: même fenêtre que `write`, contre un programme qui ignore notre verrou.
    pub(super) fn remove_moved(&self, path: &RelPath, old: &Path, bytes: &[u8]) -> io::Result<()> {
        let check = || self.check_holds(path, old).map_err(io::Error::other);
        check()?;
        let _lock = files::lock_dir(files::parent(old))?;
        files::while_held(HELD_WAIT, || {
            check()?;
            if disk::bytes(old, yaml::MAX_BYTES as u64)? != bytes {
                return Err(io::Error::other("modifié pendant son déplacement"));
            }
            fs::remove_file(old)
        })
    }

    pub(super) fn move_folder(
        &self,
        writes: &mut Writes,
        from: &RelPath,
        target: &Target,
    ) -> Result<RelPath> {
        let old = disk::exact(path::locate(&self.root, from)?);
        let _lock = self.reserve(target)?;
        let (name, _) = self.free_name(target, target.first)?;
        if target.own == Some(name.as_str()) {
            return Ok(from.clone());
        }
        let path = target.parent.join(&name)?;
        let new = target.level.dir.join(&name);
        self.rename_to_free(from, &old, &new)?;
        writes.moved((from, &path), (&old, &new));
        Ok(path)
    }

    /// Donne à un dossier un nom libre. Pris à l'instant par un autre programme, ce nom est une erreur. Un changement de
    /// casse seule vaut aussi pour un fichier, si le disque ne la distingue pas.
    ///
    /// Le nom est d'abord réservé : sous Windows, renommer un dossier remplacerait un fichier de ce nom. Un dossier vide,
    /// lui, peut être remplacé, et lui seul.
    ///
    /// shortcut: un partage réseau de Windows ne sait pas remplacer un dossier vide. Il faut alors libérer le nom juste
    /// avant de renommer : un fichier créé sous ce nom par un autre poste entre ces deux appels serait perdu. Employer
    /// `MoveFileExW` sans remplacement, qui demande `unsafe`, si le cas se présente.
    pub(super) fn rename_to_free(&self, path: &RelPath, old: &Path, new: &Path) -> Result<()> {
        let check = |place| self.check_holds(path, place).map_err(io::Error::other);
        // Windows refuse tant qu'un programme tient l'élément.
        let renamed = files::while_held(HELD_WAIT, || {
            check(old)?;
            check(files::parent(new))?;
            match is_same(old, new) {
                true => fs::rename(old, new),
                false => take_name(old, new),
            }
        });
        renamed.map_err(|error| refused(path, error))
    }

    /// Copie un dossier à l'abri des regards, puis lui donne son nom : jamais de copie à moitié faite dans l'arbre.
    pub(super) fn copy_folder(
        &self,
        writes: &mut Writes,
        node: &Node,
        target: &Target,
        change: impl Fn(&mut Value, &str, u32) -> Result<()>,
    ) -> Result<RelPath> {
        let from = target.level.dir.join(node.path.name());
        self.check_holds(&node.path, &from)?;
        let mut hidden = tempfile::Builder::new();
        hidden.prefix(".iamapi-").suffix(".tmp");
        let copied = hidden.tempdir_in(&target.level.dir);
        let copied = copied.map_err(|error| refused(&node.path, error))?;
        let rights = copy::folder(&from, copied.path(), &node.path, |path, place| {
            self.check_holds(path, place)
        })?;
        let _lock = self.reserve(target)?;
        let (name, n) = self.free_name(target, target.first)?;
        let path = target.parent.join(&name)?;
        if node.error.is_none() {
            let settings = copied.path().join(SETTINGS);
            let (text, like) = match disk::bytes(&settings, yaml::MAX_BYTES as u64) {
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    let mut value = json!({ "info": { "type": "folder" }, "request": inherited() });
                    change(&mut value, &name, n)?;
                    (yaml::emit(&value)?.into_bytes(), None)
                }
                Err(error) => return Err(disk::read_error(error, &node.path)),
                Ok(bytes) => {
                    let text = changed(&bytes, true, |value| change(value, &name, n))?;
                    (text, Some(from.join(SETTINGS)))
                }
            };
            // Recopié, il peut être en lecture seule : un autre prend sa place.
            let removed = like.as_ref().map_or(Ok(()), |_| fs::remove_file(&settings));
            removed
                .and_then(|()| self.create_new(&path, &settings, &text, like.as_deref()))
                .map_err(|error| refused(&path, error))?;
        }
        let place = target.level.dir.join(&name);
        self.rename_to_free(&path, copied.path(), &place)?;
        // Son ancien nom n'existe plus : rien à effacer.
        copy::restore(rights, &copied.keep(), &place);
        writes.moved.push((None, Some(place)));
        // Voir `write`.
        let _ = self.ensure_id();
        Ok(path)
    }

    /// Réserve le dossier de `target` entre les processus. Sous Windows, c'est déjà y écrire.
    fn reserve(&self, target: &Target) -> Result<fs::File> {
        let dir = &target.level.dir;
        self.check_holds(target.parent, dir)?;
        files::lock_dir(dir).map_err(|error| refused(&target.parent.child(target.stem), error))
    }
}

/// Donne à un dossier le nom `new`, que rien ne porte.
pub(super) fn take_name(old: &Path, new: &Path) -> io::Result<()> {
    fs::create_dir(new)?;
    fs::rename(old, new).or_else(|error| {
        fs::remove_dir(new)?;
        match cfg!(windows) {
            true => fs::rename(old, new),
            false => Err(error),
        }
    })
}

/// Deux écritures du nom d'un même élément ? Un disque qui ne distingue ni la casse ni les accents répond aux deux, et n'en
/// liste qu'une. Sinon `new`, même créé à l'instant, est l'élément d'un autre.
fn is_same(old: &Path, new: &Path) -> bool {
    let key = |place: &Path| place.file_name().map(|name| fold(&name.to_string_lossy()));
    let is_new = |entry: io::Result<fs::DirEntry>| {
        entry.map_or(true, |entry| {
            Some(entry.file_name().as_os_str()) == new.file_name()
        })
    };
    old != new
        && old.parent() == new.parent()
        && key(old) == key(new)
        && fs::symlink_metadata(new).is_ok()
        && fs::read_dir(files::parent(new)).is_ok_and(|mut entries| !entries.any(is_new))
}

impl Writes {
    /// Fichier que nous venons de créer.
    fn arrive(&mut self, path: &RelPath, file: PathBuf, bytes: Vec<u8>) {
        if let Ok(text) = String::from_utf8(bytes.clone()) {
            self.originals.insert(file.clone(), Original::of(text));
        }
        self.steps.push(Step::Created {
            path: path.clone(),
            file,
            bytes,
        });
    }
}

/// Nom et extension, avec son point. Un dossier n'a pas d'extension.
pub(super) fn split_extension(name: &str, is_folder: bool) -> (&str, &str) {
    let dot = name.rfind('.').filter(|_| !is_folder);
    name.split_at(dot.unwrap_or(name.len()))
}

/// Octets d'un fichier dont l'objet est changé. Illisible, il reste tel quel.
pub(super) fn changed(
    bytes: &[u8],
    is_readable: bool,
    change: impl Fn(&mut Value) -> Result<()>,
) -> Result<Vec<u8>> {
    match std::str::from_utf8(bytes) {
        Ok(text) if is_readable => {
            let mut wanted = yaml::parse(text)?;
            change(&mut wanted)?;
            Ok(edit(text, None, &wanted)?.into_bytes())
        }
        _ => Ok(bytes.to_owned()),
    }
}
