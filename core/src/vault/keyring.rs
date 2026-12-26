//! Trousseau du système : Gestionnaire d'identification sous Windows, Secret Service sous Linux.
//!
//! Chaque système a sa fonction de classement, qui range une erreur de bibliothèque dans l'un des deux
//! codes de [`KeyStore`]. Une erreur inconnue n'est jamais prise pour une absence.

use super::key::{Key, KeyStore};
use crate::error::{Code, Error, Result};
use zeroize::Zeroizing;

/// L'application et la CLI prennent toutes deux [`SystemKeyring::default`] : une seule clé par compte.
pub struct SystemKeyring {
    /// Nom de l'entrée, visible dans les outils du système.
    name: &'static str,
}

impl Default for SystemKeyring {
    fn default() -> Self {
        Self { name: "IamApi" }
    }
}

impl KeyStore for SystemKeyring {
    fn load(&self) -> Result<Vec<Key>> {
        system::load(self.name).map_err(failure).and_then(found)
    }

    fn store(&self, key: &Key) -> Result<()> {
        system::store(self.name, key.expose()).map_err(failure)
    }
}

/// Entrée d'un autre programme, ou abîmée : une erreur, pas une absence. La remplacer perdrait une clé
/// qui a pu servir.
fn found(entries: impl IntoIterator<Item = Zeroizing<Vec<u8>>>) -> Result<Vec<Key>> {
    let key = |bytes: Zeroizing<Vec<u8>>| Key::from_slice(&bytes);
    let keys: Option<Vec<_>> = entries.into_iter().map(key).collect();
    keys.ok_or_else(|| Error::new(Code::SecretsKeyring, []))
}

fn failure(error: system::Error) -> Error {
    let code = if system::is_absent(&error) {
        Code::SecretsNoKey
    } else {
        Code::SecretsKeyring
    };
    Error::new(code, []).caused_by(error)
}

#[cfg(unix)]
mod system {
    use secret_service::blocking::{Collection, Item, SecretService};
    pub use secret_service::{EncryptionType, Error};
    use std::collections::HashMap;
    use std::io::{self, ErrorKind};
    use std::time::Duration;
    use zbus::connection::Builder;
    use zbus::fdo;
    use zeroize::Zeroizing;

    type Result<T> = std::result::Result<T, Error>;

    /// Attente d'une réponse du service, celle des bibliothèques D-Bus courantes. Le temps que prend
    /// l'utilisateur pour déverrouiller son trousseau n'est pas compté : sa réponse vient par un signal.
    const ANSWER: Duration = Duration::from_secs(25);

    pub fn load(name: &str) -> Result<Vec<Zeroizing<Vec<u8>>>> {
        with_service(Builder::session(), ANSWER, |service| {
            // D'abord : certains trousseaux taisent les entrées d'une collection verrouillée, et un
            // « rien trouvé » ferait créer une seconde clé.
            if let Some(collection) = default_collection(service)? {
                unlock(&collection)?;
            }
            let found = service.search_items(attributes(name))?;
            // Toutes : leur ordre change quand le trousseau redémarre.
            let items = found.unlocked.iter().chain(&found.locked);
            items.map(read).collect()
        })
    }

    pub fn store(name: &str, key: &[u8]) -> Result<()> {
        with_service(Builder::session(), ANSWER, |service| {
            let collection = match default_collection(service)? {
                Some(collection) => collection,
                // Session neuve : le système demande un mot de passe pour ce trousseau.
                None => service.create_collection("Login", "default")?,
            };
            unlock(&collection)?;
            // Sans remplacement : une clé arrivée entre-temps protège peut-être un autre coffre.
            let kind = "application/octet-stream";
            collection.create_item(name, attributes(name), key, false, kind)?;
            Ok(())
        })
    }

    /// Pas de bus de session, ou aucun service qui réponde à ce nom.
    pub fn is_absent(error: &Error) -> bool {
        let unknown = |error: &fdo::Error| {
            matches!(
                error,
                fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
            )
        };
        match error {
            // `Address` : `DBUS_SESSION_BUS_ADDRESS` est vide ou ne désigne aucun bus.
            Error::Unavailable | Error::Zbus(zbus::Error::Address(_)) => true,
            Error::Zbus(zbus::Error::Connection(error, _)) => matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ),
            Error::ZbusFdo(error) => unknown(error),
            Error::Zbus(zbus::Error::FDO(error)) => unknown(error),
            _ => false,
        }
    }

    /// Sur un fil à part : si une autre dépendance active `zbus/tokio`, une connexion ouverte depuis une
    /// tâche tokio compterait sur cette tâche pour avancer, alors qu'elle attend ici.
    pub fn with_service<T: Send>(
        bus: Builder<'_>,
        wait: Duration,
        work: impl FnOnce(&SecretService<'_>) -> Result<T> + Send,
    ) -> Result<T> {
        let run = || work(&connect(bus, wait)?);
        std::thread::scope(|scope| scope.spawn(run).join())
            .unwrap_or(Err(Error::Crypto("le fil du trousseau s'est arrêté")))
    }

    /// Aucun appel n'attend plus de `wait` : un service figé donne une erreur, pas un blocage. Le délai de
    /// zbus ne couvre pas la connexion elle-même, d'où le second.
    fn connect<'a>(bus: Builder<'_>, wait: Duration) -> Result<SecretService<'a>> {
        let connection = zruntime::block_on(async {
            let runtime = zruntime::SharedRuntime::current()?;
            let build = runtime.timeout(wait, bus.method_timeout(wait).build());
            build.await.map_err(io::Error::from)?
        })?;
        SecretService::connect_with_existing(EncryptionType::Dh, connection)
    }

    fn default_collection<'a>(service: &'a SecretService<'a>) -> Result<Option<Collection<'a>>> {
        match service.get_default_collection() {
            Ok(collection) => Ok(Some(collection)),
            Err(Error::NoResult) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Le système demande son accord à l'utilisateur, qui peut le refuser.
    fn unlock(collection: &Collection<'_>) -> Result<()> {
        if collection.is_locked()? {
            collection.unlock()?;
        }
        collection.ensure_unlocked()
    }

    fn read(item: &Item<'_>) -> Result<Zeroizing<Vec<u8>>> {
        if item.is_locked()? {
            item.unlock()?;
        }
        item.ensure_unlocked()?;
        item.get_secret().map(Zeroizing::new)
    }

    fn attributes(name: &str) -> HashMap<&str, &str> {
        HashMap::from([("application", name)])
    }
}

#[cfg(windows)]
mod system {
    pub use keyring_core::Error;
    use keyring_core::api::CredentialStoreApi;
    use keyring_core::{Entry, Result};
    use std::collections::HashMap;
    use windows_native_keyring_store::Store;
    use zeroize::Zeroizing;

    pub fn load(name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match entry(name)?.get_secret() {
            Ok(key) => Ok(Some(key.into())),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// shortcut: une clé arrivée entre-temps est remplacée. Deux dossiers de données qui créent leur coffre
    /// au même instant perdraient le premier, prendre un verrou commun au compte si ce cas se présente.
    pub fn store(name: &str, key: &[u8]) -> Result<()> {
        entry(name)?.set_secret(key)
    }

    /// Session sans Gestionnaire d'identification, par exemple ouverte à distance par clé SSH.
    pub fn is_absent(error: &Error) -> bool {
        matches!(error, Error::NoStorageAccess(_))
    }

    /// `Local` : la clé reste sur ce poste, comme le coffre qu'elle ouvre.
    fn entry(name: &str) -> Result<Entry> {
        let options = HashMap::from([("target", name), ("persistence", "Local")]);
        Store::new()?.build(name, "", Some(&options))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use secret_service::Error as Cause;
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    use std::time::Duration;
    use zbus::fdo;

    /// Une entrée illisible prise pour une absence ferait créer une clé de trop.
    #[test]
    fn a_foreign_or_damaged_entry_is_an_error_not_an_absence() {
        let entries = |lengths: &[usize]| {
            let entries = lengths.iter().map(|len| vec![7; *len].into());
            found(entries.collect::<Vec<_>>())
        };
        assert!(entries(&[]).unwrap().is_empty());
        let keys = entries(&[Key::LEN, Key::LEN]).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].expose(), &[7; Key::LEN]);
        for len in [0, Key::LEN - 1, Key::LEN + 1] {
            for lengths in [vec![len], vec![Key::LEN, len]] {
                let refused = entries(&lengths).unwrap_err();
                assert_eq!(refused.code, Code::SecretsKeyring, "{lengths:?} octets");
            }
        }
    }

    /// Réponses d'un bus à une connexion : authentification, puis nom attribué (`Hello`).
    const WELCOME: &[u8] = b"OK 0123456789abcdef0123456789abcdef\r\nAGREE_UNIX_FD\r\n\
        l\x02\x01\x01\x09\0\0\0\x01\0\0\0\x0f\0\0\0\x05\x01u\0\x01\0\0\0\x08\x01g\0\x01s\0\0\
        \x04\0\0\0:1.1\0";

    /// Bus figé dès la connexion, puis service figé sur un bus qui marche.
    #[test]
    fn a_service_that_never_answers_is_an_error_not_a_wait() {
        for answers in [b"", WELCOME] {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("bus");
            let bus = UnixListener::bind(&socket).unwrap();
            let (done, result) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let address = format!("unix:path={}", socket.display());
                let bus = zbus::connection::Builder::address(address.as_str());
                done.send(system::with_service(
                    bus,
                    Duration::from_millis(300),
                    |_| Ok(()),
                ))
            });
            // Reste ouverte jusqu'à la fin du tour : une connexion fermée serait une autre panne.
            let (mut silent, _) = bus.accept().unwrap();
            silent.write_all(answers).unwrap();

            let result = result.recv_timeout(Duration::from_secs(60));
            let cause = result.expect("toujours bloqué").unwrap_err();

            let shown = format!("{cause:?}");
            assert!(shown.contains("TimedOut"), "{shown}");
            assert_eq!(failure(cause).code, Code::SecretsKeyring);
        }
    }

    fn unreachable(address: zbus::Address, kind: std::io::ErrorKind) -> Cause {
        Cause::Zbus(zbus::Error::Connection(
            std::sync::Arc::new(kind.into()),
            Box::new(address),
        ))
    }

    /// Prendre un verrou ou une panne pour une absence ferait créer une clé de trop.
    #[test]
    fn only_a_missing_service_counts_as_absent() {
        let unknown = || fdo::Error::ServiceUnknown("org.freedesktop.secrets".into());
        let crashed = || fdo::Error::SpawnChildExited("démarrage raté".into());
        let socket = |kind| unreachable("unix:path=/run/user/1/bus".parse().unwrap(), kind);
        for (cause, expected) in [
            (Cause::Unavailable, Code::SecretsNoKey),
            (
                Cause::Zbus(zbus::Error::Address("vide".into())),
                Code::SecretsNoKey,
            ),
            (
                Cause::Zbus(std::io::Error::from(std::io::ErrorKind::TimedOut).into()),
                Code::SecretsKeyring,
            ),
            (Cause::ZbusFdo(unknown()), Code::SecretsNoKey),
            (socket(std::io::ErrorKind::NotFound), Code::SecretsNoKey),
            (
                socket(std::io::ErrorKind::ConnectionRefused),
                Code::SecretsNoKey,
            ),
            (
                socket(std::io::ErrorKind::PermissionDenied),
                Code::SecretsKeyring,
            ),
            (
                Cause::Zbus(zbus::Error::FDO(Box::new(unknown()))),
                Code::SecretsNoKey,
            ),
            (Cause::Locked, Code::SecretsKeyring),
            (Cause::Prompt, Code::SecretsKeyring),
            (Cause::PromptDisconnected, Code::SecretsKeyring),
            (Cause::NoResult, Code::SecretsKeyring),
            (Cause::Crypto("bloc"), Code::SecretsKeyring),
            (Cause::ZbusFdo(crashed()), Code::SecretsKeyring),
            (
                Cause::Zbus(zbus::Error::FDO(Box::new(crashed()))),
                Code::SecretsKeyring,
            ),
            (
                Cause::Zbus(zbus::Error::Handshake("refus".into())),
                Code::SecretsKeyring,
            ),
        ] {
            let case = format!("{cause:?}");
            assert_eq!(failure(cause).code, expected, "{case}");
        }
    }
}
