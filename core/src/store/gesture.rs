//! Gestes sur l'arbre : créer, renommer, dupliquer, déplacer, jeter.
//!
//! - **Aucun ne remplace un fichier.** Un nom pris, même à la casse ou à l'écriture des accents près, en donne un
//!   autre.
//! - **Une coupure ne perd rien.** Un fichier est écrit sous son nouveau nom avant que l'ancien ne soit retiré : au
//!   pire, il en reste deux. Un dossier change de place d'un coup.
//! - **Une erreur ne laisse rien à moitié fait** : ce qui avait commencé est défait (`undo.rs`).
//! - **Un fichier illisible change de nom ou de place tel quel** : seul son `seq` ne peut pas suivre.
//! - **Un lien est refusé** : le geste toucherait ce qu'il désigne. Un voisin qui en est un garde son `seq`, même si
//!   l'élément doit alors se mettre un peu plus loin.

use super::listing::{self, LIMITS};
use super::name::{file_stem, numbered, split_number};
use super::place::{Target, changed, split_extension};
use super::save::{Saved, Wanted, refused};
use super::tree::{Kind, Level, Node};
use super::undo::Step;
use super::{Collection, ENVIRONMENTS, Hash, MANIFEST, RelPath, SETTINGS, Writes};
use super::{disk, order, path, rank, tree};
use crate::error::{Code, Result};
use crate::{files, yaml};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::{self, ErrorKind};
use std::mem;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Essais de retouche d'un fichier qu'un autre programme écrit au même instant.
const ATTEMPTS: usize = 3;

/// Attente d'un élément qu'un autre programme lit, le temps qu'il finisse, avant de dire la corbeille impossible.
const HELD_WAIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewKind {
    Request,
    Folder,
    Environment,
}

/// Élément à créer.
pub struct NewItem {
    pub kind: NewKind,
    /// Nom à afficher, d'où vient celui du fichier.
    pub name: String,
    /// Objet du fichier, complété par le nom et le `seq`. Un dossier sans `request` reçoit `auth: inherit` : sans
    /// cela, il couperait l'authentification de ses requêtes.
    pub value: Value,
}

/// Ce qu'un geste a fait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// Chemin de l'élément après le geste.
    pub path: RelPath,
    /// Fichiers dont le contenu a changé : l'élément s'il existait, ses voisins renumérotés, et ce qui cite un
    /// environnement renommé. Un brouillon parti de `before` peut continuer de `after`. Parti d'un autre contenu, il est
    /// en conflit : un autre programme venait de changer ce fichier. La surveillance l'annonce aussi.
    pub rewritten: Vec<Rewritten>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewritten {
    /// Chemin après le geste.
    pub path: RelPath,
    /// `None` : un `folder.yml` créé pour porter un nom ou un `seq`.
    pub before: Option<Hash>,
    pub after: Hash,
}

impl Collection {
    /// Crée un élément juste après `after`, ou à la fin de `parent`. Un environnement ignore l'un et l'autre.
    pub fn create(
        &self,
        parent: &RelPath,
        after: Option<&RelPath>,
        item: &NewItem,
    ) -> Result<Done> {
        check_name(&item.name)?;
        let value = tree::object(item.value.clone())?;
        self.whole(|writes| match item.kind {
            NewKind::Environment => self.create_environment(writes, &file_stem(&item.name), value),
            _ => self.create_in_tree(writes, parent, after, item, value),
        })
    }

    /// `stem` : nom de fichier voulu, sans extension.
    pub(super) fn create_environment(
        &self,
        writes: &mut Writes,
        stem: &str,
        value: Value,
    ) -> Result<Done> {
        self.check_environments_name()?;
        let parent = RelPath::default().child(ENVIRONMENTS);
        let level = match self.level(&parent) {
            Err(error) if error.code == Code::StoreParentMissing => {
                let dir = path::locate(&self.root, &parent)?;
                self.check_holds(&parent, &dir)?;
                match fs::create_dir(&dir) {
                    // Créé à l'instant par un autre processus.
                    Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                        return Err(refused(&parent, error));
                    }
                    _ => self.level(&parent),
                }
            }
            level => level,
        }?;
        let target = Target {
            parent: &parent,
            level: &level,
            stem,
            extension: ".yml",
            first: 1,
            own: None,
            folder: None,
        };
        // Bruno affiche le nom du fichier : `name` dit la même chose.
        let text = |stem: &str, _| yaml::emit(&named(&value, stem)).map(String::into_bytes);
        let (path, _) = self.add_file(writes, &target, None, text)?;
        Ok(Done {
            path,
            rewritten: Vec::new(),
        })
    }

    /// Un élément nommé `Environments`, sans `environments` : Windows prendrait l'un pour l'autre, et l'environnement créé y
    /// serait une requête. Refusé partout, puisqu'une collection se partage.
    fn check_environments_name(&self) -> Result<()> {
        let (top, dir) = (RelPath::default(), self.root.path());
        let entries = listing::entries(&self.root, &top, dir, LIMITS.entries)?.into_iter();
        let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
        let names = names.filter(|name| name.eq_ignore_ascii_case(ENVIRONMENTS));
        let names: Vec<_> = names.collect();
        match names.first() {
            Some(other) if names.iter().all(|name| name != ENVIRONMENTS) => {
                Err(top.child(other).refused(Code::StoreName))
            }
            _ => Ok(()),
        }
    }

    fn create_in_tree(
        &self,
        writes: &mut Writes,
        parent: &RelPath,
        after: Option<&RelPath>,
        item: &NewItem,
        mut value: Value,
    ) -> Result<Done> {
        let level = self.level_of_tree(parent)?;
        let before = match after {
            Some(after) => index_after(&level.items, after)?,
            None => level.items.len(),
        };
        let is_folder = item.kind == NewKind::Folder;
        set_info(&mut value, "name", item.name.clone().into())?;
        let node = if is_folder {
            set_info(&mut value, "type", "folder".into())?;
            if let Some(value) = value.as_object_mut() {
                value.entry("request").or_insert_with(inherited);
            }
            tree::describe(parent.child("x").child(SETTINGS), Ok(Value::Null))
        } else {
            tree::describe(parent.child("x.yml"), Ok(value.clone()))
        };
        let ranks = rank::insert(&level.items, &node, &item.name, before);
        set_info(&mut value, "seq", ranks.own.into())?;
        // Avant d'écrire quoi que ce soit : un objet impossible à écrire est refusé ici.
        let text = yaml::emit(&value)?;
        let rewritten = self.renumber(writes, ranks.others)?;
        let target = Target {
            parent,
            level: &level,
            stem: &file_stem(&item.name),
            extension: if is_folder { "" } else { ".yml" },
            first: 1,
            own: None,
            folder: None,
        };
        let path = if is_folder {
            self.add_folder(writes, &target, &text)?
        } else {
            let content = |_: &str, _| Ok(text.clone().into_bytes());
            self.add_file(writes, &target, None, content)?.0
        };
        Ok(Done { path, rewritten })
    }

    /// Change le nom affiché et celui du fichier ou du dossier. Chemin vide : le nom de la collection, pas son
    /// dossier. Un environnement cité par `extends` ou par `defaultEnvironment` y change de nom aussi.
    pub fn rename(&self, path: &RelPath, name: &str) -> Result<Done> {
        check_name(name)?;
        self.whole(|writes| self.rename_item(writes, path, name))
    }

    fn rename_item(&self, writes: &mut Writes, path: &RelPath, name: &str) -> Result<Done> {
        let set_name = |value: &mut Value| set_info(value, "name", name.into());
        if path.as_str().is_empty() {
            let manifest = path.child(MANIFEST);
            let rewritten = self.retouch(writes, &manifest, None, set_name)?;
            return Ok(Done {
                path: path.clone(),
                rewritten: Vec::from_iter(rewritten),
            });
        }
        let (mut level, index) = self.own_item(path)?;
        let node = level.items.swap_remove(index);
        let is_environment = matches!(node.kind, Kind::Environment);
        let stem = file_stem(name);
        // Le nom affiché, même en abrégé : validé sans y toucher, il ne doit pas couper celui du fichier.
        if node.name == name || is_environment && node.name == stem {
            return Ok(Done {
                path: path.clone(),
                rewritten: Vec::new(),
            });
        }
        let is_folder = matches!(node.kind, Kind::Folder(_));
        let target = Target {
            parent: &path.parent(),
            level: &level,
            stem: &stem,
            extension: if is_folder { "" } else { ".yml" },
            first: 1,
            own: Some(path.name()),
            folder: is_folder.then_some(path),
        };
        match node.kind {
            Kind::Folder(_) => self.rename_folder(writes, &node, &target, name),
            Kind::Environment => self.move_file(writes, &node, &target, |value, stem| {
                *value = named(value, stem);
                Ok(())
            }),
            Kind::Request { .. } => {
                self.move_file(writes, &node, &target, |value, _| set_name(value))
            }
        }
    }

    fn rename_folder(
        &self,
        writes: &mut Writes,
        node: &Node,
        target: &Target,
        name: &str,
    ) -> Result<Done> {
        let path = self.move_folder(writes, &node.path, target)?;
        let settings = path.child(SETTINGS);
        let place = target.level.dir.join(path.name()).join(SETTINGS);
        let has_settings = fs::symlink_metadata(place).is_ok();
        // Sans `folder.yml`, le nom du dossier suffit s'il dit la même chose.
        if node.error.is_some() || !has_settings && path.name() == name {
            return Ok(Done {
                path,
                rewritten: Vec::new(),
            });
        }
        let set_name = |value: &mut Value| set_info(value, "name", name.into());
        let rewritten = self.retouch(writes, &settings, Some(name), set_name)?;
        Ok(Done {
            path,
            rewritten: Vec::from_iter(rewritten),
        })
    }

    /// Copie un élément juste après lui, dossiers et fichiers de toute sorte compris. Manquent `.git`, `node_modules`
    /// et `target` ; un lien est recopié, pas ce qu'il désigne.
    pub fn duplicate(&self, path: &RelPath) -> Result<Done> {
        self.whole(|writes| self.duplicate_item(writes, path))
    }

    fn duplicate_item(&self, writes: &mut Writes, path: &RelPath) -> Result<Done> {
        let (level, index) = self.own_item(path)?;
        let node = &level.items[index];
        let is_folder = matches!(node.kind, Kind::Folder(_));
        let (stem, number) = split_number(split_extension(path.name(), is_folder).0);
        let target = Target {
            parent: &path.parent(),
            level: &level,
            stem,
            extension: if is_folder { "" } else { ".yml" },
            first: number + 1,
            own: None,
            folder: is_folder.then_some(path),
        };
        let is_environment = matches!(node.kind, Kind::Environment);
        let (_, n) = self.free_name(&target, target.first)?;
        let name = copy_name(&node.name, number, n);
        let ranks = (!is_environment && node.error.is_none())
            .then(|| rank::insert(&level.items, node, &name, index + 1));
        let seq = ranks.as_ref().map(|ranks| ranks.own);
        let rewritten = ranks.map(|ranks| self.renumber(writes, ranks.others));
        let change = |value: &mut Value, stem: &str, n: u32| {
            if is_environment {
                *value = named(value, stem);
            }
            let Some(seq) = seq else {
                return Ok(());
            };
            // Celui du fichier : l'arbre l'abrège.
            let name = value["info"]["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty());
            let name = copy_name(name.unwrap_or(&node.name), number, n);
            set_info(value, "name", name.into())?;
            set_info(value, "seq", seq.into())
        };
        let rewritten = rewritten.transpose()?.unwrap_or_default();
        let path = if is_folder {
            self.copy_folder(writes, node, &target, change)?
        } else {
            let from = path::locate(&self.root, path)?;
            let bytes = self.bytes(path, &from)?;
            let content = |stem: &str, n| {
                changed(&bytes, node.error.is_none(), |value| change(value, stem, n))
            };
            self.add_file(writes, &target, Some(&from), content)?.0
        };
        Ok(Done { path, rewritten })
    }

    /// Met un élément dans `parent`, juste après `after`, ou à la première place. `parent` peut être son dossier : seul
    /// l'ordre change alors.
    pub fn relocate(
        &self,
        path: &RelPath,
        parent: &RelPath,
        after: Option<&RelPath>,
    ) -> Result<Done> {
        self.whole(|writes| self.relocate_item(writes, path, parent, after))
    }

    fn relocate_item(
        &self,
        writes: &mut Writes,
        path: &RelPath,
        parent: &RelPath,
        after: Option<&RelPath>,
    ) -> Result<Done> {
        let (mut from, index) = self.own_item(path)?;
        let node = from.items.swap_remove(index);
        let mut to = self.level_of_tree(parent)?;
        let is_inside = to.dir.starts_with(from.dir.join(path.name()));
        if matches!(node.kind, Kind::Environment) || is_inside {
            return Err(path.refused(Code::StorePlace));
        }
        let is_own = |item: &Node| to.dir == from.dir && item.path.name() == path.name();
        let own = to.items.iter().position(is_own);
        if let Some(own) = own {
            to.items.remove(own);
        }
        let before = match (after, own) {
            (None, _) => 0,
            (Some(after), Some(own)) if after.name() == path.name() => own,
            (Some(after), _) => index_after(&to.items, after)?,
        };
        let mates_before = |index: usize| {
            let mates = to.items[..index].iter();
            mates
                .filter(|item| order::group(item) == order::group(&node))
                .count()
        };
        if own.is_some_and(|own| mates_before(own) == mates_before(before)) {
            return Ok(Done {
                path: path.clone(),
                rewritten: Vec::new(),
            });
        }
        self.place(writes, node, parent, &to, before, own.is_some())
    }

    /// `to` : contenu du dossier `parent`, sans `node`, que `stays` dit y être déjà.
    fn place(
        &self,
        writes: &mut Writes,
        node: Node,
        parent: &RelPath,
        to: &Level,
        before: usize,
        stays: bool,
    ) -> Result<Done> {
        let is_folder = matches!(node.kind, Kind::Folder(_));
        let (stem, extension) = split_extension(node.path.name(), is_folder);
        let target = Target {
            parent,
            level: to,
            stem,
            extension,
            first: 1,
            own: None,
            folder: is_folder.then_some(&node.path),
        };
        if stays && let Some(error) = node.error {
            return Err(error);
        }
        if node.error.is_some() {
            return self.carry(writes, &node, &target);
        }
        let ranks = rank::insert(&to.items, &node, &node.name, before);
        let set_seq = |value: &mut Value| set_info(value, "seq", ranks.own.into());
        let mut rewritten = self.renumber(writes, ranks.others)?;
        if !is_folder && !stays {
            let mut done = self.move_file(writes, &node, &target, |value, _| set_seq(value))?;
            done.rewritten.append(&mut rewritten);
            return Ok(done);
        }
        let path = match stays {
            true => node.path.clone(),
            false => self.move_folder(writes, &node.path, &target)?,
        };
        let file = if is_folder {
            path.child(SETTINGS)
        } else {
            path.clone()
        };
        let name = is_folder.then_some(node.name.as_str());
        rewritten.extend(self.retouch(writes, &file, name, set_seq)?);
        Ok(Done { path, rewritten })
    }

    /// Change de dossier un élément illisible, tel quel.
    fn carry(&self, writes: &mut Writes, node: &Node, target: &Target) -> Result<Done> {
        if target.folder.is_none() {
            return self.move_file(writes, node, target, |_, _| Ok(()));
        }
        Ok(Done {
            path: self.move_folder(writes, &node.path, target)?,
            rewritten: Vec::new(),
        })
    }

    /// Met un élément à la corbeille du système. S'il ne peut pas y aller, il reste en place, avec
    /// `store.no_trash` : rien n'est jamais supprimé pour de bon.
    pub fn trash(&self, path: &RelPath) -> Result<()> {
        self.trash_with(path, to_trash)
    }

    /// Comme [`Collection::trash`], avec la corbeille `bin`. Aucun essai ne doit toucher à la vraie.
    pub fn trash_with(&self, path: &RelPath, bin: impl Fn(&Path) -> io::Result<()>) -> Result<()> {
        let mut writes = self.lock();
        let (level, _) = self.item(path)?;
        let place = level.dir.join(path.name());
        self.discard(path, &place, bin)?;
        writes.leave(&place, None);
        Ok(())
    }

    /// Seul le disque dit si l'élément est parti, et une absence ne prouve rien quand la corbeille a échoué : il a pu
    /// changer de place.
    pub(super) fn discard(
        &self,
        path: &RelPath,
        place: &Path,
        bin: impl Fn(&Path) -> io::Result<()>,
    ) -> Result<()> {
        self.check_holds(path, place)?;
        let thrown = files::while_held(HELD_WAIT, || bin(place));
        let left = fs::symlink_metadata(place);
        let is_gone = matches!(&left, Err(error) if error.kind() == ErrorKind::NotFound);
        let (code, cause) = match (thrown, left) {
            (Ok(()), _) if is_gone => return Ok(()),
            (Err(error), _) if is_gone => (Code::StoreMissing, error),
            (Err(error), _) | (Ok(()), Err(error)) => (Code::StoreNoTrash, error),
            (Ok(()), Ok(_)) => (Code::StoreNoTrash, ErrorKind::Unsupported.into()),
        };
        Err(path.refused(code).caused_by(cause))
    }

    /// Contenu d'un dossier de l'arbre. `environments` n'y est pas : une requête y deviendrait un environnement.
    pub(super) fn level_of_tree(&self, path: &RelPath) -> Result<Level> {
        if path.as_str() == ENVIRONMENTS {
            return Err(path.refused(Code::StorePlace));
        }
        self.level(path)
    }

    pub(super) fn level(&self, path: &RelPath) -> Result<Level> {
        tree::level(&self.root, path)
    }

    /// Rang d'un élément parmi ses voisins : ceux de l'arbre ou, pour un environnement, les autres. Tout autre fichier du
    /// dossier est refusé, `opencollection.yml` et `folder.yml` compris, et le dossier des environnements aussi : ailleurs,
    /// ils n'en seraient plus.
    fn item(&self, path: &RelPath) -> Result<(Level, usize)> {
        let mut level = self.level(&path.parent())?;
        let position = |items: &[Node]| items.iter().position(|item| item.path == *path);
        let index = position(&level.items).or_else(|| {
            let index = position(&level.environments)?;
            level.items = mem::take(&mut level.environments);
            Some(index)
        });
        let index = index.ok_or_else(|| path.refused(Code::StoreMissing))?;
        if path.as_str() == ENVIRONMENTS {
            return Err(path.refused(Code::StorePlace));
        }
        let place = level.dir.join(path.name());
        if fs::read_link(&place).is_ok() {
            return Err(path.refused(Code::StoreLink));
        }
        // Un nom qui n'est pas en Unicode : `path` n'en est qu'une image.
        if let Err(error) = fs::symlink_metadata(&place) {
            let known = level.items[index].error.take();
            return Err(known.unwrap_or_else(|| disk::read_error(error, path)));
        }
        Ok((level, index))
    }

    /// Comme [`Self::item`], pour un geste qui écrit dans l'élément : le `folder.yml` d'un dossier n'est pas un lien non
    /// plus.
    fn own_item(&self, path: &RelPath) -> Result<(Level, usize)> {
        let found = self.item(path)?;
        let settings = found.0.dir.join(path.name()).join(SETTINGS);
        match fs::read_link(settings) {
            Ok(_) => Err(path.child(SETTINGS).refused(Code::StoreLink)),
            Err(_) => Ok(found),
        }
    }

    /// Écrit le `seq` des voisins qui cèdent leur place, dans l'ordre reçu : voir [`rank::Ranks::others`].
    pub(super) fn renumber(
        &self,
        writes: &mut Writes,
        others: Vec<(&Node, i64)>,
    ) -> Result<Vec<Rewritten>> {
        let renumber = |(node, seq): (&Node, i64)| {
            let set_seq = |value: &mut Value| set_info(value, "seq", seq.into());
            let rewritten = match node.kind {
                Kind::Folder(_) => {
                    let settings = node.path.child(SETTINGS);
                    self.retouch(writes, &settings, Some(&node.name), set_seq)
                }
                _ => self.retouch(writes, &node.path, None, set_seq),
            };
            rewritten.transpose()
        };
        others.into_iter().filter_map(renumber).collect()
    }

    /// Change le contenu d'un fichier lisible. `folder` : nom du dossier dont c'est le `folder.yml`, à créer s'il manque.
    pub(super) fn retouch(
        &self,
        writes: &mut Writes,
        path: &RelPath,
        folder: Option<&str>,
        change: impl Fn(&mut Value) -> Result<()>,
    ) -> Result<Option<Rewritten>> {
        for _ in 0..ATTEMPTS {
            let file = disk::exact(path::locate(&self.root, path)?);
            let (known, mut value) = match (disk::text(&self.root, &file, path), folder) {
                (Err(error), Some(name)) if error.code == Code::StoreMissing => {
                    let info = json!({ "name": name, "type": "folder" });
                    (None, json!({ "info": info, "request": inherited() }))
                }
                (text, _) => {
                    let text = text?;
                    let value = yaml::parse(&text)?;
                    (Some(text), value)
                }
            };
            change(&mut value)?;
            let before = known.as_ref().map(Hash::of);
            let is_news = before.is_some_and(|before| writes.is_news(&file, before));
            match self.store(writes, path, before, Wanted::Value(&value))? {
                Saved::Unchanged => return Ok(None),
                Saved::Written(text) => {
                    writes.set_news(&file, is_news);
                    let after = Hash::of(&text);
                    writes.steps.push(rewrote(path, file, known, text));
                    return Ok(Some(Rewritten {
                        path: path.clone(),
                        before,
                        after,
                    }));
                }
                Saved::Conflict { .. } => {}
            }
        }
        Err(path.refused(Code::StoreWrite))
    }

    /// Met à jour ce qui cite l'environnement `from` : `extends` des autres, et le choix par défaut de la collection.
    /// Un fichier illisible est laissé tel quel.
    pub(super) fn cite(
        &self,
        writes: &mut Writes,
        from: &RelPath,
        to: &RelPath,
    ) -> Result<Vec<Rewritten>> {
        let stem = |path: &RelPath| split_extension(path.name(), false).0.to_owned();
        let (old, new) = (stem(from), stem(to));
        let replace = |name: &mut Value| {
            if name.as_str() == Some(old.as_str()) {
                *name = new.as_str().into();
            }
        };
        let mut rewritten = Vec::new();
        for node in self.level(&to.parent())?.environments {
            if node.error.is_some() || node.path == *from {
                continue;
            }
            let file = self.retouch(writes, &node.path, None, |value| {
                match value.get_mut("extends") {
                    Some(Value::Array(names)) => names.iter_mut().for_each(replace),
                    Some(name) => replace(name),
                    None => {}
                }
                Ok(())
            });
            rewritten.extend(file?);
        }
        if tree::manifest(&self.root)?.1.is_none() {
            let manifest = RelPath::default().child(MANIFEST);
            let default = "/extensions/bruno/presets/defaultEnvironment";
            let file = self.retouch(writes, &manifest, None, |value| {
                value.pointer_mut(default).into_iter().for_each(replace);
                Ok(())
            });
            rewritten.extend(file?);
        }
        Ok(rewritten)
    }
}

/// Met un fichier ou un dossier à la corbeille du système.
pub fn to_trash(place: &Path) -> io::Result<()> {
    dua_trash::trash(place)
        .map(drop)
        .map_err(|error| match error.kind() {
            // Le Shell de Windows refuse sans code du système : rien n'y distingue un élément lu à cet instant.
            ErrorKind::Other if cfg!(windows) => io::Error::new(ErrorKind::WouldBlock, error),
            _ => error,
        })
}

pub(crate) fn check_name(name: &str) -> Result<()> {
    match name.trim().is_empty() {
        true => Err(crate::error::Error::new(Code::StoreBlankName, [])),
        false => Ok(()),
    }
}

/// Nom de la copie numéro `n`, quand le fichier recopié porte le numéro `number`.
fn copy_name(name: &str, number: u32, n: u32) -> String {
    let base = name.strip_suffix(numbered("", number).as_str());
    numbered(base.unwrap_or(name), n)
}

fn index_after(items: &[Node], after: &RelPath) -> Result<usize> {
    let index = items.iter().position(|item| item.path == *after);
    index
        .map(|index| index + 1)
        .ok_or_else(|| after.refused(Code::StoreMissing))
}

/// `before` : `None` pour un fichier créé.
fn rewrote(path: &RelPath, file: PathBuf, before: Option<String>, after: String) -> Step {
    let path = path.clone();
    match before {
        Some(before) => Step::Rewrote {
            path,
            file,
            before,
            after,
        },
        None => Step::Created {
            path,
            file,
            bytes: after.into_bytes(),
        },
    }
}

pub(super) fn inherited() -> Value {
    json!({ "auth": "inherit" })
}

/// Change un champ d'`info`, à la place où Bruno l'écrit s'il manque.
pub(super) fn set_info(value: &mut Value, key: &str, content: Value) -> Result<()> {
    tree::check_info(value)?;
    let Some(file) = value.as_object_mut() else {
        return Ok(());
    };
    if !file.get("info").is_some_and(Value::is_object) {
        file.shift_insert(0, "info".to_owned(), Map::new().into());
    }
    let info = file.get_mut("info").and_then(Value::as_object_mut);
    let Some(info) = info else {
        return Ok(());
    };
    let place = ["name", "type", "seq"]
        .iter()
        .position(|known| *known == key);
    match info.get_mut(key) {
        Some(known) => *known = content,
        None => {
            let place = place.unwrap_or(info.len()).min(info.len());
            info.shift_insert(place, key.to_owned(), content);
        }
    }
    Ok(())
}

/// Environnement de ce nom.
fn named(value: &Value, name: &str) -> Value {
    let mut fields = value.as_object().cloned().unwrap_or_default();
    match fields.get_mut("name") {
        Some(known) => *known = name.into(),
        None => drop(fields.shift_insert(0, "name".to_owned(), name.into())),
    }
    Value::Object(fields)
}
