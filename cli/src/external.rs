//! Secrets externes : coffres de ce poste, sinon ceux des variables d'environnement habituelles.

use crate::args::Options;
use crate::command::unlocked;
use crate::console::Console;
use crate::files::Files;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::external::{
    Account, Allowed, Failure, Identity, Login, OnePassword, Server, Service, accounts,
};
use iamapi_core::files::data_dir;
use iamapi_core::vault::Secret;
use std::env;
use url::Url;

/// Nom à donner à `--allow-vault` pour `OP_SERVICE_ACCOUNT_TOKEN`.
const ONE_PASSWORD: &str = "1password";

/// Coffres de ce poste, avec de quoi se connecter à ceux que l'utilisateur accepte. À appeler avant d'écouter Ctrl+C : une
/// phrase de passe peut être demandée.
pub fn vaults(
    options: &Options,
    files: &mut Files,
    console: &Console,
) -> Result<Vec<(Account, Option<Secret>)>> {
    let folder = data_dir();
    let known = folder.as_deref().map(accounts).transpose()?;
    let mut known: Vec<_> = known
        .unwrap_or_default()
        .into_iter()
        .map(|one| (one, None))
        .collect();
    for name in &options.allowed_vaults {
        let found = known.iter_mut().find(|(account, _)| account.name == *name);
        match (found, &folder) {
            (Some((account, credential)), Some(folder)) => {
                *credential = unlocked(files, console, |files| files.credential(folder, account))?;
            }
            _ => {
                let given = from_environment(name);
                known.push(given.ok_or_else(|| Error::new(Code::CliExternalUnknown, []))?);
            }
        }
    }
    Ok(known)
}

/// Accords de cette exécution : ils valent pour l'environnement choisi et ceux qu'il étend.
pub fn allowed(options: &Options) -> Vec<Allowed> {
    let names = options.allowed_vaults.iter().cloned();
    let allowed = names.map(|account| Allowed {
        account,
        environment: None,
    });
    allowed.collect()
}

/// Dit pourquoi un secret n'a pas pu être lu. L'envoi, ensuite, le refuse en le nommant.
pub fn tell(failure: &Failure, accounts: &[(Account, Option<Secret>)], console: &Console) {
    let Failure {
        wanted,
        account,
        error,
    } = failure;
    let chosen = account.iter().map(String::as_str);
    let place: Vec<_> = chosen.chain([wanted.location.as_str()]).collect();
    let params = [
        ("name", wanted.name.clone()),
        ("location", place.join(", ")),
        ("problem", console.text(error)),
    ];
    console.tell(&Error::new(Code::CliExternal, params));
    if error.code == Code::ExternalUnconfirmed {
        let same = accounts
            .iter()
            .filter(|(one, _)| Some(one.service.provider()) == wanted.provider);
        let names: Vec<_> = same.map(|(one, _)| one.name.as_str()).collect();
        let names = ("names", names.join(", "));
        console.tell(&Error::new(Code::CliExternalAllow, [names]));
    }
}

/// Le nom est l'adresse de `VAULT_ADDR` : un script qui la change ne doit pas faire partir le jeton ailleurs.
fn from_environment(name: &str) -> Option<(Account, Option<Secret>)> {
    let variable = |name| {
        env::var(name)
            .ok()
            .filter(|value: &String| !value.is_empty())
    };
    let origin = |text: &str| Url::parse(text).ok().map(|url| url.origin());
    let (service, token) = if name.eq_ignore_ascii_case(ONE_PASSWORD) {
        let service = OnePassword {
            program: None,
            identity: Identity::ServiceAccount,
        };
        let token = variable("OP_SERVICE_ACCOUNT_TOKEN")?;
        (Service::OnePassword(service), Some(token))
    } else {
        let address = variable("VAULT_ADDR")?;
        let same = origin(&address).filter(|one| one.is_tuple());
        same.filter(|one| origin(name).as_ref() == Some(one))?;
        let service = Server {
            address,
            nodes: Vec::new(),
            namespace: variable("VAULT_NAMESPACE"),
            login: Login::Token,
        };
        (Service::Vault(service), variable("VAULT_TOKEN"))
    };
    let name = name.to_owned();
    Some((Account { name, service }, token.map(Secret::new)))
}
