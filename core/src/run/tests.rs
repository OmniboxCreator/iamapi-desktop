//! Documents et secrets en mémoire, serveurs locaux pour les envois.

mod called;
mod certificates;
mod cookies;
mod corpus;
mod deliveries;
mod external;
mod jar;
mod keep;
mod load;
mod scripts;
mod send;
mod sentinel;
mod series;
mod signed;
mod token;
mod unreadable;

use super::*;
use crate::net::ClientOptions;
use crate::net::tests::servers::closed_port;
use crate::request::Proxy;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use tempfile::TempDir;

/// Collection en mémoire.
#[derive(Default)]
pub(crate) struct Memory {
    pub files: BTreeMap<String, Value>,
    /// Fichiers illisibles, et leur erreur.
    broken: BTreeMap<String, Error>,
    pub secrets: BTreeMap<(String, String), String>,
    /// Refus du coffre à toute question.
    refusal: Option<Error>,
    /// Portée et nom de chaque secret demandé.
    asked: RefCell<Vec<(String, String)>>,
}

impl Source for Memory {
    fn document(&self, path: &RelPath) -> Result<Option<Value>> {
        match self.broken.get(path.as_str()) {
            Some(error) => Err(error.clone()),
            None => Ok(self.files.get(path.as_str()).cloned()),
        }
    }

    fn secret(&self, scope: &str, name: &str) -> Result<Option<Secret>> {
        let key = (scope.to_owned(), name.to_owned());
        self.asked.borrow_mut().push(key.clone());
        match &self.refusal {
            Some(error) => Err(error.clone()),
            None => Ok(self.secrets.get(&key).map(Secret::new)),
        }
    }
}

impl Memory {
    fn file(mut self, path: &str, value: Value) -> Self {
        self.files.insert(path.to_owned(), value);
        self
    }

    fn with_secret(mut self, scope: &str, name: &str, value: &str) -> Self {
        let key = (scope.to_owned(), name.to_owned());
        self.secrets.insert(key, value.to_owned());
        self
    }

    fn refusing(mut self, code: Code) -> Self {
        self.refusal = Some(Error::new(code, []));
        self
    }

    /// `path` vide : requête jamais enregistrée. `environment` vide : aucun.
    fn try_load(&self, path: &str, environment: &str, request: &Value) -> Result<Context> {
        let path = rel(path);
        let environment = rel(&format!("environments/{environment}.yml"));
        let target = Target {
            path: Some(&path).filter(|path| !path.as_str().is_empty()),
            request,
            environment: Some(&environment).filter(|path| path.name() != ".yml"),
        };
        Context::load(self, &target)
    }

    fn load(&self, path: &str, environment: &str, request: &Value) -> Context {
        let loaded = self.try_load(path, environment, request);
        loaded.unwrap_or_else(|error| panic!("{error}"))
    }
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// Requête GET vers cette adresse.
fn get(url: &str) -> Value {
    json!({"info": {"name": "r", "type": "http"}, "http": {"method": "GET", "url": url}})
}

fn plain(name: &str, value: &str) -> Value {
    json!({"name": name, "value": value})
}

fn hidden(name: &str) -> Value {
    json!({"name": name, "secret": true})
}

fn environment(variables: &[Value]) -> Value {
    json!({"variables": variables})
}

/// Fichier de dossier ou de collection qui déclare ces variables.
fn declaring(variables: &[Value]) -> Value {
    json!({"request": {"auth": "inherit", "variables": variables}})
}

pub(crate) fn defaults(root: impl Into<PathBuf>) -> Defaults {
    Defaults {
        root: root.into(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: Some(Duration::from_secs(30)),
        follow_redirects: true,
        max_redirects: 5,
        verify_tls: true,
        proxy: Proxy::Off,
    }
}

fn prepared(context: &Context) -> Prepared {
    let prepared = context.prepare(&defaults(""));
    prepared.unwrap_or_else(|error| panic!("{error}"))
}

fn refused(context: &Context) -> Error {
    context.prepare(&defaults("")).err().expect("envoi permis")
}

fn error(result: Result<Context>) -> Error {
    result.err().expect("lecture permise")
}

fn missing(prepared: &Prepared) -> Vec<&str> {
    let missing = prepared.resolved.missing.iter();
    missing.map(|one| one.name.as_str()).collect()
}

/// Bien au-delà du nécessaire : fait échouer un test au lieu de le bloquer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

/// Serveur local : rend chaque requête reçue, octet par octet, et répond ce que `answer` en fait.
pub(crate) fn serve(
    answer: impl Fn(&[u8]) -> Vec<u8> + Send + 'static,
) -> (u16, Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, received) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
                request.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&request).to_ascii_lowercase();
            if head.contains("transfer-encoding: chunked") {
                while !request.ends_with(b"0\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
                    request.push(byte[0]);
                }
            }
            let mut lengths = head
                .lines()
                .filter_map(|line| line.strip_prefix("content-length:"));
            let length = lengths
                .next()
                .map_or(0, |length| length.trim().parse().unwrap());
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            request.extend(body);
            let response = answer(&request);
            let _ = sender.send(request);
            let _ = stream.write_all(&response);
        }
    });
    (port, received)
}

fn ok(_: &[u8]) -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()
}

fn json_answer(body: &Value) -> Vec<u8> {
    let body = body.to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into()
}

/// Client et dossier de ses réponses.
pub(crate) fn client() -> (Client, TempDir) {
    let folder = tempfile::tempdir().unwrap();
    (
        Client::new(ClientOptions::new(folder.path())).unwrap(),
        folder,
    )
}
