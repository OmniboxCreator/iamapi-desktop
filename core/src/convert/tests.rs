//! Serveur témoin des essais d'import : ce qu'il répond, et comment comparer ce qu'il reçoit.

use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;

/// `/redirige` envoie ailleurs, `/jeton` donne un jeton OAuth 2.0 ; tout le reste répond `ok`.
pub(super) fn answer(request: &[u8]) -> Vec<u8> {
    match request.split(|byte| *byte == b' ').nth(1) {
        Some(b"/redirige") => {
            b"HTTP/1.1 302 Found\r\nLocation: /arrivee\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
        Some(b"/jeton") => {
            let token = r#"{"access_token":"acces-1","token_type":"Bearer","expires_in":3600}"#;
            let length = token.len();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
            format!("{head}\r\nContent-Length: {length}\r\n\r\n{token}").into()
        }
        _ => b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec(),
    }
}

/// Requêtes reçues, un caractère par octet.
pub(super) fn received(inbox: &Receiver<Vec<u8>>, host: &str) -> Vec<String> {
    let text = |bytes: Vec<u8>| bytes.into_iter().map(char::from).collect::<String>();
    let received = inbox.try_iter().map(text);
    received.map(|text| text.replace(host, "HOTE")).collect()
}

/// Lignes d'une requête, sans ce que chaque programme écrit à sa façon : son nom, ce qu'il accepte par défaut, la limite
/// multipart et la longueur qui en dépend, l'ordre des en-têtes.
fn lines(raw: &str) -> Vec<String> {
    let Some((head, body)) = raw.split_once("\r\n\r\n") else {
        // Notre refus.
        return vec![raw.to_owned()];
    };
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap().to_owned();
    let own = |name: &str, value: &str| match name {
        "user-agent" => ["curl/", "IamApi/", "bruno-runtime/", "axios/"]
            .iter()
            .any(|own| value.starts_with(own)),
        "accept" => matches!(value, "*/*" | "application/json, text/plain, */*"),
        "accept-encoding" => matches!(
            value,
            "deflate, gzip, br, zstd" | "gzip, deflate, br, zstd" | "gzip, compress, deflate, br"
        ),
        // Une connexion par requête chez nous ; Bruno la garde.
        "connection" => value.eq_ignore_ascii_case("keep-alive"),
        // D'avant HTTP/1.1, et sans effet depuis.
        "proxy-connection" => true,
        _ => false,
    };
    let headers = lines.map(|line| {
        let (name, value) = line.split_once(':').unwrap();
        (name.to_ascii_lowercase(), value.trim().to_owned())
    });
    let mut headers: Vec<_> = headers.filter(|(name, value)| !own(name, value)).collect();
    let boundary = headers.iter().find_map(|(name, value)| {
        let is_drawn = value.contains("------------------------") || value.contains("----IamApi");
        let value = value
            .split_once("boundary=")
            .filter(|_| name == "content-type" && is_drawn);
        Some(value?.1.to_owned())
    });
    headers.retain(|(name, _)| boundary.is_none() || name != "content-length");
    headers.sort();
    let headers = headers
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"));
    let lines = [first].into_iter().chain(headers).chain([body.to_owned()]);
    lines
        .map(|line| match &boundary {
            Some(boundary) => line.replace(boundary.as_str(), "LIMITE"),
            None => line,
        })
        .collect()
}

fn difference(mut ours: Vec<String>, other: Vec<String>) -> Vec<String> {
    let mut lines = Vec::new();
    for line in other {
        match ours.iter().position(|one| *one == line) {
            Some(at) => drop(ours.remove(at)),
            None => lines.push(format!("- {line}")),
        }
    }
    lines.extend(ours.iter().map(|line| format!("+ {line}")));
    lines
}

/// Écarts trouvés, par cas. « - » : propre à l'autre programme ; « + » : propre à nous.
#[derive(Default)]
pub(super) struct Differences(BTreeMap<String, Vec<String>>);

impl Differences {
    pub fn add(&mut self, name: &str, lines: Vec<String>) {
        if !lines.is_empty() {
            self.0.insert(name.to_owned(), lines);
        }
    }

    /// Requêtes parties de part et d'autre, dans l'ordre.
    pub fn compare(&mut self, name: &str, ours: &[String], other: &[String]) {
        let at = |list: &[String], rank: usize| list.get(rank).map_or(Vec::new(), |raw| lines(raw));
        let ranks = 0..ours.len().max(other.len());
        let lines = ranks.flat_map(|rank| difference(at(ours, rank), at(other, rank)));
        self.add(name, lines.collect());
    }

    /// Ce doivent être exactement les écarts connus, rangés par raison dans un fichier `ecarts.json`.
    pub fn assert_known(self, known: Value) {
        type Reasons = BTreeMap<String, BTreeMap<String, Vec<String>>>;
        let reasons: Reasons = serde_json::from_value(known).unwrap();
        let mut known: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, lines) in reasons.into_values().flatten() {
            known.entry(name).or_default().extend(lines);
        }
        let sorted = |lines: Option<&Vec<String>>| {
            let mut lines = lines.cloned().unwrap_or_default();
            lines.sort();
            lines
        };
        let names = known.keys().chain(self.0.keys());
        let pairs = names.map(|name| (name, sorted(known.get(name)), sorted(self.0.get(name))));
        let wrong = pairs.filter(|(_, known, found)| known != found);
        let wrong: BTreeMap<_, _> = wrong.map(|(name, _, found)| (name, found)).collect();
        let shown = serde_json::to_string_pretty(&wrong).unwrap();
        assert!(wrong.is_empty(), "{shown}");
    }
}
