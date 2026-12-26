//! Serveur NTLM des essais, écrit d'après MS-NLMP : il contrôle la réponse NTLMv2, l'intégrité des trois messages (MIC) et la
//! liaison de canal. Il ne partage aucun calcul avec la bibliothèque `sspi` ni avec Windows ; les exemples de la norme le contrôlent.

use hmac::{Hmac, KeyInit, Mac};
use md4::Md4;
use md5::{Digest, Md5};
use rc4::{Rc4, StreamCipher};

type Hash = [u8; 16];

const CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
/// Ceux d'un serveur Windows : Unicode, signature, session étendue, échange de clé de 128 bits (section 2.2.2.5).
const FLAGS: u32 = 0xe289_8215;
/// Paires de `TargetInfo` (section 2.2.2.1).
const COMPUTER: u16 = 1;
const DOMAIN: u16 = 2;
const AV_FLAGS: u16 = 6;
const TIMESTAMP: u16 = 7;
const BINDING: u16 = 10;
/// Place du MIC dans le message 3.
const MIC: std::ops::Range<usize> = 72..88;

/// Une connexion, vue du serveur.
pub struct Acceptor {
    /// Nom et mot de passe ; le domaine est celui que donne le client.
    pub account: (&'static str, &'static str),
    /// Liaison exigée : `tls-server-end-point:` et l'empreinte du certificat.
    pub binding: Option<Vec<u8>>,
    messages: Vec<Vec<u8>>,
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> Hash {
    let mut mac = Hmac::<Md5>::new_from_slice(key).unwrap();
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().into()
}

/// `NTOWFv2` (section 3.3.2).
fn owner_key((user, domain, password): (&str, &str, &str)) -> Hash {
    let secret = Md4::digest(utf16(password));
    hmac(&secret, &[&utf16(&user.to_uppercase()), &utf16(domain)])
}

fn decrypted(key: &Hash, bytes: &[u8]) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    Rc4::new_from_slice(key)
        .unwrap()
        .apply_keystream(&mut bytes);
    bytes
}

fn number(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rev()
        .fold(0, |sum, &byte| sum << 8 | usize::from(byte))
}

/// Champ désigné par sa longueur et sa position, à cet endroit du message.
fn field(message: &[u8], at: usize) -> &[u8] {
    let (length, start) = (
        number(&message[at..at + 2]),
        number(&message[at + 4..at + 8]),
    );
    &message[start..start + length]
}

fn text(bytes: &[u8]) -> String {
    let units: Vec<_> = bytes.chunks(2).map(|two| number(two) as u16).collect();
    String::from_utf16(&units).unwrap()
}

fn pairs(list: &[(u16, &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (kind, value) in list.iter().chain(&[(0, &[][..])]) {
        bytes.extend(kind.to_le_bytes());
        bytes.extend((value.len() as u16).to_le_bytes());
        bytes.extend(*value);
    }
    bytes
}

fn pair(mut list: &[u8], wanted: u16) -> Option<&[u8]> {
    loop {
        let (kind, length) = (number(&list[..2]), number(&list[2..4]));
        match kind {
            0 => return None,
            _ if kind == usize::from(wanted) => return Some(&list[4..4 + length]),
            _ => list = &list[4 + length..],
        }
    }
}

/// Message 2 (section 2.2.1.2). Sa date oblige le client à joindre un MIC.
fn challenge() -> Vec<u8> {
    let target = utf16("ATELIER");
    let date = 133_800_000_000_000_000_u64.to_le_bytes();
    let info = pairs(&[
        (DOMAIN, &target),
        (COMPUTER, &utf16("SERVEUR")),
        (TIMESTAMP, &date),
    ]);
    let place = |length: usize, start: usize| {
        let length = (length as u16).to_le_bytes();
        [&length[..], &length, &(start as u32).to_le_bytes()].concat()
    };
    [
        b"NTLMSSP\0\x02\0\0\0",
        &*place(target.len(), 56),
        &FLAGS.to_le_bytes(),
        &CHALLENGE,
        &[0; 8],
        &place(info.len(), 56 + target.len()),
        // Version 10.0, révision 15.
        &[10, 0, 0x61, 0x4a, 0, 0, 0, 15],
        &target,
        &info,
    ]
    .concat()
}

impl Acceptor {
    pub fn new(account: (&'static str, &'static str), binding: Option<Vec<u8>>) -> Self {
        Self {
            account,
            binding,
            messages: Vec::new(),
        }
    }

    /// Le défi à rendre, puis `None` quand le client est reconnu ; sinon, la raison du refus.
    pub fn step(&mut self, message: &[u8]) -> Result<Option<Vec<u8>>, &'static str> {
        assert!(message.starts_with(b"NTLMSSP\0"), "{message:?}");
        match message[8] {
            1 => self.messages = vec![message.to_vec(), challenge()],
            3 if self.messages.len() == 2 => {
                let first = std::mem::take(&mut self.messages);
                return self.check(&first[0], &first[1], message).map(|()| None);
            }
            _ => return Err("message hors de propos sur cette connexion"),
        }
        Ok(Some(self.messages[1].clone()))
    }

    /// Message 3 (section 2.2.1.3), jugé comme le ferait un serveur qui exige tout.
    fn check(&self, first: &[u8], second: &[u8], third: &[u8]) -> Result<(), &'static str> {
        let (response, domain, user) = (field(third, 20), field(third, 28), field(third, 36));
        let (name, password) = self.account;
        if response.len() < 48 || !text(user).eq_ignore_ascii_case(name) {
            return Err("compte inconnu");
        }
        let key = owner_key((name, &text(domain), password));
        let (proof, asked) = response.split_at(16);
        if hmac(&key, &[&CHALLENGE, asked]) != proof {
            return Err("mot de passe faux");
        }
        let session = hmac(&key, &[proof]);
        let session = match field(third, 52) {
            [] => session.to_vec(),
            encrypted => decrypted(&session, encrypted),
        };
        let info = &asked[28..];
        let mut bare = third.to_vec();
        bare[MIC].fill(0);
        let has_mic = pair(info, AV_FLAGS).is_some_and(|flags| flags[0] & 2 != 0);
        if !has_mic || hmac(&session, &[first, second, &bare]) != third[MIC] {
            return Err("contrôle d'intégrité faux");
        }
        let Some(data) = &self.binding else {
            return Ok(());
        };
        let wanted =
            Md5::digest([&[0; 16][..], &(data.len() as u32).to_le_bytes(), &**data].concat());
        match pair(info, BINDING) == Some(&wanted) {
            true => Ok(()),
            false => Err("liaison de canal fausse"),
        }
    }
}

/// Section 4.2.4 : ce serveur calcule comme la norme.
#[test]
fn the_server_agrees_with_the_examples_of_the_specification() {
    let info = pairs(&[(DOMAIN, &utf16("Domain")), (COMPUTER, &utf16("Server"))]);
    let asked = [
        &[1, 1, 0, 0, 0, 0, 0, 0][..],
        &[0; 8],
        &[0xaa; 8],
        &[0; 4],
        &info,
        &[0; 4],
    ]
    .concat();
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };

    let key = owner_key(("User", "Domain", "Password"));
    let proof = hmac(&key, &[&CHALLENGE, &asked]);
    let session = hmac(&key, &[&proof]);

    assert_eq!(hex(&key), "0c868a403bfd7a93a3001ef22ef02e3f");
    assert_eq!(hex(&proof), "68cd0ab851e51c96aabc927bebef6a1c");
    assert_eq!(hex(&session), "8de40ccadbc14a82f15cb0ad0de95ca3");
    // RC4 chiffre et déchiffre de même.
    let encrypted = decrypted(&session, &[0x55; 16]);
    assert_eq!(hex(&encrypted), "c5dad2544fc9799094ce1ce90bc9d03e");
}
