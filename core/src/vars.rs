//! Variables : portées, priorités, substitution de `{{nom}}`.

mod dynamic;
mod json;
mod path;
mod render;
#[cfg(test)]
mod tests;

pub(crate) use dynamic::generator;
pub use json::Json;
pub(crate) use path::keys;
pub(crate) use render::{Spent, next_placeholder, placeholders};

use crate::error::Result;
use crate::model::{self, ValueType, VariableContent};
use crate::store::RelPath;
use crate::vault::Secret;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::mem;

/// Ancienne écriture d'un secret externe, `{{$secrets.nom.clé}}`, que Bruno 4 comprend encore à côté de `{{nom.clé}}`. Aucune
/// variable d'un fichier ne répond sous ce préfixe.
pub(crate) const EXTERNAL: &str = "$secrets.";

/// Nom d'un secret externe à chercher devant ses clés, en octets. Sans cette limite, un nom fait de points demanderait autant de
/// recherches qu'il en a, chacune de sa longueur.
const MAX_EXTERNAL: usize = 255;

/// D'où vient une variable, de la plus forte à la plus faible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Runtime,
    Request,
    Folder(Document),
    Environment(Document),
    Collection,
    Global,
}

/// Dossier ou environnement d'une collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// Nom à afficher.
    pub name: String,
    /// Le dossier lui-même, sans `folder.yml`, ou le fichier de l'environnement.
    pub path: RelPath,
}

/// Une valeur et la façon de la lire : seul un texte écrit par l'utilisateur peut citer d'autres
/// variables (D-SAFE-03).
#[derive(Clone)]
pub enum VarValue {
    /// Texte de la collection ou d'un environnement : ses `{{…}}` sont substitués.
    Template(Json),
    /// Valeur venue d'un serveur ou d'un script : jamais relue comme gabarit.
    Literal(Value),
    /// Valeur du coffre : littérale elle aussi, et masquée partout. Le type déclaré dit si elle se lit
    /// par chemin, comme pour une valeur publique.
    Secret(Secret, Option<ValueType>),
    /// Secret déclaré, absent du coffre de ce poste. Il masque les portées plus faibles : envoyer la
    /// valeur d'une autre portée à sa place passerait inaperçu.
    MissingSecret,
}

#[derive(Clone)]
pub struct Var {
    pub name: String,
    pub value: VarValue,
}

/// Résultat d'une substitution. Pas de `Debug` : le texte peut porter un secret.
///
/// Ne jamais substituer `text` une seconde fois : une valeur littérale y serait relue.
pub struct Rendered {
    pub text: String,
    /// Variables employées, chacune une fois, dans l'ordre de rencontre.
    pub uses: Vec<Use>,
    /// Variables sans valeur, chacune une fois. Elles restent écrites `{{nom}}` dans `text`.
    pub missing: Vec<Missing>,
    /// Valeurs secrètes présentes dans `text`, telles quelles et avec leurs échappements JSON, chacune
    /// une fois et sans ordre utile. Pour un objet, aussi chaque texte et chaque nombre qu'il
    /// contient : un serveur peut le renvoyer réindenté.
    pub secrets: Vec<Secret>,
    /// Une variable employée, à n'importe quelle profondeur, n'a que des blancs pour valeur.
    pub(crate) has_blank: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub name: String,
    pub origin: Origin,
    pub secret: bool,
    /// Écrite par un script qui a pu y mettre un secret : voir [`Scopes::scripts_saw_secret`].
    pub by_script: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// Nom de la variable si elle est secrète. Sinon, texte exact entre les accolades : espaces,
    /// sauts de ligne ou morceau de corps compris.
    pub name: String,
    /// Déclarée secrète, mais absente du coffre de ce poste.
    pub secret: bool,
    /// Où elle est déclarée sans valeur. `None` : nulle part.
    pub origin: Option<Origin>,
    /// Endroits de la requête qui l'emploient, hérités compris. Rempli par `request`, vide avant ; vide
    /// aussi pour une variable qui ne sert qu'au proxy de la collection.
    pub used_in: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Address,
    Headers,
    Auth,
    Body,
}

/// Variable telle que l'interface la montre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub origin: Origin,
    /// Valeur écrite par un script : celle du fichier, à ce niveau, ne sert pas.
    pub by_script: bool,
    /// Valeur résolue, chaque passage secret masqué ; telle qu'écrite si elle ne peut pas l'être (boucle,
    /// texte démesuré). `None` : la variable est secrète.
    pub value: Option<String>,
    pub secret: bool,
    /// Déclarée secrète, sans valeur sur ce poste.
    pub missing: bool,
    /// Niveaux plus faibles qui définissent le même nom, du plus fort au plus faible.
    pub shadows: Vec<Origin>,
}

/// Valeur la plus forte de chaque nom, et sa provenance.
#[derive(Clone, Default)]
pub struct Scopes {
    defined: HashMap<String, Defined>,
    /// Seules les clés autorisées du .env, hors des portées ordinaires et des scripts.
    pub(crate) dotenv: HashMap<String, VarValue>,
    /// Noms des secrets externes.
    external: HashSet<String>,
    /// Un script a reçu un secret : rien ne dit ce qu'il en a fait. Tout ce que les scripts écrivent, même coupé ou retourné, ne part
    /// alors que vers un serveur accepté pour eux (D-SEC-07).
    pub(crate) scripts_saw_secret: bool,
}

#[derive(Clone)]
struct Defined {
    origin: Origin,
    value: VarValue,
    by_script: bool,
    shadows: Vec<Origin>,
}

/// Variable citée par un gabarit : elle-même, ou une partie de l'objet qu'elle porte.
struct Found<'s, 'p> {
    name: &'s str,
    origin: &'s Origin,
    value: &'s VarValue,
    by_script: bool,
    path: Vec<Cow<'p, str>>,
    /// Secret externe : ce chemin tel qu'écrit, qui est d'abord une clé. `api.key` est un nom courant dans Vault.
    key: Option<&'p str>,
}

impl Scopes {
    /// Ne pas écraser une redéfinition plus proche ni un secret externe.
    pub(crate) fn restore(&mut self, origin: &Origin, name: &str, value: &VarValue) {
        let external = self
            .defined
            .get(&format!("{EXTERNAL}{name}"))
            .is_some_and(|one| one.origin == *origin);
        if let Some(one) = self.defined.get_mut(name)
            && one.origin == *origin
            && matches!(one.value, VarValue::MissingSecret)
            && !external
        {
            one.value = value.clone();
        }
    }

    pub(crate) fn forget(&mut self, name: &str) {
        self.defined.remove(name);
    }

    /// Valeur du secret externe `name`, s'il a été lu.
    pub(crate) fn read_external(&self, name: &str) -> Option<(&Secret, Option<ValueType>)> {
        match &self.defined.get(&format!("{EXTERNAL}{name}"))?.value {
            VarValue::Secret(secret, kind) => Some((secret, *kind)),
            _ => None,
        }
    }

    /// À rang égal (dossiers, environnements « extends »), la dernière liste ajoutée gagne : ajouter
    /// le parent avant l'enfant.
    ///
    /// Entre doublons d'une liste, le dernier gagne, mais un secret l'emporte sur une valeur
    /// ordinaire, comme chez Bruno (`toVariablesMap`).
    pub fn add(&mut self, origin: Origin, mut vars: Vec<Var>) {
        vars.retain(|var| !var.name.starts_with(EXTERNAL));
        // Tri stable : les secrets passent après les valeurs ordinaires, donc les remplacent.
        vars.sort_by_key(|var| var.value.is_secret());
        self.insert(origin, vars, false);
    }

    /// Même chose, pour ce qu'un script a écrit.
    pub(crate) fn add_scripted(&mut self, origin: Origin, var: Var) {
        self.insert(origin, vec![var], true);
    }

    /// Un script a écrit la valeur qui sert, même sans avoir reçu de secret.
    pub(crate) fn is_scripted(&self, name: &str) -> bool {
        self.defined.get(name).is_some_and(|one| one.by_script)
    }

    /// Secret externe, sans valeur tant que [`Scopes::fill`] ne la donne pas. Il l'emporte sur les autres variables du même
    /// environnement, comme chez Bruno : l'ajouter après elles.
    pub(crate) fn add_external(&mut self, origin: Origin, name: &str) {
        let names = [name.to_owned(), format!("{EXTERNAL}{name}")];
        let value = VarValue::MissingSecret;
        let vars = names.map(|name| Var {
            name,
            value: value.clone(),
        });
        self.insert(origin, vars.into(), false);
        self.external.insert(name.to_owned());
    }

    /// Donne sa valeur au secret externe de cet environnement. Un objet JSON se lit par ses clés.
    pub(crate) fn fill(&mut self, origin: &Origin, name: &str, secret: &Secret) {
        for name in [name, &format!("{EXTERNAL}{name}")] {
            if let Some(defined) = self.defined.get_mut(name)
                && defined.origin == *origin
            {
                defined.value = VarValue::Secret(secret.clone(), Some(ValueType::Object));
            }
        }
    }

    fn insert(&mut self, origin: Origin, vars: Vec<Var>, by_script: bool) {
        for Var { name, value } in vars {
            let origin = origin.clone();
            match self.defined.entry(name) {
                Entry::Vacant(entry) => {
                    entry.insert(Defined {
                        origin,
                        value,
                        by_script,
                        shadows: Vec::new(),
                    });
                }
                Entry::Occupied(mut entry) => entry.get_mut().add(origin, value, by_script),
            }
        }
    }

    /// Toutes les variables, par nom. Une variable illisible n'empêche pas de voir les autres.
    pub fn list(&self) -> Vec<Listed> {
        let shown = self
            .defined
            .iter()
            .filter(|(name, _)| !name.starts_with(EXTERNAL));
        let mut defined: Vec<_> = shown.collect();
        defined.sort_unstable_by_key(|(name, _)| *name);
        // Commun à toute la liste, relue à chaque changement : une petite collection hostile la rendrait
        // sinon aussi lente qu'elle a de variables.
        let mut spent = Spent::default();
        let listed = defined.into_iter().map(|(name, defined)| Listed {
            name: name.clone(),
            origin: defined.origin.clone(),
            by_script: defined.by_script,
            value: self.shown(&defined.value, &mut spent),
            secret: defined.value.is_secret(),
            missing: matches!(defined.value, VarValue::MissingSecret),
            shadows: defined.shadows.clone(),
        });
        listed.collect()
    }

    fn shown(&self, value: &VarValue, spent: &mut Spent) -> Option<String> {
        match value {
            VarValue::Template(json) => {
                let written = json.text();
                let resolved = self.render_masked(&written, spent);
                Some(resolved.map_or(written, |rendered| rendered.text))
            }
            VarValue::Literal(Value::String(text)) => Some(text.clone()),
            VarValue::Literal(value) => Some(value.to_string()),
            VarValue::Secret(..) | VarValue::MissingSecret => None,
        }
    }

    /// Substitue les `{{…}}`. Erreur `vars.cycle` ou `vars.too_large` ; une variable introuvable n'en
    /// est pas une.
    pub fn render(&self, template: &str) -> Result<Rendered> {
        self.render_within(template, &mut Spent::default())
    }

    /// Même chose, la limite de taille portant sur tous les gabarits qui partagent `spent`.
    pub(crate) fn render_within(&self, template: &str, spent: &mut Spent) -> Result<Rendered> {
        render::render(self, template, spent, false)
    }

    /// Même chose, `•••` à la place de chaque secret.
    pub(crate) fn render_masked(&self, template: &str, spent: &mut Spent) -> Result<Rendered> {
        render::render(self, template, spent, true)
    }

    /// Secret externe que ce nom cite par une de ses clés, et cette clé : `db.prod` et `cle` pour `db.prod.cle`. Le nom d'un tel
    /// secret peut contenir des points, comme chez Bruno ; le plus long l'emporte.
    pub(crate) fn external<'p>(&self, cited: &'p str) -> Option<(&'p str, &'p str)> {
        let ends = cited.match_indices(['.', '[']).map(|(at, _)| at);
        let ends = ends.take_while(|at| *at <= MAX_EXTERNAL);
        let end = ends
            .filter(|&at| self.external.contains(&cited[..at]))
            .last()?;
        let (name, key) = cited.split_at(end);
        Some((name, key.strip_prefix('.').unwrap_or(key)))
    }

    /// Nom entier d'abord, dans toutes les portées ; puis clé d'un secret externe ; sinon chemin dans un objet.
    fn find<'p>(&self, placeholder: &'p str) -> Option<Found<'_, 'p>> {
        if let Some((name, value)) = self.dotenv.get_key_value(placeholder) {
            return Some(Found {
                name,
                value,
                origin: &Origin::Collection,
                by_script: false,
                path: Vec::new(),
                key: None,
            });
        }
        let former = placeholder.strip_prefix(EXTERNAL);
        let cited = former.unwrap_or(placeholder);
        let mut path = path::keys(cited);
        if former.is_none() && is_reserved(placeholder, &path) {
            return None;
        }
        let mut key = None;
        let (name, defined) = if let Some(whole) = self.defined.get_key_value(placeholder) {
            path.clear();
            whole
        } else {
            let root = match self.external(cited) {
                Some((name, rest)) => {
                    path = path::keys(rest);
                    key = Some(rest);
                    name.into()
                }
                None if path.is_empty() => return None,
                None => path.remove(0),
            };
            match former {
                Some(_) => self.defined.get_key_value(&format!("{EXTERNAL}{root}")),
                None => self.defined.get_key_value(root.as_ref()),
            }?
        };
        Some(Found {
            name,
            origin: &defined.origin,
            value: &defined.value,
            by_script: defined.by_script && self.scripts_saw_secret,
            path,
            key,
        })
    }
}

impl Defined {
    fn add(&mut self, origin: Origin, value: VarValue, by_script: bool) {
        if self.origin.rank() >= origin.rank() {
            self.value = value;
            self.by_script = by_script;
            let weaker = mem::replace(&mut self.origin, origin);
            // Même document : une ligne en double, pas un niveau masqué.
            if weaker != self.origin {
                self.shadows.insert(0, weaker);
            }
        } else if !self.shadows.contains(&origin) {
            let stronger = |shadow: &Origin| shadow.rank() < origin.rank();
            let at = self.shadows.partition_point(stronger);
            self.shadows.insert(at, origin);
        }
    }
}

/// Les variables ordinaires ne peuvent remplacer un nom réservé.
fn is_reserved(placeholder: &str, path: &[Cow<'_, str>]) -> bool {
    placeholder.starts_with('$')
        || matches!(path, [root, key, ..] if root == "process" && key == "env")
}

impl Origin {
    /// 0 : la plus forte (F-VAR-04).
    fn rank(&self) -> u8 {
        match self {
            Self::Runtime => 0,
            Self::Request => 1,
            Self::Folder(_) => 2,
            Self::Environment(_) => 3,
            Self::Collection => 4,
            Self::Global => 5,
        }
    }
}

impl Found<'_, '_> {
    /// Valeur citée. Ajoute à `read` le texte à parcourir.
    fn read(&self, read: &mut usize) -> Option<VarValue> {
        // Une clé sans point est déjà tout le chemin.
        let key = self.key.filter(|_| self.path.len() > 1);
        let whole = key.and_then(|key| self.value.at(&[key.into()], read));
        whole.or_else(|| self.value.at(&self.path, read))
    }
}

impl VarValue {
    /// Partie d'un objet, lue de la même façon que l'ensemble. Ajoute à `read` le texte à parcourir.
    fn at(&self, path: &[Cow<'_, str>], read: &mut usize) -> Option<Self> {
        if path.is_empty() {
            return Some(self.clone());
        }
        match self {
            Self::Template(json) => json.at(path, read).map(Self::Template),
            Self::Literal(value) => path::read(value, path, read).map(Self::Literal),
            Self::Secret(secret, kind) => {
                *read += secret.expose().len();
                let whole = typed(*kind, secret.expose());
                let (_, above) = path.split_last()?;
                // Une lettre seule ne se masque pas : bout à bout, elles rendraient le secret en clair partout.
                if whole.at(above, read)?.is_text() {
                    return None;
                }
                let part = whole.at(path, read)?;
                Some(match part.boolean_or_null() {
                    // Rien à masquer : cacher chaque `true` d'une réponse la rendrait illisible.
                    Some(word) => Self::Literal(word),
                    None => Self::Secret(Secret::new(part.text()), None),
                })
            }
            Self::MissingSecret => Some(Self::MissingSecret),
        }
    }

    fn is_secret(&self) -> bool {
        matches!(self, Self::Secret(..) | Self::MissingSecret)
    }
}

/// Variables actives d'une liste du fichier. `secret` donne la valeur d'un secret d'après son nom,
/// ou `None` s'il est absent de ce poste.
///
/// Une valeur absente ou illisible vaut un texte vide, comme chez Bruno ; `Parsed::issues` signale la
/// seconde.
pub fn from_model(vars: &[model::Variable], secret: impl Fn(&str) -> Option<Secret>) -> Vec<Var> {
    let read = |variable: &model::Variable| match &variable.content {
        VariableContent::Value(value) => VarValue::Template(match value.selected() {
            Some(value) => typed(value.kind, &value.data),
            None => "".into(),
        }),
        VariableContent::Secret(kind) => match secret(&variable.name) {
            Some(secret) => given(secret.expose(), *kind, true),
            None => VarValue::MissingSecret,
        },
    };
    model::active(vars)
        .map(|variable| Var {
            name: variable.name.to_string(),
            value: read(variable),
        })
        .collect()
}

/// Valeur littérale, d'où qu'elle vienne, lue selon le type que le fichier déclare.
pub(crate) fn given(text: &str, kind: Option<ValueType>, is_secret: bool) -> VarValue {
    let value = typed(kind, text);
    let shown = value.text();
    if is_secret {
        VarValue::Secret(Secret::new(shown), kind)
    } else if shown.contains("{{") {
        // shortcut: les champs d'un tel objet ne se lisent pas, à lever si `Literal` garde un jour l'écriture d'un
        // JSON.
        VarValue::Literal(shown.into())
    } else {
        // Sans `{{`, un gabarit est littéral.
        VarValue::Template(value)
    }
}

/// Seul un objet change de forme ; un nombre garde son écriture (`1.0`, entier de 30 chiffres).
///
/// Un objet dont le JSON est invalide garde son texte, comme chez Bruno : `{"id": {{id}}}` ne devient
/// du JSON qu'une fois substitué, et une faute de frappe reste visible dans ce qui part.
pub(crate) fn typed(kind: Option<ValueType>, text: &str) -> Json {
    match kind {
        Some(ValueType::Object) => Json::parse(text).unwrap_or_else(|| text.into()),
        Some(ValueType::Number | ValueType::Boolean | ValueType::Null) => Json::scalar(text),
        Some(ValueType::String) | None => text.into(),
    }
}
