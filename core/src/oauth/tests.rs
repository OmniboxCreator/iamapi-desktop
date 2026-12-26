//! Contre des serveurs locaux. Le navigateur est une fonction qui suit la redirection : aucun test n'ouvre
//! le vrai, ni n'accède à Internet.

mod answers;
mod browsing;
mod flows;
mod keeping;
mod listening;
mod secrecy;

use super::*;
use crate::model::{Auth, Details, Request};
use crate::net::tests::servers::{answering, closed_port, next};
use crate::net::tests::{Bench, SENTINEL, get};
use crate::net::{Phase, tests::servers};
use crate::request::{Proxy, Settings};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedReceiver;

/// `base`, dont ces champs remplacent les siens.
fn with(mut base: Value, fields: Value) -> Value {
    let Value::Object(fields) = fields else {
        panic!()
    };
    base.as_object_mut().unwrap().extend(fields);
    base
}

/// Configuration lue comme dans un fichier.
fn grant(fields: Value) -> Grant {
    let base = json!({"type": "oauth2", "credentials": {"clientId": "boutique"}});
    let auth = with(base, fields);
    let file = json!({"info": {"type": "http"}, "http": {"auth": auth}});
    let request = Request::from_value(&file);
    assert!(request.issues.is_empty(), "{:?}", request.issues);
    let Details::Http(http) = request.value.details else {
        panic!();
    };
    let Some(Auth::OAuth2(config)) = http.auth else {
        panic!();
    };
    Grant {
        flow: config.flow.unwrap(),
        config,
        settings: Settings {
            timeout: None,
            ..get("").settings
        },
        proxy: Proxy::Off,
        certificates: Vec::new(),
    }
}

fn token(access: &str) -> Token {
    Token {
        access: Secret::new(access),
        refresh: None,
        id: None,
        expires_at: None,
    }
}

fn silent(_: Event) {}

fn no_browser(url: &Url) -> Result<()> {
    panic!("navigateur ouvert : {}", url.host_str().unwrap());
}

/// Réponse JSON d'un serveur de jetons.
fn json_answer(status: &str, body: &Value) -> Vec<u8> {
    let body = body.to_string();
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json");
    format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into()
}

/// Serveur OAuth 2.0 : `/autoriser` accorde aussitôt le code `code-1`, tout le reste reçoit `answer`.
async fn provider(answer: Value) -> (String, UnboundedReceiver<Vec<u8>>) {
    let (port, received) = answering(move |request| {
        let target = request.split(' ').nth(1).unwrap();
        if !target.starts_with("/autoriser?") {
            return json_answer("200 OK", &answer);
        }
        let asked = Url::parse(&format!("http://sso.test{target}")).unwrap();
        let mut back = Url::parse(&parameter(&asked, "redirect_uri").unwrap()).unwrap();
        let state = parameter(&asked, "state").unwrap();
        back.query_pairs_mut()
            .append_pair("code", "code-1")
            .append_pair("state", &state);
        format!("HTTP/1.1 302 Found\r\nLocation: {back}\r\n\r\n").into()
    })
    .await;
    (format!("http://sso.test:{port}"), received)
}

fn parameter(url: &Url, name: &str) -> Option<String> {
    let mut found = url.query_pairs().filter(|(known, _)| known == name);
    let value = found.next().map(|(_, value)| value.into_owned());
    assert!(found.next().is_none(), "{name} en double");
    value
}

/// Navigateur : suit la redirection jusqu'à l'adresse de retour. Ne bloque pas, comme le vrai.
fn browser(url: &Url) -> Result<()> {
    let url = url.clone();
    tokio::spawn(async move {
        let answer = visit("GET", url.as_str(), "").await;
        let location = answer
            .lines()
            .find_map(|line| line.strip_prefix("Location: "));
        visit("GET", location.unwrap(), "").await;
    });
    Ok(())
}

/// Une requête d'un navigateur, et la réponse entière.
async fn visit(method: &str, address: &str, body: &str) -> String {
    let url = Url::parse(address).unwrap();
    let mut stream = connect(&url).await.unwrap();
    let mut target = url.path().to_owned();
    target.extend(url.query().map(|query| format!("?{query}")));
    let head = format!(
        "{method} {target} HTTP/1.1\r\nHost: x\r\nContent-Length: {}",
        body.len()
    );
    stream
        .write_all(format!("{head}\r\n\r\n{body}").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    let reading = stream.read_to_string(&mut answer);
    tokio::time::timeout(servers::PATIENCE, reading)
        .await
        .expect("sans réponse")
        .unwrap();
    answer
}

async fn connect(url: &Url) -> std::io::Result<TcpStream> {
    let port = url.port().unwrap();
    match url.host_str() {
        Some("[::1]") => TcpStream::connect(("::1", port)).await,
        _ => TcpStream::connect(("127.0.0.1", port)).await,
    }
}

/// Requête reçue : première ligne, en-têtes en minuscules, champs du corps.
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    form: Vec<(String, String)>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(known, _)| known == name);
        let value = found.next().map(|(_, value)| value.as_str());
        assert!(found.next().is_none(), "{name} en double");
        value
    }

    fn form(&self) -> Vec<(&str, &str)> {
        self.form
            .iter()
            .map(|(name, value)| (&**name, &**value))
            .collect()
    }
}

async fn seen(received: &mut UnboundedReceiver<Vec<u8>>) -> Seen {
    let request = String::from_utf8(next(received).await).unwrap();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let line = lines.next().unwrap().to_owned();
    let headers = lines.map(|line| line.split_once(": ").unwrap());
    Seen {
        line,
        headers: headers
            .map(|(name, value)| (name.to_lowercase(), value.to_owned()))
            .collect(),
        form: form_urlencoded::parse(body.as_bytes())
            .into_owned()
            .collect(),
    }
}
