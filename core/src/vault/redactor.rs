//! Masquage des secrets dans un texte (D-SEC-04).
//!
//! Le texte est parcouru tel quel, puis décodé (URL, formulaire, JSON, entités XML et HTML) : un secret est trouvé
//! quels que soient les caractères que l'outil a choisi d'échapper. Un secret commence n'importe où dans un base64 :
//! ses trois alignements sont cherchés directement.
//!
//! **Toutes** les occurrences sont relevées, même chevauchantes, et leur union est masquée. Chercher le
//! plus long d'abord puis avancer laisserait la fin d'un secret qui en chevauche un autre.
//!
//! **Secrets courts** (moins de [`SHORT`] caractères) : masqués seulement s'ils sont isolés, et ni en base64 ni lus
//! dans un autre jeu de caractères. Les masquer partout rendrait le texte illisible et désignerait le secret par les
//! trous.
//!
//! **Échappé puis mis en base64** : c'est l'en-tête Basic d'OAuth2 (RFC 6749, § 2.3.1) et la charge d'un
//! JWT. Seules les écritures des encodeurs courants sont assurées, voir [`patterns::base64`].
//!
//! **Beaucoup de secrets** : un serveur peut choisir 64 Kio de cookies, et leurs formes base64 demanderaient des
//! centaines de Mo. Au-delà de [`MAX_FORMS`], c'est le texte qui est décodé, de quatre façons. La recherche prend alors
//! plus de temps, mais ce temps suit la taille du texte, quels que soient les secrets, même emboîtés, voir [`matcher`].
//! Seule différence : un base64 dont la fin manque n'y est pas reconnu.
//!
//! **Texte de toute taille** : [`Redactor::redact_to`] le reçoit par morceaux et rend exactement ce que rendrait
//! [`Redactor::redact`] sur le texte entier. Ce qu'il en retient ne suit ni sa taille, ni celle des secrets : au-delà de
//! 16 Kio, un secret est masqué par morceaux, même s'il en manque, voir [`patterns::written`].
//!
//! **Fins de ligne** : un secret de plusieurs lignes est trouvé avec `\n`, `\r\n` ou `\r`, la même partout.
//!
//! **Jeu de caractères** : un secret accentué est trouvé dans un texte écrit en UTF-8 ou en windows-1252 et lu dans l'un
//! ou l'autre, ou dans celui que donne [`Redactor::for_charset`]. Un jeu à plusieurs octets peut lire le bord d'un
//! secret, même sans accent, avec ce qui le touche : le caractère qui en naît est masqué aussi.
//!
//! Non couverts : double échappement (JSON dans du JSON), base64 d'une écriture peu courante (`%2f` en
//! minuscules, `\u00e9`, entités), base64 coupé en lignes, hexadécimal, contenu compressé, entité de plus de 12
//! octets ou dont [`reading`] ignore le nom, fins de ligne mélangées dans un même secret (la vue les ramène d'abord à
//! une seule, sauf sous forme échappée), secret en JSON ou en XML que le serveur récrit avec d'autres blancs, secret
//! rendu dans une autre casse (une clé hexadécimale remise en minuscules), entité numérique sans son `;` ; dans un
//! autre jeu de caractères, secret de plus de 16 Kio, ou à qui il reste moins de [`SHORT`] caractères une fois son bord
//! lu avec ce qui le touche, et secret qu'un serveur choisit d'écrire derrière un changement de jeu d'ISO-2022-JP.

mod matcher;
mod patterns;
mod reading;
mod stream;
mod track;

pub(crate) use stream::Marked;
pub use stream::Redacting;

use super::secret::{MASK, Secret};
use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use matcher::Matcher;
use reading::sextet;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::ops::Range;

/// En dessous, un secret est « court ».
const SHORT: usize = 4;
/// Octets de formes base64 dans l'automate, au plus : de quoi tenir une clé privée et des dizaines de jetons. Il prend
/// une quinzaine de fois cette taille.
const MAX_FORMS: usize = 160 * 1024;
/// Octets d'un caractère UTF-8, au plus : ce qu'il faut voir de chaque côté d'une occurrence.
const NEAR: usize = 4;

/// Pas de `Debug` : les formes cherchées sont les secrets eux-mêmes.
pub struct Redactor {
    secrets: Vec<Secret>,
    matcher: Matcher,
    /// `matcher` ignore les formes base64 : le texte est décodé.
    reads_base64: bool,
}

/// Comment étendre ou refuser une occurrence.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
    Whole,
    /// Refusée si elle touche une lettre ou un chiffre.
    Isolated,
    /// Les caractères voisins portent aussi quelques bits du secret : `(avant, après)`.
    Base64(bool, bool),
    /// Lu dans un autre jeu de caractères : `(avant, après)`, le voisin est fait aussi d'octets du secret. Refusée s'il
    /// est en ASCII : il ne peut pas en venir.
    Misread(bool, bool),
}

impl Redactor {
    pub fn new<'a>(secrets: impl IntoIterator<Item = &'a Secret>) -> Self {
        let secrets = secrets.into_iter().cloned().collect();
        Self::within(MAX_FORMS, secrets, &[UTF_8, WINDOWS_1252])
    }

    fn within(max_forms: usize, secrets: Vec<Secret>, charsets: &[&'static Encoding]) -> Self {
        let texts = secrets.iter().map(|secret| secret.expose());
        let texts: Vec<_> = texts.flat_map(patterns::line_ends).collect();
        let written = texts.iter().map(|text| patterns::written(text, charsets));
        let mut patterns: Vec<_> = written.flatten().collect();
        let encoded = patterns::base64(&texts, max_forms);
        let reads_base64 = encoded.is_none();
        patterns.extend(encoded.unwrap_or_default());
        Self {
            matcher: Matcher::new(patterns),
            secrets,
            reads_base64,
        }
    }

    /// Le même, pour un texte lu dans ce jeu de caractères : le serveur a pu l'annoncer à tort. `None` si celui-ci
    /// convient déjà.
    pub(crate) fn for_charset(&self, charset: &'static Encoding) -> Option<Self> {
        let is_known = [UTF_8, WINDOWS_1252].contains(&charset)
            || patterns::keeps_ascii(charset)
                && self.secrets.iter().all(|secret| secret.expose().is_ascii());
        let charsets = [UTF_8, WINDOWS_1252, charset];
        (!is_known).then(|| Self::within(MAX_FORMS, self.secrets.clone(), &charsets))
    }

    /// `text` sans aucun secret, chacun remplacé par `•••`.
    pub fn redact<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if self.matcher.is_empty() {
            return Cow::Borrowed(text);
        }
        let mut masking = self.redact_to(Vec::with_capacity(text.len()));
        let masked = masking.write_all(text.as_bytes());
        match masked.and_then(|()| masking.finish()) {
            Ok((_, false)) => Cow::Borrowed(text),
            Ok((masked, true)) => Cow::Owned(String::from_utf8_lossy(&masked).into_owned()),
            // Écrire en mémoire n'échoue pas.
            Err(_) => Cow::Borrowed(MASK),
        }
    }

    /// Même résultat, pour un texte écrit morceau par morceau, coupé n'importe où : ce qui est masqué va dans
    /// `out`. Terminer par [`Redacting::finish`].
    pub fn redact_to<W: Write>(&self, out: W) -> Redacting<'_, W> {
        Redacting::new(self, out, None)
    }

    /// `text` sans rien masquer : chaque passage à masquer est placé entre `marks`, que le texte ne contient pas.
    pub(crate) fn mark<R: Read>(&self, text: R, marks: [u8; 2]) -> Marked<'_, R> {
        Marked::new(self, text, marks)
    }
}

/// Réunion de passages quelconques : triés, disjoints, même bout à bout.
fn union(mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    spans.sort_unstable_by_key(|span| span.start);
    let mut union = Vec::new();
    for span in spans {
        cover(&mut union, span);
    }
    union
}

/// Ajoute `span` à des passages disjoints, réuni à ceux qu'il touche. Les passages arrivent dans l'ordre
/// de leur fin ou dans celui de leur début. Au fil de l'eau : un secret comme `0000` peut avoir une occurrence par
/// octet du texte.
fn cover(spans: &mut Vec<Range<usize>>, mut span: Range<usize>) {
    while let Some(last) = spans.pop_if(|last| last.end >= span.start) {
        span = last.start.min(span.start)..last.end.max(span.end);
    }
    spans.push(span);
}

impl Form {
    fn span(self, text: &[u8], found: Range<usize>) -> Option<Range<usize>> {
        let before = &text[found.start.saturating_sub(NEAR)..found.start];
        let after = &text[found.end..text.len().min(found.end + NEAR)];
        match self {
            Self::Whole => Some(found),
            Self::Isolated => {
                // Une suite d'octets invalide devient `\u{fffd}`, qui n'est pas une lettre.
                let before = String::from_utf8_lossy(before).chars().next_back();
                let after = String::from_utf8_lossy(after).chars().next();
                let word = |near: Option<char>| near.is_some_and(char::is_alphanumeric);
                (!word(before) && !word(after)).then_some(found)
            }
            Self::Base64(first, last) => {
                let digit = |near: Option<&u8>| near.is_some_and(|byte| sextet(*byte).is_some());
                let start = found.start - usize::from(first && digit(before.last()));
                Some(start..found.end + usize::from(last && digit(after.first())))
            }
            Self::Misread(first, last) => {
                // Octets du caractère voisin. `%E9` décodé seul n'est pas de l'UTF-8 : il ne vaut que lui-même.
                let is_char = |bytes: &[u8]| std::str::from_utf8(bytes).is_ok();
                let head = (1..=before.len()).find(|n| is_char(&before[before.len() - n..]));
                let tail = (1..=after.len()).find(|n| is_char(&after[..*n]));
                let head = head.unwrap_or(before.len().min(1)) * usize::from(first);
                let tail = tail.unwrap_or(after.len().min(1)) * usize::from(last);
                let is_refused = first && before.last().is_some_and(u8::is_ascii)
                    || last && after.first().is_some_and(u8::is_ascii);
                (!is_refused).then(|| found.start - head..found.end + tail)
            }
        }
    }
}

#[cfg(test)]
mod tests;
