use super::format::{Digest, digest};
use crate::error::Result;
use std::fmt;
use std::io;
use zeroize::Zeroize;

/// Clé maîtresse du coffre. Effacée de la mémoire à sa libération, jamais affichée.
///
/// Dans une boîte : déplacer la clé ne laisse pas de copie sur la pile.
#[derive(Clone)]
pub struct Key(Box<[u8; Self::LEN]>);

impl Key {
    pub const LEN: usize = 32;

    pub(super) fn new(bytes: &[u8; Self::LEN]) -> Self {
        let mut key = Self(Box::new([0; Self::LEN]));
        key.0.copy_from_slice(bytes);
        key
    }

    /// `None` si la longueur n'est pas [`Self::LEN`].
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self::new)
    }

    pub fn expose(&self) -> &[u8; Self::LEN] {
        &self.0
    }

    pub(super) fn random() -> io::Result<Self> {
        let mut key = Self::new(&[0; Self::LEN]);
        getrandom::fill(&mut *key.0).map_err(io::Error::other)?;
        Ok(key)
    }

    /// Identifiant public : reconnaît la clé sans rien en révéler.
    pub(super) fn id(&self) -> Digest {
        digest(&[b"iamapi key id", self.expose()])
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("•••")
    }
}

/// Lieu où la clé maîtresse est gardée d'une session à l'autre.
///
/// Les trois réponses de `load` ne se confondent jamais, car elles décident du sort d'un coffre :
/// - `Ok(…)` : le trousseau est ouvert. Une liste vide est le seul cas où une clé peut être créée.
///   Deux coffres créés au même instant en laissent deux : toutes sont rendues, dans un ordre
///   quelconque, et c'est l'en-tête du coffre qui désigne la sienne ;
/// - `Err(secrets.no_key)` : cette session n'a pas de trousseau. Une phrase de passe peut servir ;
/// - `Err(secrets.keyring)` : verrouillé, refusé, en panne, ou contenu illisible.
///
/// Dans le doute, c'est `secrets.keyring`. Les appels bloquent, parfois le temps que l'utilisateur
/// réponde au système : ne pas les faire depuis une tâche asynchrone.
pub trait KeyStore: Send + Sync {
    fn load(&self) -> Result<Vec<Key>>;

    /// Appelé seulement après un `load` qui a rendu une liste vide.
    fn store(&self, key: &Key) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_key_and_a_wrong_length_is_refused() {
        let key = Key::from_slice(&[0xAB; 32]).unwrap();
        assert_eq!(format!("{key:?}"), "•••");
        assert_eq!(key.expose(), &[0xAB; 32]);
        assert!(Key::from_slice(&[0xAB; 31]).is_none());
        assert!(Key::from_slice(&[0xAB; 33]).is_none());
    }

    #[test]
    fn random_keys_differ_and_their_id_does_not_contain_them() {
        let (a, b) = (Key::random().unwrap(), Key::random().unwrap());
        assert_ne!(a.expose(), b.expose());
        assert_ne!(a.id(), b.id());
        assert_eq!(a.id(), a.clone().id());
        let id = a.id();
        let shared = |part: &[u8]| id.windows(4).any(|other| other == part);
        assert!(!a.expose().windows(4).any(shared));
    }
}
