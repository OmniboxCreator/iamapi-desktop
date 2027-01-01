//! Ce qu'il y a à jouer dans un dossier ou une collection, brouillons compris, dans l'ordre que montre l'arbre.

use crate::api::*;
use crate::collections::{MANIFEST, Space};
use crate::shell::Shell;
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::run::Source;
use iamapi_core::series::{self, Filter, Item};
use iamapi_core::store::{self, Kind, Node, RelPath as StorePath, Tree};
use iamapi_core::vault::Secret;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

/// Ce qui jouera, pour le moteur et pour l'écran ; puis ce qui ne s'envoie pas.
type Found = (Vec<(Item, SeriesItem)>, Vec<StorePath>);

impl Shell {
    pub fn series_items(&self, doc: DocId) -> Result<SeriesContent, Failure> {
        let space = self.place(&doc)?;
        let (root, _) = self.series_root(&space, &doc)?;
        let (found, aside) = self.playable(&space, &root)?;
        let aside = aside.iter().map(|path| RelPath(path.to_string()));
        Ok(SeriesContent {
            items: found.into_iter().map(|(_, shown)| shown).collect(),
            aside: aside.collect(),
        })
    }

    /// Dossier de ce document, vide pour la collection, et son nom.
    pub(super) fn series_root(
        &self,
        space: &Space,
        doc: &DocId,
    ) -> Result<(StorePath, String), Failure> {
        let mut inside = self.ready(space)?;
        let doc = self.opened(&mut inside, doc)?;
        match doc.kind {
            DocKind::Folder | DocKind::Collection => {
                Ok((doc.path.clone().unwrap_or_default(), doc.name.clone()))
            }
            _ => Err(Failure::internal("ce document ne s'exécute pas en série")),
        }
    }

    pub(super) fn playable(&self, space: &Space, root: &StorePath) -> Result<Found, Failure> {
        let (store, rows) = {
            let inside = self.ready(space)?;
            (Arc::clone(inside.store()?), inside.tree.clone())
        };
        let tree = Tree {
            name: String::new(),
            error: None,
            items: nested(&rows)?,
            environments: Vec::new(),
        };
        let shelf = Shelf {
            shell: self,
            space,
            store,
            scripted: RefCell::default(),
        };
        // Avec ses scripts, qui valent pour toutes. Illisible, chaque requête le dira en jouant.
        let _ = shelf.document(&StorePath::new(MANIFEST)?);
        let (items, aside) = series::items(
            &shelf,
            &tree,
            std::slice::from_ref(root),
            true,
            &Filter::default(),
        )?;
        let shown = |item: Item| {
            let lost = item
                .method
                .is_empty()
                .then(|| shelf.failure(&item.path, &rows));
            let shown = SeriesItem {
                path: RelPath(item.path.to_string()),
                name: item.name.clone(),
                method: item.method.clone(),
                tags: item.tags.clone(),
                tested: item.is_tested,
                scripted: shelf.is_scripted(&item.path),
                failure: lost.flatten(),
            };
            (item, shown)
        };
        Ok((items.into_iter().map(shown).collect(), aside))
    }
}

/// L'arbre de l'écran, de nouveau emboîté.
fn nested(rows: &[TreeNode]) -> CoreResult<Vec<Node>> {
    let mut nodes = Vec::new();
    let mut rest = rows;
    while let Some((row, after)) = rest.split_first() {
        let inside = after.iter().take_while(|one| one.depth > row.depth).count();
        let (own, next) = after.split_at(inside);
        rest = next;
        let protocol = match row.kind {
            NodeKind::App => "app",
            NodeKind::Script => "script",
            _ => "",
        };
        let kind = match row.kind {
            NodeKind::Folder => Kind::Folder(nested(own)?),
            _ => Kind::Request {
                protocol: protocol.to_owned(),
                method: row.method.clone(),
                address: String::new(),
            },
        };
        // Seule compte sa présence : un dossier qui n'a pas pu être lu joue, et échoue.
        let error = row.failure.as_ref();
        let error = error.map(|_| Error::new(Code::StoreMissing, [("path", row.path.0.clone())]));
        nodes.push(Node {
            path: StorePath::new(&row.path.0)?,
            name: row.name.clone(),
            kind,
            seq: None,
            error,
        });
    }
    Ok(nodes)
}

/// Le brouillon d'abord, sinon le fichier.
struct Shelf<'a> {
    shell: &'a Shell,
    space: &'a Space,
    store: Arc<store::Collection>,
    /// Fichiers lus dont quelque chose ne joue qu'avec l'accord des scripts.
    scripted: RefCell<HashSet<String>>,
}

impl Source for Shelf<'_> {
    fn document(&self, path: &StorePath) -> CoreResult<Option<Value>> {
        let is_parent = path.name() == "folder.yml" || path.as_str() == MANIFEST;
        let value = match self.shell.parent(self.space, path)? {
            Some(value) => Arc::unwrap_or_clone(value),
            None if is_parent => return Ok(None),
            None => self.store.read(path)?.value,
        };
        if has_scripts(&value) {
            self.scripted.borrow_mut().insert(path.to_string());
        }
        Ok(Some(value))
    }

    fn secret(&self, _: &str, _: &str) -> CoreResult<Option<Secret>> {
        Ok(None)
    }
}

impl Shelf<'_> {
    fn failure(&self, path: &StorePath, rows: &[TreeNode]) -> Option<Failure> {
        if let Err(error) = self.document(path) {
            let row = rows.iter().find(|row| row.path.0 == path.as_str());
            // D'un dossier perdu, l'arbre sait pourquoi.
            let known = row.and_then(|row| row.failure.clone());
            return known.or(Some(error.into()));
        }
        None
    }

    fn is_scripted(&self, path: &StorePath) -> bool {
        let scripted = self.scripted.borrow();
        let mut folder = path.parent();
        while !folder.as_str().is_empty() {
            if scripted.contains(&format!("{folder}/folder.yml")) {
                return true;
            }
            folder = folder.parent();
        }
        scripted.contains(path.as_str()) || scripted.contains(MANIFEST)
    }
}

/// Scripts, vérifications ou extractions, non désactivés.
fn has_scripts(file: &Value) -> bool {
    const PLACES: [&str; 5] = [
        "/runtime/scripts",
        "/runtime/assertions",
        "/runtime/actions",
        "/request/scripts",
        "/request/actions",
    ];
    let rows = PLACES.iter().filter_map(|place| file.pointer(place));
    let mut rows = rows.filter_map(Value::as_array).flatten();
    rows.any(|row| {
        let is_blank = row["code"]
            .as_str()
            .is_some_and(|code| code.trim().is_empty());
        row["disabled"] != true && !is_blank
    })
}
