//! Le coffre, ouvert ou non (docs/06, section 4).
//!
//! Il s'ouvre hors du fil principal : le trousseau peut attendre l'utilisateur. Rien d'autre ne l'attend.

use crate::api::*;
use crate::shell::{Shell, hold};
use iamapi_core::error::{Code, Result as CoreResult};
use iamapi_core::files::VAULT;
use iamapi_core::vault::{Secret, Vault as CoreVault};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

pub enum Safe {
    Opening,
    Open(CoreVault),
    /// Une phrase de passe l'ouvre.
    Locked,
    Unavailable {
        failure: Failure,
        can_create: bool,
    },
}

impl Safe {
    fn status(&self) -> Vault {
        match self {
            Self::Opening => Vault::Opening,
            Self::Open(_) => Vault::Ready,
            Self::Locked => Vault::Locked,
            Self::Unavailable {
                failure,
                can_create,
            } => Vault::Unavailable {
                failure: failure.clone(),
                can_create: *can_create,
            },
        }
    }
}

impl Shell {
    pub(crate) fn vault_file(&self) -> PathBuf {
        self.data.join(VAULT)
    }

    /// Emploie le coffre, ouvert s'il ne l'est pas. Un trousseau en panne est redemandé à chaque fois : l'utilisateur a pu
    /// le déverrouiller. Tout changement d'état est annoncé.
    pub(crate) fn vault<T>(
        &self,
        work: impl FnOnce(&mut CoreVault) -> CoreResult<T>,
    ) -> Result<T, Failure> {
        let mut safe = hold(&self.safe);
        let before = safe.status();
        if matches!(*safe, Safe::Opening | Safe::Unavailable { .. }) {
            let keys = (self.keys)();
            // Un coffre qui n'existe pas s'ouvre toujours : après un refus, seul le trousseau dit s'il répond enfin.
            let is_refused =
                matches!(*safe, Safe::Unavailable { .. }) && !self.vault_file().exists();
            let answers = if is_refused {
                keys.load().map(drop)
            } else {
                Ok(())
            };
            let opened = answers.and_then(|()| CoreVault::open(&self.vault_file(), keys));
            *safe = match opened {
                Ok(vault) => Safe::Open(vault),
                Err(error) if error.code == Code::SecretsPassphraseRequired => Safe::Locked,
                Err(error) => self.unavailable(error.code, error.into()),
            };
        }
        let done = match &mut *safe {
            Safe::Open(vault) => work(vault).map_err(|error| (error.code, Failure::from(error))),
            Safe::Unavailable { failure, .. } => {
                let refused = Err(failure.clone());
                return self.announce(&before, &safe, refused);
            }
            Safe::Locked | Safe::Opening => {
                let locked = Failure::ui(Code::SecretsPassphraseRequired.as_str());
                return self.announce(&before, &safe, Err(locked));
            }
        };
        // Un coffre neuf ne demande sa clé qu'au premier secret : c'est là que l'absence de trousseau se voit.
        let done = done.map_err(|(code, failure)| {
            if matches!(code, Code::SecretsNoKey | Code::SecretsKeyring) {
                *safe = self.unavailable(code, failure.clone());
            }
            failure
        });
        self.announce(&before, &safe, done)
    }

    /// Une phrase de passe ne remplace le trousseau que pour un coffre qui n'existe pas encore.
    fn unavailable(&self, code: Code, failure: Failure) -> Safe {
        let has_no_key = matches!(code, Code::SecretsNoKey | Code::SecretsKeyring);
        Safe::Unavailable {
            failure,
            can_create: has_no_key && !self.vault_file().exists(),
        }
    }

    fn announce<T>(
        &self,
        before: &Vault,
        safe: &Safe,
        done: Result<T, Failure>,
    ) -> Result<T, Failure> {
        let vault = safe.status();
        if vault != *before {
            self.emit(AppEvent::VaultChanged { vault });
        }
        done
    }

    pub fn vault_unlock(self: &Arc<Self>, passphrase: String) -> Result<(), Failure> {
        let passphrase = Secret::new(passphrase);
        let (is_settled, may_create) = match &*hold(&self.safe) {
            Safe::Open(_) | Safe::Locked => (true, false),
            Safe::Opening => (false, true),
            // Vrai : l'écran a proposé de créer un coffre.
            Safe::Unavailable { can_create, .. } => (false, *can_create),
        };
        // Le trousseau passe d'abord : une phrase de passe choisirait sinon la clé du coffre à sa place. En panne tout à l'heure,
        // il répond peut-être maintenant.
        if !is_settled {
            let _ = self.vault(|_| Ok(()));
        }
        {
            let mut safe = hold(&self.safe);
            match &*safe {
                Safe::Open(_) => {
                    // Ouvert à l'instant par le trousseau : même suite que par une phrase de passe.
                    if !is_settled {
                        drop(safe);
                        self.wake_collections();
                    }
                    return Ok(());
                }
                Safe::Locked => {}
                Safe::Unavailable {
                    can_create: true, ..
                } if may_create => {}
                Safe::Unavailable { failure, .. } => return Err(failure.clone()),
                Safe::Opening => return Err(Failure::internal("coffre pas encore demandé")),
            }
            *safe = Safe::Open(CoreVault::open_with_passphrase(
                &self.vault_file(),
                passphrase,
            )?);
            self.emit(AppEvent::VaultChanged {
                vault: safe.status(),
            });
        }
        self.wake_collections();
        Ok(())
    }

    /// Les collections déjà ouvertes attendaient le coffre pour savoir à qui elles sont.
    fn wake_collections(self: &Arc<Self>) {
        let spaces = hold(&self.spaces).clone();
        let shell = Arc::clone(self);
        thread::spawn(move || {
            shell.settle_or_tell();
            for space in spaces {
                let is_unknown = space.lock().owner.is_none();
                if is_unknown {
                    shell.attach(&space);
                }
                if let Some(collection) = space.id.clone() {
                    shell.emit(AppEvent::VariablesChanged { collection });
                }
            }
        });
    }
}
