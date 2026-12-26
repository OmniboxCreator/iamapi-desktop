//! Cas communs. Les valeurs attendues marquées « Bruno » viennent des octets que `bru` 4.4.0 a
//! réellement envoyés à un serveur local, ou de son code exécuté.

mod auth;
mod body;
mod corpus;
mod files;
mod headers;
mod login;
mod oauth2;
mod recipients;
mod secrecy;
mod settings;
mod signing;
mod url;

use super::*;
use crate::error::Code;
use crate::store::RelPath;
use crate::vars::{Document, Json, Origin, Place, Var, VarValue};
use crate::vault::Secret;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

struct Case {
    collection: Value,
    /// Du plus éloigné au plus proche. `null` : dossier sans `folder.yml`.
    folders: Vec<Value>,
    request: Value,
    vars: Vec<Var>,
    defaults: Defaults,
}

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/collections")
}

fn defaults(root: &Path) -> Defaults {
    Defaults {
        root: root.to_owned(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: Some(Duration::from_secs(30)),
        follow_redirects: true,
        max_redirects: 5,
        verify_tls: true,
        proxy: Proxy::System,
    }
}

/// Requête HTTP vers `http://h/x`, complétée par ces champs.
fn http(fields: Value) -> Case {
    let mut block = json!({"method": "GET", "url": "http://h/x"});
    let fields = fields.as_object().unwrap().clone();
    block.as_object_mut().unwrap().extend(fields);
    Case {
        collection: json!({}),
        folders: Vec::new(),
        request: json!({"info": {"name": "r", "type": "http"}, "http": block}),
        vars: Vec::new(),
        defaults: defaults(&fixtures().join("boutique")),
    }
}

fn get(url: &str) -> Case {
    http(json!({"url": url}))
}

/// Dossier de ce rang, tel que [`Case::folder`] l'ajoute.
fn document(rank: usize) -> Document {
    let name = format!("d{rank}");
    let path = RelPath::new(&name).unwrap();
    Document { name, path }
}

impl Case {
    fn add(mut self, name: &str, value: VarValue) -> Self {
        self.vars.push(Var {
            name: name.into(),
            value,
        });
        self
    }

    fn var(self, name: &str, value: &str) -> Self {
        self.add(name, VarValue::Template(Json::from(value)))
    }

    fn secret(self, name: &str, value: &str) -> Self {
        self.add(name, VarValue::Secret(Secret::new(value), None))
    }

    fn settings(mut self, settings: Value) -> Self {
        self.request["settings"] = settings;
        self
    }

    fn collection(mut self, collection: Value) -> Self {
        self.collection = collection;
        self
    }

    fn folder(mut self, folder: Value) -> Self {
        self.folders.push(folder);
        self
    }

    fn run(&self) -> Result<Resolved> {
        let collection = crate::model::OpenCollection::from_value(&self.collection).value;
        let folders = self.folders.iter().enumerate();
        let folders: Vec<_> = folders
            .map(|(rank, folder)| {
                let folder = match folder {
                    Value::Null => Folder::default(),
                    folder => Folder::from_value(folder).value,
                };
                (document(rank), folder)
            })
            .collect();
        let mut scopes = Scopes::default();
        scopes.add(Origin::Global, self.vars.clone());
        let chain = Chain {
            collection: &collection,
            folders: &folders,
            request: &Request::from_value(&self.request).value,
        };
        resolve(&chain, &scopes, &self.defaults)
    }

    fn ok(&self) -> Resolved {
        self.run()
            .unwrap_or_else(|error| panic!("{} {:?}", error.code.as_str(), error.params))
    }

    fn error(&self) -> Error {
        self.run().err().expect("la résolution devait échouer")
    }

    fn code(&self) -> Code {
        self.error().code
    }
}

impl Resolved {
    /// Valeurs de tous les en-têtes de ce nom.
    fn values(&self, name: &str) -> Vec<&str> {
        let named = |header: &&Header| header.name.eq_ignore_ascii_case(name);
        let found = self.headers.iter().filter(named);
        found.map(|header| header.value.as_str()).collect()
    }

    fn header(&self, name: &str) -> &Header {
        let mut named = self.headers.iter().filter(|header| header.name == name);
        let found = named.next().unwrap_or_else(|| panic!("{name} absent"));
        assert!(named.next().is_none(), "{name} en double");
        found
    }

    fn hides(&self, text: &str) -> bool {
        self.secrets.iter().any(|secret| secret.expose() == text)
    }
}

/// Corps complet, chaque fichier remplacé par son contenu.
fn bytes(body: &Body) -> Vec<u8> {
    let chunks = body.chunks().into_iter();
    chunks
        .flat_map(|chunk| match chunk {
            Chunk::Bytes(bytes) => bytes,
            Chunk::File(file) => std::fs::read(file.path).unwrap(),
        })
        .collect()
}

fn text(body: &Body) -> String {
    String::from_utf8(bytes(body)).unwrap()
}

#[test]
fn only_http_requests_are_resolved() {
    for (file, kind) in [
        (
            json!({"info": {"type": "graphql"}, "graphql": {}}),
            "graphql",
        ),
        (json!({"info": {"type": "grpc"}, "grpc": {}}), "grpc"),
        (
            json!({"info": {"type": "websocket"}, "websocket": {}}),
            "websocket",
        ),
        (json!({"type": "script", "script": "x"}), "script"),
        (json!({"info": {"type": "app"}, "code": "x"}), "app"),
        (json!({"info": {"type": "soap"}}), "soap"),
        // Un type qui n'a pas la forme d'un nom n'est pas recopié dans l'erreur.
        (json!({"info": {"type": "jeton = s3cr3t"}}), "?"),
        (json!({"info": {"type": "a".repeat(33)}}), "?"),
    ] {
        let mut case = get("http://h/x");
        case.request = file;

        let error = case.error();

        assert_eq!(error.code, Code::RequestKind);
        assert_eq!(error.params["kind"], kind);
    }
}

#[test]
fn method_is_free_and_sent_in_upper_case() {
    // Bruno : « purge » part en PURGE, une méthode vide en GET.
    for (written, sent) in [
        ("get", "GET"),
        ("purge", "PURGE"),
        ("", "GET"),
        ("M-SEARCH", "M-SEARCH"),
    ] {
        assert_eq!(http(json!({"method": written})).ok().method, sent);
    }
    assert_eq!(http(json!({"method": null})).ok().method, "GET");
    for refused in ["GET /", "PO\r\nST", "MÉTHODE"] {
        assert_eq!(http(json!({"method": refused})).code(), Code::RequestMethod);
    }
}

#[test]
fn missing_variables_are_listed_once_and_do_not_stop_the_resolution() {
    let resolved = http(json!({
        "method": "POST",
        "url": "{{base}}/x/{{base}}",
        "headers": [
            {"name": "X-{{nom}}", "value": "{{base}}"},
            {"name": "Proxy-Authorization", "value": "Jeton {{jeton}}"},
        ],
        "body": {"type": "multipart-form", "data": [
            {"name": "f", "type": "file", "value": ["{{dossier}}/a.png"]},
        ]},
        "auth": {"type": "bearer", "token": "{{jeton}}"},
    }))
    .collection(json!({"config": {"proxy": {"inherit": false, "config": {
        "protocol": "{{proto}}", "hostname": "{{hote}}", "port": "{{port}}",
    }}}}))
    .add("jeton", VarValue::MissingSecret)
    .ok();

    let missing: Vec<_> = resolved
        .missing
        .iter()
        .map(|one| (&*one.name, one.secret))
        .collect();
    let mut sorted = missing.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        [
            ("base", false),
            ("dossier", false),
            ("hote", false),
            ("jeton", true),
            ("nom", false),
            ("port", false),
            ("proto", false),
        ]
    );
    // Une variable sans valeur n'est pas un secret à masquer : l'interface doit pouvoir la montrer.
    assert!(resolved.secrets.is_empty());
}

/// Le panneau d'une variable absente dit où elle sert, et où la saisir.
#[test]
fn a_missing_variable_says_where_it_is_used() {
    let resolved = http(json!({
        "method": "POST",
        "url": "http://{{hote}}/:id?q={{partout}}&r={{partout}}",
        "params": [{"name": "id", "value": "{{partout}}", "type": "path"}],
        "headers": [{"name": "X-A", "value": "{{partout}}"}, {"name": "{{nom}}", "value": ""}],
        "body": {"type": "json", "data": "{{corps}}{{partout}}"},
        "auth": {"type": "bearer", "token": "{{jeton}}{{partout}}"},
    }))
    .collection(json!({"config": {"proxy": {"inherit": false, "config": {
        "hostname": "{{relais}}", "port": "{{corps}}",
    }}}}))
    .add("jeton", VarValue::MissingSecret)
    .ok();

    let of = |name: &str| {
        let found = resolved.missing.iter().find(|one| one.name == name);
        found.unwrap_or_else(|| panic!("{name}"))
    };
    use Place::*;
    for (name, places) in [
        ("hote", vec![Address]),
        ("partout", vec![Address, Auth, Headers, Body]),
        ("nom", vec![Headers]),
        ("corps", vec![Body]),
        ("jeton", vec![Auth]),
        // Le proxy n'est pas une partie de la requête.
        ("relais", vec![]),
    ] {
        assert_eq!(of(name).used_in, places, "{name}");
    }
    assert_eq!(of("jeton").origin, Some(Origin::Global));
    assert_eq!(of("hote").origin, None);
}

/// L'aperçu d'une requête neuve montre déjà le reste. L'envoi est refusé par `run` et par `net`.
#[test]
fn an_empty_address_still_shows_the_rest() {
    for url in ["", " \n"] {
        let resolved = http(json!({
            "url": url,
            "headers": [{"name": "X-A", "value": "1"}],
            "auth": {"type": "apikey", "key": "c", "value": "k", "placement": "query"},
        }))
        .ok();
        assert_eq!(resolved.url, "");
        assert_eq!(resolved.values("X-A"), ["1"]);
        assert_eq!(resolved.values("Host"), [""; 0]);
    }
}

#[test]
fn variables_used_are_listed_once_with_their_origin() {
    let resolved = http(json!({
        "url": "http://{{hote}}/{{hote}}",
        "headers": [{"name": "X-A", "value": "{{cle}}"}, {"name": "X-B", "value": "{{cle}}"}],
    }))
    .var("hote", "{{racine}}.test")
    .var("racine", "a")
    .var("inutile", "b")
    .secret("cle", "k")
    .ok();

    let mut uses: Vec<_> = resolved
        .uses
        .iter()
        .map(|one| (&*one.name, one.secret))
        .collect();
    uses.sort_unstable();
    assert_eq!(uses, [("cle", true), ("hote", false), ("racine", false)]);
    assert!(resolved.uses.iter().all(|one| one.origin == Origin::Global));
}

#[test]
fn cycle_and_size_errors_come_through_unchanged() {
    let cycle = get("http://h/{{a}}").var("a", "{{b}}").var("b", "{{a}}");
    assert_eq!(cycle.code(), Code::VarsCycle);

    let huge = "x".repeat(1 << 20);
    let body = json!({"type": "text", "data": "{{a}}".repeat(200)});
    let large = http(json!({"method": "POST", "body": body})).var("a", &huge);
    assert_eq!(large.code(), Code::VarsTooLarge);
}

/// Aucun champ ne dépasse seul la limite : sans cumul, quelques lignes donneraient 480 Mio.
#[test]
fn size_limit_covers_the_whole_request() {
    let fields: Vec<_> = (0..40)
        .map(|_| json!({"name": "f", "value": "{{a4}}"}))
        .collect();
    let paths = vec!["fichiers/pixel.png"; 40];
    let parts = json!([{"name": "{{a4}}", "type": "file", "value": paths}]);
    for (kind, data) in [
        ("form-urlencoded", json!(fields)),
        ("multipart-form", parts),
    ] {
        let mut case = http(json!({"method": "POST", "body": {"type": kind, "data": data}}))
            .var("a0", &"x".repeat(150));
        for n in 1..5 {
            let cited = format!("{{{{a{}}}}}", n - 1).repeat(17);
            case = case.var(&format!("a{n}"), &cited);
        }

        let error = case.error();

        assert_eq!(error.code, Code::VarsTooLarge, "{kind}");
        assert_eq!(error.params["name"], "a4");
    }
}

/// À part, pour échouer à la limite au lieu d'attendre la fin : quelques secondes suffisent, il faut
/// plusieurs minutes si chaque nom est comparé à tous les autres.
fn within_limit<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, waiting) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    waiting.recv_timeout(Duration::from_secs(30)).unwrap()
}

#[test]
fn many_names_and_secrets_are_collected_without_reading_the_lists_again() {
    const NAMES: usize = 100_000;
    let body: String = (0..NAMES)
        .map(|n| format!("{{{{v{n}}}}}{{{{absente{n}}}}}"))
        .collect();
    let texts: Vec<_> = (0..NAMES).map(|n| format!("texte {n}")).collect();
    let body = json!({"type": "text", "data": body + "{{objet}}"});
    let mut case =
        http(json!({"method": "POST", "body": body})).secret("objet", &json!(texts).to_string());
    for n in 0..NAMES {
        case = case.var(&format!("v{n}"), "x");
    }

    let resolved = within_limit(move || case.ok());

    assert_eq!(resolved.uses.len(), NAMES + 1);
    assert_eq!(resolved.missing.len(), NAMES);
    // Les textes, puis l'objet entier, tel quel et échappé.
    assert_eq!(resolved.secrets.len(), NAMES + 2);
}

#[test]
fn many_headers_and_path_params_are_matched_without_reading_the_lists_again() {
    const HEADERS: usize = 100_000;
    const PARAMS: usize = 50_000;
    let headers = |from: usize| -> Value {
        let names = (from..from + HEADERS).map(|n| json!({"name": format!("X-{n}"), "value": "1"}));
        names.collect()
    };
    let params =
        (0..PARAMS).map(|n| json!({"name": format!("p{n}"), "value": "v", "type": "path"}));
    let url: String = (0..PARAMS)
        .map(|n| format!("/:p{n}/{{{{absente {n}}}}}"))
        .collect();
    let case = http(json!({
        "url": format!("http://h{url}"),
        "params": params.collect::<Value>(),
        "headers": headers(HEADERS / 2),
    }))
    .settings(json!({"encodeUrl": false}))
    .collection(json!({"request": {"headers": headers(0)}}));

    let resolved = within_limit(move || case.ok());

    let written = resolved.headers.iter().filter(|h| h.name.starts_with("X-"));
    assert_eq!(written.count(), HEADERS * 3 / 2);
    assert_eq!(resolved.missing.len(), PARAMS);
    assert!(resolved.url.starts_with("http://h/v/{{absente 0}}/v/"));
}

/// `{:?}` finirait dans un journal. La constante du type cache celle du trait s'il a `Debug`.
#[test]
fn no_type_that_carries_a_value_can_be_printed() {
    use std::marker::PhantomData;
    trait Silent {
        const PRINTS: bool = false;
    }
    struct Probe<T>(PhantomData<T>);
    impl<T> Silent for Probe<T> {}
    impl<T: std::fmt::Debug> Probe<T> {
        const PRINTS: bool = true;
    }
    macro_rules! prints {
        ($($name:ty),*) => { [$((stringify!($name), <Probe<$name>>::PRINTS)),*] };
    }

    let printed = prints!(
        Settings,
        Resolved,
        Header,
        Body,
        FileRef,
        Part,
        PartContent,
        Chunk,
        Proxy,
        ManualProxy,
        Defaults,
        Grant,
        Signing,
        crate::oauth::Token
    );

    let printed: Vec<_> = printed.iter().filter(|(_, prints)| *prints).collect();
    assert_eq!(printed, [&("Settings", true)]);
}

#[test]
fn rendered_text_is_never_rendered_again() {
    let literal = |text: &str| VarValue::Literal(Value::String(text.into()));
    let resolved = http(json!({
        "method": "POST",
        "url": "http://h/:id?q={{v}}",
        "params": [{"name": "id", "value": "{{v}}", "type": "path"}],
        "headers": [{"name": "X-A", "value": "{{v}}"}],
        "body": {"type": "json", "data": "\"{{v}}\""},
        "auth": {"type": "bearer", "token": "{{v}}"},
    }))
    .settings(json!({"encodeUrl": false}))
    .add("v", literal("{{cible}}"))
    .var("cible", "PIRATE")
    .ok();

    assert_eq!(resolved.url, "http://h/{{cible}}?q={{cible}}");
    assert_eq!(resolved.values("X-A"), ["{{cible}}"]);
    assert_eq!(resolved.values("Authorization"), ["Bearer {{cible}}"]);
    assert_eq!(text(&resolved.body), "\"{{cible}}\"");
    assert!(resolved.missing.is_empty());
}
