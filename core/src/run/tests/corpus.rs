//! Collections de `fixtures/` : chaque requête se prépare, et part comme de Bruno 4.4.0.
//!
//! `fixtures/octets/` : requêtes (`cas*.json`) et octets que `bru` 4.4.0 a réellement envoyés (`releve*.json`,
//! `releve3.json` pour les fichiers de `fixtures/collections`, `releve4.json` pour les demandes de jeton et les
//! cookies). Comparés aux octets reçus de [`Prepared::authorize`] et de [`Prepared::send`].

use super::*;
use std::fs;
use std::net::TcpStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use url::Url;

pub(super) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures")
}

fn yaml(path: &Path) -> Option<Value> {
    Some(crate::yaml::parse(&fs::read_to_string(path).ok()?).unwrap())
}

/// Fichiers d'une collection du corpus, sans coffre.
pub(super) struct Files(pub PathBuf);

impl Source for Files {
    fn document(&self, path: &RelPath) -> Result<Option<Value>> {
        Ok(yaml(&self.0.join(path.as_str())))
    }

    fn secret(&self, _: &str, _: &str) -> Result<Option<Secret>> {
        Ok(None)
    }
}

/// Chemin de chaque requête HTTP d'une collection, et son contenu.
fn requests(root: &Path) -> Vec<(RelPath, Value)> {
    let mut found = Vec::new();
    let mut folders = vec![RelPath::default()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(folder.as_str())).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let path = folder.join(&name).unwrap();
            let file = root.join(path.as_str());
            if file.is_dir() && name != "environments" {
                folders.push(path);
            } else if name.ends_with(".yml") {
                let request = yaml(&file).unwrap();
                if request["info"]["type"] == "http" {
                    found.push((path, request));
                }
            }
        }
    }
    found
}

const COLLECTIONS: [&str; 4] = ["boutique", "minimale", "protocoles", "serialiseur"];

/// Seul refus : une clé privée que le corpus ne fournit pas.
#[test]
fn every_request_of_the_corpus_is_prepared_or_says_why() {
    let mut count = 0;
    for collection in COLLECTIONS {
        let source = Files(fixtures().join("collections").join(collection));
        let environments = fs::read_dir(source.0.join("environments"));
        let names = environments.into_iter().flatten().map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            Some(rel(&format!("environments/{name}")))
        });
        for environment in names.chain([None]) {
            for (path, request) in requests(&source.0) {
                let target = Target {
                    path: Some(&path),
                    request: &request,
                    environment: environment.as_ref(),
                };
                let mut context = Context::load(&source, &target).unwrap();
                // Aucune clé n'entre dans le dépôt : le certificat que `boutique` cite n'existe pas.
                context.collection.config.client_certificates.clear();
                context.variables();
                match context.prepare(&defaults(&source.0)) {
                    Ok(prepared) => assert!(!prepared.resolved.headers.is_empty()),
                    Err(error) => {
                        assert_eq!(error.code, Code::RequestFileMissing, "{path} : {error}");
                        assert_eq!(path.name(), "OAuth 1 par clé RSA.yml");
                    }
                }
                count += 1;
            }
        }
    }
    assert!(count > 200, "{count} requêtes préparées");
}

/// Ce qu'une requête a donné : octets de Bruno, un texte par envoi s'il y en a plusieurs, ou refus. `releve3.json` a
/// été pris sans serveur de jetons : `releve4.json` l'emporte.
fn recorded() -> BTreeMap<String, Value> {
    let files = [
        "releve.json",
        "releve2.json",
        "releve3.json",
        "releve4.json",
    ];
    let read = |name| fs::read_to_string(fixtures().join("octets").join(name)).unwrap();
    let records = files.map(|name| serde_json::from_str::<BTreeMap<_, _>>(&read(name)).unwrap());
    records.into_iter().flatten().collect()
}

/// Tête et corps, ce qui varie sans rien changer mis à part.
///
/// Écarts voulus, communs à toutes les requêtes : ordre des en-têtes (chez nous `Host`, puis ceux de
/// l'utilisateur dans l'ordre du fichier) ; `User-Agent`, `Accept-Encoding` (nous lisons aussi `zstd`, pas
/// `compress`) et `Connection`, propres à chaque programme ; limite multipart tirée au hasard, et la longueur
/// qui en dépend.
pub(super) fn sent(raw: &str) -> Vec<String> {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let mut lines = head.split("\r\n");
    let line = lines.next().unwrap().to_owned();
    let headers = lines.map(|line| {
        let (name, value) = line.split_once(':').unwrap();
        (name.to_ascii_lowercase(), value.trim().to_owned())
    });
    let mut headers: Vec<_> = headers.collect();
    let boundary = headers
        .iter()
        .find_map(|(_, value)| Some(value.split_once("boundary=")?.1));
    // L'utilisateur a pu écrire un autre type de corps.
    let first = || Some(body.strip_prefix("--")?.split_once("\r\n")?.0);
    let boundary = boundary.or_else(first).map(str::to_owned);
    let quiet = |name: &str| match name {
        "user-agent" | "accept-encoding" | "connection" => true,
        "content-length" => boundary.is_some(),
        _ => false,
    };
    headers.retain(|(name, _)| !quiet(name));
    headers.sort();
    let headers = headers
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"));
    let body = match body.split_once("&code_verifier=") {
        Some((before, rest)) => {
            let (verifier, after) = rest.split_once('&').unwrap();
            assert_eq!(verifier.len(), 43);
            format!("{before}&code_verifier=VERIFIER&{after}")
        }
        None => body.to_owned(),
    };
    let parts = [line].into_iter().chain(headers).chain([body]);
    let neutral = |text: String| match &boundary {
        Some(boundary) => text.replace(boundary, "LIMITE"),
        None => text,
    };
    parts.map(neutral).collect()
}

/// Lignes propres à Bruno, marquées « - », puis à nous, marquées « + ».
pub(super) fn difference(mut ours: Vec<String>, bruno: Vec<String>) -> Vec<String> {
    let mut lines = Vec::new();
    for line in bruno {
        match ours.iter().position(|one| *one == line) {
            Some(at) => drop(ours.remove(at)),
            None => lines.push(format!("- {line}")),
        }
    }
    lines.extend(ours.iter().map(|line| format!("+ {line}")));
    lines
}

/// Envoie des requêtes à un serveur local.
struct Bench {
    client: Client,
    _responses: TempDir,
    host: String,
    /// Port du retour du navigateur. Celui du corpus, 8990, peut être pris par un autre programme.
    callback: u16,
    received: Receiver<Vec<u8>>,
    /// Réponse entière, par chemin. Les autres chemins répondent `ok`.
    answers: Arc<Mutex<BTreeMap<String, String>>>,
    /// Requêtes qui ne donnent pas ce que Bruno a envoyé, et en quoi.
    differences: BTreeMap<String, Vec<String>>,
    /// Cas que ce système ne peut pas jouer.
    skipped: Vec<String>,
}

impl Bench {
    fn new() -> Self {
        let answers = Arc::new(Mutex::new(BTreeMap::<String, String>::new()));
        let (port, received) = serve({
            let answers = answers.clone();
            move |request| {
                let line = String::from_utf8_lossy(request);
                let path = line.split([' ', '?']).nth(1).unwrap();
                let answer = answers.lock().unwrap().get(path).cloned();
                answer.map_or_else(|| ok(request), String::into_bytes)
            }
        });
        let (client, responses) = client();
        Self {
            client,
            _responses: responses,
            host: format!("127.0.0.1:{port}"),
            callback: closed_port(),
            received,
            answers,
            differences: BTreeMap::new(),
            skipped: Vec::new(),
        }
    }

    /// Répond ainsi à une demande de jeton, puis à ces chemins, et seulement à eux.
    fn answer(&self, token: &Value, others: &Value) {
        let others = others.as_object().into_iter().flatten();
        let others = others.map(|(path, answer)| (path.as_str(), answer));
        let answers = [("/jeton", token)].into_iter().chain(others);
        let text = |(path, answer): (&str, &Value)| (path.into(), answer.as_str().unwrap().into());
        *self.answers.lock().unwrap() = answers.map(text).collect();
    }

    /// Requêtes que le serveur a reçues, un caractère par octet comme dans le relevé, et notre refus.
    async fn send(&self, context: &Context, root: &TempDir) -> (Vec<Vec<String>>, Option<String>) {
        let refusal = self.exchange(context, root).await.err();
        let callback = format!("%3A{}%2F", self.callback);
        let received = self.received.try_iter().map(|bytes| {
            let text: String = bytes.into_iter().map(char::from).collect();
            sent(
                &text
                    .replace(&self.host, "HOTE")
                    .replace(&callback, "%3A8990%2F"),
            )
        });
        let refusal = refusal.map(|error| format!("+ refusée : {}", error.code.as_str()));
        (received.collect(), refusal)
    }

    async fn exchange(&self, context: &Context, root: &TempDir) -> Result<()> {
        let mut prepared = context.prepare(&defaults(root.path()))?;
        let quiet = |_| {};
        prepared
            .authorize(&self.client, None, &agree, &quiet)
            .await?;
        let jar = Jar::default();
        prepared.send(&self.client, Some(&jar), &quiet).await?;
        Ok(())
    }

    async fn compare(&mut self, name: &str, context: &Context, root: &TempDir, bruno: &Value) {
        // Adresse écrite dans la requête, où rien n'écoutait : le relevé ne dit rien.
        if bruno.to_string().contains("ECONNREFUSED") {
            return;
        }
        let (ours, refusal) = self.send(context, root).await;
        let mut bruno: Vec<_> = match bruno {
            Value::String(raw) => vec![sent(raw)],
            Value::Array(all) => all.iter().map(|raw| sent(raw.as_str().unwrap())).collect(),
            _ if refusal.is_some() => return,
            _ => vec![vec!["refusée".to_owned()]],
        };
        if refusal.is_some() {
            // Ce que Bruno envoie quand même n'apprend rien de plus.
            bruno.truncate(ours.len());
        }
        // Une requête en plus vient avant les autres : c'est la demande de jeton.
        let count = ours.len().max(bruno.len());
        let padded = |list: Vec<Vec<String>>| {
            std::iter::repeat_n(Vec::new(), count - list.len()).chain(list)
        };
        let pairs = padded(ours).zip(padded(bruno));
        let lines = pairs.flat_map(|(ours, bruno)| difference(ours, bruno));
        let lines: Vec<_> = lines.chain(refusal).collect();
        if !lines.is_empty() {
            self.differences.insert(name.to_owned(), lines);
        }
    }

    /// Les écarts doivent être exactement ceux de `ecarts.json`, qui les range par raison.
    fn assert_differences(&self, kind: &str) {
        type Reasons = BTreeMap<String, BTreeMap<String, Vec<String>>>;
        let known: BTreeMap<String, Reasons> =
            serde_json::from_str(include_str!("ecarts.json")).unwrap();
        let known: BTreeMap<_, _> = known[kind].values().flatten().collect();
        let found: BTreeMap<_, _> = self.differences.iter().collect();
        let mut wrong = BTreeMap::new();
        for name in known.keys().chain(found.keys()) {
            if !self.skipped.contains(name) && known.get(name) != found.get(name) {
                wrong.insert(name, found.get(name));
            }
        }
        let shown = serde_json::to_string_pretty(&wrong).unwrap();
        assert!(wrong.is_empty(), "{shown}");
    }
}

/// Navigateur et serveur d'autorisation réunis : l'accord est donné, et son retour part aussitôt.
fn agree(url: &Url) -> Result<()> {
    let asked: BTreeMap<_, _> = url.query_pairs().into_owned().collect();
    let back = Url::parse(&asked["redirect_uri"]).unwrap();
    let (path, state) = (back.path(), &asked["state"]);
    let request = if asked["response_type"] == "code" {
        format!("GET {path}?code=code-1&state={state} HTTP/1.1\r\nHost: x\r\n\r\n")
    } else {
        let body = format!("access_token=acces-1&state={state}");
        let length = body.len();
        format!("POST {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n\r\n{body}")
    };
    let mut stream = TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
    std::thread::spawn(move || {
        stream.write_all(request.as_bytes()).unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
    });
    Ok(())
}

/// Dossier `fichiers`, avec le contenu qu'il avait pendant le relevé.
fn attachments(names: &[&str]) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("fichiers");
    fs::create_dir(&folder).unwrap();
    for name in names {
        fs::write(folder.join(name), "XX").unwrap();
    }
    root
}

#[tokio::test]
async fn the_files_of_the_corpus_are_sent_as_bruno_sends_them() {
    let (mut bench, recorded) = (Bench::new(), recorded());
    bench.answer(&later_cases(&bench.host)["jeton"], &Value::Null);
    let root = attachments(&["pixel.png", "notice.txt"]);
    let mut count = 0;
    for collection in COLLECTIONS {
        let source = Files(fixtures().join("collections").join(collection));
        for (path, mut request) in requests(&source.0) {
            // À comparer avec l'heure et le nonce que Bruno a pris : voir `signed`.
            if signed::SIGNED.contains(&path.name()) {
                continue;
            }
            if let Some(callback) = request.pointer_mut("/http/auth/callbackUrl") {
                *callback = format!("http://127.0.0.1:{}/retour", bench.callback).into();
            }
            let target = Target {
                path: Some(&path),
                request: &request,
                environment: None,
            };
            let mut context = Context::load(&source, &target).unwrap();
            // Le relevé donne à chaque variable citée la valeur `v-<nom>`, même déclarée.
            let mut names: Vec<_> = context
                .variables()
                .into_iter()
                .map(|one| one.name)
                .collect();
            let cited = context.prepare(&defaults(root.path()));
            let missing = cited.iter().flat_map(|one| &one.resolved.missing);
            names.extend(missing.map(|one| one.name.clone()));
            for name in names {
                context.define(&name, &format!("v-{name}"));
            }
            for name in ["host", "sso"] {
                context.define(name, &format!("http://{}", bench.host));
            }
            let name = path.name();
            let bruno = &recorded[&format!("corpus {name}")];
            bench.compare(name, &context, &root, bruno).await;
            count += 1;
        }
    }
    assert_eq!(count, 59 - signed::SIGNED.len());
    bench.assert_differences("corpus");
}

/// Même chose pour les cas de `fixtures/octets/`. Les tests de `request` disent pourquoi pour chacun.
#[tokio::test]
async fn delicate_requests_are_sent_as_bruno_sends_them() {
    let (mut bench, recorded) = (Bench::new(), recorded());
    for file in ["cas.json", "cas2.json"] {
        let cases = fs::read_to_string(fixtures().join("octets").join(file)).unwrap();
        let cases: Vec<Value> = serde_json::from_str(&cases.replace("HOTE", &bench.host)).unwrap();
        for case in cases {
            let files = case["fichiers"].as_array().into_iter().flatten();
            let files: Vec<_> = files.map(|name| name.as_str().unwrap()).collect();
            // Windows n'accepte pas ce nom de fichier.
            let name = case["nom"].as_str().unwrap();
            if cfg!(windows) && files.iter().any(|name| name.contains('"')) {
                bench.skipped.push(name.to_owned());
                continue;
            }
            let root = attachments(&files);
            let context = case_context(&case, &bench.host);
            bench.compare(name, &context, &root, &recorded[name]).await;
        }
    }
    bench.assert_differences("delicats");
}

/// Demandes de jeton et cookies : tout ce qu'un même serveur a reçu, dans l'ordre.
#[tokio::test]
async fn tokens_and_cookies_are_sent_as_bruno_sends_them() {
    let (mut bench, recorded) = (Bench::new(), recorded());
    let root = attachments(&[]);
    let later = later_cases(&bench.host);
    for case in later["cas"].as_array().unwrap() {
        bench.answer(&later["jeton"], &case["reponses"]);
        let context = case_context(case, &bench.host);
        let name = case["nom"].as_str().unwrap();
        bench.compare(name, &context, &root, &recorded[name]).await;
    }
    bench.assert_differences("jetons et cookies");
}

/// `cas4.json` : `jeton`, réponse à une demande de jeton, et `cas`.
fn later_cases(host: &str) -> Value {
    let cases = fs::read_to_string(fixtures().join("octets/cas4.json")).unwrap();
    serde_json::from_str(&cases.replace("HOTE", host)).unwrap()
}

/// Les fichiers que `releve.mjs` écrit pour ce cas.
fn case_context(case: &Value, host: &str) -> Context {
    let mut http = case["http"].clone();
    let settings = http.as_object_mut().unwrap().remove("settings");
    let mut request = json!({"info": {"name": "r", "type": "http"}, "http": http});
    if let Some(settings) = settings {
        request["settings"] = settings;
    }
    let mut source = Memory::default();
    if case["collection"].is_object() {
        source = source.file("opencollection.yml", case["collection"].clone());
    }
    let mut path = String::new();
    for (rank, folder) in case["dossiers"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        path += &format!("d{rank}/");
        if folder.is_object() {
            source = source.file(&format!("{path}folder.yml"), folder.clone());
        }
    }
    let variables = case["vars"].as_object().into_iter().flatten();
    let variables: Vec<_> = variables
        .map(|(name, value)| plain(name, value.as_str().unwrap()))
        .collect();
    let source = source.file("environments/e.yml", environment(&variables));
    let mut context = source.load(&format!("{path}r.yml"), "e", &request);
    context.define("base", &format!("http://{host}"));
    context.define("hote", host);
    context
}
