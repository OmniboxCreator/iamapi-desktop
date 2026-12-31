//! Substitution des `{{…}}`, en une passe et sans aucune évaluation.
//!
//! Syntaxe de Bruno (`interpolate` de `@usebruno/common` 0.28, motif `{{([^}]+)}}` puis `get` de
//! lodash) : espaces autour du nom non tolérés, nom entier cherché avant le chemin d'objet, objet
//! rendu en JSON compact dont les `{{…}}` sont substitués à leur tour, sans échappement.
//! Trois écarts voulus : Bruno relit le texte obtenu, donc aussi une valeur reçue d'un serveur ; il
//! laisse un cycle tel quel ; il convertit les nombres (`1.0` devient `1`).

use super::*;
use crate::error::{Code, Error};
use crate::vault::MASK;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

/// Texte ajouté par les variables, au plus : borne la mémoire, avec `secrets` qui retient chaque valeur
/// une seule fois. Le texte lu dans les variables a la même limite, comptée à part : borne le temps,
/// même si rien n'est ajouté.
const MAX_TEXT: usize = 32 * MIB;
const MIB: usize = 1 << 20;
/// Variables imbriquées, au plus. Borne la pile.
const MAX_DEPTH: usize = 64;

/// Texte déjà ajouté et déjà lu.
#[derive(Clone, Copy, Default)]
pub(crate) struct Spent {
    added: usize,
    read: usize,
}

/// `is_masked` : pour l'affichage, `•••` à la place de chaque secret.
pub(super) fn render(
    scopes: &Scopes,
    template: &str,
    spent: &mut Spent,
    is_masked: bool,
) -> Result<Rendered> {
    let mut renderer = Renderer {
        scopes,
        is_masked,
        known: HashMap::new(),
        open: Vec::new(),
        spent: *spent,
        cited: HashSet::new(),
        uses: Vec::new(),
        missing: Vec::new(),
        secrets: BTreeSet::new(),
        has_blank: false,
    };
    let text = renderer.text(template)?;
    *spent = renderer.spent;
    // Un serveur renvoie souvent ce qu'il a reçu dans un JSON.
    let mut secrets = renderer.secrets;
    let escaped: Vec<_> = secrets.iter().map(|text| json::escaped(text)).collect();
    secrets.extend(escaped);
    Ok(Rendered {
        text,
        uses: renderer.uses,
        missing: renderer.missing,
        secrets: secrets.into_iter().map(Secret::new).collect(),
        has_blank: renderer.has_blank,
    })
}

struct Renderer<'s> {
    scopes: &'s Scopes,
    is_masked: bool,
    /// Texte de chaque `{{…}}` déjà rendu, `None` s'il est sans valeur : une expansion en 2^n ne
    /// demande que n substitutions. Une même valeur peut s'écrire de plusieurs façons (`o.a`,
    /// `o['a']`) : c'est `spent.read` qui borne ce cas.
    known: HashMap<String, Option<Rc<str>>>,
    /// Noms en cours de résolution, du premier au plus profond.
    open: Vec<String>,
    spent: Spent,
    /// Noms déjà rangés dans `uses` ou `missing`.
    cited: HashSet<&'s str>,
    uses: Vec<Use>,
    missing: Vec<Missing>,
    secrets: BTreeSet<String>,
    has_blank: bool,
}

impl<'s> Renderer<'s> {
    fn text(&mut self, template: &str) -> Result<String> {
        let mut text = String::new();
        let mut rest = template;
        while let Some((before, name, after)) = next_placeholder(rest) {
            text.push_str(before);
            if let Some(value) = self.value(name)? {
                self.spent.added += value.len();
                self.check_size(name)?;
                self.has_blank |= value.trim().is_empty();
                text.push_str(&value);
            } else {
                text.push_str(&rest[before.len()..rest.len() - after.len()]);
            }
            rest = after;
        }
        text.push_str(rest);
        Ok(text)
    }

    fn value(&mut self, name: &str) -> Result<Option<Rc<str>>> {
        if let Some(known) = self.known.get(name) {
            return Ok(known.clone());
        }
        let value = self.resolve(name)?.map(Rc::from);
        self.known.insert(name.to_owned(), value.clone());
        Ok(value)
    }

    fn resolve(&mut self, placeholder: &str) -> Result<Option<String>> {
        if let Some(generate) = generator(placeholder) {
            return generate().map(Some).map_err(|error| {
                Error::new(Code::VarsRandom, []).caused_by(std::io::Error::other(error))
            });
        }
        let Some(found) = self.scopes.find(placeholder) else {
            return Ok(self.unknown(placeholder));
        };
        let value = found.read(&mut self.spent.read);
        self.check_size(found.name)?;
        let Some(value) = value else {
            return Ok(self.unknown(placeholder));
        };
        let name = found.name.to_owned();
        let secret = found.value.is_secret();
        let by_script = found.by_script;
        if self.cited.insert(found.name) {
            let origin = found.origin.clone();
            match value {
                VarValue::MissingSecret => self.missing.push(Missing {
                    name,
                    secret,
                    origin: Some(origin),
                    used_in: Vec::new(),
                }),
                _ => self.uses.push(Use {
                    name,
                    origin,
                    secret,
                    by_script,
                }),
            }
        }
        Ok(match value {
            VarValue::MissingSecret => None,
            VarValue::Template(value) => Some(self.nested(placeholder, &value.text())?),
            VarValue::Literal(Value::String(text)) => Some(text),
            VarValue::Literal(value) => Some(value.to_string()),
            VarValue::Secret(..) if self.is_masked => Some(MASK.to_owned()),
            VarValue::Secret(secret, _) => {
                self.hide(secret.expose());
                Some(secret.expose().to_owned())
            }
        })
    }

    /// Retient ce qu'il faudra masquer : `text` et, si c'est un objet, tout ce qu'il contient, quel
    /// que soit son type déclaré.
    fn hide(&mut self, text: &str) {
        let mut pending = vec![text.to_owned()];
        while let Some(text) = pending.pop() {
            if text.is_empty() || self.secrets.contains(&text) {
                continue;
            }
            if let Some(object) = Json::parse(&text) {
                pending.extend(object.leaves());
            }
            self.secrets.insert(text);
        }
    }

    fn unknown(&mut self, placeholder: &str) -> Option<String> {
        self.missing.push(Missing {
            name: placeholder.to_owned(),
            secret: false,
            origin: None,
            used_in: Vec::new(),
        });
        None
    }

    /// Substitue le texte d'une variable, en refusant les boucles et les chaînes trop longues.
    fn nested(&mut self, name: &str, template: &str) -> Result<String> {
        if let Some(start) = self.open.iter().position(|open| open == name) {
            let names = format!("{} → {name}", self.open[start..].join(" → "));
            return Err(Error::new(Code::VarsCycle, [("names", names)]));
        }
        if self.open.len() == MAX_DEPTH {
            return Err(self.too_large(name));
        }
        self.spent.read += template.len();
        self.check_size(name)?;
        self.open.push(name.to_owned());
        let text = self.text(template)?;
        self.open.pop();
        Ok(text)
    }

    fn check_size(&self, name: &str) -> Result<()> {
        if self.spent.added.max(self.spent.read) > MAX_TEXT {
            return Err(self.too_large(name));
        }
        Ok(())
    }

    /// Cite la variable du gabarit de départ. `name` a une valeur : ce n'est pas un bout de texte.
    fn too_large(&self, name: &str) -> Error {
        let params = [
            (
                "name",
                self.open.first().map_or(name, String::as_str).into(),
            ),
            ("mib", (MAX_TEXT / MIB).to_string()),
            ("depth", MAX_DEPTH.to_string()),
        ];
        Error::new(Code::VarsTooLarge, params)
    }
}

/// Passe sur le nom de chaque `{{…}}` d'un document.
pub(crate) fn placeholders(value: &Value, visit: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => {
            let mut rest = text.as_str();
            while let Some((_, name, after)) = next_placeholder(rest) {
                visit(name);
                rest = after;
            }
        }
        Value::Array(items) => items.iter().for_each(|item| placeholders(item, visit)),
        Value::Object(fields) => fields.values().for_each(|field| placeholders(field, visit)),
        _ => {}
    }
}

/// Texte avant, nom, texte après. Le nom va jusqu'à la première `}`, que suit une seconde.
pub(crate) fn next_placeholder(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    loop {
        let open = from + text[from..].find("{{")?;
        let (name, after) = text[open + 2..].split_once('}')?;
        if let Some(after) = after.strip_prefix('}').filter(|_| !name.is_empty()) {
            return Some((&text[..open], name, after));
        }
        from = text.len() - after.len();
    }
}
