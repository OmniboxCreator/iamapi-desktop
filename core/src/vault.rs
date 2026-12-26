//! Valeurs sensibles : leur type, le coffre, la clé maîtresse, le masquage.
//!
//! Les secrets sont dans un seul fichier chiffré ([`Vault`]). Sa clé vient du trousseau du système
//! ([`SystemKeyring`]) ou d'une phrase de passe. Sans l'un ni l'autre, rien n'est enregistré : aucune
//! clé n'est déduite d'une donnée publique de la machine (D-SEC-02).

mod file;
mod format;
mod key;
mod keyring;
mod redactor;
mod secret;

pub use file::{Attachment, Copied, Owner, Vault};
pub use key::{Key, KeyStore};
pub use keyring::SystemKeyring;
pub use redactor::{Redacting, Redactor};
pub(crate) use secret::MASK;
pub use secret::Secret;

use uuid::Uuid;

/// Propriétaire, dans le coffre, des secrets de ce poste qui ne sont à aucune collection : proxy des réglages, comptes des coffres
/// externes. Son emplacement est le dossier de données.
pub const STATION: Uuid = Uuid::from_u128(0x6961_6d61_7069_4000_8000_0000_0000_0001);
