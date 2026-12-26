//! Format du fichier `coffre.bin`, version 1.
//!
//! | Octets | Contenu |
//! |---|---|
//! | 8 | `IAMAPI\r\n` |
//! | 4 | version, petit-boutiste ; avec la marque, seule partie commune à toutes les versions |
//! | 4 | longueur de l'en-tête, petit-boutiste |
//! | n | en-tête en JSON ([`Header`]) |
//! | 16 | empreinte de ce qui précède : un en-tête abîmé n'est pas pris pour une mauvaise clé |
//! | 24 | nonce, neuf à chaque écriture |
//! | reste | contenu chiffré par XChaCha20-Poly1305, qui authentifie aussi tout ce qui précède |

use super::key::Key;
use argon2::{Algorithm, Argon2, Params};
use blake2::Digest as _;
use blake2::digest::consts::U16;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::io;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"IAMAPI\r\n";
const VERSION: u32 = 1;

pub type Digest = [u8; 16];

/// Partie lisible du coffre. Elle ne dit ni combien de secrets il contient, ni de quelle collection.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub key_id: Digest,
    /// Absent : la clé est dans le trousseau.
    pub derivation: Option<Derivation>,
}

/// Comment refaire la clé à partir de la phrase de passe.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Derivation {
    pub salt: [u8; 16],
    pub cost: Cost,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    /// Second choix de la RFC 9106 (64 Mio, 3 passes), sur une voie : le calcul n'est pas parallèle.
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        passes: 3,
        lanes: 1,
    };

    /// Au-delà, le fichier est tenu pour piégé : il épuiserait la mémoire ou figerait l'application.
    const MAX: Self = Self {
        memory_kib: 256 * 1024,
        passes: 10,
        lanes: 4,
    };

    fn params(self) -> Option<Params> {
        let bounded = self.memory_kib <= Self::MAX.memory_kib
            && self.passes <= Self::MAX.passes
            && self.lanes <= Self::MAX.lanes;
        let params = || Params::new(self.memory_kib, self.passes, self.lanes, Some(Key::LEN));
        bounded.then(params)?.ok()
    }
}

impl Derivation {
    pub fn key(&self, passphrase: &str) -> io::Result<Key> {
        let params = self.cost.params();
        let params = params.ok_or_else(|| io::Error::other("coût hors limites"))?;
        let argon2 = Argon2::new(Algorithm::Argon2id, argon2::Version::V0x13, params);
        let mut out = Zeroizing::new([0; Key::LEN]);
        argon2
            .hash_password_into(passphrase.as_bytes(), &self.salt, &mut *out)
            .map_err(io::Error::other)?;
        Ok(Key::new(&out))
    }
}

#[derive(Debug)]
pub enum Unreadable {
    Damaged,
    Version,
}

pub struct Sealed<'a> {
    pub header: Header,
    /// Tout ce qui précède `body`.
    clear: &'a [u8],
    nonce: &'a [u8; 24],
    body: &'a [u8],
}

pub fn parse(bytes: &[u8]) -> Result<Sealed<'_>, Unreadable> {
    let rest = bytes.strip_prefix(MAGIC).ok_or(Unreadable::Damaged)?;
    let (version, rest) = rest.split_first_chunk().ok_or(Unreadable::Damaged)?;
    if u32::from_le_bytes(*version) != VERSION {
        return Err(Unreadable::Version);
    }
    parse_v1(bytes, rest).ok_or(Unreadable::Damaged)
}

fn parse_v1<'a>(bytes: &'a [u8], rest: &'a [u8]) -> Option<Sealed<'a>> {
    let (len, rest) = rest.split_first_chunk()?;
    let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
    let (header, after_header) = rest.split_at_checked(len)?;
    let (check, after_check) = after_header.split_first_chunk()?;
    let (nonce, body) = after_check.split_first_chunk()?;
    if digest(&[&bytes[..bytes.len() - after_header.len()]]) != *check {
        return None;
    }
    let header: Header = serde_json::from_slice(header).ok()?;
    if let Some(derivation) = &header.derivation {
        derivation.cost.params()?;
    }
    Some(Sealed {
        header,
        clear: &bytes[..bytes.len() - body.len()],
        nonce,
        body,
    })
}

impl Sealed<'_> {
    /// `None` si le contenu a été altéré, ou si ce n'est pas la bonne clé.
    pub fn open(&self, key: &Key) -> Option<Zeroizing<Vec<u8>>> {
        let payload = Payload {
            msg: self.body,
            aad: self.clear,
        };
        let plain = cipher(key).decrypt(&XNonce::from(*self.nonce), payload);
        plain.ok().map(Zeroizing::new)
    }
}

/// Fichier complet, prêt à être écrit.
pub fn seal(header: &Header, key: &Key, plain: &[u8]) -> io::Result<Vec<u8>> {
    let header = serde_json::to_vec(header)?;
    let len = u32::try_from(header.len()).map_err(io::Error::other)?;
    let mut bytes = MAGIC.to_vec();
    bytes.extend(VERSION.to_le_bytes());
    bytes.extend(len.to_le_bytes());
    bytes.extend(header);
    bytes.extend(digest(&[&bytes]));
    let nonce: [u8; 24] = random()?;
    bytes.extend(nonce);
    let payload = Payload {
        msg: plain,
        aad: &bytes,
    };
    let body = cipher(key).encrypt(&XNonce::from(nonce), payload);
    bytes.extend(body.map_err(io::Error::other)?);
    Ok(bytes)
}

fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.expose().into())
}

/// BLAKE2b sur 128 bits, des parties mises bout à bout.
pub fn digest(parts: &[&[u8]]) -> Digest {
    let hasher = blake2::Blake2b::<U16>::new();
    let hasher = parts
        .iter()
        .fold(hasher, |hasher, part| hasher.chain_update(part));
    hasher.finalize().into()
}

pub fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes)
}
