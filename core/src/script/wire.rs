//! Messages entre le parent et l'enfant : quatre octets de longueur, puis du JSON.
//!
//! Chacun porte le numéro du script en cours : un message d'un autre script est ignoré par l'enfant, et fait jeter l'enfant par le
//! parent. L'enfant est tenu pour hostile : types stricts, taille contrôlée avant de lire, mémoire prise au fil des octets reçus.

use super::{
    Changes, Cookie, CookieCall, Incoming, Level, Outgoing, Page, Request, Response, Scope, json,
};
use crate::i18n::Lang;
use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::io::{self, ErrorKind, Read, Write};
use std::net::IpAddr;
use tokio::io::{AsyncRead, AsyncReadExt};
use zeroize::Zeroizing;

/// De quoi porter un corps de réponse au plus grand, chaque octet échappé, et le reste.
pub(super) const TO_CHILD: usize = 128 << 20;
/// Une requête du script, son dernier état, ou une ligne du journal.
pub(super) const FROM_CHILD: usize = 32 << 20;

/// Compté pour chaque en-tête, en plus de son texte : même vide, il occupe des octets dans le parent. Ainsi, 107 Mio au plus fort pour les
/// 32 000 en-têtes vides que permet [`FROM_CHILD`], au lieu de plus d'un Gio pour un million.
pub(super) const HEADER_SIZE: usize = 1 << 10;

const LENGTH: usize = 4;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Numbered<T> {
    pub run: u32,
    pub message: T,
}

#[derive(Serialize, Deserialize)]
pub(super) enum ToChild {
    Run(Box<Task>),
    Answer(Answer),
    /// Quel proxy pour cette adresse ? Voir [`super::chooser`].
    Choose(Box<Question>),
}

#[derive(Serialize, Deserialize)]
pub(super) struct Answer {
    pub id: u32,
    pub reply: Reply,
    /// Changées par la requête que le script a appelée.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<Written>,
}

#[derive(Serialize, Deserialize)]
pub(super) enum Reply {
    Response(Incoming),
    /// La requête appelée a demandé elle-même à ne pas partir.
    Skipped,
    Cookies(Vec<Cookie>),
    /// Le secret est au coffre. Sa valeur est dans [`Answer::variables`].
    Kept,
    /// Module lu par le parent : son chemin réel dans la collection, et son texte.
    Module {
        path: String,
        text: String,
    },
    /// Texte déjà dans la langue du script. `code` : celui de l'erreur.
    Refused {
        code: String,
        text: String,
    },
    /// Adresses d'un nom ; aucune s'il est inconnu.
    Addresses(Vec<IpAddr>),
}

/// Ce que reçoit le script de configuration du proxy (PAC).
#[derive(Serialize, Deserialize)]
pub(super) struct Question {
    /// `None` : celui de la question précédente, que l'enfant garde prêt.
    pub script: Option<String>,
    pub url: String,
    pub host: String,
    /// Adresses de ce poste, la plus probable d'abord.
    pub own: Vec<IpAddr>,
}

/// Un script et ce qu'il voit.
#[derive(Serialize, Deserialize)]
pub(super) struct Task {
    /// Nom cité dans les piles d'appels.
    pub file: String,
    pub code: String,
    /// `true` : en français.
    pub is_french: bool,
    #[serde(default)]
    pub modules: bool,
    pub variables: Vec<Known>,
    pub input: Input,
}

/// Ce que le prélude lit lui-même.
#[derive(Serialize, Deserialize)]
pub(super) struct Input {
    pub collection: String,
    pub environment: Option<String>,
    /// Sans son corps, qui est à part.
    pub request: Request,
    #[serde(serialize_with = "as_text", deserialize_with = "apart")]
    pub body: Value,
    pub response: Option<Response>,
    /// Le corps dépasse la limite : il n'est pas dans `response`.
    pub is_body_too_large: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Known {
    pub scope: Scope,
    pub name: String,
    pub content: Content,
}

/// `kind` : type écrit dans le fichier.
#[derive(Serialize, Deserialize)]
pub(super) enum Content {
    Template { text: String, kind: Option<String> },
    Literal(#[serde(serialize_with = "as_text", deserialize_with = "apart")] Value),
    Secret { text: String, kind: Option<String> },
    Missing,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum FromChild {
    Cookies {
        id: u32,
        call: CookieCall,
    },
    /// Secret à ranger au coffre, ou à en effacer (`None`).
    Keep {
        id: u32,
        name: String,
        value: Option<String>,
    },
    Log {
        level: Level,
        text: String,
    },
    /// Un test commence. Sans verdict, il compte comme un échec.
    Test {
        name: String,
    },
    /// `rank` : celui du test, dans l'ordre des débuts.
    Verdict {
        rank: usize,
        failure: Option<Thrown>,
    },
    Send {
        id: u32,
        request: Outgoing,
    },
    RunRequest {
        id: u32,
        path: String,
        /// Ce que le script a écrit jusqu'ici : la requête appelée le lit.
        written: Vec<Written>,
    },
    /// `require(name)`, depuis un module du dossier `from`.
    Module {
        id: u32,
        from: String,
        name: String,
    },
    Done(Box<Done>),
    /// Script PAC : adresses de ce nom ?
    Lookup {
        id: u32,
        name: String,
    },
    /// Réponse à [`ToChild::Choose`], telle que le script l'écrit. `is_loaded` : il est prêt pour la question suivante.
    Chosen {
        answer: std::result::Result<String, Thrown>,
        is_loaded: bool,
    },
}

/// État laissé par un script qui s'est terminé, même mal.
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Done {
    pub failure: Option<Thrown>,
    pub rejections: Vec<Thrown>,
    pub variables: Vec<Written>,
    /// Fonction appelée avec une langue, que QuickJS ignore.
    pub locale: Option<String>,
    pub left: Left,
}

/// Dernière valeur d'une variable ; `None` : supprimée.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Written {
    pub scope: Scope,
    pub name: String,
    #[serde(
        default,
        serialize_with = "as_text",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<Value>,
}

/// Ce que le prélude rend à la fin.
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Left {
    pub request: Changes,
    #[serde(
        serialize_with = "as_text",
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub body: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<Page>,
}

/// Une valeur voyage comme un texte JSON, relu à part du message qui la porte. Celui-ci ne s'ajoute donc pas à sa profondeur, limitée par
/// `serde_json` : une valeur admise d'un script l'est aussi par le suivant. `RawValue` ferait de même, mais voir [`json`].
pub(super) fn as_text<S: Serializer>(value: &impl Serialize, to: S) -> Result<S::Ok, S::Error> {
    let text = serde_json::to_string(value).map_err(S::Error::custom)?;
    to.serialize_str(&text)
}

pub(super) fn apart<'de, D: Deserializer<'de>>(value: D) -> Result<Value, D::Error> {
    let text = String::deserialize(value)?;
    json::read(&text).map_err(D::Error::custom)
}

/// Un champ écrit vaut `Some`, même `null` ; un champ absent, `None`.
pub(super) fn present<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Value>, D::Error> {
    apart(value).map(Some)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Thrown {
    pub kind: ThrownKind,
    pub name: String,
    pub message: String,
    /// Pile écrite par QuickJS, dont le parent tire les lignes.
    pub stack: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThrownKind {
    Exception,
    /// `null` : levé par le script, ou par un moteur sans mémoire.
    Null,
    Memory,
    Stack,
    /// Le script attend une promesse que rien ne tiendra.
    Stalled,
    /// Son dernier état ne tient pas dans un message.
    TooLarge,
    /// Ses changements de la requête n'ont pas pu être relus.
    Unreadable,
    /// Un test de trop, dont le script a étouffé le refus.
    Tests,
}

impl Written {
    /// Octets, pour les mêmes limites que [`Outgoing::size`].
    pub(super) fn size(&self) -> usize {
        self.name.len()
            + self
                .value
                .as_ref()
                .map_or(0, |value| value.to_string().len())
    }
}

impl CookieCall {
    /// Octets, pour les mêmes limites que [`Outgoing::size`].
    pub(super) fn size(&self) -> usize {
        match self {
            Self::Clear {} => 0,
            Self::List { url } | Self::Empty { url } => url.len(),
            Self::Remove { url, name } => url.len() + name.len(),
            Self::Save { url, cookies } => {
                let size = |one: &Cookie| {
                    let others = [&one.domain, &one.path, &one.same_site];
                    let others = others.into_iter().flatten().map(String::len);
                    HEADER_SIZE + one.key.len() + one.value.len() + others.sum::<usize>()
                };
                url.len() + cookies.iter().map(size).sum::<usize>()
            }
        }
    }
}

impl Outgoing {
    /// Ce que le parent garde jusqu'à la réponse, en octets. [`FROM_CHILD`] au plus pour tous les envois en cours : l'enfant refuse
    /// celui de trop, et le parent n'en croit pas l'enfant.
    pub(super) fn size(&self) -> usize {
        // Tous nommés : un champ ajouté sans être compté ne compile pas.
        let Self {
            method,
            url,
            headers,
            body,
            is_base64: _,
            timeout: _,
        } = self;
        let headers = headers.iter();
        let headers = headers.map(|(name, value)| HEADER_SIZE + name.len() + value.len());
        let body = body.as_ref().map_or(0, String::len);
        method.len() + url.len() + headers.sum::<usize>() + body
    }
}

impl Task {
    pub fn lang(&self) -> Lang {
        if self.is_french { Lang::Fr } else { Lang::En }
    }
}

/// Message prêt à partir, longueur comprise. `None` s'il dépasse `max` octets.
pub(super) fn encode<T: Serialize>(
    run: u32,
    message: &T,
    max: usize,
) -> Option<Zeroizing<Vec<u8>>> {
    let mut frame = Zeroizing::new(vec![0; LENGTH]);
    serde_json::to_writer(&mut *frame, &Numbered { run, message }).ok()?;
    let length = frame.len() - LENGTH;
    let written = u32::try_from(length).ok().filter(|_| length <= max)?;
    frame[..LENGTH].copy_from_slice(&written.to_le_bytes());
    Some(frame)
}

fn length(frame: &[u8], max: usize) -> io::Result<Option<usize>> {
    let Some(start) = frame.first_chunk::<LENGTH>() else {
        return Ok(None);
    };
    let length = u32::from_le_bytes(*start) as usize;
    match length <= max {
        true => Ok(Some(length)),
        false => Err(invalid("message trop long")),
    }
}

fn decode<T: DeserializeOwned>(json: &[u8]) -> io::Result<Numbered<T>> {
    serde_json::from_slice(json).map_err(invalid)
}

fn invalid(cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, cause)
}

/// Côté enfant, sur un fil qui ne fait que cela.
pub(super) fn read(input: &mut impl Read) -> io::Result<Numbered<ToChild>> {
    let mut start = [0; LENGTH];
    input.read_exact(&mut start)?;
    let wanted = length(&start, TO_CHILD)?.unwrap_or_default();
    let mut json = Zeroizing::new(Vec::new());
    input.take(wanted as u64).read_to_end(&mut json)?;
    if json.len() < wanted {
        return Err(ErrorKind::UnexpectedEof.into());
    }
    decode(&json)
}

pub(super) fn write(out: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    out.write_all(frame)?;
    out.flush()
}

/// Côté parent. Abandonner [`Frames::next`] ne perd aucun octet : il vit dans un `select!`.
pub(super) struct Frames<R> {
    input: R,
    received: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Frames<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            received: Vec::new(),
        }
    }

    pub async fn next(&mut self) -> io::Result<Numbered<FromChild>> {
        loop {
            if let Some(length) = length(&self.received, FROM_CHILD)?
                && let Some(json) = self.received.get(LENGTH..LENGTH + length)
            {
                let message = decode(json);
                self.received.drain(..LENGTH + length);
                return message;
            }
            if self.input.read_buf(&mut self.received).await? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}
