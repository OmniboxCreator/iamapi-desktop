//! Signature d'une requête, au moment où elle part (F-AUTH-14 à F-AUTH-17).
//!
//! `net` appelle [`sign`] à chaque étape, juste avant de l'envoyer : l'heure et le hasard sont ceux de l'envoi. Une étape
//! redirigée vers la même origine est donc signée de nouveau ; vers une autre, elle ne l'est plus.
//!
//! La signature porte sur ce qui part, à l'octet près : adresse non réécrite, en-tête `Host` envoyé, corps lu en flux par
//! `net`, qui n'en donne ici que l'empreinte.

mod aws;
mod edge_grid;
mod oauth1;
mod profile;
#[cfg(test)]
pub(crate) mod tests;
mod wsse;

use crate::error::{Code, Error, Result};
use crate::request::signing::{Signing, X_AMZ_HASH};
use crate::request::{AllowedProfile, Header, HeaderOrigin, Resolved};
use crate::vault::{MASK, Secret};
use aws_lc_rs::digest::{Algorithm, Digest, SHA256};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use std::borrow::Cow;
use std::io;
use std::path::Path;
use time::OffsetDateTime;
use tokio::io::AsyncReadExt;
use zeroize::Zeroizing;

/// Seuls caractères qu'AWS et OAuth 1.0 laissent tels quels (RFC 3986, « unreserved »).
const RESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Heure et hasard d'une signature.
pub(crate) struct Moment {
    pub time: OffsetDateTime,
    pub random: [u8; 16],
}

impl Moment {
    pub fn now() -> Result<Self> {
        let mut random = [0; 16];
        // Sans hasard, un nonce resservirait : le serveur ne verrait plus une requête rejouée.
        getrandom::fill(&mut random).map_err(|cause| {
            Error::new(Code::SignaturesRandom, []).caused_by(io::Error::other(cause))
        })?;
        let time = OffsetDateTime::now_utc();
        Ok(Self { time, random })
    }

    pub fn nonce(&self) -> String {
        hex(&self.random)
    }

    /// `20261223`
    fn day(&self) -> String {
        let (year, month, day) = self.time.to_calendar_date();
        format!("{year:04}{:02}{day:02}", u8::from(month))
    }

    /// `13:20:15`
    fn clock(&self) -> String {
        let (hour, minute, second) = self.time.to_hms();
        format!("{hour:02}:{minute:02}:{second:02}")
    }
}

/// Accord dont l'envoi aurait besoin pour signer avec un profil AWS du poste, à demander avant : [`send`](crate::net) le
/// refuserait. Rien pour un hôte tiré d'un secret, qui ne se montre ni ne s'enregistre.
pub fn profile_wanted(request: &Resolved) -> Option<AllowedProfile> {
    let Some(Signing::AwsV4 {
        config,
        allowed,
        is_host_secret,
        ..
    }) = &request.signing
    else {
        return None;
    };
    let (url, headers) = (&request.url, &request.headers);
    let wanted = aws::unagreed(config, allowed, *is_host_secret, url, headers).ok()??;
    (wanted.host != MASK).then_some(wanted)
}

/// Requête à signer, puis signée.
pub(crate) struct Message<'a> {
    pub method: &'a str,
    pub url: String,
    pub headers: Vec<Header>,
    /// Formulaire envoyé, si le corps en est un. Possédé : la signature l'a complété.
    pub form: Option<Cow<'a, str>>,
    /// Secrets lus ou calculés ici, à masquer comme ceux de `Resolved`.
    pub secrets: Vec<Secret>,
}

impl Message<'_> {
    /// Valeur d'un en-tête qui n'est pas de la signature.
    fn written(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        let header = headers.find(|one| one.origin != HeaderOrigin::Auth && one.is(name))?;
        Some(&header.value)
    }

    /// Remplit l'en-tête annoncé, ou l'ajoute.
    fn set(&mut self, name: &str, value: String, sensitive: bool) {
        let mut headers = self.headers.iter_mut();
        match headers.find(|one| one.origin == HeaderOrigin::Auth && one.is(name)) {
            Some(header) => header.value = value,
            None => self.headers.push(Header {
                sensitive,
                ..Header::automatic(name, value, HeaderOrigin::Auth)
            }),
        }
    }

    /// Pose la valeur qui authentifie la requête. `signature` : ce qu'un serveur en répéterait seul.
    fn authenticate(&mut self, name: &str, value: String, signature: &str) {
        self.hide(signature);
        self.hide(&value);
        self.set(name, value, true);
    }

    fn hide(&mut self, text: &str) {
        self.secrets.push(Secret::new(text));
    }
}

/// Empreinte du corps dont cette signature a besoin : algorithme, et nombre d'octets à lire au plus. Aucune pour un corps
/// vide : EdgeGrid n'en met pas, les autres prennent celle d'un texte vide.
pub(crate) fn hashed(
    signing: &Signing,
    message: &Message,
    is_empty: bool,
) -> Option<(&'static Algorithm, u64)> {
    if is_empty {
        return None;
    }
    match signing {
        // L'utilisateur peut la donner lui-même, ou écrire `UNSIGNED-PAYLOAD`.
        Signing::AwsV4 { .. } => {
            let is_given = message.written(X_AMZ_HASH).is_some();
            (!is_given).then_some((&SHA256, u64::MAX))
        }
        Signing::OAuth1 { config, .. } => {
            let is_wanted = oauth1::has_body_hash(config, message);
            is_wanted.then(|| (oauth1::algorithm(config), u64::MAX))
        }
        Signing::Wsse(_) => None,
        Signing::EdgeGrid(config) => {
            let limit = edge_grid::max_body(config);
            (message.method == "POST").then_some((&SHA256, limit))
        }
    }
}

/// `body` : empreinte demandée par [`hashed`]. `None` aussi pour un corps vide.
pub(crate) async fn sign(
    signing: &Signing,
    message: &mut Message<'_>,
    body: Option<Digest>,
    moment: &Moment,
) -> Result<()> {
    match signing {
        Signing::AwsV4 {
            config,
            files,
            allowed,
            is_host_secret,
        } => {
            aws::agreed(config, allowed, *is_host_secret, message)?;
            aws::sign(config, files, message, body, moment).await
        }
        Signing::OAuth1 { config, key } => {
            oauth1::sign(config, key.as_ref(), message, body, moment).await
        }
        Signing::Wsse(config) => {
            wsse::sign(config, message, moment);
            Ok(())
        }
        Signing::EdgeGrid(config) => edge_grid::sign(config, message, body, moment),
    }
}

/// Petit fichier de texte. Au-delà de `max` octets, une erreur.
async fn read(path: &Path, max: u64) -> io::Result<Zeroizing<String>> {
    // D'un coup : un tampon qui grandit laisserait des morceaux de clé en mémoire.
    let file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    if size > max {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut text = Zeroizing::new(String::with_capacity(size as usize + 1));
    file.take(max).read_to_string(&mut text).await?;
    Ok(text)
}

pub(crate) fn encoded(bytes: &[u8]) -> String {
    percent_encode(bytes, RESERVED).to_string()
}

/// Paires d'une adresse ou d'un formulaire, lues comme un navigateur les écrit (`+` vaut une espace), puis encodées selon
/// la RFC 3986.
fn pairs(text: &str) -> impl Iterator<Item = (String, String)> {
    let part = |text: &str| {
        let text = text.replace('+', " ");
        encoded(&Cow::from(percent_decode_str(&text)))
    };
    let pairs = text.split('&').filter(|pair| !pair.is_empty());
    pairs.map(move |pair| {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        (part(name), part(value))
    })
}

/// Chemin, au moins `/`, et requête sans son « ? ».
fn path_and_query(target: &str) -> (&str, &str) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    (if path.is_empty() { "/" } else { path }, query)
}

/// Blancs des bords retirés, les autres réduits à une espace.
fn one_spaced(value: &str) -> String {
    let words: Vec<_> = value.split_ascii_whitespace().collect();
    words.join(" ")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
