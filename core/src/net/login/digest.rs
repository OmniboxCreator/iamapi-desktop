//! Digest (RFC 7616) : MD5, SHA-256 et SHA-512-256, avec ou sans `-sess`, `auth` et `auth-int`. Bruno 4.4.0 ne connaît que MD5.
//!
//! Le défi vient d'un serveur peut-être hostile. Ses textes sont gardés en octets, tels quels : un ancien serveur écrit son
//! `realm` en ISO-8859-1, et c'est sur ces octets-là qu'il calcule.

use super::challenge::Offer;
use crate::error::Result;
use crate::net::upload::Upload;
use crate::request::Body;
use crate::signatures::Moment;
use crate::vault::Secret;
use aws_lc_rs::digest::{Context, SHA256, SHA512_256};
use md5::{Digest as _, Md5};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};
use zeroize::Zeroizing;

/// `realm`, `nonce` et `opaque` réunis, en octets : ils reviennent tous dans notre réponse.
const MAX_ECHO: usize = 8 * 1024;

/// Caractères laissés tels quels dans `username*` (RFC 5987, « attr-char »).
const ENCODED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'!')
    .remove(b'#')
    .remove(b'$')
    .remove(b'&')
    .remove(b'+')
    .remove(b'-')
    .remove(b'.')
    .remove(b'^')
    .remove(b'_')
    .remove(b'`')
    .remove(b'|')
    .remove(b'~');

/// Du plus faible au plus fort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Algorithm {
    Md5,
    Sha256,
    Sha512_256,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protection {
    /// Défi sans `qop`, de la RFC 2069.
    Absent,
    Auth,
    /// Le corps est compris dans l'empreinte.
    AuthInt,
}

pub struct Challenge {
    algorithm: Algorithm,
    is_session: bool,
    protection: Protection,
    realm: Vec<u8>,
    nonce: Vec<u8>,
    opaque: Option<Vec<u8>>,
    is_utf8: bool,
    has_user_hash: bool,
    /// Notre nonce précédent a vieilli : les identifiants ne sont pas en cause.
    pub is_stale: bool,
    /// Le même tant que ce défi sert : `-sess` l'exige, et rien ne l'interdit aux autres.
    client_nonce: String,
    /// Réponses déjà données à ce défi.
    count: u32,
}

/// Ce que l'empreinte couvre.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub method: &'a str,
    /// Cible exacte de la ligne de requête.
    pub target: &'a str,
    pub body: &'a Body,
}

enum Hasher {
    Md5(Md5),
    Sha(Context),
}

impl Algorithm {
    fn hasher(self) -> Hasher {
        match self {
            Self::Md5 => Hasher::Md5(Md5::new()),
            Self::Sha256 => Hasher::Sha(Context::new(&SHA256)),
            Self::Sha512_256 => Hasher::Sha(Context::new(&SHA512_256)),
        }
    }

    /// Empreinte de ces morceaux, séparés par des deux-points.
    fn hash(self, parts: &[&[u8]]) -> Zeroizing<String> {
        let mut hasher = self.hasher();
        for (rank, part) in parts.iter().enumerate() {
            if rank > 0 {
                hasher.update(b":");
            }
            hasher.update(part);
        }
        hasher.finish()
    }

    fn name(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha256 => "SHA-256",
            Self::Sha512_256 => "SHA-512-256",
        }
    }
}

impl Hasher {
    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Md5(hash) => hash.update(bytes),
            Self::Sha(hash) => hash.update(bytes),
        }
    }

    fn finish(self) -> Zeroizing<String> {
        let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Zeroizing::new(match self {
            Self::Md5(hash) => hex(&hash.finalize()),
            Self::Sha(hash) => hex(hash.finish().as_ref()),
        })
    }
}

impl Challenge {
    /// Le plus fort des défis que nous savons relever ; à force égale, le premier.
    pub fn strongest(offers: &[Offer]) -> Result<Option<Self>> {
        let mut best: Option<Self> = None;
        for offer in offers.iter().filter(|offer| offer.is("Digest")) {
            let read = Self::read(offer)?;
            let is_better = |one: &Self| best.as_ref().is_none_or(|b| one.algorithm > b.algorithm);
            if let Some(read) = read.filter(is_better) {
                best = Some(read);
            }
        }
        Ok(best)
    }

    /// `None` : incomplet, démesuré, ou d'une sorte inconnue.
    fn read(offer: &Offer) -> Result<Option<Self>> {
        let named = offer.param("algorithm").unwrap_or(b"MD5");
        let named = String::from_utf8_lossy(named).to_ascii_uppercase();
        let (name, is_session) = match named.strip_suffix("-SESS") {
            Some(name) => (name, true),
            None => (&*named, false),
        };
        let all = [Algorithm::Md5, Algorithm::Sha256, Algorithm::Sha512_256];
        let algorithm = all.into_iter().find(|one| one.name() == name);
        let (Some(algorithm), Some(protection)) = (algorithm, Protection::read(offer)) else {
            return Ok(None);
        };
        let (Some(realm), Some(nonce)) = (offer.param("realm"), offer.param("nonce")) else {
            return Ok(None);
        };
        let opaque = offer.param("opaque");
        if realm.len() + nonce.len() + opaque.map_or(0, <[u8]>::len) > MAX_ECHO {
            return Ok(None);
        }
        let is = |name, expected: &str| {
            let value = offer.param(name);
            value.is_some_and(|value| value.eq_ignore_ascii_case(expected.as_bytes()))
        };
        Ok(Some(Self {
            algorithm,
            is_session,
            protection,
            realm: realm.to_vec(),
            nonce: nonce.to_vec(),
            opaque: opaque.map(<[u8]>::to_vec),
            is_utf8: is("charset", "UTF-8"),
            has_user_hash: is("userhash", "true"),
            is_stale: is("stale", "true"),
            client_nonce: Moment::now()?.nonce(),
            count: 0,
        }))
    }

    /// Valeur de l'en-tête, et ce qu'un serveur en répéterait seul.
    pub async fn answer(
        &mut self,
        (user, password): (&str, &Secret),
        asked: Asked<'_>,
    ) -> Result<(Vec<u8>, String)> {
        self.count += 1;
        let count = format!("{:08x}", self.count);
        let proof = self.proof((user, password), asked, &count).await?;
        let mut header = b"Digest ".to_vec();
        if self.has_user_hash {
            let hashed = self.algorithm.hash(&[user.as_bytes(), &self.realm]);
            quoted(&mut header, "username", hashed.as_bytes());
            header.extend(b", userhash=true");
        } else if self.is_utf8 && !user.is_ascii() {
            let encoded = percent_encode(user.as_bytes(), ENCODED);
            header.extend(format!("username*=UTF-8''{encoded}").bytes());
        } else {
            quoted(&mut header, "username", user.as_bytes());
        }
        for (name, value) in [
            ("realm", &*self.realm),
            ("nonce", &self.nonce),
            ("uri", asked.target.as_bytes()),
            ("response", proof.as_bytes()),
        ] {
            header.extend(b", ");
            quoted(&mut header, name, value);
        }
        let session = if self.is_session { "-sess" } else { "" };
        header.extend(format!(", algorithm={}{session}", self.algorithm.name()).bytes());
        if let Some(name) = self.protection.name() {
            header.extend(format!(", qop={name}, nc={count}").bytes());
        }
        if self.protection != Protection::Absent || self.is_session {
            header.extend(b", ");
            quoted(&mut header, "cnonce", self.client_nonce.as_bytes());
        }
        if let Some(opaque) = &self.opaque {
            header.extend(b", ");
            quoted(&mut header, "opaque", opaque);
        }
        Ok((header, proof.to_string()))
    }

    /// Paramètre `response` (RFC 7616, section 3.4.1).
    async fn proof(
        &self,
        (user, password): (&str, &Secret),
        asked: Asked<'_>,
        count: &str,
    ) -> Result<Zeroizing<String>> {
        let hash = |parts: &[&[u8]]| self.algorithm.hash(parts);
        let password = password.expose().as_bytes();
        let (nonce, client) = (&*self.nonce, self.client_nonce.as_bytes());
        let mut secret = hash(&[user.as_bytes(), &self.realm, password]);
        if self.is_session {
            secret = hash(&[secret.as_bytes(), nonce, client]);
        }
        let (method, target) = (asked.method.as_bytes(), asked.target.as_bytes());
        let request = match self.protection {
            Protection::AuthInt => {
                let body = self.body(asked.body).await?;
                hash(&[method, target, body.as_bytes()])
            }
            Protection::Absent | Protection::Auth => hash(&[method, target]),
        };
        let request = request.as_bytes();
        Ok(match self.protection.name() {
            None => hash(&[secret.as_bytes(), nonce, request]),
            Some(name) => {
                let (count, name) = (count.as_bytes(), name.as_bytes());
                hash(&[secret.as_bytes(), nonce, count, client, name, request])
            }
        })
    }

    /// Un fichier changé avant l'envoi donne une empreinte que le serveur refusera.
    async fn body(&self, body: &Body) -> Result<Zeroizing<String>> {
        let mut upload = Upload::open(body).await?;
        let mut hasher = self.algorithm.hasher();
        while let Some(piece) = upload.piece().await {
            hasher.update(&piece?);
            // Un corps en mémoire ne rend jamais la main : ni annulation, ni délai.
            tokio::task::yield_now().await;
        }
        Ok(hasher.finish())
    }
}

impl Protection {
    /// `auth` d'abord, comme les navigateurs : `auth-int` lit le corps deux fois. `None` : rien de connu.
    fn read(offer: &Offer) -> Option<Self> {
        let Some(offered) = offer.param("qop") else {
            return Some(Self::Absent);
        };
        let has = |name: &[u8]| {
            let mut names = offered.split(|&byte| byte == b',');
            names.any(|one| one.trim_ascii().eq_ignore_ascii_case(name))
        };
        match has(b"auth") {
            true => Some(Self::Auth),
            false => has(b"auth-int").then_some(Self::AuthInt),
        }
    }

    fn name(self) -> Option<&'static str> {
        match self {
            Self::Absent => None,
            Self::Auth => Some("auth"),
            Self::AuthInt => Some("auth-int"),
        }
    }
}

fn quoted(header: &mut Vec<u8>, name: &str, value: &[u8]) {
    header.extend(name.bytes());
    header.extend(b"=\"");
    for &byte in value {
        if matches!(byte, b'"' | b'\\') {
            header.push(b'\\');
        }
        header.push(byte);
    }
    header.push(b'"');
}

#[cfg(test)]
mod tests;
