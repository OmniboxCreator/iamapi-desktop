//! Import d'un fichier : le lire une fois, préparer ce qui sera créé, le montrer, puis seulement l'écrire (D-DATA-05).
//!
//! 1. [`Import::open`] lit le fichier et le convertit. Rien n'y est cru : taille, profondeur et nombre d'éléments sont bornés,
//!    aucun fichier qu'il cite n'est ouvert, aucune adresse contactée.
//! 2. [`Import::plan`] range le résultat dans une destination, sans rien écrire. Il se refait pour une autre.
//! 3. [`Collection::init_with`] ou [`Collection::create_all`] écrit [`Plan::files`], en entier ou pas du tout.
//!
//! **Rien n'est perdu en silence** (D-IMP-01) : chaque élément de la source a sa ligne dans [`Plan::lines`], avec ce qui n'a pas
//! suivi. **Aucune valeur sensible** n'est dans [`Plan::files`], une ligne ou une erreur : voir [`hide`].

pub(super) mod hide;
#[cfg(test)]
mod tests;

use super::postman;
use crate::error::{Code, Error, Result};
use crate::run::{ScopeKind, scope};
use crate::sensitive::is_secret;
use crate::store::{Collection, MAX_DEPTH, Names, NewFile, RelPath, check_name};
use crate::vault::Secret;
use encoding_rs::Encoding;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::iter::successors;
use std::path::Path;

/// Une collection de 10 000 requêtes et leurs exemples en fait une vingtaine.
const MAX_MIB: u64 = 64;
/// Chacune prend jusqu'à 500 octets une fois lue, même si elle n'en fait que 8 dans le fichier.
const MAX_VALUES: usize = 2_000_000;
/// Un peu moins que `serde_json`, qui s'arrête à 128. Un dossier en prend deux.
const MAX_LEVELS: usize = 120;
/// Requêtes et dossiers. Un dossier donne deux entrées, et `store` n'ouvre pas de collection de plus de 100 000.
pub(super) const MAX_ITEMS: usize = 50_000;
/// Octets d'un chemin. Windows et Bruno s'arrêtent bien avant.
const MAX_PATH: usize = 2_000;
/// Caractères montrés d'un nom, puis d'un emplacement entier.
const MAX_SHOWN: usize = 200;
const MAX_SOURCE: usize = 1_000;

const MANIFEST: &str = "opencollection.yml";
const SETTINGS: &str = "folder.yml";
const ENVIRONMENTS: &str = "environments";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportKind {
    PostmanCollection,
    PostmanEnvironment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportStatus {
    Converted,
    /// Repris, sauf ce que disent les raisons.
    Degraded,
    /// Rien n'a été créé pour lui.
    Ignored,
}

/// Un élément de la source et ce qu'il devient.
#[derive(Clone, Debug, Serialize)]
pub struct ImportLine {
    /// Noms séparés par ` / `, écrits par n'importe qui : à montrer tels quels, jamais à interpréter.
    pub source: String,
    pub request: bool,
    pub status: ImportStatus,
    /// Chemin dans la collection.
    pub target: Option<String>,
    /// Son nom était pris, ou refusé par un système de fichiers.
    pub renamed: bool,
    pub reasons: Vec<Error>,
}

/// Un secret et sa place dans le coffre, sans sa valeur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SecretPlace {
    pub name: String,
    /// Voir [`scope`].
    pub scope: String,
}

/// Fichier lu et converti, à placer. Pas de `Debug` : il porte des secrets.
pub struct Import {
    kind: ImportKind,
    name: String,
    /// Comptées dans la source, sans passer par la conversion.
    requests: usize,
    /// La collection ou l'environnement, puis son contenu dans l'ordre de la source.
    entries: Vec<Entry>,
}

/// Élément de la source.
pub(super) struct Entry {
    /// Rang du dossier qui le contient. 0 : la collection.
    pub parent: usize,
    pub name: String,
    pub kind: Part,
    /// Contenu de son fichier. Vide pour une [`Part::Note`] ou un élément perdu.
    pub value: Value,
    pub is_lost: bool,
    /// Variables secrètes que ce fichier déclare, et leur valeur.
    pub secrets: Vec<(String, Secret)>,
    pub reasons: Vec<Error>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Folder,
    Request,
    /// Partie du fichier de son parent : exemple, script, variable.
    Note,
}

/// Ce qui sera créé, et où. Pas de `Debug` : il porte des secrets.
pub struct Plan {
    pub kind: ImportKind,
    pub name: String,
    /// Requêtes de la source : autant que de lignes où [`ImportLine::request`] est vrai.
    pub requests: usize,
    /// À ranger dans le coffre une fois les fichiers créés : ceux-ci n'en ont que le nom.
    pub secrets: Vec<(SecretPlace, Secret)>,
    pub lines: Vec<ImportLine>,
    pub files: Vec<NewFile>,
}

/// Ce qui n'a pas suivi, chaque raison une fois.
#[derive(Default)]
pub(super) struct Notes {
    pub list: Vec<Error>,
    seen: BTreeSet<String>,
}

impl Notes {
    pub fn add<const N: usize>(&mut self, code: Code, params: [(&'static str, String); N]) {
        let error = Error::new(code, params);
        if self.seen.insert(error.to_string()) {
            self.list.push(error);
        }
    }

    /// Même chose, avec un seul paramètre, venu du fichier et donc abrégé.
    pub fn name(&mut self, code: Code, param: &'static str, name: &str) {
        self.add(code, [(param, shown(name, MAX_SHOWN))]);
    }
}

impl Import {
    /// Lit et convertit un fichier exporté de Postman. Une erreur `import.*` ne cite rien de son contenu.
    pub fn open(file: &Path) -> Result<Self> {
        let unreadable = |error| Error::new(Code::ImportRead, []).caused_by(error);
        let file = File::open(file).map_err(unreadable)?;
        let max = MAX_MIB << 20;
        // Avant de rien lire.
        if file.metadata().map_err(unreadable)?.len() > max {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        let read = file.take(max + 1).read_to_end(&mut bytes);
        if read.map_err(unreadable)? as u64 > max {
            return Err(too_large());
        }
        Self::read(&bytes)
    }

    /// Même conversion pour une collection embarquée et pour un fichier local.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        if bytes.len() as u64 > MAX_MIB << 20 {
            return Err(too_large());
        }
        // Postman exporte un compte entier en ZIP.
        if bytes.starts_with(b"PK\x03\x04") {
            return Err(Error::new(Code::ImportArchive, []));
        }
        let text = match Encoding::for_bom(bytes) {
            Some((encoding, _)) => encoding.decode(bytes).0,
            None => std::str::from_utf8(bytes)
                .map_err(|error| syntax(bytes, error.valid_up_to()))?
                .into(),
        };
        let (values, levels) = measure(&text);
        if values > MAX_VALUES {
            return Err(too_large());
        }
        if levels > MAX_LEVELS {
            let max = MAX_LEVELS.to_string();
            return Err(Error::new(Code::ImportTooDeep, [("max", max)]));
        }
        let value = crate::json::read(&text).map_err(|error| {
            let lines = text.split_inclusive('\n').take(error.line().max(1) - 1);
            let line = lines.map(str::len).sum::<usize>();
            syntax(text.as_bytes(), line + error.column().max(1) - 1)
        })?;
        postman::read(value)
    }

    pub(super) fn new(kind: ImportKind, requests: usize, entries: Vec<Entry>) -> Self {
        let name = entries.first().map_or("", |entry| &entry.name);
        Self {
            kind,
            name: name.to_owned(),
            requests,
            entries,
        }
    }

    pub fn kind(&self) -> ImportKind {
        self.kind
    }

    /// Nom écrit dans la source, à proposer.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Prépare l'import sous ce nom, sans rien écrire. `into` : une collection et un de ses dossiers ; absent, une nouvelle
    /// collection. Un environnement ignore ce dossier.
    ///
    /// Les noms pris sont lus ici : si l'un d'eux l'est entre-temps, l'écriture sera refusée, et ce plan est à refaire. Les
    /// variables de la destination aussi : une ligne dit laquelle de leurs valeurs partirait avec une requête reçue.
    pub fn plan(&self, name: &str, into: Option<(&Collection, &RelPath)>) -> Result<Plan> {
        self.plan_beside(name, into, &[])
    }

    /// Même chose, `taken` étant d'autres noms de fichier ou de dossier pris au même endroit, que le disque ne montre pas : ceux
    /// d'éléments absents dont le coffre garde les secrets.
    pub fn plan_beside(
        &self,
        name: &str,
        into: Option<(&Collection, &RelPath)>,
        taken: &[String],
    ) -> Result<Plan> {
        check_name(name)?;
        let mut planner = Planner {
            import: self,
            taken,
            places: HashMap::new(),
            given: HashSet::new(),
            defined: Vec::new(),
            plan: Plan {
                kind: self.kind,
                name: name.to_owned(),
                requests: self.requests,
                secrets: Vec::new(),
                lines: Vec::with_capacity(self.entries.len()),
                files: Vec::with_capacity(self.entries.len()),
            },
        };
        match self.kind {
            ImportKind::PostmanCollection => planner.collection(into)?,
            ImportKind::PostmanEnvironment => planner.environment(into)?,
        }
        debug_assert_eq!(
            planner
                .plan
                .lines
                .iter()
                .filter(|line| line.request)
                .count(),
            self.requests
        );
        Ok(planner.plan)
    }
}

struct Planner<'i> {
    import: &'i Import,
    taken: &'i [String],
    /// Dossiers déjà placés, par rang.
    places: HashMap<usize, Spot>,
    /// Variables que la destination définit pour ce qu'elle reçoit.
    given: HashSet<String>,
    /// Variables que chaque élément définit. Vide si `given` l'est.
    defined: Vec<HashSet<String>>,
    plan: Plan,
}

/// Dossier, et de quoi y ranger la suite.
struct Spot {
    path: RelPath,
    source: String,
    names: Names,
    folders: u32,
    requests: u32,
}

impl Spot {
    fn new(path: RelPath, source: String) -> Self {
        Self {
            path,
            source,
            names: Names::default(),
            folders: 0,
            requests: 0,
        }
    }
}

impl Planner<'_> {
    fn collection(&mut self, into: Option<(&Collection, &RelPath)>) -> Result<()> {
        let Some(top) = self.import.entries.first() else {
            return Ok(());
        };
        let name = self.plan.name.clone();
        let path = match into {
            None => {
                let path = RelPath::new(MANIFEST)?;
                if !top.reasons.is_empty() {
                    self.line(0, name.clone(), Some(path.to_string()), false, Vec::new());
                }
                self.keep(top, ScopeKind::Collection, &RelPath::default());
                let value = manifest(&name, &top.value);
                self.plan.files.push(NewFile { path, value });
                RelPath::default()
            }
            Some((collection, parent)) => {
                let mut names = self.names(collection, parent)?;
                let mut reasons = self.receive(collection, parent)?;
                reasons.extend(self.borrowed(0));
                let (file, renamed) = names.give(&name, "");
                let path = joined(parent, &file)?;
                let info = json!({ "name": name, "type": "folder", "seq": 0 });
                let mut value = json!({ "info": info });
                extend(&mut value, &top.value);
                self.line(0, name.clone(), Some(path.to_string()), renamed, reasons);
                self.keep(top, ScopeKind::Folder, &path);
                let settings = path.join(SETTINGS)?;
                self.plan.files.push(NewFile {
                    path: settings,
                    value,
                });
                path
            }
        };
        self.places.insert(0, Spot::new(path, String::new()));
        for (rank, entry) in self.import.entries.iter().enumerate().skip(1) {
            self.entry(rank, entry)?;
        }
        Ok(())
    }

    /// Ceux que le nouvel élément de `folder` ne peut pas prendre.
    fn names(&self, collection: &Collection, folder: &RelPath) -> Result<Names> {
        let mut names = collection.names(folder)?;
        names.extend_from_slice(self.taken);
        Ok(Names::new(&names))
    }

    fn entry(&mut self, rank: usize, entry: &Entry) -> Result<()> {
        let Some(parent) = self.places.get_mut(&entry.parent) else {
            return Ok(());
        };
        let name = shown(&entry.name, MAX_SOURCE);
        let source = match parent.source.as_str() {
            "" => name,
            above => shortened(&format!("{above} / {name}")),
        };
        if entry.is_lost || entry.kind == Part::Note {
            let target = (!entry.is_lost).then(|| match parent.path.as_str() {
                "" => MANIFEST.to_owned(),
                path => path.to_owned(),
            });
            self.line(rank, source, target, false, Vec::new());
            return Ok(());
        }
        let is_folder = entry.kind == Part::Folder;
        let extension = if is_folder { "" } else { ".yml" };
        let (file, renamed) = parent.names.give(&entry.name, extension);
        let path = joined(&parent.path, &file)?;
        let count = match is_folder {
            true => &mut parent.folders,
            false => &mut parent.requests,
        };
        *count += 1;
        let mut value = entry.value.clone();
        value["info"]["seq"] = (*count * 1_000).into();
        let target = Some(path.to_string());
        self.line(rank, source.clone(), target, renamed, self.borrowed(rank));
        let (kind, file) = match is_folder {
            true => (ScopeKind::Folder, path.join(SETTINGS)?),
            false => (ScopeKind::Request, path.clone()),
        };
        self.keep(entry, kind, &path);
        self.plan.files.push(NewFile { path: file, value });
        self.places.insert(rank, Spot::new(path, source));
        Ok(())
    }

    fn environment(&mut self, into: Option<(&Collection, &RelPath)>) -> Result<()> {
        let Some((top, variables)) = self.import.entries.split_first() else {
            return Ok(());
        };
        let folder = RelPath::new(ENVIRONMENTS)?;
        let mut hidden = HashSet::new();
        let mut names = match into {
            Some((collection, _)) => {
                self.receive(collection, &RelPath::default())?;
                hidden = secrets_of(collection)?;
                self.names(collection, &folder)?
            }
            None => {
                let value = manifest(&self.plan.name, &Value::Null);
                let path = RelPath::new(MANIFEST)?;
                self.plan.files.push(NewFile { path, value });
                Names::default()
            }
        };
        let name = self.plan.name.clone();
        let (file, renamed) = names.give(&name, ".yml");
        let path = folder.join(&file)?;
        let mut value = top.value.clone();
        // Bruno affiche le nom du fichier.
        value["name"] = file.strip_suffix(".yml").unwrap_or(&file).into();
        let target = Some(path.to_string());
        self.line(0, name, target, renamed, self.borrowed(0));
        self.keep(top, ScopeKind::Environment, &path);
        for (rank, variable) in variables.iter().enumerate() {
            let target = (!variable.is_lost).then(|| path.to_string());
            let mut notes = Notes::default();
            if hidden.contains(&variable.name) && !variable.is_lost {
                let name = format!("{{{{{}}}}}", variable.name);
                notes.name(Code::ImportShadows, "name", &name);
            }
            self.line(rank + 1, variable.name.clone(), target, false, notes.list);
        }
        self.plan.files.push(NewFile { path, value });
        Ok(())
    }

    /// Relève ce que `folder` transmettrait à ce qu'on y range : ses variables, celles des dossiers au-dessus, de la
    /// collection, et de ses environnements s'il ne s'agit pas d'en ajouter un. Rend une raison si des en-têtes par défaut
    /// s'y ajoutent.
    ///
    /// Un fichier illisible n'y compte pas : `run` refusera de s'en servir.
    fn receive(&mut self, collection: &Collection, folder: &RelPath) -> Result<Vec<Error>> {
        let read = |path: Result<RelPath>| collection.read(&path?);
        let folders = successors(Some(folder.clone()), |at| {
            (at.depth() > 0).then(|| at.parent())
        });
        let above = folders.map(|at| match at.depth() {
            0 => read(RelPath::new(MANIFEST)),
            _ => read(at.join(SETTINGS)),
        });
        let mut notes = Notes::default();
        for file in above.flatten() {
            let request = &file.value["request"];
            self.given.extend(active(&request["variables"]));
            if active(&request["headers"]).next().is_some() {
                notes.add(Code::ImportHeaders, []);
            }
        }
        if self.import.kind == ImportKind::PostmanCollection {
            let environments = RelPath::new(ENVIRONMENTS)?;
            for name in collection.names(&environments)? {
                if let Ok(file) = read(environments.join(&name)) {
                    self.given.extend(active(&file.value["variables"]));
                }
            }
        }
        if !self.given.is_empty() {
            let defined = |entry: &Entry| {
                let all = ["request", "runtime"].map(|block| &entry.value[block]["variables"]);
                let all = all.into_iter().chain([&entry.value["variables"]]);
                all.flat_map(active).collect()
            };
            self.defined = self.import.entries.iter().map(defined).collect();
        }
        Ok(notes.list)
    }

    /// Variables que cet élément cite sans que la source les définisse, et que la destination, elle, définit.
    fn borrowed(&self, rank: usize) -> Vec<Error> {
        if self.given.is_empty() {
            return Vec::new();
        }
        let mut cited = HashSet::new();
        for block in ["http", "graphql", "request", "runtime", "variables"] {
            postman::cite(&self.import.entries[rank].value[block], &mut cited);
        }
        // 0 est son propre parent.
        let above = successors(Some(rank), |at| {
            (*at > 0).then(|| self.import.entries[*at].parent)
        });
        let above: Vec<_> = above.map(|at| &self.defined[at]).collect();
        let is_own = |name: &String| above.iter().any(|defined| defined.contains(name));
        cited.retain(|name| self.given.contains(name) && !is_own(name));
        let mut cited: Vec<_> = cited.into_iter().collect();
        cited.sort();
        let mut notes = Notes::default();
        for name in cited {
            notes.name(Code::ImportVariable, "name", &format!("{{{{{name}}}}}"));
        }
        notes.list
    }

    /// `more` : raisons propres à cette destination.
    fn line(
        &mut self,
        rank: usize,
        source: String,
        target: Option<String>,
        renamed: bool,
        more: Vec<Error>,
    ) {
        let entry = &self.import.entries[rank];
        let reasons = [&entry.reasons[..], &more].concat();
        let status = match () {
            () if entry.is_lost => ImportStatus::Ignored,
            () if reasons.is_empty() => ImportStatus::Converted,
            () => ImportStatus::Degraded,
        };
        self.plan.lines.push(ImportLine {
            source,
            request: entry.kind == Part::Request,
            status,
            target,
            renamed,
            reasons,
        });
    }

    fn keep(&mut self, entry: &Entry, kind: ScopeKind, path: &RelPath) {
        let scope = scope(kind, path);
        let places = entry.secrets.iter().map(|(name, secret)| {
            let (name, scope) = (name.clone(), scope.clone());
            (SecretPlace { name, scope }, secret.clone())
        });
        self.plan.secrets.extend(places);
    }
}

/// Noms des lignes actives d'une liste du format.
fn active(list: &Value) -> impl Iterator<Item = String> {
    let list = list.as_array().into_iter().flatten();
    let active = list.filter(|one| one["disabled"] != true);
    active.filter_map(|one| Some(one["name"].as_str()?.to_owned()))
}

/// Variables secrètes de la collection elle-même. Un environnement passe avant elle : s'il déclare l'une d'elles, donnée peut-être
/// par un import à une valeur trouvée en clair, c'est la sienne qui part.
fn secrets_of(collection: &Collection) -> Result<HashSet<String>> {
    let Ok(file) = collection.read(&RelPath::new(MANIFEST)?) else {
        return Ok(HashSet::new());
    };
    let variables = file.value["request"]["variables"].as_array();
    let variables = variables.into_iter().flatten();
    let secret = variables.filter(|one| is_secret(one) && one["disabled"] != true);
    let names = secret.filter_map(|one| one["name"].as_str().map(str::to_owned));
    Ok(names.collect())
}

/// Comme celui de [`Collection::init`].
fn manifest(name: &str, content: &Value) -> Value {
    let mut value = json!({ "opencollection": "1.0.0", "info": { "name": name } });
    extend(&mut value, content);
    value["bundled"] = false.into();
    value["extensions"] = json!({ "bruno": { "ignore": ["node_modules", ".git"] } });
    value
}

fn extend(value: &mut Value, content: &Value) {
    if let (Some(value), Some(content)) = (value.as_object_mut(), content.as_object()) {
        value.extend(content.clone());
    }
}

fn joined(folder: &RelPath, name: &str) -> Result<RelPath> {
    let path = folder.join(name)?;
    if path.depth() > MAX_DEPTH || path.as_str().len() > MAX_PATH {
        let params = [
            ("path", shown(path.as_str(), MAX_SHOWN)),
            ("max", MAX_DEPTH.to_string()),
        ];
        return Err(Error::new(Code::StoreTooDeep, params));
    }
    Ok(path)
}

/// Début d'un texte.
pub(super) fn shown(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Nom à montrer dans un rapport.
pub(super) fn short(name: &str) -> String {
    shown(name, MAX_SHOWN)
}

/// Fin d'un emplacement : c'est elle qui le distingue des autres.
fn shortened(source: &str) -> String {
    match source.len().checked_sub(MAX_SOURCE) {
        None | Some(0) => source.to_owned(),
        Some(extra) => format!("…{}", &source[source.ceil_char_boundary(extra)..]),
    }
}

/// Au moins autant que de valeurs dans ce JSON, et sa profondeur. Sans rien garder en mémoire.
fn measure(text: &str) -> (usize, usize) {
    let (mut values, mut level, mut deepest) = (1, 0_usize, 0);
    let mut is_string = false;
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' if is_string => drop(bytes.next()),
            b'"' => is_string = !is_string,
            _ if is_string => {}
            b',' => values += 1,
            b'[' | b'{' => {
                values += 1;
                level += 1;
                deepest = deepest.max(level);
            }
            b']' | b'}' => level = level.saturating_sub(1),
            _ => {}
        }
    }
    (values, deepest)
}

fn too_large() -> Error {
    let params = [
        ("mib", MAX_MIB.to_string()),
        ("values", MAX_VALUES.to_string()),
    ];
    Error::new(Code::ImportTooLarge, params)
}

/// JSON fautif à partir de l'octet `at`.
fn syntax(text: &[u8], at: usize) -> Error {
    let before = String::from_utf8_lossy(&text[..at.min(text.len())]);
    let last = before.rsplit('\n').next().unwrap_or_default();
    let params = [
        ("line", (before.matches('\n').count() + 1).to_string()),
        ("column", (last.chars().count() + 1).to_string()),
    ];
    Error::new(Code::ImportSyntax, params)
}
