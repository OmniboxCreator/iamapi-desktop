//! Contre de vrais serveurs HashiCorp Vault et OpenBao, que prépare `scripts/coffres-reels essayer` : ces essais n'ont lieu que là,
//! et y échouent si le serveur manque.

use super::*;
use iamapi_core::external::{Access, Account, Allowed, Login, Reader, Server, Service, Wanted};
use iamapi_core::model::SecretProvider;
use iamapi_core::net::{Authority, Client, ClientOptions};
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::vault::Secret;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};

fn given(name: &str) -> String {
    let name = format!("COFFRE_{name}");
    std::env::var(&name)
        .unwrap_or_else(|_| panic!("{name} absent : lancer scripts/coffres-reels essayer"))
}

struct Station {
    reader: Reader,
    client: Client,
    defaults: Defaults,
    account: Account,
    credential: Secret,
    runtime: Runtime,
    _folder: tempfile::TempDir,
}

impl Station {
    fn new(address: &str, login: Login, credential: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut options = ClientOptions::new(folder.path());
        options.authority = Some(Authority {
            file: given("AUTORITE").into(),
            replaces_system: false,
        });
        let server = Server {
            address: address.to_owned(),
            nodes: Vec::new(),
            namespace: None,
            login,
        };
        Self {
            reader: Reader::default(),
            client: Client::new(options).unwrap(),
            defaults: Defaults {
                root: "collection".into(),
                allowed_files: Vec::new(),
                allowed_certificates: Vec::new(),
                allowed_sessions: Vec::new(),
                timeout: None,
                follow_redirects: true,
                max_redirects: 5,
                verify_tls: true,
                proxy: Proxy::Off,
            },
            account: Account {
                name: "atelier".to_owned(),
                service: Service::Vault(server),
            },
            credential: Secret::new(credential),
            runtime: Builder::new_current_thread().enable_all().build().unwrap(),
            _folder: folder,
        }
    }

    fn server(&mut self) -> &mut Server {
        let Service::Vault(server) = &mut self.account.service else {
            panic!();
        };
        server
    }

    fn read(&self, location: &str) -> std::result::Result<String, String> {
        let wanted = Wanted {
            name: "paiement".to_owned(),
            environment: "Production".to_owned(),
            provider: Some(SecretProvider::HashicorpVaultServer),
            location: location.to_owned(),
        };
        let allowed = Allowed {
            account: "atelier".to_owned(),
            environment: None,
        };
        let access = Access {
            client: &self.client,
            defaults: &self.defaults,
            accounts: &[(self.account.clone(), Some(self.credential.clone()))],
            allowed: &[allowed],
        };
        let read = self.runtime.block_on(self.reader.read(&access, &[wanted]));
        let read = read.into_iter().next().unwrap();
        read.map(|secret| secret.expose().to_owned())
            .map_err(|error| error.to_string())
    }
}

fn app_role() -> Login {
    Login::AppRole {
        mount: None,
        role_id: given("ROLE"),
    }
}

fn ada() -> Login {
    Login::UserPass {
        mount: None,
        username: "ada".to_owned(),
    }
}

const KV2: &str = r#"{"cle":"valeur-2","port":"5432"}"#;
const KV1: &str = r#"{"cle":"valeur-1"}"#;

fn value(of_key: &str) -> std::result::Result<String, String> {
    Ok(format!(r#"{{"cle":"{of_key}"}}"#))
}

fn failed(code: &str) -> std::result::Result<String, String> {
    Err(format!("external.{code}"))
}

#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn a_token_reads_what_its_policy_allows() {
    let address = given("ADRESSE");
    let root = Station::new(&address, Login::Token, "racine");
    for (location, expected) in [
        ("secret/data/boutique", Ok(KV2.to_owned())),
        ("secret/boutique", Ok(KV2.to_owned())),
        ("kv1/boutique", Ok(KV1.to_owned())),
        ("equipe/kv/data/boutique", value("valeur-3")),
        ("equipe/kv/boutique", value("valeur-3")),
        ("/secret/data/boutique", Ok(KV2.to_owned())),
        ("secret/data/versions", value("valeur-v2")),
        ("secret/data/versions?version=1", value("valeur-v1")),
        ("secret/versions?version=1", value("valeur-v1")),
        ("secret/data/avec espace", value("valeur-espacee")),
        ("secret/data/avec%20espace", value("valeur-espacee")),
        ("secret/data/app/data/config", value("valeur-segment")),
        ("secret/app/data/config", value("valeur-segment")),
        ("bail/boutique", value("valeur-bail")),
        (
            "kv1/avec-data",
            Ok(r#"{"autre":"a","data":{"cle":"valeur-dedans"}}"#.to_owned()),
        ),
        ("secret/data/absent", failed("missing")),
        ("secret/data/efface", failed("missing")),
        ("nulle/part", failed("missing")),
        ("transit/export/encryption-key/k", failed("engine")),
        ("auth/token/lookup-self", failed("engine")),
        ("%61uth/token/lookup-self", failed("engine")),
    ] {
        assert_eq!(root.read(location), expected, "{location}");
    }
    let unknown = Station::new(&address, Login::Token, "faux");
    assert_eq!(unknown.read("secret/data/boutique"), failed("token"));
}

/// Sans la politique par défaut, le second ne peut pas se lire lui-même.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn a_token_with_few_rights_is_enough() {
    let address = given("ADRESSE");
    for token in ["LIMITE", "STRICT"] {
        let limited = Station::new(&address, Login::Token, &given(token));
        assert_eq!(
            limited.read("secret/data/boutique"),
            Ok(KV2.to_owned()),
            "{token}"
        );
        assert_eq!(
            limited.read("secret/boutique"),
            Ok(KV2.to_owned()),
            "{token}"
        );
        assert_eq!(limited.read("kv1/boutique"), Ok(KV1.to_owned()), "{token}");
        assert_eq!(
            limited.read("secret/data/nombres"),
            failed("denied"),
            "{token}"
        );
    }
}

/// Le jeton d'AppRole vit 3 s sur ce serveur, 6 au plus.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn a_session_that_expires_during_use_is_opened_again() {
    let address = given("ADRESSE");
    let station = Station::new(&address, app_role(), &given("SECRET"));
    assert_eq!(station.read("secret/data/boutique"), Ok(KV2.to_owned()));
    // À la moitié de sa vie, il est renouvelé ; passé sa fin, redemandé. Jamais lu, chaque chemin est un vrai appel.
    for (wait, location, expected) in [
        (2, "kv1/boutique", Ok(KV1.to_owned())),
        (2, "secret/boutique", Ok(KV2.to_owned())),
        (7, "secret/data/nombres", failed("denied")),
    ] {
        std::thread::sleep(Duration::from_secs(wait));
        assert_eq!(station.read(location), expected, "{location}");
    }
    let refused = Station::new(&address, app_role(), "faux");
    assert_eq!(refused.read("secret/data/boutique"), failed("login"));

    let station = Station::new(&address, ada(), "mdp");
    assert_eq!(station.read("secret/data/boutique"), Ok(KV2.to_owned()));
    let refused = Station::new(&address, ada(), "faux");
    assert_eq!(refused.read("secret/data/boutique"), failed("login"));
}

/// OpenBao seul : Vault réserve les espaces de noms à sa version payante.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn a_namespace_has_its_own_secrets() {
    let namespace = given("ESPACE");
    if namespace.is_empty() {
        println!("ce serveur n'a pas d'espaces de noms");
        return;
    }
    let mut station = Station::new(&given("ADRESSE"), Login::Token, "racine");
    station.server().namespace = Some(namespace.clone());
    let own = value("valeur-espace");
    assert_eq!(station.read("secret/data/boutique"), own);
    assert_eq!(station.read("secret/boutique"), own);
    station.server().namespace = None;
    assert_eq!(
        station.read(&format!("{namespace}/secret/data/boutique")),
        own
    );
    assert_eq!(station.read(&format!("{namespace}/secret/boutique")), own);
    assert_eq!(
        station.read(&format!("{namespace}/kv1/boutique")),
        value("valeur-espace-1")
    );
    // Le serveur ne dit pas à ces jetons limités quel moteur y répond.
    for token in ["racine", &given("LIMITE"), &given("STRICT")] {
        let station = Station::new(&given("ADRESSE"), Login::Token, token);
        for location in ["auth/token/lookup-self", "sys/internal/ui/mounts"] {
            let read = station.read(&format!("{namespace}/{location}"));
            assert!(
                [failed("engine"), failed("denied")].contains(&read),
                "{location} : {read:?}"
            );
        }
    }
}

/// Réponse JSON de ce serveur au jeton racine.
fn asked(path: &str, body: &str) -> serde_json::Value {
    let done = std::process::Command::new("curl")
        .args(["-s", "-H", "X-Vault-Token: racine", "-d", body])
        .arg(format!("{}/v1/{path}", given("ADRESSE")))
        .output();
    serde_json::from_slice(&done.unwrap().stdout).unwrap()
}

/// Son premier emploi tombe dans sa dernière seconde : le serveur dit `ttl: 0`, comme pour un jeton sans fin.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn a_token_in_its_last_second_is_renewed() {
    let body = r#"{"policies":["lecture"],"ttl":"4s"}"#;
    let created = asked("auth/token/create", body);
    let token = created["auth"]["client_token"].as_str().unwrap();
    let station = Station::new(&given("ADRESSE"), Login::Token, token);
    std::thread::sleep(Duration::from_millis(3400));
    for (location, expected) in [
        ("secret/data/boutique", Ok(KV2.to_owned())),
        ("kv1/boutique", Ok(KV1.to_owned())),
        ("secret/boutique", Ok(KV2.to_owned())),
    ] {
        assert_eq!(station.read(location), expected, "{location}");
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Fichier d'une équipe venue de Bruno : variable dans le chemin, clés et ligne à points, version fixée.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn the_command_reads_a_file_written_for_bruno() {
    let bench = collection();
    settle(&bench, &given("ADRESSE"), &fake_op(&bench, &[]));
    bench.station_secret("external/atelier", "token", &given("LIMITE"));
    let (port, received) = serve(ok);
    let rows = [
        ("spring", "/secret/data/{{dossier}}"),
        ("db.prod", "secret/data/boutique"),
    ];
    let rows = rows.map(|(name, path)| format!("    - name: {name}\n      path: \"{path}\"\n"));
    bench.write(
        "environments/Production.yml",
        &format!(
            "variables:\n  - name: dossier\n    value: boutique\nexternalSecrets:\n  type: hashicorp-vault-server\n  variables:\n{}",
            rows.concat()
        ),
    );
    let run = |cited: &str| {
        let url = format!("http://127.0.0.1:{port}/{cited}");
        bench.request("r.yml", "GET", &url, "");
        bench.with_passphrase(&[&ARGS[..], &["--allow-vault", "atelier"]].concat())
    };
    let shown = run("{{spring.cle}}/{{db.prod.port}}/{{$secrets.db.prod.cle}}");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let line = "GET /valeur-2/5432/valeur-2 HTTP/1.1\r\n";
    assert!(requests(&received)[0].starts_with(line));

    // `points` n'est lisible que par le jeton racine.
    bench.station_secret("external/atelier", "token", "racine");
    let environment = bench.read("environments/Production.yml");
    bench.write(
        "environments/Production.yml",
        &environment.replace("value: boutique", "value: points"),
    );
    let shown =
        run("{{spring.api.key}}/{{spring.spring.datasource.password}}/{{spring.spring.profil}}");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let line = "GET /valeur-point/valeur-spring/valeur-profil HTTP/1.1\r\n";
    assert!(requests(&received)[0].starts_with(line));
}

/// Dans l'ordre : TLS, puis la commande, puis la mort du nœud actif, puis le serveur scellé.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn the_command_reads_a_cluster_under_a_private_authority() {
    let (active, standby, token) = (given("ACTIF"), given("ATTENTE"), given("JETON"));
    let own = Ok(r#"{"cle":"valeur-tls"}"#.to_owned());
    for address in [&active, &standby] {
        let station = Station::new(address, Login::Token, &token);
        assert_eq!(station.read("secret/data/boutique"), own, "{address}");
    }

    let bench = collection();
    let program = fake_op(&bench, &[]);
    settle(&bench, &active, &program);
    bench.station_secret("external/atelier", "token", &token);
    let (port, received) = serve(ok);
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{paiement.cle}}}}"),
        "",
    );
    let args = [&ARGS[..], &["--allow-vault", "atelier"]].concat();
    let passphrase = ("IAMAPI_PASSPHRASE", crate::bench::PASSPHRASE);
    let authority = given("AUTORITE");
    let trusted = bench.run_with(&args, &[passphrase, ("SSL_CERT_FILE", &authority)]);
    assert_eq!(trusted.code, 0, "{}", trusted.errors);
    assert!(!trusted.errors.contains("valeur-tls") && !trusted.errors.contains(&token));
    let sent = requests(&received);
    assert!(
        sent[0].starts_with("GET /valeur-tls HTTP/1.1\r\n"),
        "{sent:?}"
    );
    let stranger = bench.run_with(&[&args[..], &["--insecure"]].concat(), &[passphrase]);
    assert_eq!(stranger.code, 1, "{}", stranger.errors);
    assert!(requests(&received).is_empty());

    if !given("ESPACE").is_empty() {
        // OpenBao relaie, ou prend la place du nœud actif, selon l'instant. Sa redirection n'est jouée que par son relevé.
        return;
    }
    let killed = std::process::Command::new("kill")
        .arg(given("PID"))
        .status();
    assert!(killed.unwrap().success());
    std::thread::sleep(Duration::from_secs(1));
    // Une connexion est une écriture : le nœud en attente ne peut que renvoyer vers l'autre.
    let mut station = Station::new(&standby, ada(), "mdp");
    let refused = station.read("secret/data/boutique");
    assert_eq!(refused, failed("redirect"));
    station.server().nodes = vec![active];
    let followed = station.read("secret/data/boutique").unwrap_err();
    assert!(followed.starts_with("net.refused "), "{followed}");
}

/// Lance `r.yml`, qui lit ce champ par le vrai programme `op`.
fn run_true_op(bench: &Bench, field: &str, token: &str) -> crate::bench::Shown {
    let environment = "environments/Commun.yml";
    let written = bench.read(environment);
    let reference = format!("op://atelier commun/{field}");
    bench.write(environment, &written.replace(REFERENCE, &reference));
    bench.station_secret("external/équipe", "token", token);
    // Il range ses réglages dans le dossier de l'utilisateur.
    let home = bench.root();
    let mut command = bench.command(&[&ARGS[..], &["--allow-vault", "équipe"]].concat());
    command.env("HOME", &home).env("XDG_CONFIG_HOME", &home);
    command.env("IAMAPI_PASSPHRASE", crate::bench::PASSPHRASE);
    let shown = crate::bench::Shown::of(command.output().unwrap());
    bench.write(environment, &written);
    shown
}

/// Sans compte 1Password, il lit un faux serveur Connect.
#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn the_true_op_program_gives_its_secret_to_the_command() {
    let bench = collection();
    let (program, address) = (given("OP"), given("CONNECT"));
    let accounts = serde_json::json!([{"name": "équipe", "type": "one-password", "program": program,
        "login": {"method": "connect", "address": address}}]);
    fs::write(bench.data_dir().join(ACCOUNTS), accounts.to_string()).unwrap();
    let (port, received) = serve(ok);
    let url = format!("http://127.0.0.1:{port}/{{{{acces}}}}");
    bench.request("r.yml", "GET", &url, "");

    let shown = run_true_op(&bench, "boutique/password", "jeton-connect");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    shown.hides("S3nt-1Password é");
    let sent = requests(&received);
    let line = "GET /S3nt-1Password%20%C3%A9 HTTP/1.1\r\n";
    assert!(sent[0].starts_with(line), "{sent:?}");
    for (field, token, expected) in [
        ("boutique/absent", "jeton-connect", Code::ExternalMissing),
        (
            "boutique/desktop app",
            "jeton-connect",
            Code::ExternalMissing,
        ),
        (
            "status 401/password",
            "jeton-connect",
            Code::ExternalMissing,
        ),
        ("absent/password", "jeton-connect", Code::ExternalMissing),
        ("boutique/password", "faux", Code::ExternalLogin),
    ] {
        let shown = run_true_op(&bench, field, token);
        let expected = text(expected, []);
        assert_eq!(shown.code, 1);
        assert!(shown.errors.contains(&expected), "{}", shown.errors);
    }
    assert!(requests(&received).is_empty());
}

#[test]
#[ignore = "vrai serveur : scripts/coffres-reels essayer"]
fn z_a_sealed_server_says_so() {
    let address = given("ADRESSE");
    let sealed = std::process::Command::new("curl")
        .args(["-s", "-X", "PUT", "-H", "X-Vault-Token: racine"])
        .arg(format!("{address}/v1/sys/seal"))
        .status();
    assert!(sealed.unwrap().success());
    for (login, secret) in [(Login::Token, "racine"), (app_role(), &*given("SECRET"))] {
        let station = Station::new(&address, login, secret);
        assert_eq!(station.read("secret/data/boutique"), failed("sealed"));
    }
}
