//! Serveur Vault ou OpenBao, joué avec ses vraies réponses. `scripts/coffres-reels` les relève.

use crate::net::tests::servers::answering;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedReceiver;

pub const TOKEN: &str = "hvs.jeton-de-ce-poste";
pub const SECRET_ID: &str = "secret-id-de-ce-poste";
pub const PASSWORD: &str = "mot-de-passe-de-ce-poste";
/// Valeurs que gardent les secrets relevés.
pub const KV2: &str = r#"{"cle":"valeur-2","port":"5432"}"#;
pub const KV1: &str = r#"{"cle":"valeur-1"}"#;

const RECORDED: [(&str, &str); 2] = [
    (
        "vault",
        include_str!("../../../../fixtures/coffres/vault-2.2.3.txt"),
    ),
    (
        "openbao",
        include_str!("../../../../fixtures/coffres/openbao-2.7.4.txt"),
    ),
];

pub struct Vault {
    pub address: String,
    pub is_openbao: bool,
    state: Arc<Mutex<State>>,
    received: UnboundedReceiver<Vec<u8>>,
}

struct State {
    /// Statut et adresse d'une redirection, puis corps.
    answers: HashMap<&'static str, (&'static str, &'static str)>,
    /// Jetons acceptés.
    tokens: BTreeSet<String>,
    issued: usize,
    is_sealed: bool,
    /// Le jeton ne lit que ses secrets et les moteurs qui les gardent : ni les autres moteurs, ni lui-même.
    is_strict: bool,
    /// Le jeton n'a que les droits de l'API : `secret/boutique` est refusé, et non introuvable.
    is_limited: bool,
    /// Champs changés dans la réponse `soi`.
    own: Vec<(&'static str, &'static str)>,
    standby: Option<String>,
}

/// Une requête reçue : `GET /v1/…`, en-têtes, corps.
pub struct Asked {
    pub line: String,
    pub head: String,
    pub body: String,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut lines = self.head.lines().filter_map(|line| line.split_once(": "));
        lines
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    }

    fn read(request: &str) -> Self {
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let line = head.lines().next().unwrap();
        Self {
            line: line.strip_suffix(" HTTP/1.1").unwrap().to_owned(),
            head: head.to_owned(),
            body: body.to_owned(),
        }
    }
}

impl Vault {
    /// Les deux, l'un après l'autre : leurs réponses diffèrent.
    pub async fn both() -> [Self; 2] {
        [Self::start(0).await, Self::start(1).await]
    }

    pub async fn new() -> Self {
        Self::start(0).await
    }

    async fn start(rank: usize) -> Self {
        let (name, recorded) = RECORDED[rank];
        let state = State {
            answers: answers(recorded),
            tokens: BTreeSet::from([TOKEN.to_owned()]),
            issued: 0,
            is_sealed: false,
            is_strict: false,
            is_limited: false,
            own: Vec::new(),
            standby: None,
        };
        let state = Arc::new(Mutex::new(state));
        let shared = state.clone();
        let (port, received) =
            answering(move |request| shared.lock().unwrap().answer(&Asked::read(request))).await;
        Self {
            address: format!("http://vault.test:{port}"),
            is_openbao: name == "openbao",
            state,
            received,
        }
    }

    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
    }

    pub fn seal(&self) {
        self.set(|state| state.is_sealed = true);
    }

    pub fn limit(&self) {
        self.set(|state| state.is_limited = true);
    }

    pub fn restrict(&self) {
        self.set(|state| (state.is_limited, state.is_strict) = (true, true));
    }

    /// Expirés, ou révoqués : le serveur ne fait pas la différence.
    pub fn expire_all(&self) {
        self.set(|state| state.tokens.clear());
    }

    pub fn describe_token(&self, own: &[(&'static str, &'static str)]) {
        self.set(|state| state.own = own.to_vec());
    }

    /// En attente : renvoie tout vers le nœud actif, à cette adresse.
    pub fn stand_by(&self, active: &str) {
        self.set(|state| state.standby = Some(active.to_owned()));
    }

    /// Requêtes reçues depuis la dernière fois.
    pub fn asked(&mut self) -> Vec<Asked> {
        let received = std::iter::from_fn(|| self.received.try_recv().ok());
        received
            .map(|request| Asked::read(&String::from_utf8(request).unwrap()))
            .collect()
    }

    pub fn lines(&mut self) -> Vec<String> {
        self.asked().into_iter().map(|asked| asked.line).collect()
    }
}

/// `### titre`, une ligne pour le statut, une pour le corps.
fn answers(recorded: &'static str) -> HashMap<&'static str, (&'static str, &'static str)> {
    let blocks = recorded.split("### ").skip(1);
    let read = blocks.map(|block| {
        let mut lines = block.lines();
        let title = lines.next().unwrap();
        (
            title,
            (lines.next().unwrap(), lines.next().unwrap_or_default()),
        )
    });
    read.collect()
}

impl State {
    fn answer(&mut self, asked: &Asked) -> Vec<u8> {
        let (method, path) = asked.line.split_once(" /v1/").unwrap();
        if let Some(active) = &self.standby {
            let (head, _) = self.answers["en attente"];
            assert!(head.starts_with("307 "), "{head}");
            return response(307, Some(&format!("{active}/v1/{path}")), "");
        }
        let (title, token) = self.route(method, path, asked);
        let (status, body) = self.answers[title];
        let status = status.split(' ').next().unwrap().parse().unwrap();
        let token = format!("\"{token}\"");
        let mut body = body
            .replace(r#""hvs.jeton""#, &token)
            .replace(r#""s.jeton""#, &token);
        if title == "soi" {
            for (field, value) in &self.own {
                let at = body.rfind(&format!("\"{field}\":")).unwrap() + field.len() + 3;
                let end = at + body[at..].find([',', '}']).unwrap();
                body.replace_range(at..end, value);
            }
        }
        response(status, None, &body)
    }

    /// Réponse relevée qui convient, et le jeton qu'elle cite.
    fn route(&mut self, method: &str, path: &str, asked: &Asked) -> (&'static str, String) {
        let none = String::new;
        if self.is_sealed {
            return ("scelle", none());
        }
        if let ("POST", Some((method, _))) = (method, path.split_once("/login")) {
            let (expected, granted, refused) = match method {
                "auth/approle" => (SECRET_ID, "approle", "approle refuse"),
                "auth/userpass" => (PASSWORD, "userpass", "userpass refuse"),
                _ => return ("methode absente", none()),
            };
            if !asked.body.contains(&format!("\":\"{expected}\"")) {
                return (refused, none());
            }
            self.issued += 1;
            let token = format!("hvs.session-{}", self.issued);
            self.tokens.insert(token.clone());
            return (granted, token);
        }
        let token = asked.header("X-Vault-Token").unwrap_or_default().to_owned();
        if !self.tokens.contains(&token) {
            return ("jeton inconnu", none());
        }
        let title = match (method, path) {
            (_, "auth/token/lookup-self" | "auth/token/renew-self") if self.is_strict => {
                "soi refuse"
            }
            ("GET", "auth/token/lookup-self" | "equipe2/auth/token/lookup-self") => "soi",
            ("POST", "auth/token/renew-self") => "renouvele",
            ("GET", path) => match path.strip_prefix("sys/internal/ui/mounts/") {
                Some(path)
                    if self.is_strict
                        && !path.starts_with("secret/")
                        && !path.starts_with("kv1/") =>
                {
                    "montage refuse"
                }
                Some(path) => mounted(path),
                None => self.stored(path),
            },
            _ => panic!("requête imprévue : {}", asked.line),
        };
        (title, token)
    }

    fn stored(&self, path: &str) -> &'static str {
        match path {
            "secret/data/boutique"
            | "equipe/kv/data/boutique"
            | "secret/data/avec%20espace"
            | "secret/data/app/data/config" => "kv2",
            "secret/data/points" => "kv2 points",
            "secret/data/versions?version=1" => "kv2 version 1",
            "secret/data/nombres" => "kv2 nombres",
            "secret/data/efface" => "kv2 efface",
            "secret/data/interdit" => "droit refuse",
            "kv1/boutique" => "kv1",
            "kv1/avec-data" => "kv1 avec data",
            "bail/boutique" => "bail",
            "equipe2/sys/internal/ui/mounts" if self.answers.contains_key("espace montages") => {
                "espace montages"
            }
            "transit/export/encryption-key/k" => "transit",
            "secret/boutique" | "secret/app/data/config" | "equipe/kv/boutique" => {
                match self.is_limited {
                    true => "droit refuse",
                    false => "kv2 sans data",
                }
            }
            path if path.starts_with("secret/data/") => "kv2 absent",
            _ => "moteur absent",
        }
    }
}

fn mounted(path: &str) -> &'static str {
    match path.split('/').next().unwrap() {
        "secret" => "montage kv2",
        "equipe" => "montage kv2 profond",
        "equipe2" => "montage jetons",
        "kv1" => "montage kv1",
        "bail" => "montage bail",
        "transit" => "montage transit",
        _ => "montage refuse",
    }
}

fn response(status: u16, location: Option<&str>, body: &str) -> Vec<u8> {
    let location = location.map(|to| format!("Location: {to}\r\n"));
    let location = location.unwrap_or_default();
    let length = body.len();
    format!("HTTP/1.1 {status} Statut\r\nContent-Type: application/json\r\n{location}Content-Length: {length}\r\n\r\n{body}")
        .into_bytes()
}
