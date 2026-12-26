//! Serveurs des parcours joués dans la vraie application (`app/scripts/essai-envoyer`, `essai-envoyer.ps1`) : les mêmes sous Linux et
//! sous Windows, sans rien à y installer. `essai-reponse.ps1` n'en prend que le coffre.

use super::servers::*;
use crate::secrets::own;
use iamapi_core::vault::{Secret, Vault};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::{env, fs, thread};

/// Écrit les ports dans `$IAMAPI_ESSAI/ports`, puis chaque requête reçue dans `recu/0001`, à l'octet près, jusqu'à ce que `fin`
/// apparaisse.
#[test]
#[ignore = "lancé par les parcours de la vraie application"]
fn serves_the_trials_of_the_application() {
    let folder = PathBuf::from(env::var_os("IAMAPI_ESSAI").unwrap());
    fs::create_dir_all(folder.join("recu")).unwrap();
    if let Some(data) = env::var_os("IAMAPI_ESSAI_COFFRE") {
        lock_vault(Path::new(&data));
    }
    let count = Arc::new(AtomicUsize::new(1));
    let plain = Server::new(route);
    let secure = distrusted(|_| ok("Content-Type: text/plain\r\n", "certificat accepté"));
    let silent = mute();
    let ports = [("http", &plain), ("tls", &secure), ("muet", &silent)];
    let ports = ports.map(|(name, server)| format!("{name}={}\n", server.port));
    // D'un coup : le parcours le lit dès qu'il existe.
    fs::write(folder.join("ports.tmp"), ports.concat()).unwrap();
    fs::rename(folder.join("ports.tmp"), folder.join("ports")).unwrap();
    for server in [plain, secure] {
        let (folder, count) = (folder.clone(), Arc::clone(&count));
        thread::spawn(move || {
            while let Some(request) = server.bytes() {
                let rank = count.fetch_add(1, Ordering::SeqCst);
                record(&folder, rank, &request);
            }
        });
    }
    while !folder.join("fin").exists() {
        thread::sleep(Duration::from_millis(100));
    }
}

/// Rend actif et protégé l'environnement des parcours, dans la base que `$IAMAPI_ESSAI_BASE` désigne. Application fermée.
#[test]
#[ignore = "lancé par les parcours de la vraie application"]
fn protects_the_environment_of_the_trials() {
    let base = rusqlite::Connection::open(env::var_os("IAMAPI_ESSAI_BASE").unwrap()).unwrap();
    let choose = "UPDATE collection SET choices = json_set(choices, '$.environment', ?1, '$.protected', json_array(?1))";
    let chosen = base.execute(choose, ["environments/Prod.yml"]).unwrap();
    assert_eq!(chosen, 1, "une seule collection");
}

/// Coffre protégé par une phrase de passe, créé d'avance : sous Windows, le trousseau du système répond toujours, et ces parcours ne
/// doivent rien y laisser.
fn lock_vault(data: &Path) {
    let phrase = Secret::new("une phrase de passe");
    let mut vault = Vault::open_with_passphrase(&data.join("coffre.bin"), phrase).unwrap();
    let owner = own(&mut vault, data).unwrap();
    vault
        .set(&owner, "essai", "essai", Secret::new("x"))
        .unwrap();
}

fn record(folder: &Path, rank: usize, request: &[u8]) {
    let name = folder.join("recu").join(format!("{rank:04}"));
    let temporary = folder.join("recu.tmp");
    fs::write(&temporary, request).unwrap();
    fs::rename(temporary, name).unwrap();
}

fn route(request: &str) -> Reply {
    let target = request.split(' ').nth(1).unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match path {
        "/bonjour" => ok(
            "Content-Type: text/plain\r\nSet-Cookie: session=cookie-du-serveur; Path=/\r\n",
            "bonjour",
        ),
        "/renvoi" => found(302, "/arrivee", ""),
        "/attente" => Reply::Stalled(String::new()),
        "/moitie" => Reply::Stalled(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 1000\r\n\r\nmoitié"
                .to_owned(),
        ),
        // Un vrai serveur montrerait sa page de connexion ; celui-ci accepte aussitôt.
        "/accord" => {
            let field = |name: &str| {
                let mut fields = url::form_urlencoded::parse(query.as_bytes());
                fields.find(|(own, _)| own == name).unwrap().1.into_owned()
            };
            let state: String =
                url::form_urlencoded::byte_serialize(field("state").as_bytes()).collect();
            found(
                302,
                &format!("{}?code=c0de&state={state}", field("redirect_uri")),
                "",
            )
        }
        "/jeton" => json(
            "{\"access_token\":\"jeton-du-serveur\",\"token_type\":\"Bearer\",\"expires_in\":3600}",
        ),
        // Répète tout ce qu'il a reçu, secrets compris. Ici, l'un d'eux dans un en-tête aussi.
        "/echo" => {
            let key = request
                .lines()
                .find_map(|line| line.strip_prefix("X-Cle: "));
            ok(
                &format!(
                    "Content-Type: application/json\r\nX-Echo: {}\r\n",
                    key.unwrap_or_default()
                ),
                &serde_json::json!({ "recu": request }).to_string(),
            )
        }
        _ => json(&serde_json::json!({ "recu": request }).to_string()),
    }
}
