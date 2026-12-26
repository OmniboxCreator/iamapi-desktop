use super::*;
use std::sync::Arc;

const PASSPHRASE: &str = "une phrase de passe";

/// Trousseau en mémoire, partagé entre les clones comme le vrai l'est entre les processus.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    keys: Vec<Key>,
    /// Code rendu par tout accès.
    failure: Option<Code>,
    /// Accepte la clé sans la garder.
    forgetful: bool,
    stores: usize,
}

impl Fake {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn failing(code: Code) -> Self {
        let fake = Self::default();
        fake.state().failure = Some(code);
        fake
    }

    fn boxed(&self) -> Box<dyn KeyStore> {
        Box::new(self.clone())
    }
}

impl KeyStore for Fake {
    fn load(&self) -> Result<Vec<Key>> {
        let state = self.state();
        state
            .failure
            .map_or_else(|| Ok(state.keys.clone()), |code| Err(Error::new(code, [])))
    }

    fn store(&self, key: &Key) -> Result<()> {
        let mut state = self.state();
        state.stores += 1;
        if let Some(code) = state.failure {
            return Err(Error::new(code, []));
        }
        if !state.forgetful {
            state.keys.push(key.clone());
        }
        Ok(())
    }
}

/// Dossier jetable, avec un trousseau et des dossiers de collection.
struct Bench {
    dir: tempfile::TempDir,
    keyring: Fake,
}

impl Bench {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keyring: Fake::default(),
        }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("données/coffre.bin")
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.file()).unwrap()
    }

    fn overwrite(&self, bytes: &[u8]) {
        fs::create_dir_all(self.dir.path().join("données")).unwrap();
        fs::write(self.file(), bytes).unwrap();
    }

    fn try_open(&self) -> Result<Vault> {
        Vault::open(&self.file(), self.keyring.boxed())
    }

    fn open(&self) -> Vault {
        self.try_open().unwrap()
    }

    fn try_passphrase(&self, passphrase: &str) -> Result<Vault> {
        Vault::new(&self.file(), cheap(passphrase))
    }

    fn collection(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }
}

/// Coûts les plus faibles qu'accepte Argon2 : les vrais prennent des secondes sans optimisation.
fn cheap(passphrase: &str) -> Source {
    Source::Passphrase {
        passphrase: Secret::new(passphrase),
        cost: Cost {
            memory_kib: 8,
            passes: 1,
            lanes: 1,
        },
    }
}

fn code<T>(result: Result<T>) -> Code {
    match result {
        Ok(_) => panic!("une erreur était attendue"),
        Err(error) => error.code,
    }
}

/// Droit d'accès d'une collection dont l'emplacement est nouveau ou connu.
fn owner(vault: &mut Vault, id: Uuid, path: &Path) -> Owner {
    match vault.attach(id, path, |_| Ok(true)).unwrap() {
        Attachment::Known(owner) | Attachment::New(owner) => owner,
        other => panic!("{other:?}"),
    }
}

fn exposed(vault: &Vault, owner: &Owner, name: &str) -> Option<String> {
    let value = vault.get(owner, "dev", name).unwrap();
    value.map(|secret| secret.expose().to_owned())
}

const ID: Uuid = Uuid::from_u128(0x5eed);

mod content;
mod keys;
mod owners;
mod servers;
