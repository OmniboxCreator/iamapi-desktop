//! Fichiers exportés de Postman : collection aux formats 2.0 et 2.1, environnement, variables globales.
//!
//! Faits établis d'après le schéma publié (`schema.postman.com/collection/json/v2.1.0`) et le moteur d'envoi de Postman
//! (`postman-runtime`, code public), relus le 24 décembre 2026 : corps écarté des GET, type annoncé selon le langage, jeton collé.
//! L'application elle-même n'a pas été essayée. Le format est lu avec tolérance : un élément mal formé est signalé, il n'arrête
//! pas les autres.
//!
//! **Scripts et exemples.** Un script Postman appelle `pm.*`, que Bruno ne connaît pas : ses appels sont traduits, voir [`scripts`].
//! Un exemple est repris tel quel : Bruno le montre et n'en fait rien.

mod auth;
mod environment;
mod request;
mod scripts;
#[cfg(test)]
mod tests;
mod vault;

use super::import::hide::{Hider, MAX_SECRETS, Mask, is_telling};
use super::import::{Entry, Import, ImportKind, MAX_ITEMS, Notes, Part, short};
use crate::error::{Code, Error, Result};
use crate::model::{
    Auth, Description, Folder, Info, Request, RequestDefaults, Selectable, Variable,
};
use crate::model::{VariableContent, VariableValue};
use crate::vars::{keys, next_placeholder, placeholders};
use crate::vault::Secret;
use crate::yaml;
use request::Behavior;
pub(super) use request::{
    after_scheme, credentials, cut, entry, note_protocol, param, split_query, take_account,
    without_names,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Nom que Postman donne lui-même.
const UNTITLED: &str = "Untitled";

/// Secrets du coffre de Postman nommés au plus dans une ligne du rapport.
const MAX_NAMED: usize = 20;

pub(super) fn read(mut value: Value) -> Result<Import> {
    let mut vault = BTreeSet::new();
    vault::rename(&mut value, &mut vault);
    let refused = |code| Err(Error::new(code, []));
    let schema = value["info"]["schema"].as_str().unwrap_or_default();
    let is_known = schema.is_empty() || ["/v2.0", "/v2.1"].iter().any(|one| schema.contains(one));
    match &value {
        _ if value["item"].is_array() && value["info"].is_object() && is_known => {
            collection(&value, vault)
        }
        _ if value["values"].is_array() => environment::read(&value, vault),
        _ if value["collections"].is_array() || value["environments"].is_array() => {
            refused(Code::ImportArchive)
        }
        _ if value["requests"].is_array() => refused(Code::ImportOldFormat),
        _ => refused(Code::ImportFormat),
    }
}

fn collection(value: &Value, vault: BTreeSet<String>) -> Result<Import> {
    let (requests, folders) = count(&value["item"]);
    if requests + folders > MAX_ITEMS {
        let max = MAX_ITEMS.to_string();
        return Err(Error::new(Code::ImportTooMany, [("max", max)]));
    }
    let mut reader = Reader {
        entries: Vec::with_capacity(requests + folders + 1),
        taken: HashSet::new(),
        redeclared: redeclared(value),
        hidden: 0,
        vault,
    };
    cite(value, &mut reader.taken);
    let info = &value["info"];
    let behavior = Behavior::default();
    let mut events = scripts::read(&value["event"]);
    let (mut top, behavior) =
        reader.defaults(value, &info["description"], &mut events, None, &behavior)?;
    top.name = name(&info["name"], &Mask::new(&top.secrets));
    reader.entries.push(top);
    for event in events {
        let name = if event.name == TESTS {
            TESTS
        } else {
            "Pre-request Script"
        };
        match event.script {
            Some(_) => reader.entries.push(Entry {
                reasons: event.reasons,
                ..note(0, name.to_owned())
            }),
            None => reader.lost(0, name, Part::Note, event.reasons),
        }
    }
    reader.items(&value["item"], 0, &behavior)?;
    let top = &mut reader.entries[0];
    declare(&mut top.value, "request", reader.vault.iter());
    top.reasons
        .extend(vault_names(Code::ImportVaultNames, &reader.vault));
    yaml::emit(&top.value)?;
    let kind = ImportKind::PostmanCollection;
    Ok(Import::new(kind, requests, reader.entries))
}

/// Requêtes et dossiers. Tout ce qui n'est pas un dossier compte pour une requête, même illisible.
fn count(items: &Value) -> (usize, usize) {
    let mut total = (0, 0);
    let mut pending = vec![items];
    while let Some(items) = pending.pop() {
        for item in items.as_array().into_iter().flatten() {
            match is_folder(item) {
                true => {
                    total.1 += 1;
                    pending.push(&item["item"]);
                }
                false => total.0 += 1,
            }
        }
    }
    total
}

fn is_folder(item: &Value) -> bool {
    !item["item"].is_null()
}

struct Reader {
    entries: Vec<Entry>,
    /// Noms de variable à ne pas reprendre, voir [`Hider`].
    taken: HashSet<String>,
    /// Ceux que la source déclare plusieurs fois : ils n'ont pas partout la même valeur.
    redeclared: HashSet<String>,
    /// Valeurs sensibles trouvées jusqu'ici.
    hidden: usize,
    /// Variables qui tiennent lieu de secrets du coffre de Postman, à déclarer pour toute la collection.
    vault: BTreeSet<String>,
}

impl Reader {
    /// La profondeur est celle du fichier, que [`Import::read`] a bornée.
    fn items(&mut self, items: &Value, parent: usize, behavior: &Behavior) -> Result<()> {
        for item in items.as_array().into_iter().flatten() {
            if !is_folder(item) {
                self.request(item, parent, behavior);
                check_secrets(self.hidden)?;
                continue;
            }
            let (rank, behavior) = self.folder(item, parent, behavior)?;
            self.items(&item["item"], rank, &behavior)?;
        }
        Ok(())
    }

    /// Rang du dossier, et les réglages dont son contenu hérite.
    fn folder(
        &mut self,
        item: &Value,
        parent: usize,
        behavior: &Behavior,
    ) -> Result<(usize, Behavior)> {
        let description = &item["description"];
        let mut events = scripts::read(&item["event"]);
        let inherited = Some(Auth::Inherit);
        let (mut entry, behavior) =
            self.defaults(item, description, &mut events, inherited, behavior)?;
        entry
            .reasons
            .extend(events.into_iter().flat_map(|event| event.reasons));
        entry.parent = parent;
        entry.name = name(&item["name"], &Mask::new(&entry.secrets));
        if !item["request"].is_null() {
            // Un dossier n'en a pas.
            let params = [("name", "request".to_owned())];
            entry
                .reasons
                .push(Error::new(Code::ImportUnreadable, params));
        }
        let info = Info {
            name: Some(entry.name.as_str().into()),
            seq: Some(0),
            ..Info::default()
        };
        let folder = Folder {
            info,
            ..Folder::default()
        };
        let mut value = folder.to_value();
        if let (Some(value), Value::Object(content)) = (value.as_object_mut(), entry.value) {
            value.extend(content);
        }
        entry.value = value;
        self.entries.push(entry);
        Ok((self.entries.len() - 1, behavior))
    }

    /// Ce qu'une collection ou un dossier transmet : `request` et `docs` du fichier. `unsaid` : son authentification si la
    /// source n'en dit rien. Rend aussi `behavior`, réglages dont elle hérite, avec les siens.
    fn defaults(
        &mut self,
        source: &Value,
        description: &Value,
        events: &mut [scripts::Event],
        unsaid: Option<Auth>,
        behavior: &Behavior,
    ) -> Result<(Entry, Behavior)> {
        let mut notes = Notes::default();
        listed(&source["item"], "item", &mut notes);
        listed(&source["event"], "event", &mut notes);
        let behavior = behavior.with(&source["protocolProfileBehavior"], &mut notes);
        let auth = match &source["auth"] {
            Value::Null => unsaid,
            auth => auth::read(auth, &mut notes),
        };
        let mut hider = Hider::new(&self.taken);
        let list = &source["variable"];
        let variables = variables(list, &self.redeclared, &mut hider, &mut notes);
        let defaults = Folder {
            request: RequestDefaults {
                scripts: events.iter().filter_map(|e| e.script.clone()).collect(),
                auth,
                variables,
                ..RequestDefaults::default()
            },
            docs: text_of(description).map(|content| Description {
                content: content.into(),
                kind: Some("text/markdown".into()),
            }),
            ..Folder::default()
        };
        let mut value = defaults.to_value();
        if let Some(fields) = value.as_object_mut() {
            fields.shift_remove("info");
        }
        hider.document(&mut value);
        scripts::adapt(events, &mut value, "request", None, &mut hider);
        note_dynamic(&value["request"], &mut notes);
        self.vault.append(&mut hider.vault);
        let secrets = hider.found;
        self.hidden += secrets.len();
        check_secrets(self.hidden)?;
        declare(&mut value, "request", names_of(&secrets));
        yaml::emit(&value)?;
        // Un nom donné ici vaut dans tout ce que ce dossier contient.
        self.taken
            .extend(secrets.iter().map(|(name, _)| name.clone()));
        let entry = Entry {
            parent: 0,
            name: String::new(),
            kind: Part::Folder,
            value,
            is_lost: false,
            secrets,
            reasons: notes.list,
        };
        Ok((entry, behavior))
    }

    fn request(&mut self, item: &Value, parent: usize, behavior: &Behavior) {
        let mut notes = Notes::default();
        let behavior = behavior.with(&item["protocolProfileBehavior"], &mut notes);
        let Some(mut request) = request::read(&item["request"], &behavior, &mut notes) else {
            let name = name(&item["name"], &Mask::default());
            return self.lost(parent, &name, Part::Request, notes.list);
        };
        listed(&item["event"], "event", &mut notes);
        let mut events = scripts::read(&item["event"]);
        request.runtime.scripts = events.iter().filter_map(|e| e.script.clone()).collect();
        let responses = listed(&item["response"], "response", &mut notes);
        let mut examples: Vec<_> = responses.iter().map(request::example).collect();
        request.info.seq = Some(0);
        request.info.name = Some("".into());
        request.examples = examples.iter().flatten().cloned().collect();
        let mut written = self.write(&mut request, item, &mut events, &mut notes);
        if yaml::emit(&written.0).is_err() {
            // Une réponse enregistrée peut faire des dizaines de Mio.
            request.examples.clear();
            examples.fill(None);
            written = self.write(&mut request, item, &mut events, &mut notes);
        }
        let (value, secrets, mask) = written;
        notes
            .list
            .extend(events.into_iter().flat_map(|event| event.reasons));
        self.hidden += secrets.len();
        let own = name(&item["name"], &mask);
        if let Err(error) = yaml::emit(&value) {
            return self.lost(parent, &own, Part::Request, vec![error]);
        }
        for block in ["http", "graphql"] {
            note_dynamic(&value[block], &mut notes);
        }
        self.entries.push(Entry {
            parent,
            name: own,
            kind: Part::Request,
            value,
            is_lost: false,
            secrets,
            reasons: notes.list,
        });
        let names = responses
            .iter()
            .map(|one| short(&name(&one["name"], &mask)));
        self.examples(names.zip(examples.iter().map(Option::is_some)));
    }

    /// Une ligne par exemple de la requête qui vient d'être ajoutée : son nom, et s'il est repris.
    fn examples(&mut self, examples: impl Iterator<Item = (String, bool)>) {
        let rank = self.entries.len() - 1;
        for (name, is_kept) in examples {
            match is_kept {
                true => self.entries.push(note(rank, name)),
                false => {
                    let reasons = vec![Error::new(Code::ImportExample, [])];
                    self.lost(rank, &name, Part::Note, reasons);
                }
            }
        }
    }

    /// Contenu du fichier, ses secrets, et de quoi les cacher d'un nom.
    fn write(
        &mut self,
        request: &mut Request,
        item: &Value,
        events: &mut [scripts::Event],
        notes: &mut Notes,
    ) -> (Value, Vec<(String, Secret)>, Mask) {
        let mut hider = Hider::new(&self.taken);
        request.runtime.variables =
            variables(&item["variable"], &self.redeclared, &mut hider, notes);
        let mut value = request.to_value();
        hider.document(&mut value);
        scripts::adapt(
            events,
            &mut value,
            "runtime",
            item["id"].as_str(),
            &mut hider,
        );
        self.vault.append(&mut hider.vault);
        let secrets = hider.found;
        let mask = Mask::new(&secrets);
        value["info"]["name"] = name(&item["name"], &mask).into();
        let examples = value.get_mut("examples").and_then(Value::as_array_mut);
        for example in examples.into_iter().flatten() {
            example["name"] = name(&example["name"], &mask).into();
        }
        declare(&mut value, "runtime", names_of(&secrets));
        (value, secrets, mask)
    }

    fn lost(&mut self, parent: usize, name: &str, kind: Part, reasons: Vec<Error>) {
        self.entries.push(Entry {
            kind,
            is_lost: true,
            reasons,
            ..note(parent, name.to_owned())
        });
    }
}

/// Au-delà, des valeurs sont restées en clair : rien de cet import ne doit servir.
fn check_secrets(count: usize) -> Result<()> {
    match count > MAX_SECRETS {
        true => {
            let max = MAX_SECRETS.to_string();
            Err(Error::new(Code::ImportTooManySecrets, [("max", max)]))
        }
        false => Ok(()),
    }
}

fn note(parent: usize, name: String) -> Entry {
    Entry {
        parent,
        name,
        kind: Part::Note,
        value: Value::Null,
        is_lost: false,
        secrets: Vec::new(),
        reasons: Vec::new(),
    }
}

/// Leur valeur est à saisir : le rapport les nomme.
fn vault_names(code: Code, names: &BTreeSet<String>) -> Option<Error> {
    let mut shown: Vec<_> = names
        .iter()
        .take(MAX_NAMED)
        .map(|name| short(name))
        .collect();
    if names.len() > MAX_NAMED {
        shown.push("…".to_owned());
    }
    let shown = ("names", shown.join(", "));
    (!names.is_empty()).then(|| Error::new(code, [shown]))
}

fn names_of(secrets: &[(String, Secret)]) -> impl ExactSizeIterator<Item = &String> {
    secrets.iter().map(|(name, _)| name)
}

/// Déclare ces secrets parmi les variables du bloc `block`, à sa place dans le fichier.
fn declare<'n>(value: &mut Value, block: &str, secrets: impl ExactSizeIterator<Item = &'n String>) {
    let Some(file) = value.as_object_mut().filter(|_| secrets.len() > 0) else {
        return;
    };
    if !file.contains_key(block) {
        // `runtime` suit `info` et le bloc du protocole ; `request` ouvre le fichier d'un dossier.
        let place = if block == "runtime" { 2 } else { 0 };
        file.shift_insert(place.min(file.len()), block.to_owned(), Map::new().into());
    }
    let mut variables = match file[block]["variables"].take() {
        Value::Array(variables) => variables,
        _ => Vec::new(),
    };
    let names = variables.iter().filter_map(|one| one["name"].as_str());
    let known: HashSet<_> = names.map(str::to_owned).collect();
    let new = secrets.filter(|name| !known.contains(*name));
    variables.extend(new.map(|name| json!({ "secret": true, "name": name })));
    file[block]["variables"] = variables.into();
}

/// Nom d'un élément, sans aucune valeur sensible : Postman nomme une requête d'après son adresse.
fn name(written: &Value, mask: &Mask) -> String {
    let written = text(written);
    match written.trim() {
        "" => UNTITLED.to_owned(),
        _ => mask.apply(&written),
    }
}

/// Éléments d'une liste. Autre chose est signalé sous ce nom ; rien ne l'est pas.
fn listed<'v>(value: &'v Value, name: &str, notes: &mut Notes) -> &'v [Value] {
    if !value.is_array() && !value.is_null() {
        notes.name(Code::ImportUnreadable, "name", name);
    }
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Variables d'une collection, d'un dossier, d'une requête ou d'un environnement. `redeclared` : noms qui n'ont pas partout la
/// même valeur.
fn variables(
    list: &Value,
    redeclared: &HashSet<String>,
    hider: &mut Hider,
    notes: &mut Notes,
) -> Vec<Variable> {
    let mut read = Vec::new();
    for variable in listed(list, "variable", notes) {
        // Avant `key`, le nom était dans `id`.
        let name = [&variable["key"], &variable["id"]].map(text);
        match name.into_iter().find(|name| !name.trim().is_empty()) {
            Some(name) => read.push((name, variable)),
            None if variable.is_object() && text(&variable["value"]).is_empty() => {}
            None => notes.name(Code::ImportUnreadable, "name", "variable"),
        }
    }
    // Le coffre n'a qu'une place par nom : elle est à la ligne qui sert, la dernière active.
    let mut owners: HashMap<&str, (usize, bool)> = HashMap::new();
    for (rank, (name, variable)) in read.iter().enumerate() {
        let is_active = !is_disabled(variable);
        if is_active
            || owners
                .get(name.as_str())
                .is_none_or(|(_, is_active)| !is_active)
        {
            owners.insert(name, (rank, is_active));
        }
    }
    let read_one = |(rank, (name, source)): (usize, &(String, &Value))| {
        let is_owner = owners
            .get(name.as_str())
            .is_some_and(|(owner, _)| *owner == rank);
        let is_stable = !redeclared.contains(name) && !is_disabled(source) && is_simple(name);
        self::variable(name, source, is_owner, is_stable, hider)
    };
    read.iter().enumerate().map(read_one).collect()
}

fn is_disabled(variable: &Value) -> bool {
    is_true(&variable["disabled"]) || variable["enabled"] == false
}

/// Un `{{…}}` peut-il citer ce nom sans être lu autrement ? Un point ouvre un chemin, un `$` annonce une variable dynamique.
fn is_simple(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// `is_owner` : la place du coffre qui porte son nom est à elle. Sinon, son secret prend un autre nom, qu'elle cite.
/// `is_stable` : voir [`Hider::declare`].
fn variable(
    name: &str,
    source: &Value,
    is_owner: bool,
    is_stable: bool,
    hider: &mut Hider,
) -> Variable {
    let value = text(&source["value"]);
    let is_typed = source["type"] == "secret";
    let is_secret = is_typed || is_telling(name);
    let is_literal = next_placeholder(&value).is_none();
    let content = if is_secret && is_literal && is_owner && (is_typed || !value.is_empty()) {
        // Sans valeur dans la source, elle reste à saisir.
        if !value.is_empty() {
            hider.declare(name, &value, is_stable);
        }
        VariableContent::Secret(None)
    } else {
        let data = match is_secret {
            true => hider.credential(name, &value),
            false => value,
        };
        let data = VariableValue {
            kind: None,
            data: data.into(),
        };
        VariableContent::Value(Selectable::One(data))
    };
    Variable {
        name: name.into(),
        content,
        description: text_of(&source["description"]).map(description),
        disabled: is_disabled(source),
    }
}

const TESTS: &str = "Tests";

/// Seules les variables dynamiques inconnues restent sans valeur après import.
pub(super) fn note_dynamic(value: &Value, notes: &mut Notes) {
    placeholders(value, &mut |name| {
        if name.starts_with('$') && crate::vars::generator(name).is_none() {
            notes.name(Code::ImportDynamic, "name", &format!("{{{{{name}}}}}"));
        }
    });
}

/// Retient le nom de toute variable citée ou déclarée.
pub(super) fn cite(value: &Value, names: &mut HashSet<String>) {
    placeholders(value, &mut |name| {
        names.insert(name.to_owned());
        names.extend(keys(name).first().map(|root| root.to_string()));
    });
    names.extend(declared(value));
}

/// Nom de chaque variable que déclare la source, autant de fois qu'elle le fait.
fn declared(value: &Value) -> Vec<String> {
    let mut names = Vec::new();
    let mut pending = vec![value];
    while let Some(holder) = pending.pop() {
        for list in [&holder["variable"], &holder["values"]] {
            for variable in list.as_array().into_iter().flatten() {
                names.extend([text(&variable["key"]), text(&variable["id"])]);
            }
        }
        pending.extend(holder["item"].as_array().into_iter().flatten());
    }
    names
}

/// Noms que la source déclare plusieurs fois.
fn redeclared(value: &Value) -> HashSet<String> {
    let mut seen = HashSet::new();
    let names = declared(value).into_iter();
    names.filter(|name| !seen.insert(name.clone())).collect()
}

fn description(content: String) -> Description {
    Description {
        content: content.into(),
        kind: None,
    }
}

/// Description : un texte, ou un objet qui le porte. `None` si rien n'y est écrit.
fn text_of(description: &Value) -> Option<String> {
    let content = match description {
        Value::Object(fields) => text(fields.get("content").unwrap_or(&Value::Null)),
        other => text(other),
    };
    (!content.trim().is_empty()).then_some(content)
}

/// Texte d'une valeur simple. Postman en écrit aussi sans guillemets ; un objet garde son JSON.
fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn is_true(value: &Value) -> bool {
    value == true || value == "true"
}
