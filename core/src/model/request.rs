//! Fichier d'une requête, d'un script ou d'une application.

use super::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub info: Info,
    pub details: Details,
    pub runtime: Runtime,
    pub settings: Settings,
    pub examples: Vec<Example>,
    pub docs: Option<Description>,
    pub app: Option<RequestApp>,
}

/// Bloc propre au protocole.
#[derive(Clone, Debug, PartialEq)]
pub enum Details {
    Http(Http),
    Graphql(Graphql),
    Grpc(Grpc),
    Websocket(Websocket),
    /// Fichier JavaScript partagé.
    Script(Text),
    /// Interface HTML/JS autonome.
    App(Text),
    /// Type absent ou inconnu, ou fichier qui n'est pas un objet : le fichier entier. Seul `info`
    /// est lu, et reporté à l'écriture.
    Unknown(Masked<Value>),
}

impl Default for Details {
    fn default() -> Self {
        Self::Http(Http::default())
    }
}

impl Request {
    pub fn from_value(value: &Value) -> Parsed<Self> {
        Reader::parse(value)
    }

    pub fn to_value(&self) -> Value {
        self.write()
    }

    /// `http`, `graphql`, `grpc`, `websocket`, `script`, `app`, ou le type inconnu du fichier.
    pub fn kind(&self) -> &str {
        match &self.details {
            Details::Http(_) => "http",
            Details::Graphql(_) => "graphql",
            Details::Grpc(_) => "grpc",
            Details::Websocket(_) => "websocket",
            Details::Script(_) => "script",
            Details::App(_) => "app",
            Details::Unknown(_) => self.info.kind.as_deref().unwrap_or_default(),
        }
    }

    /// Méthode à afficher : celle du fichier, sinon celle qui sera envoyée. Vide sans objet.
    pub fn method(&self) -> &str {
        match &self.details {
            Details::Http(http) => http.method.as_deref().unwrap_or("GET"),
            Details::Graphql(graphql) => graphql.method.as_deref().unwrap_or("POST"),
            Details::Grpc(grpc) => grpc.method.as_deref().unwrap_or_default(),
            _ => "",
        }
    }

    /// URL du fichier, variables non remplacées. Vide sans objet.
    pub fn url(&self) -> &str {
        let url = match &self.details {
            Details::Http(http) => &http.url,
            Details::Graphql(graphql) => &graphql.url,
            Details::Grpc(grpc) => &grpc.url,
            Details::Websocket(websocket) => &websocket.url,
            _ => &None,
        };
        url.as_deref().unwrap_or_default()
    }
}

impl Node for Request {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let unknown = |info| Self {
            info,
            details: Details::Unknown(Masked(value.clone())),
            ..Self::default()
        };
        let Some(object) = reader.object(value) else {
            return Some(unknown(Info::default()));
        };
        let info: Info = reader.field(object, "info");
        let kind = kind(value, &info, reader);
        report_former_auth(value, kind, reader);
        let details = match kind {
            "http" => Details::Http(reader.field(object, "http")),
            "graphql" => Details::Graphql(reader.field(object, "graphql")),
            "grpc" => Details::Grpc(reader.field(object, "grpc")),
            "websocket" => Details::Websocket(reader.field(object, "websocket")),
            "script" => Details::Script(reader.field(object, "script")),
            "app" => Details::App(reader.field(object, "code")),
            _ => return Some(unknown(info)),
        };
        Some(Self {
            info,
            details,
            runtime: reader.field(object, "runtime"),
            settings: reader.field(object, "settings"),
            examples: reader.field(object, "examples"),
            docs: reader.field(object, "docs"),
            app: reader.field(object, "app"),
        })
    }

    fn write(&self) -> Value {
        let mut object = Map::new();
        node::put(&mut object, "info", &self.info.with_kind(self.kind()));
        match &self.details {
            Details::Http(http) => node::put(&mut object, "http", http),
            Details::Graphql(graphql) => node::put(&mut object, "graphql", graphql),
            Details::Grpc(grpc) => node::put(&mut object, "grpc", grpc),
            Details::Websocket(websocket) => node::put(&mut object, "websocket", websocket),
            Details::App(code) => node::put(&mut object, "code", code),
            // Un script porte son type à la racine et n'a pas d'identité.
            Details::Script(code) => {
                let mut script = Map::new();
                node::put(&mut script, "script", code);
                return node::with_type("script", Value::Object(script));
            }
            Details::Unknown(file) => return with_info(file, &self.info),
        }
        node::put(&mut object, "runtime", &self.runtime);
        node::put(&mut object, "settings", &self.settings);
        node::put(&mut object, "examples", &self.examples);
        node::put(&mut object, "docs", &self.docs);
        node::put(&mut object, "app", &self.app);
        Value::Object(object)
    }
}

/// Fichier d'un type inconnu : intact, sauf les champs connus de `info` si on les a changés.
fn with_info(file: &Value, info: &Info) -> Value {
    let mut file = file.clone();
    if let Some(object) = file.as_object_mut() {
        let before: Info = Reader::default().field(object, "info");
        if before == *info {
            return file;
        }
        let written = object.entry("info").or_insert_with(|| Map::new().into());
        if let (Some(written), Value::Object(before), Value::Object(after)) =
            (written.as_object_mut(), before.write(), info.write())
        {
            written.retain(|key, _| after.contains_key(key) || !before.contains_key(key));
            written.extend(after);
        }
    }
    file
}

/// Blocs de protocole, tous porteurs d'une authentification.
const BLOCKS: [&str; 4] = ["http", "graphql", "grpc", "websocket"];

/// Bruno 3.0.0-rc1 rangeait l'authentification dans `runtime`, et Bruno la lit encore à cet endroit
/// si le bloc n'en a pas. Ici elle est ignorée : il faut le dire.
fn report_former_auth(value: &Value, kind: &str, reader: &mut Reader) {
    let absent = |block: &str| value[block]["auth"].is_null();
    if BLOCKS.contains(&kind) && absent(kind) && !absent("runtime") {
        reader.issue_at(&["runtime", "auth"], Code::ModelRuntimeAuth);
    }
}

/// Type du fichier : `info.type`, sinon `type` à la racine (scripts), sinon le bloc présent. Ce
/// dernier cas est signalé, car Bruno refuse d'ouvrir un tel fichier.
fn kind<'a>(value: &'a Value, info: &'a Info, reader: &mut Reader) -> &'a str {
    if let Some(kind) = info.kind.as_deref().or(value["type"].as_str()) {
        return kind;
    }
    if value["info"]["type"].is_null() {
        reader.issue_at(&["info", "type"], Code::ModelText);
    }
    BLOCKS
        .into_iter()
        .find(|block| value.get(block).is_some())
        .unwrap_or_default()
}

record! {
    pub struct Http {
        method: Option<Text> = "method",
        url: Option<Text> = "url",
        headers: Vec<Entry> = "headers",
        params: Vec<Param> = "params",
        body: Selectable<Body> = "body",
        auth: Option<Auth> = "auth",
    }
}

record! {
    pub struct Param {
        name: Text = "name",
        value: Text = "value",
        kind: Option<ParamKind> = "type",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
}

choice! {
    pub enum ParamKind { Query = "query", Path = "path" }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Raw {
        kind: RawKind,
        data: Text,
    },
    Form(Vec<Entry>),
    Multipart(Vec<MultipartField>),
    File(Vec<FileEntry>),
    /// Type absent ou inconnu, ou contenu illisible, même en partie : la valeur du fichier.
    Unknown(Masked<Value>),
}

choice! {
    pub enum RawKind { Json = "json", Text = "text", Xml = "xml", Sparql = "sparql" }
}

record! {
    pub struct MultipartField {
        name: Text = "name",
        kind: Option<MultipartKind> = "type",
        /// Texte, ou chemins de fichiers.
        value: TextList = "value",
        content_type: Option<Text> = "contentType",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
    finish = files_as_list
}

/// Bruno parcourt la valeur d'un champ `file` comme une liste, même pour un fichier ou aucun.
fn files_as_list(field: &MultipartField, object: &mut Map<String, Value>) {
    if field.kind == Some(MultipartKind::File) {
        object.insert("value".to_owned(), field.value.0.write());
        node::move_last(object, &["contentType", "description", "disabled"]);
    }
}

choice! {
    pub enum MultipartKind { Text = "text", File = "file" }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileEntry {
    pub file_path: Text,
    pub content_type: Text,
    pub selected: bool,
    pub description: Option<Description>,
}

impl Node for FileEntry {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let object = reader.object(value)?;
        Some(Self {
            file_path: reader.field(object, "filePath"),
            content_type: reader.field(object, "contentType"),
            selected: reader.field(object, "selected"),
            description: reader.field(object, "description"),
        })
    }

    fn write(&self) -> Value {
        let mut object = Map::new();
        node::put(&mut object, "filePath", &self.file_path);
        node::put(&mut object, "contentType", &self.content_type);
        // Obligatoire dans le format, même à `false`.
        node::put(&mut object, "selected", &Some(self.selected));
        node::put(&mut object, "description", &self.description);
        Value::Object(object)
    }
}

impl Body {
    /// Fichier à envoyer. Comme dans Bruno, aucun s'il n'y en a pas de sélectionné.
    pub fn selected_file(&self) -> Option<&FileEntry> {
        match self {
            Self::File(files) => files.iter().find(|file| file.selected),
            _ => None,
        }
    }
}

impl Content for Body {
    const KEY: &'static str = "body";

    /// Une variante a toujours un corps, `type: none` s'il est vide.
    fn unreadable(variants: &Value) -> Option<Self> {
        Some(Self::Unknown(Masked(variants.clone())))
    }
}

impl Node for Body {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let object = reader.object(value);
        let tag = object.and_then(|object| reader.tag(object));
        // Bruno écrit parfois ce type au lieu d'omettre le corps.
        if tag == Some("none") {
            return None;
        }
        let known = object.and_then(|object| {
            reader.intact(|reader| {
                Some(match tag? {
                    "json" | "text" | "xml" | "sparql" => Self::Raw {
                        kind: reader.field::<Option<RawKind>>(object, "type")?,
                        data: reader.field(object, "data"),
                    },
                    "form-urlencoded" => Self::Form(reader.field(object, "data")),
                    "multipart-form" => Self::Multipart(reader.field(object, "data")),
                    "file" => Self::File(reader.field(object, "data")),
                    _ => return None,
                })
            })
        });
        Some(known.unwrap_or_else(|| Self::Unknown(Masked(value.clone()))))
    }

    fn write(&self) -> Value {
        let (tag, data) = match self {
            Self::Raw { kind, data } => (kind.as_str(), data.write()),
            Self::Form(fields) => ("form-urlencoded", fields.write()),
            Self::Multipart(fields) => ("multipart-form", fields.write()),
            Self::File(files) => ("file", files.write()),
            Self::Unknown(value) => return value.write(),
        };
        node::with_type(
            tag,
            Value::Object(Map::from_iter([("data".to_owned(), data)])),
        )
    }
}

record! {
    pub struct Graphql {
        method: Option<Text> = "method",
        url: Option<Text> = "url",
        headers: Vec<Entry> = "headers",
        params: Vec<Param> = "params",
        body: Selectable<GraphqlBody> = "body",
        auth: Option<Auth> = "auth",
    }
}

record! {
    pub struct GraphqlBody {
        query: Option<Text> = "query",
        /// Objet JSON, en texte.
        variables: Option<Text> = "variables",
    }
}

impl Content for GraphqlBody {
    const KEY: &'static str = "body";
}

record! {
    pub struct Grpc {
        url: Option<Text> = "url",
        /// `/paquet.Service/Methode`.
        method: Option<Text> = "method",
        method_type: Option<GrpcMethodType> = "methodType",
        proto_file_path: Option<Text> = "protoFilePath",
        metadata: Vec<Entry> = "metadata",
        /// En flux, les variantes sont les messages à envoyer, dans l'ordre.
        message: Selectable<Text> = "message",
        auth: Option<Auth> = "auth",
    }
}

/// Seul le message gRPC est un texte à variantes.
impl Content for Text {
    const KEY: &'static str = "message";
}

choice! {
    pub enum GrpcMethodType {
        Unary = "unary",
        ClientStreaming = "client-streaming",
        ServerStreaming = "server-streaming",
        BidiStreaming = "bidi-streaming",
    }
}

record! {
    pub struct Websocket {
        url: Option<Text> = "url",
        headers: Vec<Entry> = "headers",
        message: Selectable<WebsocketMessage> = "message",
        auth: Option<Auth> = "auth",
    }
}

record! {
    pub struct WebsocketMessage {
        kind: Option<WebsocketMessageKind> = "type",
        data: Text = "data",
    }
}

impl Content for WebsocketMessage {
    const KEY: &'static str = "message";
}

choice! {
    pub enum WebsocketMessageKind { Text = "text", Json = "json", Xml = "xml", Binary = "binary" }
}

record! {
    pub struct Runtime {
        variables: Vec<Variable> = "variables",
        scripts: Vec<Script> = "scripts",
        assertions: Vec<Assertion> = "assertions",
        actions: Vec<Action> = "actions",
    }
}

record! {
    /// Interface HTML/JS jointe à une requête.
    pub struct RequestApp {
        enabled: Option<bool> = "enabled",
        code: Option<Text> = "code",
    }
}

record! {
    /// Réponse enregistrée, avec la requête qui l'a produite.
    pub struct Example {
        name: Option<Text> = "name",
        description: Option<Description> = "description",
        request: Option<ExampleRequest> = "request",
        response: Option<ExampleResponse> = "response",
    }
}

record! {
    /// Sans authentification ni variantes, et l'URL d'abord : c'est la forme écrite par Bruno.
    pub struct ExampleRequest {
        url: Option<Text> = "url",
        method: Option<Text> = "method",
        headers: Vec<Entry> = "headers",
        params: Vec<Param> = "params",
        body: Option<Body> = "body",
    }
}

record! {
    pub struct ExampleResponse {
        status: Option<u16> = "status",
        status_text: Option<Text> = "statusText",
        headers: Vec<Entry> = "headers",
        body: Option<ExampleBody> = "body",
    }
}

record! {
    pub struct ExampleBody {
        kind: Option<ExampleBodyKind> = "type",
        data: Text = "data",
    }
}

choice! {
    pub enum ExampleBodyKind {
        Json = "json",
        Text = "text",
        Xml = "xml",
        Html = "html",
        Binary = "binary",
    }
}
