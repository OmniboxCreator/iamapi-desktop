//! Fichiers PFX que personne ne fait en vrai : piégés, coûteux ou contradictoires. Ceux d'OpenSSL et de Windows ont leurs
//! propres essais.

use super::pki;
use crate::net::pfx::{Contents, Refusal, read};
use p12_keystore::{EncryptionAlgorithm, MacAlgorithm};
use pkcs8::der::asn1::OctetString;
use pkcs8::der::oid::db::rfc5911;
use pkcs8::der::{Any, Decode, Encode};
use pkcs8::pkcs5::pbes2::{self, Kdf, Pbkdf2Params, Salt, ScryptParams};
use pkcs8::spki::AlgorithmIdentifierOwned;
use pkcs12::Pfx;
use pkcs12::cms::content_info::{CmsVersion, ContentInfo};
use pkcs12::cms::encrypted_data::EncryptedData;
use pkcs12::cms::enveloped_data::EncryptedContentInfo;
use pkcs12::pbe_params::EncryptedPrivateKeyInfo;
use pkcs12::pfx::Version;
use pkcs12::safe_bag::{SafeBag, SafeContents};

const PHRASE: &str = "clé à accents";
const ENOUGH: u64 = 1_000_000;

fn rounds(rounds: u32) -> Kdf {
    Kdf::Pbkdf2(Pbkdf2Params::hmac_sha256(rounds, &[0; 8]).unwrap())
}

fn seal(kdf: Kdf, content: &[u8]) -> (AlgorithmIdentifierOwned, OctetString) {
    let encryption = pbes2::EncryptionScheme::Aes256Cbc { iv: [0; 16] };
    let parameters = pbes2::Parameters { kdf, encryption };
    let sealed = parameters.encrypt(PHRASE, content).unwrap();
    let algorithm = AlgorithmIdentifierOwned {
        oid: pbes2::PBES2_OID,
        parameters: Some(Any::from_der(&parameters.to_der().unwrap()).unwrap()),
    };
    (algorithm, OctetString::new(sealed).unwrap())
}

fn locked_safe(kdf: Kdf, content: &[u8]) -> ContentInfo {
    let (content_enc_alg, sealed) = seal(kdf, content);
    let data = EncryptedData {
        version: CmsVersion::V0,
        enc_content_info: EncryptedContentInfo {
            content_type: rfc5911::ID_DATA,
            content_enc_alg,
            encrypted_content: Some(sealed),
        },
        unprotected_attrs: None,
    };
    ContentInfo {
        content_type: rfc5911::ID_ENCRYPTED_DATA,
        content: Any::encode_from(&data).unwrap(),
    }
}

fn locked_keys(kdf: Kdf, key: &[u8], count: usize) -> Vec<u8> {
    let (encryption_algorithm, encrypted_data) = seal(kdf, key);
    let key = EncryptedPrivateKeyInfo {
        encryption_algorithm,
        encrypted_data,
    };
    let bag = SafeBag {
        bag_id: pkcs12::PKCS_12_PKCS8_KEY_BAG_OID,
        bag_value: key.to_der().unwrap(),
        bag_attributes: None,
    };
    vec![bag; count].to_der().unwrap()
}

fn file(safes: Vec<ContentInfo>) -> Vec<u8> {
    let safes = OctetString::new(safes.to_der().unwrap()).unwrap();
    let pfx = Pfx {
        version: Version::V3,
        auth_safe: ContentInfo {
            content_type: rfc5911::ID_DATA,
            content: Any::encode_from(&safes).unwrap(),
        },
        mac_data: None,
    };
    pfx.to_der().unwrap()
}

/// Fait par `p12-keystore` : 100 tours par chiffrement et 50 pour le contrôle d'intégrité.
fn usual(algorithm: EncryptionAlgorithm, mac: MacAlgorithm) -> Vec<u8> {
    let store = pki::self_signed("Alice").store();
    let writer = store.writer(PHRASE).encryption_algorithm(algorithm);
    let writer = writer.encryption_iterations(100).mac_iterations(50);
    writer.mac_algorithm(mac).write().unwrap()
}

fn unreadable(read: Result<Contents, Refusal>) -> bool {
    matches!(read, Err(Refusal::Unreadable(_)))
}

/// Un fichier de 20 Kio aux 200 coffres occupait un fil bien après l'envoi, et rien ne l'annonçait. Le compte tient à un tour
/// près, coffres imbriqués compris.
#[test]
fn one_budget_covers_everything_a_file_makes_us_compute() {
    use EncryptionAlgorithm as E;
    let empty = SafeContents::new().to_der().unwrap();
    let scrypt = Kdf::Scrypt(ScryptParams {
        salt: Salt::new([0; 8]).unwrap(),
        cost_parameter: 16,
        block_size: 8,
        parallelization: 3,
        key_length: None,
    });
    let key = pki::self_signed("Alice").key;
    let keys = locked_keys(rounds(70), key.secret_der(), 2);
    let sha1 = MacAlgorithm::HmacSha1;
    for (name, bytes, cost) in [
        (
            "coffres",
            file(vec![locked_safe(rounds(100), &empty); 3]),
            300,
        ),
        (
            "clés dans un coffre",
            file(vec![locked_safe(rounds(100), &keys)]),
            240,
        ),
        ("scrypt", file(vec![locked_safe(scrypt, &empty)]), 768),
        // Certificats et clé, puis contrôle d'intégrité. 24 octets de clé 3DES font deux condensats, et le vecteur un.
        ("AES", usual(E::PbeWithHmacSha256AndAes256, sha1), 250),
        ("3DES", usual(E::PbeWithShaAnd3KeyTripleDesCbc, sha1), 650),
        ("RC2", usual(E::PbeWithShaAnd40BitRc4Cbc, sha1), 450),
    ] {
        assert!(read(&bytes, PHRASE, cost).is_ok(), "{name}");
        assert!(unreadable(read(&bytes, PHRASE, cost - 1)), "{name}");
    }
}

#[test]
fn every_usual_integrity_check_is_understood() {
    let algorithm = EncryptionAlgorithm::PbeWithHmacSha256AndAes256;
    for mac in [
        MacAlgorithm::HmacSha1,
        MacAlgorithm::HmacSha224,
        MacAlgorithm::HmacSha256,
        MacAlgorithm::HmacSha384,
        MacAlgorithm::HmacSha512,
    ] {
        let bytes = usual(algorithm, mac);

        let found = read(&bytes, PHRASE, ENOUGH).unwrap();
        let guessed = read(&bytes, "devinette", ENOUGH);

        assert_eq!((found.certificates.len(), found.keys.len()), (1, 1));
        assert!(matches!(guessed, Err(Refusal::Locked)), "{mac:?}");
    }
    let rare = usual(algorithm, MacAlgorithm::HmacSha512_256);
    assert!(unreadable(read(&rare, PHRASE, ENOUGH)));
}

/// Une phrase fausse rend parfois un remplissage juste, une fois sur 256 : sans contrôle d'intégrité, un contenu illisible
/// met en cause la phrase, pas le fichier.
#[test]
fn nonsense_in_an_unchecked_file_means_a_wrong_passphrase() {
    let nonsense = b"pas du DER";
    let keys = locked_keys(rounds(1), nonsense, 1);
    for content in [&nonsense[..], &keys] {
        let bytes = file(vec![locked_safe(rounds(1), content)]);
        let refused = read(&bytes, PHRASE, ENOUGH);
        assert!(matches!(refused, Err(Refusal::Locked)));
    }
}

/// Des formes permises par la norme, et que nous ne lisons pas : coffre pour une clé publique, fichier signé.
#[test]
fn other_kinds_of_safes_are_not_supported() {
    let mut enveloped = locked_safe(rounds(1), b"");
    enveloped.content_type = rfc5911::ID_ENVELOPED_DATA;
    let mut signed = Pfx::from_der(&file(vec![])).unwrap();
    signed.auth_safe.content_type = rfc5911::ID_SIGNED_DATA;
    for bytes in [file(vec![enveloped]), signed.to_der().unwrap()] {
        assert!(unreadable(read(&bytes, PHRASE, ENOUGH)));
    }
}
