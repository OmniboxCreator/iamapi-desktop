//! Substitution, un champ à la fois, et tout ce qu'il faut en retenir.

use super::recipients::Sent;
use crate::error::Result;
use crate::vars::{Missing, Place, Rendered, Scopes, Spent, Use};
use crate::vault::{MASK, Secret};
use serde_json::Value;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

pub(super) struct Values<'a> {
    scopes: &'a Scopes,
    /// La limite de taille vaut pour la requête entière : une petite collection hostile remplirait la
    /// mémoire avec beaucoup de champs.
    spent: Spent,
    /// Noms déjà rangés, avec leur rang dans `missing`, ou `None` s'ils sont dans `uses` : une variable
    /// n'est jamais dans les deux.
    cited: HashMap<String, Option<usize>>,
    /// Partie de la requête en cours de résolution, que [`Missing::used_in`] retient.
    pub place: Option<Place>,
    pub uses: Vec<Use>,
    pub sent: Sent,
    pub missing: Vec<Missing>,
    /// Dans l'ordre de rencontre, répétitions comprises.
    pub secrets: Vec<Secret>,
}

/// Champ substitué, à ne jamais substituer de nouveau (D-SAFE-03).
pub(super) struct Field {
    pub text: String,
    /// Une de ses variables est un secret, même absent de ce poste, ou vient d'un script qui en a reçu un.
    pub is_secret: bool,
    /// Toutes ses variables ont une valeur. Sinon, contrôler la forme du texte n'a pas de sens : la
    /// requête est résolue quand même, et la variable figure dans `missing`.
    pub is_complete: bool,
    /// Une de ses variables, ou une variable que celle-ci cite, n'a que des blancs pour valeur.
    pub has_blank: bool,
}

impl<'a> Values<'a> {
    pub fn new(scopes: &'a Scopes) -> Self {
        Self {
            scopes,
            spent: Spent::default(),
            cited: HashMap::new(),
            place: None,
            uses: Vec::new(),
            sent: Sent::new(),
            missing: Vec::new(),
            secrets: Vec::new(),
        }
    }

    /// Pour résoudre cette partie de la requête.
    pub fn at(&mut self, place: Place) -> &mut Self {
        self.place = Some(place);
        self
    }

    pub fn render(&mut self, template: &str) -> Result<Field> {
        let Rendered {
            text,
            uses,
            missing,
            secrets,
            has_blank,
        } = self.scopes.render_within(template, &mut self.spent)?;
        let field = Field {
            text,
            is_secret: uses.iter().any(|one| one.secret || one.by_script)
                || missing.iter().any(|one| one.secret),
            is_complete: missing.is_empty(),
            has_blank,
        };
        for one in uses {
            if one.secret || one.by_script {
                let key = (one.name.clone(), self.place);
                self.sent.insert(key, (one.origin.clone(), one.by_script));
            }
            if let Entry::Vacant(entry) = self.cited.entry(one.name.clone()) {
                entry.insert(None);
                self.uses.push(one);
            }
        }
        for one in missing {
            self.miss(one);
        }
        for secret in secrets {
            self.keep(secret.expose());
        }
        Ok(field)
    }

    /// Ce qui reste de ce gabarit une fois chaque secret retiré.
    pub fn without_secrets(&mut self, template: &str) -> Result<String> {
        let masked = self.scopes.render_masked(template, &mut self.spent)?;
        Ok(masked.text.replace(MASK, ""))
    }

    /// Rend à part les variables sans valeur que `work` est seul à employer : elles n'arrêtent pas l'envoi.
    pub fn apart<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> (T, Vec<Missing>) {
        let before = self.missing.len();
        let done = work(self);
        let missing = self.missing.split_off(before);
        for one in &missing {
            self.cited.remove(&one.name);
        }
        (done, missing)
    }

    fn miss(&mut self, missing: Missing) {
        let rank = *self.cited.entry(missing.name.clone()).or_insert_with(|| {
            self.missing.push(missing);
            Some(self.missing.len() - 1)
        });
        let Some(missing) = rank.and_then(|rank| self.missing.get_mut(rank)) else {
            return;
        };
        if let Some(place) = self.place
            && !missing.used_in.contains(&place)
        {
            missing.used_in.push(place);
        }
    }

    /// Champ sensible par nature : sa valeur est masquée même écrite en clair. Incomplet, il n'est pas
    /// retenu : il contient des noms de variables, à montrer.
    pub fn render_sensitive(&mut self, template: &str) -> Result<Field> {
        let field = self.render(template)?;
        if field.is_complete {
            self.hide_text(&field.text);
        }
        Ok(field)
    }

    /// Avec sa forme échappée en JSON, que `vars` donne aussi pour les secrets du coffre.
    pub fn hide_text(&mut self, text: &str) {
        self.keep(text);
        let json = Value::from(text).to_string();
        self.keep(&json[1..json.len() - 1]);
    }

    fn keep(&mut self, text: &str) {
        let trimmed = text.trim();
        // Masquer un blanc rendrait tout illisible sans rien protéger.
        if trimmed.is_empty() {
            return;
        }
        self.secrets.push(Secret::new(text));
        // Un en-tête, un chemin ou un hôte part sans les blancs des bords.
        if trimmed.len() < text.len() {
            self.hide_text(trimmed);
        }
    }
}

/// Noms à citer dans l'erreur. Le « nom » d'une variable absente peut être un morceau de corps, long et sur
/// plusieurs lignes.
pub(crate) fn names(missing: &[Missing]) -> String {
    const SHOWN: usize = 20;
    const LENGTH: usize = 60;
    let short = |one: &Missing| {
        let mut name = one.name.replace(char::is_control, " ");
        if let Some((end, _)) = name.char_indices().nth(LENGTH) {
            name.truncate(end);
            name.push('…');
        }
        name
    };
    let mut names: Vec<_> = missing.iter().take(SHOWN).map(short).collect();
    if missing.len() > SHOWN {
        names.push("…".to_owned());
    }
    names.join(", ")
}

/// Chacun une fois. Comparer chaque secret à tous les précédents figerait l'aperçu.
pub(crate) fn distinct(mut secrets: Vec<Secret>) -> Vec<Secret> {
    secrets.sort_unstable_by(|one, other| one.expose().cmp(other.expose()));
    secrets.dedup_by(|one, other| one.expose() == other.expose());
    secrets
}
