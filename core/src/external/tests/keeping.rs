//! Quel coffre, combien de lectures, et combien de temps.

use super::server::{KV1, KV2};
use super::*;

fn allow(account: &str, environment: Option<&str>) -> Allowed {
    Allowed {
        account: account.to_owned(),
        environment: environment.map(str::to_owned),
    }
}

/// Un seul appel par chemin, quel que soit le nombre de variables qui le citent.
#[tokio::test]
async fn a_place_asked_twice_is_read_once() {
    let mut vault = Vault::new().await;
    let station = Station::with_token(&vault);
    let places = ["secret/data/boutique", "kv1/boutique", "secret/data/absent"];
    let places = [places, places].concat();
    let asked: Vec<_> = places.iter().map(|place| wanted(place)).collect();
    let read = station.read_all(&asked).await;
    let read: Vec<_> = read
        .into_iter()
        .map(|one| match one {
            Ok(secret) => secret.expose().to_owned(),
            Err(error) => error.to_string(),
        })
        .collect();
    let expected = [KV2, KV1, "external.missing"];
    assert_eq!(read, [expected, expected].concat());
    let mut lines = vault.lines();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "GET /v1/auth/token/lookup-self",
            "GET /v1/kv1/boutique",
            "GET /v1/secret/data/absent",
            "GET /v1/secret/data/boutique",
            "GET /v1/sys/internal/ui/mounts/secret/data/absent",
        ]
    );
}

#[tokio::test]
async fn a_value_is_kept_a_moment_and_forgotten_on_demand() {
    let mut vault = Vault::new().await;
    let mut station = Station::with_token(&vault);
    for _ in 0..3 {
        station.read("secret/data/boutique").await.unwrap();
        station
            .read("secret/data/versions?version=1")
            .await
            .unwrap();
        station.read("secret/data/absent").await.unwrap_err();
    }
    let lines = vault.lines();
    let count = |path: &str| {
        let line = format!("GET /v1/secret/data/{path}");
        lines.iter().filter(|one| **one == line).count()
    };
    assert_eq!((count("boutique"), count("versions?version=1")), (1, 1));
    assert_eq!(count("absent"), 3, "un échec n'est pas gardé");

    station.reader.forget();
    station.read("secret/data/boutique").await.unwrap();
    assert_eq!(vault.lines().len(), 2, "le jeton est contrôlé de nouveau");

    // Le même nom pour un autre serveur : rien du premier ne sert.
    let mut other = Vault::new().await;
    station.server().address = other.address.clone();
    station.read("secret/data/boutique").await.unwrap();
    assert_eq!((vault.lines().len(), other.lines().len()), (0, 2));
}

/// Sans attendre qu'une autre lecture vienne l'effacer.
#[tokio::test]
async fn what_is_too_old_leaves_the_memory_by_itself() {
    let place = |name: &str| {
        (
            account(name, "http://vault.test", Login::Token),
            String::new(),
        )
    };
    let (now, soon) = (Instant::now(), Instant::now() + KEPT);
    let secret = Secret::new(SENTINEL);
    let kept = Kept::from([
        (place("ancien"), (secret.clone(), now)),
        (place("récent"), (secret, soon)),
    ]);
    let kept = Arc::new(Mutex::new(kept));
    sweep_later(Arc::downgrade(&kept), Duration::ZERO).await;
    let left: Vec<_> = lock(&kept)
        .keys()
        .map(|(one, _)| one.name.clone())
        .collect();
    assert_eq!(left, ["récent"]);
}

/// Une collection reçue par Git ne nomme aucun coffre : sans accord, rien n'est contacté.
#[tokio::test]
async fn a_vault_is_only_read_with_consent() {
    let mut vaults = [Vault::new().await, Vault::new().await];
    let mut station = Station::with_token(&vaults[0]);
    let second = account("production", &vaults[1].address, Login::Token);
    station.accounts.push((second, Some(Secret::new(TOKEN))));
    let place = "secret/data/boutique";
    for (allowed, expected) in [
        (vec![], Err("external.unconfirmed provider=HashiCorp Vault")),
        (
            vec![allow("autre", None), allow("atelier", Some("Recette"))],
            Err("external.unconfirmed provider=HashiCorp Vault"),
        ),
        (
            vec![
                allow("atelier", None),
                allow("production", Some("Production")),
            ],
            Err("external.several names=atelier, production"),
        ),
        (
            vec![
                allow("atelier", Some("Recette")),
                allow("production", Some("Production")),
            ],
            Ok(1),
        ),
        (vec![allow("atelier", None)], Ok(0)),
    ] {
        station.allowed = allowed;
        station.reader.forget();
        let read = station.read(place).await;
        let contacted = vaults.each_mut().map(|vault| !vault.lines().is_empty());
        match expected {
            Err(expected) => {
                assert_eq!(read, Err(expected.to_owned()));
                assert_eq!(contacted, [false; 2]);
            }
            Ok(rank) => {
                assert_eq!(read.unwrap(), KV2);
                assert_eq!(contacted, [rank == 0, rank == 1]);
            }
        }
    }
    station.accounts.clear();
    let none = Err("external.none provider=HashiCorp Vault".to_owned());
    assert_eq!(station.read(place).await, none);
}

#[tokio::test]
async fn an_unknown_provider_is_named() {
    let vault = Vault::new().await;
    let station = Station::with_token(&vault);
    for (provider, expected) in [
        (
            Some(SecretProvider::AwsSecretsManager),
            "aws-secrets-manager",
        ),
        (
            Some(SecretProvider::HashicorpVaultCloud),
            "hashicorp-vault-cloud",
        ),
        (None, "?"),
    ] {
        let asked = Wanted {
            provider,
            ..wanted("secret/data/boutique")
        };
        let read = station.read_all(&[asked]).await.remove(0);
        let expected = format!("external.provider provider={expected}");
        assert_eq!(read.unwrap_err().to_string(), expected);
    }
}

/// Forme du fichier : l'application l'écrit, la commande le relit.
#[test]
fn the_accounts_of_this_computer_have_a_fixed_form() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(accounts(folder.path()).unwrap(), []);
    let text = r#"[
  {"name":"atelier","type":"hashicorp-vault-server","address":"https://vault.exemple:8200","login":{"method":"token"}},
  {"name":"production","type":"hashicorp-vault-server","address":"https://a:8200","nodes":["https://b:8200"],"namespace":"equipe","login":{"method":"approle","mount":"ci","roleId":"r"}},
  {"name":"compte","type":"hashicorp-vault-server","address":"https://a:8200","login":{"method":"userpass","username":"ada"}},
  {"name":"annuaire","type":"hashicorp-vault-server","address":"https://a:8200","login":{"method":"ldap","username":"ada"}},
  {"name":"poste","type":"one-password","login":{"method":"session"}},
  {"name":"service","type":"one-password","program":"/opt/op","login":{"method":"service-account"}},
  {"name":"connect","type":"one-password","login":{"method":"connect","address":"http://connect:8080"}}
]"#;
    let file = folder.path().join(ACCOUNTS);
    fs::write(&file, text).unwrap();
    let read = accounts(folder.path()).unwrap();
    let secrets: Vec<_> = read.iter().map(Account::credential).collect();
    let expected = [
        "token",
        "secret_id",
        "password",
        "password",
        "",
        "token",
        "token",
    ];
    let expected = expected.map(|name| Some(name).filter(|name| !name.is_empty()));
    assert_eq!(secrets, expected);
    assert_eq!(read[1].scope(), "external/production");
    let lines: Vec<_> = read
        .iter()
        .map(|one| serde_json::to_string(one).unwrap())
        .collect();
    let written = format!("[\n  {}\n]", lines.join(",\n  "));
    assert_eq!(written, text);

    // Illisible, elle ne vaut pas une liste vide : l'utilisateur croirait ses coffres disparus.
    fs::write(&file, "[{\"name\":\"atelier\"}]").unwrap();
    let error = accounts(folder.path()).unwrap_err();
    assert_eq!(error.code, Code::ExternalSettings);
    assert_eq!(error.params["path"], files::shown(&file));
}
