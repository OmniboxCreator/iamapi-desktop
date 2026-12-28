//! Lecture et écriture d'un nœud du fichier. Les types du modèle se déclarent avec les macros
//! `record!`, `choice!` et `tagged!` : chaque clé n'est écrite qu'une fois.

use super::*;
use std::fmt;
use std::ops::Deref;

/// Résultat d'une lecture. Chaque problème est une erreur `model.*`, dont le paramètre `path` est un
/// pointeur JSON : `value.pointer(path)` retrouve l'endroit.
#[derive(Debug)]
pub struct Parsed<T> {
    pub value: T,
    pub issues: Vec<Error>,
}

pub(super) trait Node: Sized {
    /// `None` si la valeur est inutilisable ; le problème est alors déjà noté dans `reader`.
    fn read(value: &Value, reader: &mut Reader) -> Option<Self>;
    fn write(&self) -> Value;
    /// Vrai si la clé doit être omise à l'écriture.
    fn is_absent(&self) -> bool {
        false
    }
}

enum Step {
    Key(&'static str),
    Index(usize),
}

/// Emplacement courant et problèmes rencontrés. Un chemin n'est formé que de clés du format et de
/// rangs : il ne peut pas citer le contenu du fichier.
#[derive(Default)]
pub(super) struct Reader {
    path: Vec<Step>,
    issues: Vec<Error>,
}

impl Reader {
    pub fn parse<T: Node + Default>(value: &Value) -> Parsed<T> {
        let mut reader = Self::default();
        let value = T::read(value, &mut reader).unwrap_or_default();
        Parsed {
            value,
            issues: reader.issues,
        }
    }

    fn at<T>(&mut self, step: Step, read: impl FnOnce(&mut Self) -> T) -> T {
        self.path.push(step);
        let result = read(self);
        self.path.pop();
        result
    }

    fn path(&self) -> String {
        let step = |step: &Step| match step {
            Step::Key(key) => format!("/{key}"),
            Step::Index(index) => format!("/{index}"),
        };
        self.path.iter().map(step).collect()
    }

    /// Note un problème dont le seul paramètre est l'emplacement.
    pub fn issue(&mut self, code: Code) {
        let path = self.path();
        self.issues.push(Error::new(code, [("path", path)]));
    }

    /// Même chose pour un champ absent, désigné depuis l'emplacement courant.
    pub fn issue_at(&mut self, keys: &[&'static str], code: Code) {
        let depth = self.path.len();
        self.path.extend(keys.iter().copied().map(Step::Key));
        self.issue(code);
        self.path.truncate(depth);
    }

    pub fn choice(&mut self, choices: &[&str]) {
        let params = [("path", self.path()), ("choices", choices.join(", "))];
        self.issues.push(Error::new(Code::ModelChoice, params));
    }

    /// Rend ce que `read` a lu, sauf si un problème y a été noté : il manque alors quelque chose.
    pub fn intact<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let before = self.issues.len();
        read(self).filter(|_| self.issues.len() == before)
    }

    /// Champ d'un objet. Absent, nul ou inutilisable : valeur par défaut.
    pub fn field<T: Node + Default>(
        &mut self,
        object: &Map<String, Value>,
        key: &'static str,
    ) -> T {
        match object.get(key) {
            None | Some(Value::Null) => T::default(),
            Some(value) => self
                .at(Step::Key(key), |reader| T::read(value, reader))
                .unwrap_or_default(),
        }
    }

    pub fn object<'v>(&mut self, value: &'v Value) -> Option<&'v Map<String, Value>> {
        let object = value.as_object();
        match object {
            None if self.path.is_empty() => self.issues.push(Error::new(Code::ModelRoot, [])),
            None => self.issue(Code::ModelObject),
            Some(_) => {}
        }
        object
    }

    /// Champ `type` d'un objet, qui décide de la suite de la lecture : son absence est un problème.
    pub fn tag<'v>(&mut self, object: &'v Map<String, Value>) -> Option<&'v str> {
        let tag = object.get("type").and_then(Value::as_str);
        if tag.is_none() {
            self.issue_at(&["type"], Code::ModelText);
        }
        tag
    }
}

/// Type à champs fixes : `champ: Type = "clé"`, dans l'ordre d'écriture. `finish` retouche l'objet
/// écrit, là où Bruno s'écarte de cette forme.
macro_rules! record {
    ($(#[$meta:meta])* pub struct $name:ident {
        $($(#[$field_meta:meta])* $field:ident: $type:ty = $key:literal),* $(,)?
    } $(finish = $finish:path)?) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $name { $($(#[$field_meta])* pub $field: $type),* }

        impl Node for $name {
            fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
                let object = reader.object(value)?;
                Some(Self { $($field: reader.field(object, $key)),* })
            }

            fn write(&self) -> Value {
                let mut object = Map::new();
                $(node::put(&mut object, $key, &self.$field);)*
                $($finish(self, &mut object);)?
                Value::Object(object)
            }

            fn is_absent(&self) -> bool {
                true $(&& self.$field.is_absent())*
            }
        }
    };
}

/// Liste fermée de mots. Un autre mot est un problème, pas une valeur.
macro_rules! choice {
    ($(#[$meta:meta])* pub enum $name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),* }

        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),* }
            }
        }

        impl Node for $name {
            fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
                match value.as_str() {
                    $(Some($text) => Some(Self::$variant),)*
                    _ => {
                        reader.choice(&[$($text),*]);
                        None
                    }
                }
            }

            fn write(&self) -> Value {
                self.as_str().into()
            }
        }
    };
}

/// Objet dont `type` choisit la forme. Un type inconnu est conservé tel quel, sans problème ; une
/// valeur illisible, même en partie, l'est aussi, avec un problème : à moitié lue, elle ferait autre
/// chose que ce que dit le fichier.
/// Les mots entre crochets s'écrivent seuls (`auth: inherit`) et se lisent aussi comme type.
macro_rules! tagged {
    ($(#[$meta:meta])* pub enum $name:ident {
        [$($word:ident = $word_text:literal),*]
        $($variant:ident($content:ty) = $tag:literal),* $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name {
            $($word,)*
            $($variant($content),)*
            /// Type absent ou inconnu, ou contenu illisible : la valeur du fichier.
            Unknown(Masked<Value>),
        }

        impl $name {
            /// Discriminant connu, sans sérialiser le contenu du document.
            pub fn known_type(&self) -> Option<&'static str> {
                match self {
                    $(Self::$word => Some($word_text),)*
                    $(Self::$variant(_) => Some($tag),)*
                    Self::Unknown(_) => None,
                }
            }
        }

        impl Node for $name {
            fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
                $(if value.as_str() == Some($word_text) {
                    return Some(Self::$word);
                })*
                let known = match reader.object(value).and_then(|object| reader.tag(object)) {
                    $(Some($word_text) => Some(Self::$word),)*
                    $(Some($tag) => reader
                        .intact(|reader| Node::read(value, reader))
                        .map(Self::$variant),)*
                    _ => None,
                };
                Some(known.unwrap_or_else(|| Self::Unknown(Masked(value.clone()))))
            }

            fn write(&self) -> Value {
                match self {
                    $(Self::$word => $word_text.into(),)*
                    $(Self::$variant(content) => node::with_type($tag, content.write()),)*
                    Self::Unknown(value) => value.write(),
                }
            }
        }
    };
}

/// Écrit un champ, sauf s'il est absent.
pub(super) fn put<T: Node>(object: &mut Map<String, Value>, key: &str, node: &T) {
    if !node.is_absent() {
        object.insert(key.to_owned(), node.write());
    }
}

/// Place `type` en tête d'un objet.
pub(super) fn with_type(tag: &str, content: Value) -> Value {
    let mut object = Map::from_iter([("type".to_owned(), tag.into())]);
    if let Value::Object(fields) = content {
        object.extend(fields);
    }
    Value::Object(object)
}

/// Déplace des champs à la fin, dans l'ordre donné.
pub(super) fn move_last(object: &mut Map<String, Value>, keys: &[&str]) {
    for key in keys {
        if let Some(value) = object.shift_remove(*key) {
            object.insert((*key).to_owned(), value);
        }
    }
}

const MASK: &str = "•••";

/// Contenu gardé tel quel, que `{:?}` ne montre pas : il peut porter un secret.
#[derive(Clone, Default, PartialEq)]
pub struct Masked<T>(pub T);

impl<T> Deref for Masked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Masked<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

impl<T: Node> Node for Masked<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        T::read(value, reader).map(Self)
    }

    fn write(&self) -> Value {
        self.0.write()
    }

    fn is_absent(&self) -> bool {
        self.0.is_absent()
    }
}

/// Texte d'un champ. Un nombre ou un booléen sans guillemets (`value: 42`) est accepté et le reste
/// à l'écriture. Se lit comme un `&str`. `{:?}` le masque : mots de passe et jetons en sont.
#[derive(Clone, Default)]
pub struct Text {
    text: String,
    /// Nombre ou booléen d'origine. À part, car il est rare et `Value` est gros.
    bare: Option<Box<Value>>,
}

impl Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

/// `404` et `"404"` sont le même texte.
impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self { text, bare: None }
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Node for Text {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        match value {
            Value::String(text) => Some(text.as_str().into()),
            Value::Number(_) | Value::Bool(_) => Some(Self {
                text: value.to_string(),
                bare: Some(Box::new(value.clone())),
            }),
            _ => {
                reader.issue(Code::ModelText);
                None
            }
        }
    }

    fn write(&self) -> Value {
        self.bare
            .as_deref()
            .cloned()
            .unwrap_or_else(|| self.text.as_str().into())
    }
}

impl Node for bool {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        if !value.is_boolean() {
            reader.issue(Code::ModelBoolean);
        }
        value.as_bool()
    }

    fn write(&self) -> Value {
        (*self).into()
    }

    fn is_absent(&self) -> bool {
        !self
    }
}

macro_rules! integer {
    ($($type:ty),*) => {$(
        impl Node for $type {
            fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
                let number = value.as_u64().and_then(|number| Self::try_from(number).ok());
                if number.is_none() {
                    let params = [("path", reader.path()), ("max", Self::MAX.to_string())];
                    reader.issues.push(Error::new(Code::ModelInteger, params));
                }
                number
            }

            fn write(&self) -> Value {
                (*self).into()
            }
        }
    )*};
}
integer!(u16, u32);

impl<T: Node> Node for Option<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        T::read(value, reader).map(Some)
    }

    fn write(&self) -> Value {
        self.as_ref().map_or(Value::Null, T::write)
    }

    fn is_absent(&self) -> bool {
        self.is_none()
    }
}

impl<T: Node> Node for Box<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        T::read(value, reader).map(Self::new)
    }

    fn write(&self) -> Value {
        T::write(self)
    }

    fn is_absent(&self) -> bool {
        T::is_absent(self)
    }
}

/// Un élément inutilisable est retiré ; les autres restent.
impl<T: Node> Node for Vec<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let Value::Array(items) = value else {
            reader.issue(Code::ModelList);
            return None;
        };
        let read = |(index, item)| reader.at(Step::Index(index), |reader| T::read(item, reader));
        Some(items.iter().enumerate().filter_map(read).collect())
    }

    fn write(&self) -> Value {
        self.iter().map(T::write).collect()
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

/// Contenu libre, conservé sans contrôle.
impl Node for Value {
    fn read(value: &Value, _: &mut Reader) -> Option<Self> {
        Some(value.clone())
    }

    fn write(&self) -> Value {
        self.clone()
    }
}

impl Node for Map<String, Value> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        reader.object(value).cloned()
    }

    fn write(&self) -> Value {
        Value::Object(self.clone())
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}

/// Un texte seul ou une liste de textes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextList(pub Vec<Text>);

impl Deref for TextList {
    type Target = [Text];
    fn deref(&self) -> &[Text] {
        &self.0
    }
}

impl Node for TextList {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let texts = if value.is_array() {
            Node::read(value, reader)?
        } else {
            vec![Text::read(value, reader)?]
        };
        Some(Self(texts))
    }

    fn write(&self) -> Value {
        match self.0.as_slice() {
            [single] => single.write(),
            _ => self.0.write(),
        }
    }

    fn is_absent(&self) -> bool {
        self.is_empty()
    }
}
