//! Nom de fichier tiré du nom affiché, qui reste dans le fichier.
//!
//! Le même sous Linux et sous Windows, puisqu'une collection se partage.

use super::path::is_portable;
use super::{ENVIRONMENTS, MANIFEST, SETTINGS, identity};
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use std::collections::{HashMap, HashSet};

/// Octets gardés d'un nom. Git pour Windows et Bruno s'arrêtent à 260 caractères pour le chemin entier.
const MAX_BYTES: usize = 100;

/// Nom de fichier sans extension, ou de dossier. Ce qu'un système refuse ou cache devient `-`, comme dans Bruno.
pub fn file_stem(name: &str) -> String {
    let name = ComposingNormalizerBorrowed::new_nfc().normalize(name);
    let name = name.replace(is_refused, "-");
    // Un point en tête cacherait l'élément. Windows retire ceux de la fin.
    let stem = name.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '.'));
    let stem = &stem[..stem.floor_char_boundary(MAX_BYTES)];
    let stem = stem.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if stem.is_empty() || !is_portable(stem) {
        return format!("_{stem}");
    }
    stem.to_owned()
}

fn is_refused(c: char) -> bool {
    let is_reversing =
        matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let is_line = matches!(c, '\u{2028}' | '\u{2029}');
    c.is_control()
        || is_reversing
        || is_line
        || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
}

/// `Liste`, puis `Liste (2)`, `Liste (3)`…
pub(super) fn numbered(name: &str, n: u32) -> String {
    match n {
        1 => name.to_owned(),
        _ => format!("{name} ({n})"),
    }
}

/// `Liste` et 2 pour `Liste (2)`, `Liste` et 1 pour `Liste` : la copie d'une copie prend le numéro suivant.
///
/// Un nombre de trois chiffres ou plus n'est pas un numéro de copie : `Connexion (401)`, `Rapport (2024)`.
pub(super) fn split_number(name: &str) -> (&str, u32) {
    let base = |n: u32| name.strip_suffix(numbered("", n).as_str());
    let copy = (2..100).find_map(|n| Some((base(n).filter(|base| !base.is_empty())?, n)));
    copy.unwrap_or((name, 1))
}

/// Noms d'un dossier en préparation : chacun n'est donné qu'une fois.
#[derive(Default)]
pub(crate) struct Names {
    taken: HashSet<String>,
    /// Prochain numéro à essayer pour chaque nom : 10 000 homonymes n'en relisent pas 50 millions.
    next: HashMap<String, u32>,
}

impl Names {
    pub fn new(taken: &[String]) -> Self {
        Self {
            taken: taken.iter().map(|name| fold(name)).collect(),
            next: HashMap::new(),
        }
    }

    /// Nom de fichier libre pour un élément appelé `name`. Second : ce n'est pas le nom demandé, pris ou refusé par un
    /// système.
    pub fn give(&mut self, name: &str, extension: &str) -> (String, bool) {
        let mut stem = file_stem(name);
        if extension.is_empty() {
            // `bru run` saute tout dossier dont le chemin contient ce nom, même numéroté.
            stem = stem.replace("node_modules", "node-modules");
        }
        let is_other = *stem != *ComposingNormalizerBorrowed::new_nfc().normalize(name);
        let next = self.next.entry(fold(&stem) + extension).or_insert(1);
        loop {
            let n = *next;
            let file = numbered(&stem, n) + extension;
            *next += 1;
            if !is_reserved(&file) && self.taken.insert(fold(&file)) {
                return (file, is_other || n > 1);
            }
        }
    }
}

/// Deux noms de même clé désignent le même fichier sur un système au moins. Confondre trop est sans danger : c'est
/// un autre nom qui est pris.
pub(super) fn fold(name: &str) -> String {
    let nfd = DecomposingNormalizerBorrowed::new_nfd();
    let lower = nfd.normalize(name).to_uppercase().to_lowercase();
    nfd.normalize(&lower).into_owned()
}

/// Un élément de ce nom ne serait pas montré, ou serait pris pour autre chose. `git~1` : nom court de `.git`.
pub(super) fn is_reserved(name: &str) -> bool {
    let reserved = [
        SETTINGS,
        MANIFEST,
        ENVIRONMENTS,
        identity::FILE,
        "node_modules",
        "target",
        "git~1",
    ];
    reserved
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}
