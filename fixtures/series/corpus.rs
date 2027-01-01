//! Corpus de l'exécution en série, joué par la commande et par l'application : même serveur, mêmes scénarios, même bilan attendu.
//!
//! Chaque programme d'essai l'inclut par `#[path]`. Il n'emploie que la bibliothèque standard et `serde_json`, qu'ils ont tous.

use serde_json::{Map, Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

/// Adresse écrite dans l'environnement `Essai`, que [`install`] remplace.
const PLACEHOLDER: &str = "http://serveur";

pub fn folder() -> PathBuf {
    let up = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    let mut folders = up.map(|folder| folder.join("fixtures/series"));
    folders.find(|folder| folder.is_dir()).unwrap()
}

/// Un des fichiers JSON du corpus.
pub fn read(name: &str) -> Value {
    serde_json::from_slice(&fs::read(folder().join(name)).unwrap()).unwrap()
}

/// Copie la collection dans `to`, réglée sur ce serveur.
pub fn install(to: &Path, address: &str) {
    copy(&folder().join("collection"), to);
    let environment = to.join("environments/Essai.yml");
    let text = fs::read_to_string(&environment).unwrap();
    assert!(text.contains(PLACEHOLDER));
    fs::write(environment, text.replace(PLACEHOLDER, address)).unwrap();
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let from = entry.unwrap().path();
        let to = to.join(from.file_name().unwrap());
        match from.is_dir() {
            true => copy(&from, &to),
            false => drop(fs::copy(from, to).unwrap()),
        }
    }
}

/// Sert la table de `serveur.json` jusqu'à la fin du programme, et rend son adresse. Première route dont l'adresse est la bonne et dont tous
/// les textes de `contains` sont dans la requête ; aucune : 404.
pub fn serve() -> String {
    let routes = read("serveur.json");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let routes = routes.clone();
            std::thread::spawn(move || answer(stream, &routes));
        }
    });
    address
}

/// Une requête par connexion. Un client qui coupe en route est un cas normal.
fn answer(mut stream: TcpStream, routes: &Value) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut request = String::new();
    while !request.ends_with("\r\n\r\n") {
        (reader.read_line(&mut request).ok()? > 0).then_some(())?;
    }
    let length = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let is_length = name.eq_ignore_ascii_case("content-length");
        is_length.then(|| value.trim().parse().unwrap())
    });
    let mut body = vec![0; length.unwrap_or_default()];
    reader.read_exact(&mut body).ok()?;
    request.push_str(&String::from_utf8_lossy(&body));

    let fits = |route: &&Value| {
        let start = format!("{} HTTP/1.1\r\n", route["request"].as_str().unwrap());
        let mut parts = route["contains"].as_array().into_iter().flatten();
        request.starts_with(&start) && parts.all(|part| request.contains(part.as_str().unwrap()))
    };
    let route = routes.as_array().unwrap().iter().find(fits);
    let route = route.cloned().unwrap_or_else(|| json!({ "status": 404 }));
    let headers = route["headers"].as_array().into_iter().flatten();
    let headers = headers.map(|header| format!("{}\r\n", header.as_str().unwrap()));
    let body = route["body"].as_str().unwrap_or_default();
    let answer = format!(
        "HTTP/1.1 {} X\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        route["status"],
        headers.collect::<String>(),
        body.len()
    );
    stream.write_all(answer.as_bytes()).ok()
}

/// Ce que `scenarios.json` attend d'un bilan, tel que `series::report::json` l'écrit : ni durée, ni taille, ni texte d'erreur.
pub fn reduced(report: &Value) -> Value {
    let entries = report["entries"].as_array().unwrap().iter().map(|entry| {
        let checks = entry["checks"].as_array().unwrap().iter();
        let checks = checks.map(|check| {
            let name = check["name"].as_str().unwrap().to_owned();
            (name, check["failure"].is_null().into())
        });
        let checks: Map<_, _> = checks.collect();
        json!([
            entry["path"],
            entry["iteration"],
            entry["outcome"],
            entry["status"],
            checks
        ])
    });
    json!({
        "success": report["success"], "unchecked": report["unchecked"], "stop": report["stop"]["reason"],
        "entries": entries.collect::<Value>(),
    })
}
