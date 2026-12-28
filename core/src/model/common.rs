//! Éléments partagés par les requêtes, les dossiers et la collection.

use super::*;

record! {
    /// Identité d'une requête, d'un dossier ou d'une application.
    pub struct Info {
        /// Absent : prendre le nom du fichier.
        name: Option<Text> = "name",
        /// À l'écriture, déduit du contenu ; inutile de le remplir.
        kind: Option<Text> = "type",
        seq: Option<u32> = "seq",
        tags: Vec<Text> = "tags",
        description: Option<Description> = "description",
    }
}

impl Info {
    pub(super) fn with_kind(&self, kind: &str) -> Self {
        Self {
            kind: Some(kind.into()),
            ..self.clone()
        }
    }
}

/// Description ou documentation : texte seul, ou texte avec son type MIME.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Description {
    pub content: Text,
    pub kind: Option<Text>,
}

impl Node for Description {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let Some(object) = value.as_object() else {
            return Text::read(value, reader).map(|content| Self {
                content,
                kind: None,
            });
        };
        Some(Self {
            content: reader.field(object, "content"),
            kind: reader.field(object, "type"),
        })
    }

    fn write(&self) -> Value {
        if self.kind.is_none() {
            return self.content.write();
        }
        let mut object = Map::new();
        node::put(&mut object, "content", &self.content);
        node::put(&mut object, "type", &self.kind);
        Value::Object(object)
    }
}

record! {
    /// Ligne nom / valeur : en-tête, métadonnée gRPC, champ de formulaire.
    pub struct Entry {
        name: Text = "name",
        value: Text = "value",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
}

record! {
    pub struct Script {
        kind: Option<ScriptType> = "type",
        disabled: bool = "disabled",
        code: Text = "code",
    }
}

choice! {
    pub enum ScriptType {
        BeforeRequest = "before-request",
        AfterResponse = "after-response",
        Tests = "tests",
        Hooks = "hooks",
        GrpcBeforeCallStart = "grpc:before-call-start",
        GrpcAfterCallEnd = "grpc:after-call-end",
        GrpcBeforeMessageSend = "grpc:before-message-send",
        GrpcAfterMessageReceive = "grpc:after-message-receive",
    }
}

record! {
    pub struct Assertion {
        expression: Text = "expression",
        /// Forme abrégée du fichier : `eq`, `neq`, `gt`…
        operator: Text = "operator",
        value: Option<Text> = "value",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
}

tagged! {
    pub enum Action {
        []
        SetVariable(SetVariable) = "set-variable",
    }
}

record! {
    /// Range une partie de la réponse dans une variable.
    pub struct SetVariable {
        phase: Option<ActionPhase> = "phase",
        selector: Selector = "selector",
        variable: ActionTarget = "variable",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
}

choice! {
    pub enum ActionPhase {
        BeforeRequest = "before-request",
        AfterResponse = "after-response",
    }
}

record! {
    pub struct Selector {
        expression: Text = "expression",
        method: Option<SelectorMethod> = "method",
    }
}

choice! {
    pub enum SelectorMethod { Jsonq = "jsonq" }
}

record! {
    pub struct ActionTarget {
        name: Text = "name",
        scope: Option<ActionScope> = "scope",
    }
}

choice! {
    pub enum ActionScope {
        Runtime = "runtime",
        Request = "request",
        Folder = "folder",
        Collection = "collection",
        Environment = "environment",
    }
}

record! {
    /// Réglages d'envoi, tous protocoles confondus. Absent : valeur par défaut de l'application.
    pub struct Settings {
        encode_url: Option<Setting<bool>> = "encodeUrl",
        /// En millisecondes ; 0 : sans limite.
        timeout: Option<Setting<u32>> = "timeout",
        follow_redirects: Option<Setting<bool>> = "followRedirects",
        max_redirects: Option<Setting<u32>> = "maxRedirects",
        forward_authorization_header: Option<Setting<bool>> = "forwardAuthorizationHeader",
        /// En-têtes automatiques à ne pas envoyer.
        omit_headers: Vec<Text> = "omitHeaders",
        keep_alive_interval: Option<Setting<u32>> = "keepAliveInterval",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting<T> {
    Inherit,
    Value(T),
}

impl<T: Node> Node for Setting<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        if value.as_str() == Some("inherit") {
            return Some(Self::Inherit);
        }
        T::read(value, reader).map(Self::Value)
    }

    fn write(&self) -> Value {
        match self {
            Self::Inherit => "inherit".into(),
            Self::Value(value) => value.write(),
        }
    }
}

record! {
    /// Réglages transmis par une collection ou un dossier aux requêtes qu'il contient.
    pub struct RequestDefaults {
        headers: Vec<Entry> = "headers",
        /// Métadonnées gRPC.
        metadata: Vec<Entry> = "metadata",
        auth: Option<Auth> = "auth",
        variables: Vec<Variable> = "variables",
        actions: Vec<Action> = "actions",
        scripts: Vec<Script> = "scripts",
        settings: DefaultSettings = "settings",
    }
}

record! {
    pub struct DefaultSettings {
        http: Option<Settings> = "http",
        graphql: Option<Settings> = "graphql",
    }
}

/// Contenu unique, ou variantes nommées dont une est sélectionnée. Vide si le champ est absent.
#[derive(Clone, Debug, PartialEq)]
pub enum Selectable<T> {
    One(T),
    Variants(Vec<Variant<T>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variant<T> {
    pub title: Text,
    pub selected: bool,
    /// Absent si le contenu est manquant ou illisible.
    pub content: Option<T>,
}

/// Contenu possible d'un [`Selectable`], avec la clé qui le porte dans une variante.
pub(super) trait Content: Node {
    const KEY: &'static str;

    /// Contenu qui remplace une liste dont la variante choisie est illisible, si la croire vide serait
    /// une faute.
    fn unreadable(_variants: &Value) -> Option<Self> {
        None
    }
}

impl<T> Default for Selectable<T> {
    fn default() -> Self {
        Self::Variants(Vec::new())
    }
}

impl<T> Selectable<T> {
    /// Contenu à utiliser : la variante sélectionnée, sinon la première.
    pub fn selected(&self) -> Option<&T> {
        match self {
            Self::One(content) => Some(content),
            Self::Variants(variants) => {
                let chosen = variants.iter().find(|variant| variant.selected);
                chosen.or(variants.first())?.content.as_ref()
            }
        }
    }
}

impl<T: Content> Node for Selectable<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let Value::Array(items) = value else {
            return T::read(value, reader).map(Self::One);
        };
        let variants = Node::read(value, reader).map(Self::Variants);
        // Un choix illisible compte comme fait : en envoyer un autre passerait inaperçu.
        let is_chosen =
            |item: &&Value| !matches!(item["selected"], Value::Null | Value::Bool(false));
        let is_readable = |item: &Value| {
            matches!(item["selected"], Value::Null | Value::Bool(_)) && !item[T::KEY].is_null()
        };
        let chosen = items.iter().find(is_chosen).or(items.first());
        if chosen.is_none_or(is_readable) {
            return variants;
        }
        T::unreadable(value).map(Self::One).or(variants)
    }

    fn write(&self) -> Value {
        match self {
            Self::One(content) => content.write(),
            Self::Variants(variants) => variants.write(),
        }
    }

    fn is_absent(&self) -> bool {
        matches!(self, Self::Variants(variants) if variants.is_empty())
    }
}

impl<T: Content> Node for Variant<T> {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let object = reader.object(value)?;
        if value[T::KEY].is_null() && T::unreadable(value).is_some() {
            reader.issue_at(&[T::KEY], Code::ModelObject);
        }
        Some(Self {
            title: reader.field(object, "title"),
            selected: reader.field(object, "selected"),
            content: reader.field(object, T::KEY),
        })
    }

    fn write(&self) -> Value {
        let mut object = Map::new();
        node::put(&mut object, "title", &self.title);
        node::put(&mut object, "selected", &self.selected);
        node::put(&mut object, T::KEY, &self.content);
        Value::Object(object)
    }
}

/// Ligne qu'on peut désactiver sans la supprimer.
pub trait Toggle {
    fn is_active(&self) -> bool;
}

/// Lignes actives, dans l'ordre du fichier.
pub fn active<T: Toggle>(lines: &[T]) -> impl Iterator<Item = &T> {
    lines.iter().filter(|line| line.is_active())
}

macro_rules! toggles {
    ($($name:ident),*) => {$(
        impl Toggle for $name {
            fn is_active(&self) -> bool {
                !self.disabled
            }
        }
    )*};
}
toggles!(
    Script,
    Entry,
    Param,
    MultipartField,
    Assertion,
    Variable,
    ExternalSecret,
    ClientCertificate,
    ImportPath
);

impl Toggle for Action {
    fn is_active(&self) -> bool {
        match self {
            Self::SetVariable(action) => !action.disabled,
            Self::Unknown(value) => value.get("disabled") != Some(&Value::Bool(true)),
        }
    }
}
