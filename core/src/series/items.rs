//! Les requêtes à jouer, telles que l'appelant les a sous la main : brouillons compris, pour l'application.

use super::{Filter, Item};
use crate::error::{Code, Error, Result};
use crate::model::{self, Folder, Info, Parsed, Request, Script, ScriptType};
use crate::run::Source;
use crate::store::{self, Kind, Node, RelPath, Tree};
use std::collections::{HashMap, HashSet};

/// Requêtes de ces dossiers et de ces fichiers, dans l'ordre donné, et chaque dossier dans celui de l'arbre. `roots` vide : toute la
/// collection. `is_deep` : avec les sous-dossiers.
///
/// Rend aussi ce que ces dossiers contiennent et qui ne jouera pas, à dire : sous-dossiers écartés, pages (`app`) et scripts seuls.
///
/// Un fichier illisible, ou sous un `folder.yml` illisible, y reste quel que soit le filtre : ses étiquettes sont inconnues, et la série
/// ne doit pas réussir sans lui. Il ne partira pas.
pub fn items(
    source: &dyn Source,
    tree: &Tree,
    roots: &[RelPath],
    is_deep: bool,
    filter: &Filter,
) -> Result<(Vec<Item>, Vec<RelPath>)> {
    let mut shelf = Shelf {
        source,
        filter,
        folders: HashMap::new(),
    };
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let Choice { paths, aside } = chosen(tree, roots, is_deep)?;
    for path in paths {
        if seen.insert(path) {
            found.extend(shelf.item(path)?);
        }
    }
    // Nommés à part, ils jouent quand même.
    let mut named: HashSet<_> = roots.iter().collect();
    let aside = aside.into_iter().filter(|path| named.insert(path));
    Ok((found, aside.cloned().collect()))
}

#[derive(Default)]
struct Choice<'t> {
    paths: Vec<&'t RelPath>,
    aside: Vec<&'t RelPath>,
}

fn chosen<'t>(tree: &'t Tree, roots: &[RelPath], is_deep: bool) -> Result<Choice<'t>> {
    let whole = [RelPath::default()];
    let roots = if roots.is_empty() { &whole } else { roots };
    let mut known = HashMap::new();
    index(&tree.items, &mut known);
    let mut choice = Choice::default();
    for root in roots {
        if root.as_str().is_empty() {
            choice.gather(&tree.items, is_deep);
            continue;
        }
        let absent = || Error::new(Code::SeriesAbsent, [("path", root.to_string())]);
        let node: &Node = known.get(root).copied().ok_or_else(absent)?;
        match &node.kind {
            Kind::Folder(items) if !is_lost(node) => choice.gather(items, is_deep),
            _ => choice.paths.push(&node.path),
        }
    }
    Ok(choice)
}

/// Dossier dont le contenu n'a pas pu être lu : il reste dans la série lui-même, et y échoue.
fn is_lost(node: &Node) -> bool {
    matches!(&node.kind, Kind::Folder(items) if items.is_empty() && node.error.is_some())
}

impl<'t> Choice<'t> {
    fn gather(&mut self, nodes: &'t [Node], is_deep: bool) {
        for node in nodes {
            match &node.kind {
                Kind::Folder(items) if is_deep && !is_lost(node) => self.gather(items, is_deep),
                Kind::Folder(_) if !is_deep => self.aside.push(&node.path),
                // Rien à envoyer.
                Kind::Request { protocol, .. } if protocol == "app" || protocol == "script" => {
                    self.aside.push(&node.path);
                }
                _ => self.paths.push(&node.path),
            }
        }
    }
}

fn index<'t>(nodes: &'t [Node], known: &mut HashMap<&'t RelPath, &'t Node>) {
    for node in nodes {
        known.insert(&node.path, node);
        if let Kind::Folder(items) = &node.kind {
            index(items, known);
        }
    }
}

struct Shelf<'s> {
    source: &'s dyn Source,
    filter: &'s Filter,
    /// Étiquettes de chaque dossier. `None` : `folder.yml` illisible.
    folders: HashMap<RelPath, Option<Vec<String>>>,
}

impl Shelf<'_> {
    /// `None` : écartée par le filtre.
    fn item(&mut self, path: &RelPath) -> Result<Option<Item>> {
        let missing = || Error::new(Code::StoreMissing, [("path", path.to_string())]);
        let file = self.source.document(path);
        let file = file.and_then(|file| file.ok_or_else(missing));
        let read = file.as_ref().ok().map(Request::from_value);
        let node = store::describe(path.clone(), file);
        let read = read.filter(|read| !read.value.kind().is_empty());
        let mut is_known = read.is_some();
        let mut tags = Vec::new();
        let mut is_tested = false;
        if let Some(Parsed { value, issues }) = read {
            tags = self.tags(path, &value.info, &issues)?;
            is_tested = has_tests(&value);
        }
        let mut folder = path.parent();
        while !folder.as_str().is_empty() {
            let own = self.folder(&folder)?;
            is_known &= own.is_some();
            tags.extend(own.into_iter().flatten());
            folder = folder.parent();
        }
        let mut seen = HashSet::new();
        tags.retain(|tag| seen.insert(tag.clone()));
        let method = match node.kind {
            Kind::Request { method, .. } => method,
            _ => String::new(),
        };
        let item = Item {
            path: path.clone(),
            name: node.name,
            method,
            tags,
            is_tested,
        };
        Ok(Some(item).filter(|item| !is_known || self.filter.keeps(item)))
    }

    fn folder(&mut self, folder: &RelPath) -> Result<Option<Vec<String>>> {
        if let Some(known) = self.folders.get(folder) {
            return Ok(known.clone());
        }
        let path = folder.join("folder.yml")?;
        let tags = match self.source.document(&path) {
            Ok(Some(value)) => {
                let Parsed { value, issues } = Folder::from_value(&value);
                Some(self.tags(&path, &value.info, &issues)?)
            }
            Ok(None) => Some(Vec::new()),
            Err(_) => None,
        };
        self.folders.insert(folder.clone(), tags.clone());
        Ok(tags)
    }

    /// Illisibles, elles feraient jouer ce que le filtre écarte, ou l'inverse : la série ne commence pas.
    fn tags(&self, path: &RelPath, info: &Info, issues: &[Error]) -> Result<Vec<String>> {
        let is_lost = |issue: &Error| match issue.params.get("path") {
            Some(at) => at == "/info" || at.starts_with("/info/tags"),
            None => true,
        };
        let is_used = !self.filter.tags.is_empty() || !self.filter.without.is_empty();
        if is_used && issues.iter().any(is_lost) {
            let params = [("path", path.to_string()), ("field", "/info/tags".into())];
            return Err(Error::new(Code::RunField, params));
        }
        Ok(info.tags.iter().map(|tag| tag.to_string()).collect())
    }
}

impl Filter {
    fn keeps(&self, item: &Item) -> bool {
        let has = |tags: &[String]| tags.iter().any(|tag| item.tags.contains(tag));
        let is_tagged = self.tags.is_empty() || has(&self.tags);
        is_tagged && !has(&self.without) && (item.is_tested || !self.tested_only)
    }
}

fn has_tests(request: &Request) -> bool {
    let runtime = &request.runtime;
    let is_test = |one: &Script| match one.kind {
        Some(ScriptType::Tests) => !one.code.trim().is_empty(),
        _ => calls_test(&one.code),
    };
    model::active(&runtime.assertions).next().is_some()
        || model::active(&runtime.scripts).any(is_test)
}

/// Ni `latest(…)`, ni `/…/.test(…)`. Un appel en commentaire compte : au pire, une requête de plus joue.
fn calls_test(code: &str) -> bool {
    let is_part = |one: char| one.is_alphanumeric() || "_$.".contains(one);
    let mut names = code.match_indices("test");
    names.any(|(at, name)| {
        let after = code[at + name.len()..].trim_start();
        after.starts_with('(') && !code[..at].ends_with(is_part)
    })
}

#[cfg(test)]
mod tests;
