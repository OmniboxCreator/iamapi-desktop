//! Lecture d'un fichier PFX (PKCS#12, RFC 7292) : ses certificats et ses clés, rien d'autre.
//!
//! - Le fichier choisit ce que coûte sa phrase de passe, et peut venir d'une collection : un même budget vaut pour tout ce
//!   qu'il contient. `p12-keystore`, qui ne sert qu'aux essais, borne chaque dérivation et pas leur nombre : 4 Mio en
//!   demanderaient des milliers.
//! - Tout tampon où passent la phrase de passe ou une clé s'efface à sa libération.

use aws_lc_rs::hmac;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit};
use des::TdesEde3;
use pkcs8::PrivateKeyInfoRef;
use pkcs8::der::asn1::{AnyRef, ContextSpecific, OctetString};
use pkcs8::der::oid::db::{rfc5911, rfc5912};
use pkcs8::der::referenced::OwnedToRef;
use pkcs8::der::{Decode, Encode};
use pkcs8::pkcs5::pbes2::Kdf;
use pkcs8::pkcs5::{EncryptionScheme, Error as Pkcs5Error};
use pkcs8::spki::AlgorithmIdentifierOwned;
use pkcs12::cms::content_info::ContentInfo;
use pkcs12::cms::encrypted_data::EncryptedData;
use pkcs12::kdf::{Pkcs12KeyType, derive_key};
use pkcs12::pbe_params::{EncryptedPrivateKeyInfo, Pkcs12PbeParams};
use pkcs12::safe_bag::{SafeBag, SafeContents};
use pkcs12::{CertBag, MacData, Pfx};
use rc2::Rc2;
use rustls::pki_types::CertificateDer;
use sha1::Sha1;
use sha1::digest::block_api::BlockSizeUser;
use sha1::digest::{Digest, FixedOutputReset};
use sha2::{Sha224, Sha256, Sha384, Sha512};
use zeroize::Zeroizing;

/// Ce qu'un fichier peut demander en tout, en tours de PBKDF2 : quelques secondes au plus.
pub(super) const MAX_COST: u64 = 10_000_000;

/// Coût d'une phrase de passe, en tours de PBKDF2. `None` : trop de mémoire, ou chiffrement qui n'est pas pris en charge.
pub(super) fn cost(encryption: &EncryptionScheme) -> Option<u64> {
    const MAX_MEMORY: u64 = 256 * 1024 * 1024;
    // Mesuré : scrypt parcourt à peu près 64 octets pendant un tour.
    const BYTES_PER_ROUND: u64 = 64;
    let EncryptionScheme::Pbes2(parameters) = encryption else {
        return None;
    };
    match &parameters.kdf {
        Kdf::Pbkdf2(derivation) => Some(derivation.iteration_count.into()),
        Kdf::Scrypt(derivation) => {
            let block = 128 * u64::from(derivation.block_size);
            let memory = block.checked_mul(derivation.cost_parameter)?;
            let read = memory.checked_mul(derivation.parallelization.into())?;
            (memory <= MAX_MEMORY).then_some(read / BYTES_PER_ROUND)
        }
        _ => None,
    }
}

#[derive(Debug)]
pub(super) enum Refusal {
    /// Phrase de passe fausse, ou absente.
    Locked,
    /// Fichier abîmé, chiffrement qui n'est pas pris en charge, ou trop coûteux.
    Unreadable(Box<dyn std::error::Error + Send + Sync>),
}

impl<E: std::error::Error + Send + Sync + 'static> From<E> for Refusal {
    fn from(cause: E) -> Self {
        Self::Unreadable(cause.into())
    }
}

fn unsupported() -> Refusal {
    Refusal::Unreadable("PFX : forme ou chiffrement non pris en charge".into())
}

type Opened<T> = std::result::Result<T, Refusal>;

#[derive(Default)]
pub(super) struct Contents {
    pub certificates: Vec<CertificateDer<'static>>,
    /// En PKCS#8.
    pub keys: Vec<Zeroizing<Vec<u8>>>,
}

/// `budget` : [`MAX_COST`], sauf dans les essais.
pub(super) fn read(bytes: &[u8], passphrase: &str, budget: u64) -> Opened<Contents> {
    let pfx = Pfx::from_der(bytes)?;
    // UTF-16, terminé par deux octets nuls (RFC 7292, annexe B.1). La place d'emblée, pour ne pas laisser de copie.
    let mut wide = Zeroizing::new(Vec::with_capacity(2 * passphrase.len() + 2));
    let units = passphrase.encode_utf16().chain([0]);
    wide.extend(units.flat_map(u16::to_be_bytes));
    let mut reader = Reader {
        narrow: passphrase.as_bytes(),
        wide,
        budget,
        is_checked: false,
    };
    match reader.contents(&pfx) {
        // Sans phrase de passe, OpenSSL et Java n'écrivent parfois même pas ces deux octets.
        Err(Refusal::Locked) if passphrase.is_empty() => {
            reader.wide.clear();
            reader.contents(&pfx)
        }
        done => done,
    }
}

struct Reader<'a> {
    /// Phrase de passe en UTF-8, pour PBES2.
    narrow: &'a [u8],
    /// La même, pour le contrôle d'intégrité et l'ancien chiffrement.
    wide: Zeroizing<Vec<u8>>,
    budget: u64,
    /// Le contrôle d'intégrité a prouvé la phrase de passe. Sans lui, une phrase fausse rend une fois sur 256 un remplissage
    /// juste : un contenu illisible la met alors en cause, et non le fichier.
    is_checked: bool,
}

impl Reader<'_> {
    fn contents(&mut self, pfx: &Pfx) -> Opened<Contents> {
        // Un fichier signé au lieu d'être protégé par une phrase de passe a un autre type.
        if pfx.auth_safe.content_type != rfc5911::ID_DATA {
            return Err(unsupported());
        }
        let safes = pfx.auth_safe.content.decode_as::<OctetString>()?;
        if let Some(mac) = &pfx.mac_data {
            self.check(mac, safes.as_bytes())?;
            self.is_checked = true;
        }
        let mut found = Contents::default();
        for safe in Vec::<ContentInfo>::from_der(safes.as_bytes())? {
            for bag in self.bags(&safe)? {
                self.open(bag, &mut found)?;
            }
        }
        Ok(found)
    }

    fn bags(&mut self, safe: &ContentInfo) -> Opened<SafeContents> {
        if safe.content_type == rfc5911::ID_DATA {
            let clear = safe.content.decode_as::<OctetString>()?;
            return Ok(SafeContents::from_der(clear.as_bytes())?);
        }
        if safe.content_type != rfc5911::ID_ENCRYPTED_DATA {
            return Err(unsupported());
        }
        let sealed = safe.content.decode_as::<EncryptedData>()?;
        let sealed = sealed.enc_content_info;
        let content = sealed.encrypted_content.ok_or_else(unsupported)?;
        let clear = self.decrypt(&sealed.content_enc_alg, content.as_bytes())?;
        SafeContents::from_der(&clear).map_err(|cause| match self.is_checked {
            true => cause.into(),
            false => Refusal::Locked,
        })
    }

    fn open(&mut self, bag: SafeBag, found: &mut Contents) -> Opened<()> {
        let value = Zeroizing::new(bag.bag_value);
        match bag.bag_id {
            pkcs12::PKCS_12_CERT_BAG_OID => {
                let bag = ContextSpecific::<CertBag>::from_der(&value)?.value;
                if bag.cert_id == pkcs12::PKCS_12_X509_CERT_OID {
                    let der = bag.cert_value.as_bytes().to_vec();
                    found.certificates.push(der.into());
                }
            }
            pkcs12::PKCS_12_KEY_BAG_OID => {
                let key = ContextSpecific::<AnyRef<'_>>::from_der(&value)?.value;
                found.keys.push(Zeroizing::new(key.to_der()?));
            }
            pkcs12::PKCS_12_PKCS8_KEY_BAG_OID => {
                let key = ContextSpecific::<EncryptedPrivateKeyInfo>::from_der(&value)?.value;
                let sealed = key.encrypted_data.as_bytes();
                let clear = self.decrypt(&key.encryption_algorithm, sealed)?;
                if !self.is_checked && PrivateKeyInfoRef::try_from(&clear[..]).is_err() {
                    return Err(Refusal::Locked);
                }
                found.keys.push(clear);
            }
            // Liste de révocation, autre secret.
            _ => {}
        }
        Ok(())
    }

    /// Contrôle d'intégrité (RFC 7292, section 5.1) : lui seul dit à coup sûr que la phrase de passe est fausse.
    fn check(&mut self, mac: &MacData, content: &[u8]) -> Opened<()> {
        let (algorithm, key) = match mac.mac.algorithm.oid {
            rfc5912::ID_SHA_1 => (
                hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
                self.mac_key::<Sha1>(mac)?,
            ),
            rfc5912::ID_SHA_224 => (hmac::HMAC_SHA224, self.mac_key::<Sha224>(mac)?),
            rfc5912::ID_SHA_256 => (hmac::HMAC_SHA256, self.mac_key::<Sha256>(mac)?),
            rfc5912::ID_SHA_384 => (hmac::HMAC_SHA384, self.mac_key::<Sha384>(mac)?),
            rfc5912::ID_SHA_512 => (hmac::HMAC_SHA512, self.mac_key::<Sha512>(mac)?),
            _ => return Err(unsupported()),
        };
        let key = hmac::Key::new(algorithm, &key);
        let verdict = hmac::verify(&key, content, mac.mac.digest.as_bytes());
        verdict.map_err(|_| Refusal::Locked)
    }

    fn mac_key<D: Digest + FixedOutputReset + BlockSizeUser>(
        &mut self,
        mac: &MacData,
    ) -> Opened<Zeroizing<Vec<u8>>> {
        let size = <D as Digest>::output_size();
        self.derive::<D>(Pkcs12KeyType::Mac, &mac.mac_salt, mac.iterations, size)
    }

    fn decrypt(
        &mut self,
        algorithm: &AlgorithmIdentifierOwned,
        sealed: &[u8],
    ) -> Opened<Zeroizing<Vec<u8>>> {
        let mut data = Zeroizing::new(sealed.to_vec());
        let size = match algorithm.oid {
            pkcs12::PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC => {
                self.decrypt_old::<TdesEde3>(algorithm, 24, &mut data)?
            }
            // 40 bits.
            pkcs12::PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC => {
                self.decrypt_old::<Rc2>(algorithm, 5, &mut data)?
            }
            _ => {
                let scheme = EncryptionScheme::try_from(algorithm.owned_to_ref())?;
                self.spend(cost(&scheme))?;
                match scheme.decrypt_in_place(self.narrow, &mut data) {
                    Ok(clear) => clear.len(),
                    Err(Pkcs5Error::DecryptFailed) => return Err(Refusal::Locked),
                    Err(cause) => return Err(cause.into()),
                }
            }
        };
        data.truncate(size);
        Ok(data)
    }

    /// Chiffrement d'avant PBES2 (RFC 7292, annexe C). Déchiffre sur place, et rend la taille du texte clair.
    fn decrypt_old<C: KeyInit + BlockCipherDecrypt>(
        &mut self,
        algorithm: &AlgorithmIdentifierOwned,
        key_size: usize,
        data: &mut [u8],
    ) -> Opened<usize> {
        let parameters = algorithm.parameters.as_ref().ok_or_else(unsupported)?;
        let Pkcs12PbeParams { salt, iterations } = parameters.decode_as()?;
        let key = self.derive::<Sha1>(Pkcs12KeyType::EncryptionKey, &salt, iterations, key_size)?;
        let vector = self.derive::<Sha1>(Pkcs12KeyType::Iv, &salt, iterations, 8)?;
        let cipher = cbc::Decryptor::<C>::new_from_slices(&key, &vector)?;
        let clear = cipher.decrypt_padded::<Pkcs7>(data);
        clear.map(<[u8]>::len).map_err(|_| Refusal::Locked)
    }

    /// Dérivation propre à ce format (RFC 7292, annexe B.2).
    fn derive<D: Digest + FixedOutputReset + BlockSizeUser>(
        &mut self,
        kind: Pkcs12KeyType,
        salt: &OctetString,
        rounds: i32,
        size: usize,
    ) -> Opened<Zeroizing<Vec<u8>>> {
        // Tous les tours recommencent pour chaque condensat dont la clé est faite.
        let digests = size.div_ceil(<D as Digest>::output_size()) as u64;
        self.spend(u64::try_from(rounds).ok().map(|rounds| rounds * digests))?;
        let key = derive_key::<D>(&self.wide, salt.as_bytes(), kind, rounds, size)?;
        Ok(Zeroizing::new(key))
    }

    /// `None` : refusé d'office.
    fn spend(&mut self, cost: Option<u64>) -> Opened<()> {
        let left = cost.and_then(|cost| self.budget.checked_sub(cost));
        self.budget =
            left.ok_or_else(|| Refusal::Unreadable("PFX trop coûteux à ouvrir".into()))?;
        Ok(())
    }
}
