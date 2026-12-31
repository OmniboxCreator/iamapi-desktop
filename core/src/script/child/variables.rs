//! Variables d'un script, gardées en Rust : substituées par [`vars`], comme celles d'une requête.

use super::super::wire::{Content, Known, Written};
use super::super::{Scope, cited, json};
use crate::error::{Code, Error, Result};
use crate::model::{self, Selectable, ValueType, VariableContent, VariableValue};
use crate::store::RelPath;
use crate::vars::{self, Document, Origin, Scopes, Var, VarValue};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub(super) struct Variables {
    /// Dans l'ordre des fichiers, un nom une fois par portée.
    known: Vec<Known>,
    changed: BTreeSet<(Scope, String)>,
    /// Celles que le parent a données secrètes, avec ou sans valeur.
    secrets: BTreeSet<(Scope, String)>,
    /// Refait après chaque changement, au premier texte à substituer.
    scopes: Option<Scopes>,
}

impl Variables {
    pub fn new(given: Vec<Known>) -> Self {
        let mut variables = Self {
            known: Vec::with_capacity(given.len()),
            changed: BTreeSet::new(),
            secrets: BTreeSet::new(),
            scopes: None,
        };
        for one in given {
            variables.put(one);
        }
        let is_secret =
            |one: &&Known| matches!(one.content, Content::Secret { .. } | Content::Missing);
        let secrets = variables.known.iter().filter(is_secret);
        variables.secrets = secrets.map(|one| (one.scope, one.name.clone())).collect();
        variables
    }

    /// Le dernier donné gagne, comme dans [`Scopes::add`].
    fn put(&mut self, one: Known) {
        match self.find(one.scope, &one.name) {
            Some(rank) => self.known[rank] = one,
            None => self.known.push(one),
        }
        self.scopes = None;
    }

    fn find(&self, scope: Scope, name: &str) -> Option<usize> {
        let mut known = self.known.iter();
        known.position(|one| one.scope == scope && one.name == name)
    }

    /// Celui de la portée la plus proche qui en a une valeur, même changée depuis par un script.
    pub fn secret(&self, name: &str) -> Option<Value> {
        let named = self.known.iter().filter(|one| one.name == name);
        let mut secrets: Vec<_> = named
            .filter(|one| self.secrets.contains(&(one.scope, one.name.clone())))
            .collect();
        secrets.sort_by_key(|one| one.scope);
        secrets.iter().find_map(|one| one.content.value())
    }

    pub fn has(&self, scope: Scope, name: &str) -> bool {
        self.find(scope, name).is_some()
    }

    /// Valeur, les `{{…}}` d'un fichier substitués. Un secret sans valeur sur ce poste n'en a pas.
    pub fn read(&mut self, scope: Scope, name: &str) -> Result<Option<Value>> {
        let Some(rank) = self.find(scope, name) else {
            return Ok(None);
        };
        let value = self.known[rank].content.value();
        match (&self.known[rank].content, value) {
            (Content::Template { kind, .. }, Some(Value::String(text))) => {
                // `{"id": {{id}}}` ne devient du JSON qu'une fois substitué.
                let kind = kind.clone();
                Ok(Some(typed(self.render(&text)?, kind.as_deref())))
            }
            (Content::Template { .. }, Some(value)) => self.rendered(value).map(Some),
            (_, value) => Ok(value),
        }
    }

    /// Chaque texte d'un objet, substitué à part : une valeur qui contient un guillemet n'en casse pas la forme.
    fn rendered(&mut self, value: Value) -> Result<Value> {
        Ok(match value {
            Value::String(text) => Value::String(self.render(&text)?),
            Value::Array(items) => {
                let items = items.into_iter().map(|item| self.rendered(item));
                Value::Array(items.collect::<Result<_>>()?)
            }
            Value::Object(fields) => {
                let fields = fields.into_iter();
                let fields = fields.map(|(name, field)| Ok((name, self.rendered(field)?)));
                Value::Object(fields.collect::<Result<_>>()?)
            }
            value => value,
        })
    }

    /// Toutes, telles qu'écrites.
    pub fn all(&self, scope: Scope) -> Value {
        let known = self.known.iter().filter(|one| one.scope == scope);
        let all = known.filter_map(|one| Some((one.name.clone(), one.content.value()?)));
        Value::Object(all.collect::<Map<_, _>>())
    }

    /// Une valeur écrite par un script est littérale (D-SAFE-03).
    pub fn write(&mut self, scope: Scope, name: &str, value: Value) -> Result<()> {
        // Mêmes noms que Bruno.
        if !crate::script::valid_name(name) {
            let name = ("name", cited(name));
            return Err(Error::new(Code::ScriptVariableName, [name]));
        }
        let rank = self.find(scope, name);
        // La même valeur n'est pas un changement : un gabarit relu puis récrit en reste un.
        if rank.is_some_and(|rank| self.known[rank].content.value().as_ref() == Some(&value)) {
            return Ok(());
        }
        self.changed.insert((scope, name.to_owned()));
        self.put(Known {
            scope,
            name: name.to_owned(),
            content: Content::Literal(value),
        });
        Ok(())
    }

    pub fn remove(&mut self, scope: Scope, name: &str) {
        if let Some(rank) = self.find(scope, name) {
            self.known.remove(rank);
            self.changed.insert((scope, name.to_owned()));
            self.scopes = None;
        }
    }

    pub fn clear(&mut self, scope: Scope) {
        let names = self.known.iter().filter(|one| one.scope == scope);
        let names: Vec<_> = names.map(|one| (scope, one.name.clone())).collect();
        self.changed.extend(names);
        self.known.retain(|one| one.scope != scope);
        self.scopes = None;
    }

    /// Ce qu'une requête appelée a changé, ou ce qui vient d'aller au coffre. Le parent le sait déjà : ce ne sont pas des changements de
    /// ce script.
    pub fn receive(&mut self, written: Vec<Written>) {
        for Written { scope, name, value } in written {
            self.changed.remove(&(scope, name.clone()));
            match value {
                Some(value) => self.put(Known {
                    scope,
                    name,
                    content: Content::Literal(value),
                }),
                None => {
                    self.known
                        .retain(|one| one.scope != scope || one.name != name);
                    self.scopes = None;
                }
            }
        }
    }

    /// Une variable inconnue reste écrite `{{nom}}`, comme chez Bruno. Un nom réservé non pris en charge est refusé.
    pub fn render(&mut self, template: &str) -> Result<String> {
        if !template.contains("{{") {
            return Ok(template.to_owned());
        }
        let known = &self.known;
        let scopes = self.scopes.get_or_insert_with(|| scopes(known));
        let rendered = scopes.render(template)?;
        let is_reserved = |name: &str| name.starts_with('$') || name.starts_with("process.env.");
        match rendered.missing.iter().find(|one| is_reserved(&one.name)) {
            None => Ok(rendered.text),
            Some(one) => Err(absent(&format!("{{{{{}}}}}", cited(&one.name)))),
        }
    }

    /// Dernière valeur de chaque variable touchée ; `None` : supprimée.
    pub fn changes(&self) -> Vec<Written> {
        let changed = self.changed.iter().map(|(scope, name)| {
            let rank = self.find(*scope, name);
            Written {
                scope: *scope,
                name: name.clone(),
                value: rank.and_then(|rank| self.known[rank].content.value()),
            }
        });
        changed.collect()
    }
}

/// Partie de Bruno que cette version n'a pas.
pub(super) fn absent(name: &str) -> Error {
    Error::new(Code::ScriptAbsent, [("name", name.to_owned())])
}

impl Content {
    fn value(&self) -> Option<Value> {
        match self {
            Self::Template { text, kind } => Some(typed(text.clone(), kind.as_deref())),
            Self::Secret { text, kind } => Some(typed(text.clone(), kind.as_deref())),
            Self::Literal(value) => Some(value.clone()),
            Self::Missing => None,
        }
    }
}

/// Un nombre, un booléen ou un objet garde son type. Mal écrit, il reste un texte, comme pour une requête.
fn typed(text: String, kind: Option<&str>) -> Value {
    match kind {
        None | Some("string") => Value::String(text),
        Some(_) => json::read(&text).unwrap_or(Value::String(text)),
    }
}

fn scopes(known: &[Known]) -> Scopes {
    let mut scopes = Scopes::default();
    // Leur nom ne sert qu'à l'affichage, pas à la substitution.
    let document = || Document {
        name: String::new(),
        path: RelPath::default(),
    };
    for one in known {
        let origin = match one.scope {
            Scope::Runtime => Origin::Runtime,
            Scope::Request => Origin::Request,
            Scope::Folder => Origin::Folder(document()),
            Scope::Environment => Origin::Environment(document()),
            Scope::Collection => Origin::Collection,
            Scope::Global => Origin::Global,
        };
        // Un nom réservé, que seule une clé autorisée du `.env` peut prendre.
        if one.name.starts_with("process.env.") {
            let values = var(one).into_iter().map(|one| (one.name, one.value));
            scopes.dotenv.extend(values);
            continue;
        }
        scopes.add(origin, var(one));
    }
    scopes
}

fn var(one: &Known) -> Vec<Var> {
    let value = match &one.content {
        Content::Template { text, kind } => {
            let data = VariableValue {
                kind: value_type(kind.as_deref()),
                data: text.as_str().into(),
            };
            let variable = model::Variable {
                name: one.name.as_str().into(),
                content: VariableContent::Value(Selectable::One(data)),
                description: None,
                disabled: false,
            };
            return vars::from_model(&[variable], |_| None);
        }
        Content::Secret { text, kind } => vars::given(text, value_type(kind.as_deref()), true),
        Content::Literal(value) => VarValue::Literal(value.clone()),
        Content::Missing => VarValue::MissingSecret,
    };
    let name = one.name.clone();
    vec![Var { name, value }]
}

fn value_type(written: Option<&str>) -> Option<ValueType> {
    use ValueType::{Boolean, Null, Number, Object, String};
    let mut all = [String, Number, Boolean, Null, Object].into_iter();
    all.find(|kind| Some(kind.as_str()) == written)
}
