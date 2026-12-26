//! Un geste que l'arrêt de l'application a coupé : de quoi retrouver l'élément, et finir (docs/06, section 3).
//!
//! Il est noté dans SQLite avant de toucher au disque. À la première lecture du dossier : l'élément est encore à son ancienne
//! place, rien n'a été fait. Ou il n'y est plus, et se retrouve parmi ses nouveaux voisins. Ou un fichier est aux deux places,
//! coupé entre l'écriture du nouveau et le retrait de l'ancien : le geste se refait. Dans tous les cas, ce que l'écriture
//! coupée a laissé dans le dépôt disparaît. Même sans geste : un simple enregistrement a pu être coupé aussi.

use super::{Subject, Trail, inside_of, renamed};
use crate::api::*;
use crate::collections::{Found, Inside, Space};
use crate::data;
use crate::documents::{file_of, find, read_file, reread};
use crate::routes::{Home, Route, routes};
use crate::shell::Shell;
use crate::values::is_same_request;
use iamapi_core::error::Result as CoreResult;
use iamapi_core::files;
use iamapi_core::store::{self, RelPath as StorePath};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Geste sur un élément de l'arbre.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Begun {
    pub kind: DocKind,
    pub from: String,
    /// Dossier où il va.
    parent: String,
    /// Ce qui le désigne où qu'il soit : le numéro d'un dossier, l'empreinte d'un fichier. `None` : ce disque n'en donne pas, ou
    /// un lien y mène.
    mark: Option<String>,
    /// Ceux qui étaient là avant lui.
    neighbours: Vec<String>,
    pub step: Step,
    /// Sa copie incomplète a été retirée : à refaire, même si plus rien ne dit qu'il avait commencé.
    is_redone: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// Son nouveau nom.
    Rename(String),
    /// L'élément qui le précédera.
    Move(Option<String>),
    /// Faut-il aussi oublier ses secrets ?
    Trash(bool),
    /// Lui ne change pas de place, et sa copie coupée n'est pas à finir.
    Copy,
}

/// Le geste n'a pas pu se finir. C'est déjà dit, et sa note reste pour le prochain geste, ou le prochain démarrage.
enum Refused {
    /// Par SQLite, avant que rien n'ait bougé.
    ByBase,
    ByDisk,
}

impl Begun {
    pub fn new(inside: &Inside, root: &Path, subject: Subject) -> Result<Option<Self>, Failure> {
        let Subject::Item(path, parent, step) = subject else {
            return Ok(None);
        };
        // Inconnu de l'arbre, ou la collection elle-même : `store` dira ce qu'il en pense, et rien ne la suit.
        let kind = find(inside, path.as_str()).map(|(kind, _)| kind);
        let Some(kind) = kind.filter(|kind| *kind != DocKind::Collection) else {
            return Ok(None);
        };
        Ok(Some(Self {
            mark: mark(inside.store()?, root, kind, &path),
            neighbours: inside_of(inside, parent.as_str()),
            kind,
            from: path.to_string(),
            parent: parent.to_string(),
            step,
            is_redone: false,
        }))
    }

    /// Arrivés dans ce dossier depuis le début du geste.
    fn newcomers(&self, inside: &Inside) -> Vec<StorePath> {
        let now = inside_of(inside, &self.parent).into_iter();
        let new = now.filter(|path| !self.neighbours.contains(path));
        new.filter_map(|path| StorePath::new(&path).ok()).collect()
    }

    /// Est-ce l'élément, tel qu'il était au début du geste, à son nom et à son rang près ?
    fn is_at(&self, store: &store::Collection, root: &Path, path: &StorePath) -> bool {
        let Some(own) = &self.mark else { return false };
        match (mark(store, root, self.kind, path), self.kind) {
            (Some(mark), DocKind::Folder) => mark == *own,
            (Some(mark), _) => is_same_request(&mark, own),
            (None, _) => false,
        }
    }

    /// Où est l'élément, ou sa copie, parmi ses nouveaux voisins. Un doute ne se tranche pas : rien ne le suivra.
    fn found(&self, inside: &Inside, store: &store::Collection, root: &Path) -> Option<StorePath> {
        let found = self.newcomers(inside).into_iter();
        let mut found = found.filter(|path| self.is_at(store, root, path));
        found.next().filter(|_| found.next().is_none())
    }

    pub fn changes_place(&self) -> bool {
        matches!(self.step, Step::Rename(_) | Step::Move(_))
    }

    /// Ce fichier est-il celui qui porte son nouveau nom, une fois l'élément en `to` ?
    pub fn renames(&self, to: &StorePath, file: &StorePath) -> bool {
        let own = file_of(self.kind, to).is_ok_and(|own| own == *file);
        matches!(self.step, Step::Rename(_)) && own
    }

    /// Ce que deviennent ses secrets, une fois l'élément en `to`.
    pub fn routes(&self, home: &Home, to: &StorePath) -> Vec<Route> {
        let Ok(from) = StorePath::new(&self.from) else {
            return Vec::new();
        };
        match self.step {
            Step::Trash(true) => routes(home, self.kind, &from, None),
            Step::Trash(false) | Step::Copy => Vec::new(),
            _ => routes(home, self.kind, &from, Some(to)),
        }
    }

    /// Refait le geste, ou sa fin, de là où il s'est arrêté : le nom écrit dans un `folder.yml`, le rang parmi les voisins. Sans
    /// effet s'il était complet.
    fn replayed(&self, store: &store::Collection, at: &StorePath) -> CoreResult<StorePath> {
        let done = match &self.step {
            Step::Rename(name) => store.rename(at, name),
            Step::Move(after) => {
                let after = after.as_deref().map(StorePath::new).transpose()?;
                store.relocate(at, &StorePath::new(&self.parent)?, after.as_ref())
            }
            Step::Trash(_) | Step::Copy => return Ok(at.clone()),
        };
        done.map(|done| done.path)
    }

    /// `store` a-t-il pu donner ce nom à l'élément, ou à sa copie : celui demandé, suivi d'un numéro s'il était pris ?
    fn may_be_named(&self, path: &StorePath) -> bool {
        let stem = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or_default();
            let stem = name
                .rsplit_once('.')
                .filter(|_| self.kind != DocKind::Folder);
            stem.map_or(name, |(stem, _)| stem).to_owned()
        };
        let own = stem(&self.from);
        let asked = match &self.step {
            Step::Rename(name) => store::file_stem(name),
            // La copie de « Liste (2) » est « Liste (3) ».
            Step::Copy => own.split(" (").next().unwrap_or_default().to_owned(),
            _ => own,
        };
        let name = stem(path.as_str());
        let number = name.strip_prefix(&asked);
        number.is_some_and(|n| n.is_empty() || n.starts_with(" (") && n.ends_with(')'))
    }

    /// Rien n'a bougé, mais `store` a pu réserver le nouveau nom par un dossier vide. Seul un dossier vide se retire ainsi.
    fn release_name(&self, inside: &Inside, store: &store::Collection) {
        let reserved = self.newcomers(inside).into_iter();
        let reserved = reserved.filter(|path| self.may_be_named(path));
        for path in reserved.filter(|_| self.kind == DocKind::Folder) {
            // Un dossier plein n'est pas de nous.
            let _ = store.trash_with(&path, |place| fs::remove_dir(place));
        }
    }
}

impl Shell {
    /// Finit le geste que l'arrêt de l'application a coupé. À la première lecture du dossier, avant que quiconque ne cherche
    /// l'élément à son ancienne place.
    pub(crate) fn finish_gesture(&self, space: &Space, inside: &mut Inside) {
        let (Ok(store), Some(root)) = (inside.store().cloned(), &space.root) else {
            return;
        };
        if !inside.choices.in_gesture {
            return;
        }
        let begun = inside.choices.begun.clone();
        let done = begun.map(|begun| self.finish_item(space, inside, begun, (&store, root)));
        let done = done.unwrap_or_else(|| Ok(Trail::default()));
        if let Err(Refused::ByBase) = done {
            return;
        }
        let is_over = done.is_ok();
        let mut trail = done.unwrap_or_default();
        trail
            .routes
            .extend(self.follow_thrown(space, inside).routes);
        trail.docs.extend(self.recovered(&store, inside));
        trail.docs.extend(renamed(inside));
        files::sweep(&places(root, &folders(inside)), true);
        if is_over {
            self.log("geste coupé, fini au démarrage");
            self.end_gesture(space, inside, trail);
        } else {
            // Sa note reste : `extends` peut déjà citer son nouveau nom.
            self.keep_trail(space, inside, trail);
        }
    }

    /// Un seul geste se note : celui dont la reprise a été refusée passe d'abord, ou le suivant le ferait oublier.
    pub(super) fn finish_first(&self, space: &Space, inside: &mut Inside) -> Result<(), Failure> {
        if !inside.choices.in_gesture {
            return Ok(());
        }
        self.finish_gesture(space, inside);
        self.announce_tree(space, inside, (true, true));
        match inside.choices.in_gesture {
            true => Err(Failure::ui("ui.gesture_unfinished")),
            false => Ok(()),
        }
    }

    /// Brouillons dont le geste coupé avait récrit le fichier : ils continuent de sa nouvelle version.
    fn recovered(&self, store: &store::Collection, inside: &mut Inside) -> Vec<DocId> {
        let kept = inside.waiting.values().filter(|row| row.draft.is_some());
        let ids = inside.docs.keys().chain(kept.map(|row| &row.id));
        let mut ids: Vec<_> = ids.cloned().collect();
        ids.retain(|id| {
            // Lu avant que le geste ne soit refait, peut-être.
            let doc = self.opened(inside, id).ok();
            doc.is_some_and(|doc| reread(store, doc).is_ok() && doc.recover())
        });
        ids
    }

    /// Retire de l'arbre ce qu'un simple enregistrement coupé y a laissé : lui n'est pas noté.
    pub(crate) fn tidy(&self, space: &Space) {
        let Some(root) = &space.root else { return };
        // Lire un partage réseau peut durer : la collection n'est pas tenue pendant ce temps.
        let folders = folders(&space.lock());
        files::sweep(&places(root, &folders), false);
    }

    /// Rien ne suit s'il n'avait rien changé de place, ou si l'élément ne se retrouve pas.
    fn finish_item(
        &self,
        space: &Space,
        inside: &mut Inside,
        mut begun: Begun,
        (store, root): (&store::Collection, &Path),
    ) -> Result<Trail, Refused> {
        let from = StorePath::new(&begun.from).unwrap_or_default();
        let is_there = find(inside, &begun.from).is_some();
        let is_moving = matches!(begun.step, Step::Rename(_) | Step::Move(_));
        let is_half_done =
            is_there && is_moving && self.is_half_done(space, inside, &mut begun, (store, root))?;
        let at = match &begun.step {
            _ if is_half_done => from,
            Step::Trash(_) if !is_there => from,
            Step::Rename(_) | Step::Move(_) if !is_there => {
                let Some(at) = begun.found(inside, store, root) else {
                    return Ok(Trail::default());
                };
                at
            }
            _ => {
                begun.release_name(inside, store);
                return Ok(Trail::default());
            }
        };
        let to = match begun.replayed(store, &at) {
            Ok(to) => to,
            Err(error) => {
                self.fail(error.into());
                if is_half_done {
                    return Err(Refused::ByDisk);
                }
                at
            }
        };
        if let Ok(found) = Found::read(store) {
            inside.adopt(found);
        }
        Ok(self.follow_item(space, inside, &begun, &to))
    }

    /// Un fichier est écrit sous son nouveau nom avant que l'ancien ne soit retiré, et un environnement cité sous ce nouveau nom
    /// entre les deux. Coupé là, il en reste deux : la copie s'efface, et le geste se refait. Faux : il n'avait pas commencé, ou
    /// l'un des deux a changé depuis. En erreur : la copie reste, SQLite refuse de noter qu'elle s'efface, ou le disque de l'effacer.
    fn is_half_done(
        &self,
        space: &Space,
        inside: &mut Inside,
        begun: &mut Begun,
        (store, root): (&store::Collection, &Path),
    ) -> Result<bool, Refused> {
        let is_whole =
            StorePath::new(&begun.from).is_ok_and(|from| begun.is_at(store, root, &from));
        let copy = begun.found(inside, store, root);
        let copy = copy.filter(|path| is_whole && begun.may_be_named(path));
        let Some(copy) = copy.filter(|_| begun.kind != DocKind::Folder) else {
            return Ok(begun.is_redone);
        };
        // Noté avant de l'effacer : coupé ensuite, plus rien ne dirait que le geste avait commencé.
        begun.is_redone = true;
        let before = inside.choices.begun.replace(begun.clone());
        if let Err(error) = self.db.keep(space.line(inside)) {
            self.not_kept(&error);
            inside.choices.begun = before;
            // Retenue, elle dirait plus tard la copie effacée : celle-ci la remplace.
            let _ = self.db.keep(space.line(inside));
            return Err(Refused::ByBase);
        }
        let Err(error) = store.trash_with(&copy, |place| fs::remove_file(place)) else {
            return Ok(true);
        };
        // La copie est encore là : la prochaine reprise la cherchera de nouveau, au lieu de refaire le geste à côté d'elle.
        begun.is_redone = false;
        inside.choices.begun = Some(begun.clone());
        self.fail(error.into());
        Err(Refused::ByDisk)
    }
}

fn mark(store: &store::Collection, root: &Path, kind: DocKind, path: &StorePath) -> Option<String> {
    if kind == DocKind::Folder {
        return data::identity(&real_folder(root, path)?);
    }
    let (_, disk) = read_file(store, path).ok()?;
    disk.map(|disk| disk.print().to_owned())
}

/// Un dossier de la collection, si aucun lien n'y mène : en suivre un contacterait le serveur d'un partage, et lui enverrait sous
/// Windows une preuve du mot de passe de la session. `store` s'en garde de même.
fn real_folder(root: &Path, path: &StorePath) -> Option<PathBuf> {
    let mut dir = root.to_owned();
    for name in path.as_str().split('/') {
        dir.push(name);
        fs::symlink_metadata(&dir).ok().filter(|dir| dir.is_dir())?;
    }
    Some(dir)
}

/// Dossiers de l'arbre, les seuls où nous écrivons.
fn folders(inside: &Inside) -> Vec<StorePath> {
    let tree = inside.tree.iter();
    let tree = tree.filter(|node| node.kind == NodeKind::Folder);
    let paths = tree
        .map(|node| node.path.0.as_str())
        .chain(["environments"]);
    paths.filter_map(|path| StorePath::new(path).ok()).collect()
}

/// Où ils sont, sans ceux où mène un lien.
fn places(root: &Path, folders: &[StorePath]) -> Vec<PathBuf> {
    let own = folders.iter().filter_map(|path| real_folder(root, path));
    [root.to_owned()].into_iter().chain(own).collect()
}
