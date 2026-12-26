//! Liaison de canal `tls-server-end-point` (RFC 5929, section 4.1) : elle lie l'authentification au certificat reçu. Un intermédiaire
//! qui la relaie sous le sien est alors refusé. Un proxy qui déchiffre TLS aussi : c'est son rôle.

use aws_lc_rs::digest::{SHA224, SHA256, SHA384, SHA512, digest};
use x509_parser::prelude::{FromDer, X509Certificate};
use x509_parser::signature_algorithm::SignatureAlgorithm;

/// `certificate` : celui du serveur, en DER. `None` : la norme ne définit rien pour lui (Ed25519) ; l'authentification s'en passe.
pub fn tls_server_end_point(certificate: &[u8]) -> Option<Vec<u8>> {
    let (_, parsed) = X509Certificate::from_der(certificate).ok()?;
    let signature = &parsed.signature_algorithm;
    let oid = match SignatureAlgorithm::try_from(signature).ok()? {
        SignatureAlgorithm::RSASSA_PSS(params) => params.hash_algorithm_oid().to_id_string(),
        _ => signature.algorithm.to_id_string(),
    };
    // Signature RSA, ECDSA ou DSA, puis l'empreinte seule, que nomme RSA-PSS.
    let algorithm = match oid.as_str() {
        // MD5 et SHA-1 sont remplacés par SHA-256.
        "1.2.840.113549.1.1.4"
        | "1.2.840.113549.1.1.5"
        | "1.2.840.10045.4.1"
        | "1.2.840.10040.4.3"
        | "1.3.14.3.2.26" => &SHA256,
        "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" | "2.16.840.1.101.3.4.2.1" => &SHA256,
        "1.2.840.113549.1.1.14" | "1.2.840.10045.4.3.1" | "2.16.840.1.101.3.4.2.4" => &SHA224,
        "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" | "2.16.840.1.101.3.4.2.2" => &SHA384,
        "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" | "2.16.840.1.101.3.4.2.3" => &SHA512,
        _ => return None,
    };
    let hash = digest(algorithm, certificate);
    Some([b"tls-server-end-point:", hash.as_ref()].concat())
}

/// `SEC_CHANNEL_BINDINGS` : huit entiers de 32 bits (types, longueurs, positions), puis les données.
pub fn sec_channel_bindings(data: &[u8]) -> Vec<u8> {
    const HEADER: u32 = 32;
    let size = u32::try_from(data.len()).unwrap_or_default();
    let header = [0, 0, 0, 0, 0, 0, size, HEADER];
    let header = header.into_iter().flat_map(u32::to_le_bytes);
    header.chain(data.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::tests::pki::self_signed;
    use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

    const RSA: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01";
    const ECDSA: &[u8] = b"\x2a\x86\x48\xce\x3d\x04";
    const DSA_SHA1: &[u8] = b"\x2a\x86\x48\xce\x38\x04\x03";
    const ED25519: &[u8] = b"\x2b\x65\x70";
    const SHA2: &[u8] = b"\x60\x86\x48\x01\x65\x03\x04\x02";
    const NULL: &[u8] = &[5, 0];

    fn der(tag: u8, content: &[u8]) -> Vec<u8> {
        let size = content.len();
        let length = match size {
            0..128 => vec![size as u8],
            128..256 => vec![0x81, size as u8],
            _ => vec![0x82, (size >> 8) as u8, size as u8],
        };
        [&[tag][..], &length, content].concat()
    }

    /// Nom d'un algorithme : son identifiant, en deux morceaux, et son paramètre.
    fn named(family: &[u8], last: &[u8], parameter: &[u8]) -> Vec<u8> {
        let oid = der(6, &[family, last].concat());
        der(0x30, &[&oid, parameter].concat())
    }

    /// RSA-PSS nomme son empreinte en paramètre.
    fn pss(hash: &[u8]) -> Vec<u8> {
        named(RSA, &[10], &der(0x30, hash))
    }

    /// Certificat qui se dit signé ainsi. Personne ne contrôle ici la signature elle-même.
    fn signed(algorithm: &[u8]) -> Vec<u8> {
        let identity = self_signed("a.test");
        let (_, parsed) = X509Certificate::from_der(&identity.chain[0]).unwrap();
        let content = parsed.tbs_certificate.as_ref();
        der(0x30, &[content, algorithm, &der(3, &[0; 9])].concat())
    }

    /// Par `sha2`, et non par la bibliothèque qu'emploie ce module.
    fn hash(bits: u32, bytes: &[u8]) -> Vec<u8> {
        match bits {
            224 => Sha224::digest(bytes).to_vec(),
            256 => Sha256::digest(bytes).to_vec(),
            384 => Sha384::digest(bytes).to_vec(),
            _ => Sha512::digest(bytes).to_vec(),
        }
    }

    /// RFC 5929, section 4.1 : l'empreinte est celle de la signature du certificat, SHA-256 à la place de MD5 et de SHA-1. Identifiants
    /// des RFC 3279, 4055, 5758 et 8410.
    #[test]
    fn a_certificate_is_hashed_as_it_was_signed() {
        let of_pss = |last| pss(&der(0xa0, &named(SHA2, &[last], NULL)));
        for (algorithm, bits) in [
            (named(RSA, &[4], NULL), 256),
            (named(RSA, &[5], NULL), 256),
            (named(RSA, &[14], NULL), 224),
            (named(RSA, &[11], NULL), 256),
            (named(RSA, &[12], NULL), 384),
            (named(RSA, &[13], NULL), 512),
            (named(ECDSA, &[1], &[]), 256),
            (named(ECDSA, &[3, 1], &[]), 224),
            (named(ECDSA, &[3, 2], &[]), 256),
            (named(ECDSA, &[3, 3], &[]), 384),
            (named(ECDSA, &[3, 4], &[]), 512),
            (named(DSA_SHA1, &[], &[]), 256),
            // Sans paramètre, SHA-1.
            (pss(&[]), 256),
            (of_pss(4), 224),
            (of_pss(1), 256),
            (of_pss(2), 384),
            (of_pss(3), 512),
        ] {
            let certificate = signed(&algorithm);
            let expected = [b"tls-server-end-point:", &hash(bits, &certificate)[..]].concat();
            assert_eq!(
                tls_server_end_point(&certificate),
                Some(expected),
                "{algorithm:x?}"
            );
        }
        // Ed25519 ne nomme aucune empreinte.
        let without = signed(&named(ED25519, &[], &[]));
        assert_eq!(tls_server_end_point(&without), None);
        assert_eq!(tls_server_end_point(b"illisible"), None);
    }
}
