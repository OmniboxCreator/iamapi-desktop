//! Serveurs qui vérifient eux-mêmes la signature de ce qu'ils reçoivent, d'après les textes des normes : ce calcul ne partage
//! avec `signatures` que les primitives.

use super::*;
use crate::model::{OpenCollection, Request};
use crate::request::{Chain, Defaults, resolve};
use crate::vars::Scopes;
use aws_lc_rs::digest::{Context as Hash, SHA1_FOR_LEGACY_USE_ONLY, SHA256, digest};
use aws_lc_rs::hmac;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use servers::{OK, acceptor, answering, negotiating, next, read_head, replying, serve};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

const SECRET: &str = "s3cr3t-Sentinelle";

/// Requête résolue comme celle d'un fichier. `root` : dossier de la collection.
fn signed(http: Value, settings: Value, root: &Path) -> Resolved {
    let request =
        json!({"info": {"name": "r", "type": "http"}, "http": http, "settings": settings});
    let chain = Chain {
        collection: &OpenCollection::default(),
        folders: &[],
        request: &Request::from_value(&request).value,
    };
    let defaults = Defaults {
        root: root.to_owned(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: None,
        follow_redirects: true,
        max_redirects: 5,
        verify_tls: true,
        proxy: Proxy::Off,
    };
    resolve(&chain, &Scopes::default(), &defaults).unwrap_or_else(|error| panic!("{error}"))
}

fn aws(service: &str) -> Value {
    json!({"type": "awsv4", "accessKeyId": "AKIA", "secretAccessKey": SECRET,
           "sessionToken": "jeton-Sentinelle", "service": service, "region": "eu-west-3"})
}

fn wsse() -> Value {
    json!({"type": "wsse", "username": "zoé", "password": SECRET})
}

fn edge_grid() -> Value {
    json!({"type": "akamai-edgegrid", "accessToken": "acces", "clientToken": "client", "clientSecret": SECRET,
           "headersToSign": "X-Note", "maxBodySize": 7})
}

fn oauth1(placement: &str) -> Value {
    json!({"type": "oauth1", "consumerKey": "clé", "consumerSecret": SECRET, "accessToken": "j",
           "accessTokenSecret": "t&é", "realm": "R", "placement": placement, "includeBodyHash": true})
}

/// Requête reçue, sans son corps s'il est long.
struct Received {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// SHA-256 du corps entier.
    hash: String,
}

impl Received {
    fn parse(raw: &[u8]) -> Self {
        let at = raw.windows(4).position(|end| end == b"\r\n\r\n").unwrap();
        let (head, body) = (
            String::from_utf8(raw[..at].to_vec()).unwrap(),
            &raw[at + 4..],
        );
        let mut lines = head.split("\r\n");
        let line: Vec<_> = lines.next().unwrap().split(' ').collect();
        let headers = lines.map(|line| line.split_once(": ").unwrap());
        Self {
            method: line[0].to_owned(),
            target: line[1].to_owned(),
            headers: headers
                .map(|(n, v)| (n.to_lowercase(), v.to_owned()))
                .collect(),
            body: body.to_vec(),
            hash: hexed(digest(&SHA256, body).as_ref()),
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(one, _)| one == name);
        let value = found.next().map(|(_, value)| value.as_str());
        assert!(found.next().is_none(), "{name} en double");
        value
    }

    fn query(&self) -> &str {
        self.target.split_once('?').map_or("", |(_, query)| query)
    }

    fn path(&self) -> &str {
        self.target.split('?').next().unwrap()
    }

    /// Schéma reconnu, et vérifié. Panique si la signature est fausse.
    fn verify(&self) -> &'static str {
        if self.header("x-wsse").is_some() {
            self.verify_wsse();
            return "wsse";
        }
        match self.header("authorization") {
            Some(value) if value.starts_with("AWS4-HMAC-SHA256 ") => self.verify_aws(value),
            Some(value) if value.starts_with("EG1-HMAC-SHA256 ") => self.verify_edge_grid(value),
            Some(value) if value.starts_with("OAuth ") => {
                self.verify_oauth1(value);
                return "oauth1 en-tête";
            }
            None if self.query().contains("oauth_signature=") => {
                self.verify_oauth1("");
                return "oauth1 adresse";
            }
            None if self.text().contains("oauth_signature=") => {
                self.verify_oauth1("");
                return "oauth1 corps";
            }
            _ => return "aucune",
        }
        "en-tête"
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn verify_aws(&self, value: &str) {
        let field = |name: &str| after(value, name, ',');
        let scope: Vec<_> = field("Credential=").splitn(2, '/').collect();
        let parts: Vec<_> = scope[1].split('/').collect();
        let date = self.header("x-amz-date").unwrap();
        assert_eq!((scope[0], parts[0]), ("AKIA", &date[..8]));
        let names: Vec<_> = field("SignedHeaders=").split(';').collect();
        let is_s3 = parts[2] == "s3";
        for needed in ["host", "x-amz-date", "x-amz-security-token"] {
            assert!(names.contains(&needed), "{needed}");
        }
        assert_eq!(self.header("x-amz-content-sha256").is_some(), is_s3);
        let headers: String = names
            .iter()
            .map(|name| {
                let words = self.header(name).unwrap().split(' ');
                let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
                format!("{name}:{}\n", words.join(" "))
            })
            .collect();
        // Pour S3, un « / » encodé en est un : seul compte le nom de l'objet. Pas de détour dans l'adresse, ce serveur ne
        // sait pas les réduire.
        let path = match is_s3 {
            true => self.path().replace("%2F", "/"),
            false => self.path().replace('%', "%25"),
        };
        let mut query: Vec<_> = decoded(self.query());
        if is_s3 {
            // Le vrai S3 ne lit que la première valeur d'un nom, d'après les essais d'aws4 contre lui.
            let mut seen = HashSet::new();
            query.retain(|(name, _)| seen.insert(name.clone()));
        }
        query.sort();
        let query = joined(&query);
        let request = format!(
            "{}\n{path}\n{query}\n{headers}\n{}\n{}",
            self.method,
            names.join(";"),
            self.hash
        );
        let request = hexed(digest(&SHA256, request.as_bytes()).as_ref());
        let text = format!("AWS4-HMAC-SHA256\n{date}\n{}\n{request}", scope[1]);
        let mut key = format!("AWS4{SECRET}").into_bytes();
        for part in parts.iter().copied().chain([&*text]) {
            key = mac(hmac::HMAC_SHA256, &key, part);
        }
        assert_eq!(field("Signature="), hexed(&key));
    }

    fn verify_wsse(&self) {
        let value = self.header("x-wsse").unwrap();
        let field = |name: &str| after(value, &format!("{name}=\""), '"').to_owned();
        assert_eq!(field("Username"), "zoé");
        let text = field("Nonce") + &field("Created") + SECRET;
        let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, text.as_bytes());
        assert_eq!(
            field("PasswordDigest"),
            STANDARD.encode(hexed(hash.as_ref()))
        );
    }

    fn verify_edge_grid(&self, value: &str) {
        let (unsigned, signature) = value.split_once("signature=").unwrap();
        let note = self.header("x-note").map(|note| format!("x-note:{note}"));
        let start = &self.body[..self.body.len().min(7)];
        let hash = match self.method == "POST" && !start.is_empty() {
            true => STANDARD.encode(digest(&SHA256, start)),
            false => String::new(),
        };
        let text = [
            &*self.method,
            "http",
            self.header("host").unwrap(),
            &self.target,
            &note.unwrap_or_default(),
            &hash,
            unsigned,
        ];
        let time = after(unsigned, "timestamp=", ';');
        let key = STANDARD.encode(mac(hmac::HMAC_SHA256, SECRET.as_bytes(), time));
        let expected = mac(hmac::HMAC_SHA256, key.as_bytes(), &text.join("\t"));
        assert_eq!(signature, STANDARD.encode(expected));
    }

    /// `value` : en-tête, vide si les paramètres sont ailleurs.
    fn verify_oauth1(&self, value: &str) {
        let shown = value.split(", ").filter_map(|pair| pair.split_once("=\""));
        let shown = shown.filter(|(name, _)| !name.contains("realm"));
        let trimmed = |name: &str| name.trim_start_matches("OAuth ").to_owned();
        let mut all: Vec<_> = shown
            .map(|(name, value)| (trimmed(name), value.trim_end_matches('"').to_owned()))
            .collect();
        all.extend(decoded(self.query()));
        let is_form = self.header("content-type") == Some("application/x-www-form-urlencoded");
        if is_form {
            all.extend(decoded(&self.text()));
        }
        let of = |wanted: &str, all: &[(String, String)]| {
            let found: Vec<_> = all.iter().filter(|(name, _)| name == wanted).collect();
            assert!(found.len() < 2, "{wanted} en double");
            found.first().map(|(_, value)| value.clone())
        };
        let hash = of("oauth_body_hash", &all);
        let expected = STANDARD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, &self.body));
        let expected = (!is_form).then(|| rfc3986(expected.as_bytes()));
        assert_eq!(hash, expected);
        let signature = of("oauth_signature", &all).unwrap();
        all.retain(|(name, _)| name != "oauth_signature");
        all.sort();
        let address = format!("http://{}{}", self.header("host").unwrap(), self.path());
        let text = [&*self.method, &address, &joined(&all)];
        let text = text.map(|part| rfc3986(part.as_bytes())).join("&");
        let key = format!("{SECRET}&t%26%C3%A9");
        let expected = mac(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes(), &text);
        assert_eq!(signature, rfc3986(STANDARD.encode(expected).as_bytes()));
    }
}

fn after<'a>(text: &'a str, mark: &str, end: char) -> &'a str {
    let (_, rest) = text
        .split_once(mark)
        .unwrap_or_else(|| panic!("sans {mark}"));
    rest.split(end).next().unwrap()
}

fn mac(algorithm: hmac::Algorithm, key: &[u8], text: &str) -> Vec<u8> {
    let key = hmac::Key::new(algorithm, key);
    hmac::sign(&key, text.as_bytes()).as_ref().to_vec()
}

fn hexed(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn rfc3986(bytes: &[u8]) -> String {
    let mut text = String::new();
    for &byte in bytes {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                text.push(byte.into());
            }
            _ => text += &format!("%{byte:02X}"),
        }
    }
    text
}

/// Paires décodées, puis encodées selon la RFC 3986.
fn decoded(query: &str) -> Vec<(String, String)> {
    let pairs = url::form_urlencoded::parse(query.as_bytes());
    let encoded = |text: &str| rfc3986(text.as_bytes());
    pairs
        .map(|(name, value)| (encoded(&name), encoded(&value)))
        .collect()
}

fn joined(pairs: &[(String, String)]) -> String {
    let pairs = pairs.iter().map(|(name, value)| format!("{name}={value}"));
    pairs.collect::<Vec<_>>().join("&")
}

fn redirect_to(status: u16, location: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status} x\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n").into()
}

const URL: &str = "/d%20%C3%A9/%C3%A9t%C3%A9%2F?b=%C3%A9%20%2B&a=2&a=1&vide=&seul&x=1+1";

/// Authentification, corps, et ce que doit vérifier le serveur : à la première étape, puis si la redirection retire le corps.
fn signed_bodies() -> [(Value, Value, &'static str, &'static str); 12] {
    let json = json!({"type": "json", "data": "{\"nom\": \"été\"}"});
    let form = json!({"type": "form-urlencoded", "data": [
        {"name": "nom", "value": "Zoé +&"}, {"name": "a", "value": "3"}]});
    let file = json!({"type": "file", "data": [
        {"filePath": "a.txt", "contentType": "text/plain", "selected": true}]});
    let multipart = json!({"type": "multipart-form", "data": [
        {"name": "t", "value": "é"}, {"name": "f", "type": "file", "value": ["a.txt", "vide", "a.txt"]}]});
    let (header, own) = ("en-tête", "oauth1 en-tête");
    [
        (aws("execute-api"), json.clone(), header, header),
        (aws("s3"), file.clone(), header, header),
        (aws("execute-api"), multipart.clone(), header, header),
        (wsse(), json.clone(), "wsse", "wsse"),
        (edge_grid(), file.clone(), header, header),
        (edge_grid(), multipart.clone(), header, header),
        // Un POST sans corps n'a pas d'empreinte, pas même celle d'un texte vide.
        (edge_grid(), json!({"type": "none"}), header, header),
        (oauth1("header"), json, own, own),
        (oauth1("header"), form.clone(), own, own),
        (oauth1("header"), multipart, own, own),
        (oauth1("query"), file, "oauth1 adresse", "oauth1 adresse"),
        // Sans corps, il ne reste que l'en-tête.
        (oauth1("body"), form, "oauth1 corps", own),
    ]
}

/// Accents, espaces et doublons partout ; chaque étape est vérifiée, et la seconde est signée de nouveau.
#[tokio::test]
async fn every_step_on_the_same_server_is_signed_for_itself() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "début é, puis la suite").unwrap();
    std::fs::write(folder.path().join("vide"), "").unwrap();
    for (auth, body, first, without_body) in signed_bodies() {
        for (status, method, second) in [(307, "POST", first), (303, "GET", without_body)] {
            let (port, mut received) = answering(move |request| {
                match request.split(' ').nth(1).unwrap().starts_with("/suite") {
                    true => OK.into(),
                    false => redirect_to(status, "/suite%20?z=%C3%A9&a"),
                }
            })
            .await;
            let http = json!({"method": "POST", "url": format!("http://127.0.0.1:{port}{URL}"), "auth": auth,
                              "headers": [{"name": "X-Note", "value": "é"}], "body": body});
            let request = signed(http, json!({}), folder.path());

            let exchange = bench.send(&request).await.unwrap();

            let steps = [next(&mut received).await, next(&mut received).await];
            let [one, two] = steps.map(|raw| Received::parse(&raw));
            let case = format!("{} {status} {}", auth["type"], body["type"]);
            assert_eq!((one.verify(), two.verify()), (first, second), "{case}");
            let is_emptied = status == 303 || body["type"] == "none";
            assert_eq!((&*two.method, two.body.is_empty()), (method, is_emptied));
            // Chacune sa signature, et toutes sont à masquer.
            let secrets = exchange.cookies();
            let signatures = exchange.hops.iter().map(|hop| &hop.request.signature);
            let signatures: Vec<_> = signatures.collect();
            let mut all = signatures.iter().copied().flatten();
            assert!(all.all(|one| secrets.contains(one)), "{case}");
            assert!(signatures[0].last().is_some() && signatures[0].last() != signatures[1].last());
        }
    }
}

/// Un serveur qui renvoie ailleurs, un autre qui ramène chez le premier : `/x`, `/la`, `/retour`. Rend le port du premier.
async fn detour() -> (u16, [mpsc::UnboundedReceiver<Vec<u8>>; 2]) {
    let home = Arc::new(AtomicU16::new(0));
    let back = home.clone();
    let (other, elsewhere) = answering(move |_| {
        let port = back.load(Ordering::Relaxed);
        redirect_to(307, &format!("http://127.0.0.1:{port}/retour"))
    })
    .await;
    let (port, received) = answering(move |request| match request.starts_with("POST /retour ") {
        true => OK.into(),
        false => redirect_to(307, &format!("http://127.0.0.1:{other}/la")),
    })
    .await;
    home.store(port, Ordering::Relaxed);
    (port, [received, elsewhere])
}

/// Même quand l'utilisateur demande de garder l'authentification : la signature ne vaut que pour son serveur, et un détour ne
/// la lui rend pas.
#[tokio::test]
async fn neither_signature_nor_keys_reach_another_server() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let form = json!({"type": "form-urlencoded", "data": [{"name": "nom", "value": "é"}]});
    for auth in [
        aws("s3"),
        wsse(),
        edge_grid(),
        oauth1("header"),
        oauth1("query"),
        oauth1("body"),
    ] {
        let (port, [mut received, mut elsewhere]) = detour().await;
        let http = json!({"method": "POST", "url": format!("http://127.0.0.1:{port}/x"), "auth": auth,
                          "headers": [{"name": "X-Amz-Acl", "value": "private"}], "body": form});
        let settings = json!({"forwardAuthorizationHeader": true});

        let (result, events) = bench.observe(&signed(http, settings, folder.path())).await;

        result.unwrap();
        let kind = &auth["type"];
        let first = Received::parse(&next(&mut received).await);
        assert_ne!(first.verify(), "aucune");
        for raw in [next(&mut elsewhere).await, next(&mut received).await] {
            let text = String::from_utf8(raw.clone()).unwrap().to_lowercase();
            for trace in [
                "oauth",
                "authorization",
                "wsse",
                "x-amz-",
                "sentinelle",
                "akia",
            ] {
                assert!(!text.contains(trace), "{kind} : {text}");
            }
            let one = Received::parse(&raw);
            assert_eq!(
                (&*one.text(), one.header("content-length")),
                ("nom=%C3%A9", Some("10"))
            );
        }
        // L'utilisateur l'apprend : `X-Amz-Acl` et, s'il y en a, ceux de la signature.
        let removed = events.iter().find_map(|event| match event {
            Event::Redirect { removed } => Some(removed.clone()),
            _ => None,
        });
        let announced = first.header("authorization").or(first.header("x-wsse"));
        assert_eq!(removed.unwrap().len() > 1, announced.is_some(), "{kind}");
    }
}

/// Un serveur qui recopie dans `Location` ce qu'il a reçu n'emmène pas chez un autre les paramètres d'OAuth 1.0. Seules les
/// paires signées sont retirées : le reste garde son écriture, et un jeton que le serveur donne lui-même passe.
#[tokio::test]
async fn oauth1_parameters_copied_in_a_location_stay_on_their_server() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let (other, mut elsewhere) = replying(OK).await;
    let (port, mut received) = answering(move |request| {
        let target = request.split(' ').nth(1).unwrap();
        let (path, query) = target.split_once('?').unwrap();
        match path {
            "/x" => redirect_to(302, &format!("/y?{query}")),
            _ => {
                let query = format!("{query}&oauth_token=nouveau");
                redirect_to(302, &format!("http://127.0.0.1:{other}/z?{query}"))
            }
        }
    })
    .await;
    let url = format!("http://127.0.0.1:{port}/x?a=1&b=x%20y&&c&d=2+");
    let http = json!({"method": "GET", "url": url, "auth": oauth1("query")});

    bench
        .send(&signed(http, json!({}), folder.path()))
        .await
        .unwrap();

    for _ in 0..2 {
        let step = Received::parse(&next(&mut received).await);
        assert_eq!(step.verify(), "oauth1 adresse");
    }
    let last = Received::parse(&next(&mut elsewhere).await);
    assert_eq!(last.target, "/z?a=1&b=x%20y&&c&d=2+&oauth_token=nouveau");
}

/// Mémoire la plus haute de ce processus, en Kio. `nextest` en donne un à chaque essai ; `cargo test`, un seul à tous.
fn peak() -> Option<u64> {
    std::env::var_os("NEXTEST")?;
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    line.trim().strip_suffix(" kB")?.parse().ok()
}

/// 100 Mio, sans les garder : ni ici, ni dans le client.
#[tokio::test]
async fn a_large_file_is_signed_and_sent_whole() {
    const SIZE: u64 = 100 * 1024 * 1024;
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("gros");
    std::fs::write(&path, "début é").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_len(SIZE).unwrap();
    let (sender, mut received) = mpsc::unbounded_channel();
    let port = serve(move |mut stream| {
        let sender = sender.clone();
        async move {
            let head = read_head(&mut stream).await.unwrap();
            let mut hash = Hash::new(&SHA256);
            let (mut buffer, mut left) = (vec![0; 256 * 1024], SIZE);
            while left > 0 {
                let read = stream.read(&mut buffer).await.unwrap();
                assert!(read > 0, "corps coupé");
                hash.update(&buffer[..read]);
                left -= read as u64;
            }
            let hash = hexed(hash.finish().as_ref());
            sender
                .send(Received {
                    hash,
                    ..Received::parse(&head)
                })
                .unwrap();
            stream.write_all(OK.as_bytes()).await.unwrap();
        }
    })
    .await;
    let body = json!({"type": "file", "data": [{"filePath": "gros", "selected": true}]});
    let http = json!({"method": "PUT", "url": format!("http://127.0.0.1:{port}/seau/gros"), "auth": aws("s3"), "body": body});

    let request = signed(http, json!({}), folder.path());
    let before = peak();

    bench.send(&request).await.unwrap();

    if let (Some(before), Some(after)) = (before, peak()) {
        let grown = after - before;
        assert!(grown < 30 * 1024, "{grown} Kio de plus");
    }
    let received = next(&mut received).await;
    received.verify();
    assert_eq!(
        received.header("x-amz-content-sha256"),
        Some(&*received.hash)
    );
}

/// Le fichier garde sa taille, mais plus son contenu : le serveur ne reçoit jamais une requête entière.
#[tokio::test]
async fn a_file_that_changes_after_being_signed_is_not_sent_whole() {
    const SIZE: usize = 40 * 1024 * 1024;
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.bin");
    // Le second fichier est intact : l'erreur nomme le premier.
    std::fs::write(folder.path().join("b.bin"), "intact").unwrap();
    std::fs::write(&path, vec![b'a'; SIZE]).unwrap();
    let changed = path.clone();
    let (sender, mut received) = mpsc::unbounded_channel();
    let port = serve(move |mut stream| {
        let (sender, path) = (sender.clone(), changed.clone());
        async move {
            read_head(&mut stream).await.unwrap();
            // Bien plus que ce que les tampons du système retiennent reste à lire.
            let mut file = tokio::fs::File::options()
                .write(true)
                .open(path)
                .await
                .unwrap();
            file.set_len(SIZE as u64).await.unwrap();
            tokio::io::AsyncSeekExt::seek(&mut file, std::io::SeekFrom::End(-1))
                .await
                .unwrap();
            file.write_all(b"b").await.unwrap();
            file.sync_all().await.unwrap();
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest).await;
            sender.send(rest.len()).unwrap();
        }
    })
    .await;
    let body = json!({"type": "multipart-form", "data": [{"name": "f", "type": "file", "value": ["a.bin", "b.bin"]}]});
    let http = json!({"method": "POST", "url": format!("http://127.0.0.1:{port}/x"), "auth": aws("s3"), "body": body});
    let request = signed(http, json!({}), folder.path());
    let whole = request.body.len();

    let error = bench.failure(&request).await;

    assert_eq!(error.code, Code::NetFileChanged);
    assert!(error.params["path"].ends_with("a.bin"), "{error}");
    assert!((next(&mut received).await as u64) < whole);
}

/// EdgeGrid ne signe que le début du corps : le reste peut changer sans que la signature soit fausse.
#[tokio::test]
async fn only_the_signed_part_of_a_file_is_controlled() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a");
    let file = |content: &str| {
        std::fs::write(&path, content).unwrap();
        Body::File(crate::request::FileRef {
            path: path.clone(),
            size: content.len() as u64,
        })
    };
    for (before, after, max, is_same) in [
        ("0123456789", "0123456789", 100, true),
        ("0123456789", "0123456xxx", 7, true),
        ("0123456789", "x123456789", 7, false),
        ("0123456789", "012345678x", 10, false),
        ("0123456789", "012345678x", 9, true),
    ] {
        let (hash, check) = upload::Check::of(&file(before), &SHA256, max)
            .await
            .unwrap();
        let signed = &before.as_bytes()[..before.len().min(max as usize)];
        assert_eq!(hash.as_ref(), digest(&SHA256, signed).as_ref());

        let upload = Upload::open(&file(after))
            .await
            .unwrap()
            .checked(Some(check));

        let read = http_body_util::BodyExt::collect(upload).await;
        assert_eq!(read.is_ok(), is_same, "{before} {after} {max}");
    }
}

/// HTTP/2 : `Host` devient `:authority`, et les noms d'en-têtes passent en minuscules.
#[tokio::test]
async fn an_http2_server_verifies_the_same_signature() {
    let bench = Bench::new();
    let identity = bench.authority.identity(&["h2.test"]);
    let response = http::Response::new(b"ok".to_vec());
    let (port, mut received) = negotiating(acceptor(identity, &["h2"], None), response).await;
    let folder = tempfile::tempdir().unwrap();
    let body = json!({"type": "json", "data": "{\"nom\": \"été\"}"});
    // Annoncé à HTTP/1.1, retiré en HTTP/2 : la signature ne doit pas en dépendre.
    let http = json!({"method": "POST", "url": format!("https://h2.test:{port}{URL}"), "auth": aws("execute-api"), "body": body,
                      "headers": [{"name": "Connection", "value": "keep-alive"}, {"name": "TE", "value": "gzip"}]});

    let exchange = bench
        .send(&signed(http, json!({}), folder.path()))
        .await
        .unwrap();

    assert_eq!(exchange.response.head.version, "HTTP/2");
    let (parts, body) = next(&mut received).await;
    let headers = parts.headers.iter();
    let headers = headers.map(|(name, value)| {
        let value = String::from_utf8(value.as_bytes().to_vec()).unwrap();
        (name.to_string(), value)
    });
    let host = (
        "host".to_owned(),
        parts.uri.authority().unwrap().to_string(),
    );
    let received = Received {
        method: parts.method.to_string(),
        target: parts.uri.path_and_query().unwrap().to_string(),
        headers: headers.chain([host]).collect(),
        hash: hexed(digest(&SHA256, &body).as_ref()),
        body,
    };
    assert_eq!(received.verify(), "en-tête");
}

/// Une étape signée ne ressemble jamais à la précédente : la boucle se reconnaît quand même.
#[tokio::test]
async fn a_signed_redirect_loop_is_seen() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    for auth in [aws("sqs"), oauth1("query")] {
        let (port, mut received) = replying(redirect_to(302, "/x")).await;
        let http =
            json!({"method": "GET", "url": format!("http://127.0.0.1:{port}/x"), "auth": auth});
        let error = bench.failure(&signed(http, json!({}), folder.path())).await;
        assert_eq!(error.code, Code::NetRedirectLoop);
        next(&mut received).await;
        assert!(received.try_recv().is_err());
    }
}

/// Les cookies du bocal s'ajoutent après coup : ils ne sont pas signés, et ne faussent rien.
#[tokio::test]
async fn cookies_of_the_jar_leave_the_signature_valid() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let (port, mut received) = replying(OK).await;
    let url = format!("http://127.0.0.1:{port}/x");
    let jar = Jar::default();
    jar.receive(&url::Url::parse(&url).unwrap(), b"s=1");
    let http = json!({"method": "GET", "url": url, "auth": aws("sqs")});

    let (result, _) = bench
        .observe_with(&signed(http, json!({}), folder.path()), Some(&jar))
        .await;

    result.unwrap();
    let received = Received::parse(&next(&mut received).await);
    assert_eq!(
        (received.header("cookie"), received.verify()),
        (Some("s=1"), "en-tête")
    );
}
