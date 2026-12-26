//! Contre un serveur local qui rejoue les réponses relevées sur de vrais serveurs (`fixtures/coffres/`). Le programme de
//! 1Password, lui, est joué par `cli/tests/external`.

mod hashicorp;
mod keeping;
pub(crate) mod server;

use super::*;
use crate::net::tests::{Bench, SENTINEL};
use crate::request::Proxy;
use server::{PASSWORD, SECRET_ID, TOKEN, Vault};

fn defaults() -> Defaults {
    Defaults {
        root: "collection".into(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: None,
        follow_redirects: true,
        max_redirects: 5,
        // Coupé pour la requête, il ne l'est pas pour le coffre.
        verify_tls: false,
        proxy: Proxy::Off,
    }
}

fn account(name: &str, address: &str, login: Login) -> Account {
    let server = Server {
        address: address.to_owned(),
        nodes: Vec::new(),
        namespace: None,
        login,
    };
    Account {
        name: name.to_owned(),
        service: Service::Vault(server),
    }
}

fn app_role() -> Login {
    Login::AppRole {
        mount: None,
        role_id: "role-id".to_owned(),
    }
}

fn wanted(location: &str) -> Wanted {
    Wanted {
        name: "paiement".to_owned(),
        environment: "Production".to_owned(),
        provider: Some(SecretProvider::HashicorpVaultServer),
        location: location.to_owned(),
    }
}

/// Un poste, son lecteur et un coffre accepté pour toute la collection.
struct Station {
    bench: Bench,
    reader: Reader,
    defaults: Defaults,
    accounts: Vec<(Account, Option<Secret>)>,
    allowed: Vec<Allowed>,
}

impl Station {
    fn new(account: Account, credential: &str) -> Self {
        let allowed = Allowed {
            account: account.name.clone(),
            environment: None,
        };
        Self {
            bench: Bench::new(),
            reader: Reader::default(),
            defaults: defaults(),
            accounts: vec![(account, Some(Secret::new(credential)))],
            allowed: vec![allowed],
        }
    }

    /// Réglé pour ce serveur, avec un jeton.
    fn with_token(vault: &Vault) -> Self {
        Self::new(account("atelier", &vault.address, Login::Token), TOKEN)
    }

    fn server(&mut self) -> &mut Server {
        match &mut self.accounts[0].0.service {
            Service::Vault(server) => server,
            Service::OnePassword(_) => panic!(),
        }
    }

    async fn read_all(&self, wanted: &[Wanted]) -> Vec<Result<Secret>> {
        let access = Access {
            client: &self.bench.client,
            defaults: &self.defaults,
            accounts: &self.accounts,
            allowed: &self.allowed,
        };
        self.reader.read(&access, wanted).await
    }

    /// Valeur, ou l'erreur, qui ne cite aucun secret.
    async fn read(&self, location: &str) -> std::result::Result<String, String> {
        let read = self.read_all(&[wanted(location)]).await.remove(0);
        read.map(|secret| secret.expose().to_owned())
            .map_err(|error| {
                let shown = format!("{error:?}");
                for secret in [SENTINEL, TOKEN, SECRET_ID, PASSWORD] {
                    assert!(!shown.contains(secret), "{shown}");
                }
                error.to_string()
            })
    }
}
