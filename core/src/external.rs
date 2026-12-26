//! Secrets d'un coffre d'entreprise : HashiCorp Vault et OpenBao, 1Password.
//!
//! - **La collection nomme des emplacements, ce poste décide du reste.** Serveur, compte et jeton sont réglés ici ([`Account`]).
//!   Un environnement n'en lit un que si l'utilisateur l'a accepté ([`Allowed`]) : une collection reçue par Git choisit les
//!   chemins et l'adresse où partent les valeurs.
//! - **Rien sans besoin.** Sans secret demandé, [`Reader::read`] ne contacte personne et ne lance aucun programme.
//! - **Rien sur le disque.** Une valeur lue reste [`KEPT`] en mémoire ; [`Reader::forget`] la fait relire.
//!
//! `run::Context::wanted` et `run::Context::fetch` disent quoi lire, et le rangent dans les variables.

mod hashicorp;
mod one_password;
#[cfg(test)]
pub(crate) mod tests;

pub use hashicorp::{Login, Server};
pub use one_password::{Identity, OnePassword};

use crate::error::{Code, Error, Result};
use crate::files;
use crate::model::SecretProvider;
use crate::net::Client;
use crate::request::Defaults;
use crate::vault::Secret;
use hashicorp::Session;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::poll_fn;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::Poll;
use std::time::{Duration, Instant};
use std::{fs, io};

/// Comptes réglés sur ce poste, dans le dossier de données. Aucun secret : ils sont au coffre, voir [`Account::scope`].
pub const ACCOUNTS: &str = "coffres-externes.json";

/// Assez pour essayer plusieurs fois la même requête sans relire, trop peu pour qu'une valeur changée surprenne longtemps.
const KEPT: Duration = Duration::from_secs(5 * 60);

/// Lectures menées ensemble : une collection en demande autant qu'elle veut, et chacune ouvre une connexion ou un programme.
const TOGETHER: usize = 8;

/// Secret déclaré par un environnement. Rien n'en est secret : la collection l'écrit en clair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Nom de la variable : `{{nom.clé}}` pour Vault, `{{nom}}` pour 1Password.
    pub name: String,
    /// Nom de l'environnement qui le déclare, sans extension.
    pub environment: String,
    /// `None` : le fichier ne le dit pas, ou nomme un type inconnu.
    pub provider: Option<SecretProvider>,
    /// `secret/data/boutique` ou `op://coffre/élément/champ`. Les blancs autour ne comptent pas.
    pub location: String,
}

/// Coffre réglé sur ce poste. Son nom, unique, est celui que l'utilisateur lui donne.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    #[serde(flatten)]
    pub service: Service,
}

/// Mêmes noms que `externalSecrets.type` dans un environnement.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Service {
    #[serde(rename = "hashicorp-vault-server")]
    Vault(Server),
    #[serde(rename = "one-password")]
    OnePassword(OnePassword),
}

/// Accord de l'utilisateur, gardé sur ce poste et pour une collection : cet environnement lit ses secrets dans ce coffre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    pub account: String,
    /// `None` : tous ceux de la collection. Deux environnements ont souvent deux serveurs, que rien dans leurs fichiers ne
    /// distingue.
    pub environment: Option<String>,
}

/// Ce que ce poste permet, et de quoi s'en servir.
pub struct Access<'a> {
    pub client: &'a Client,
    /// Seuls en servent le proxy, les sessions acceptées et le dossier de la collection. Ni le proxy, ni les certificats, ni les
    /// réglages d'une collection ne valent ici, et le certificat du serveur est toujours contrôlé.
    pub defaults: &'a Defaults,
    /// Avec ce que garde le coffre local : jeton, SecretID ou mot de passe.
    pub accounts: &'a [(Account, Option<Secret>)],
    pub allowed: &'a [Allowed],
}

/// Secret qui n'a pas pu être lu, et pourquoi.
#[derive(Clone, Debug)]
pub struct Failure {
    /// Son emplacement est celui qui a été demandé, sauf s'il cite un secret : il est alors tel qu'écrit.
    pub wanted: Wanted,
    /// Coffre interrogé. `None` : aucun n'a été choisi.
    pub account: Option<String>,
    pub error: Error,
}

/// Lit les coffres, et garde un court moment ce qu'il a lu. Un seul pour l'application.
#[derive(Default)]
pub struct Reader {
    kept: Arc<Mutex<Kept>>,
    sessions: Mutex<HashMap<Account, Arc<tokio::sync::Mutex<Option<Session>>>>>,
}

type Kept = HashMap<(Account, String), (Secret, Instant)>;
type Read<'l> = HashMap<&'l str, Result<Secret>>;

/// Comptes de ce poste, sans rien créer. `folder` : le dossier de données.
pub fn accounts(folder: &Path) -> Result<Vec<Account>> {
    let file = folder.join(ACCOUNTS);
    let unreadable = || Error::new(Code::ExternalSettings, [("path", files::shown(&file))]);
    let text = match fs::read(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|error| unreadable().caused_by(error))?,
    };
    serde_json::from_slice(&text).map_err(|error| unreadable().caused_by(error))
}

impl Account {
    /// Portée de ce qui sert à s'y connecter, dans le coffre local, sous `vault::STATION`.
    pub fn scope(&self) -> String {
        format!("external/{}", self.name)
    }

    /// Nom de ce secret dans cette portée. `None` : aucun n'est nécessaire.
    pub fn credential(&self) -> Option<&'static str> {
        match &self.service {
            Service::Vault(server) => Some(server.login.credential()),
            Service::OnePassword(service) => service.identity.credential(),
        }
    }
}

impl Service {
    pub fn provider(&self) -> SecretProvider {
        match self {
            Self::Vault(_) => SecretProvider::HashicorpVaultServer,
            Self::OnePassword(_) => SecretProvider::OnePassword,
        }
    }
}

/// Nom à montrer d'un fournisseur que cette version sait lire.
pub(crate) fn served(provider: Option<SecretProvider>) -> Option<&'static str> {
    match provider? {
        SecretProvider::HashicorpVaultServer => Some("HashiCorp Vault"),
        SecretProvider::OnePassword => Some("1Password"),
        _ => None,
    }
}

impl Access<'_> {
    /// Nom du coffre où ce secret se lit.
    pub(crate) fn chosen(&self, wanted: &Wanted) -> Option<String> {
        let rank = self.account(wanted).ok()?;
        Some(self.accounts[rank].0.name.clone())
    }

    /// Rang du coffre que l'utilisateur a accepté pour ce secret.
    fn account(&self, wanted: &Wanted) -> Result<usize> {
        let Some(provider) = served(wanted.provider) else {
            let written = wanted.provider.map_or("?", SecretProvider::as_str);
            let provider = ("provider", written.to_owned());
            return Err(Error::new(Code::ExternalProvider, [provider]));
        };
        let provider = ("provider", provider.to_owned());
        let accounts = self.accounts.iter().enumerate();
        let mut accounts = accounts
            .filter(|(_, (one, _))| Some(one.service.provider()) == wanted.provider)
            .peekable();
        if accounts.peek().is_none() {
            return Err(Error::new(Code::ExternalNone, [provider]));
        }
        let is_allowed = |account: &Account| {
            self.allowed.iter().any(|one| {
                let environment = one.environment.as_ref();
                one.account == account.name
                    && environment.is_none_or(|one| *one == wanted.environment)
            })
        };
        let allowed: Vec<_> = accounts.filter(|(_, (one, _))| is_allowed(one)).collect();
        match allowed[..] {
            [] => Err(Error::new(Code::ExternalUnconfirmed, [provider])),
            [(rank, _)] => Ok(rank),
            _ => {
                let names: Vec<_> = allowed.iter().map(|(_, (one, _))| &*one.name).collect();
                let names = ("names", names.join(", "));
                Err(Error::new(Code::ExternalSeveral, [names]))
            }
        }
    }
}

impl Reader {
    /// Valeurs, dans l'ordre demandé. De Vault, l'objet JSON entier rangé à ce chemin ; de 1Password, le champ.
    ///
    /// Un emplacement demandé deux fois n'est lu qu'une. Abandonner ce futur arrête tout : connexions et programmes.
    pub async fn read(&self, access: &Access<'_>, wanted: &[Wanted]) -> Vec<Result<Secret>> {
        let chosen: Vec<_> = wanted.iter().map(|one| access.account(one)).collect();
        let mut places: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
        for (one, rank) in wanted.iter().zip(&chosen) {
            if let Ok(rank) = rank {
                let locations = places.entry(*rank).or_default();
                locations.insert(one.location.trim());
            }
        }
        let ranks: Vec<_> = places.keys().copied().collect();
        let reads = places
            .into_iter()
            .map(|(rank, locations)| self.read_from(access, rank, locations));
        let reads: HashMap<_, _> = ranks.into_iter().zip(together(reads).await).collect();
        let answer = |(one, rank): (&Wanted, Result<usize>)| {
            let found = |rank| reads.get(&rank)?.get(one.location.trim()).cloned();
            found(rank?).unwrap_or_else(|| Err(Error::new(Code::ExternalAnswer, [])))
        };
        wanted.iter().zip(chosen).map(answer).collect()
    }

    /// Oublie tout ce qui a été lu, sessions comprises : le prochain envoi relira. À appeler aussi quand un compte change.
    pub fn forget(&self) {
        lock(&self.kept).clear();
        lock(&self.sessions).clear();
    }

    async fn read_from<'l>(
        &self,
        access: &Access<'_>,
        rank: usize,
        locations: BTreeSet<&'l str>,
    ) -> Read<'l> {
        let (account, credential) = &access.accounts[rank];
        let mut read = Read::new();
        let place = |location: &str| (account.clone(), location.to_owned());
        {
            let mut kept = lock(&self.kept);
            sweep(&mut kept);
            for location in &locations {
                let found = kept.get(&place(location));
                read.extend(found.map(|(secret, _)| (*location, Ok(secret.clone()))));
            }
        }
        let left = locations.into_iter().filter(|one| !read.contains_key(one));
        let left: Vec<_> = left.collect();
        if left.is_empty() {
            return read;
        }
        let credential = credential.as_ref();
        let found = match &account.service {
            Service::Vault(server) => {
                let session = lock(&self.sessions)
                    .entry(account.clone())
                    .or_default()
                    .clone();
                hashicorp::read(server, credential, access, &session, &left).await
            }
            Service::OnePassword(service) => {
                let root = &access.defaults.root;
                one_password::read(service, credential, root, &left).await
            }
        };
        let until = Instant::now() + KEPT;
        let is_lasting = |location: &str| match &account.service {
            Service::Vault(_) => true,
            Service::OnePassword(_) => one_password::is_lasting(location),
        };
        for (location, found) in left.into_iter().zip(found) {
            if let Ok(secret) = &found
                && is_lasting(location)
            {
                lock(&self.kept).insert(place(location), (secret.clone(), until));
            }
            read.insert(location, found);
        }
        tokio::spawn(sweep_later(Arc::downgrade(&self.kept), KEPT));
        read
    }
}

/// Efface à temps ce que plus aucune lecture ne viendrait effacer.
async fn sweep_later(kept: Weak<Mutex<Kept>>, wait: Duration) {
    tokio::time::sleep(wait).await;
    if let Some(kept) = kept.upgrade() {
        sweep(&mut lock(&kept));
    }
}

fn sweep(kept: &mut Kept) {
    let now = Instant::now();
    kept.retain(|_, (_, until)| *until > now);
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Mène tous ces travaux à la fois, et rend leurs résultats dans l'ordre.
async fn together<T>(works: impl IntoIterator<Item = impl Future<Output = T>>) -> Vec<T> {
    let works = works.into_iter().map(|work| (Box::pin(work), None));
    let mut works: Vec<_> = works.collect();
    poll_fn(|context| {
        let mut is_waiting = false;
        for (work, done) in works.iter_mut().filter(|(_, done)| done.is_none()) {
            match work.as_mut().poll(context) {
                Poll::Ready(result) => *done = Some(result),
                Poll::Pending => is_waiting = true,
            }
        }
        match is_waiting {
            true => Poll::Pending,
            false => Poll::Ready(()),
        }
    })
    .await;
    works.into_iter().filter_map(|(_, done)| done).collect()
}
