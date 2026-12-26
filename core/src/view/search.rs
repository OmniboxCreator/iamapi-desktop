//! Recherche d'un texte simple, sans tenir compte de la casse, à mémoire bornée.
//!
//! Deux caractères sont égaux s'ils ont la même minuscule. Les accents comptent : `é` trouve `É`, pas `e`. Seule une
//! minuscule d'un seul caractère est retenue, comparé un à un : aucune longueur ne change. Donc `ß` trouve `ẞ` mais
//! pas `ss` ; `İ` et `ı`, propres au turc, ne trouvent qu'eux-mêmes, pas `i` ; le `ς` final du grec ne trouve pas `Σ`.

use std::io::{self, Read};

/// Résultats retenus, au plus.
const MAX_FOUND: usize = 100_000;
const BLOCK: usize = 64 * 1024;

/// Ce qu'a trouvé une recherche, voir [`super::Searching::run`].
pub struct Found {
    pub(super) query: String,
    /// Place de chaque résultat, en octets. Ils ne se chevauchent pas.
    pub(super) starts: Vec<u64>,
    /// Il y en avait d'autres.
    pub(super) is_capped: bool,
}

fn folded(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => c,
    }
}

/// `text` : une vue, donc de l'UTF-8.
pub(super) fn find(mut text: impl Read, query: &str) -> io::Result<Found> {
    let mut finder = Finder::new(query);
    let mut block = vec![0; BLOCK];
    let (mut before, mut kept) = (0, 0);
    while !finder.wanted.is_empty() && !finder.found.is_capped {
        let read = text.read(&mut block[kept..])?;
        let end = kept + read;
        // Un caractère coupé attend sa suite. À la fin, il n'y en a plus.
        let whole = match std::str::from_utf8(&block[..end]) {
            Ok(text) => text,
            Err(error) if read > 0 && error.error_len().is_none() => {
                std::str::from_utf8(&block[..error.valid_up_to()]).unwrap_or_default()
            }
            Err(_) => return Err(io::ErrorKind::InvalidData.into()),
        };
        finder.read(whole, before);
        if read == 0 {
            break;
        }
        let whole = whole.len();
        before += whole as u64;
        block.copy_within(whole..end, 0);
        kept = end - whole;
    }
    Ok(finder.found)
}

/// Knuth, Morris et Pratt : chaque caractère du texte n'est lu qu'une fois, quel que soit le texte cherché.
struct Finder {
    wanted: Vec<char>,
    /// Après `n` caractères trouvés, combien le restent si le suivant ne convient pas.
    borders: Vec<usize>,
    matched: usize,
    /// Place des derniers caractères lus, autant que `wanted` en a : la casse peut changer leur taille en octets.
    places: Vec<u64>,
    next: usize,
    found: Found,
}

impl Finder {
    fn new(query: &str) -> Self {
        let wanted: Vec<char> = query.chars().map(folded).collect();
        let mut borders = vec![0; wanted.len()];
        let mut border = 0;
        for at in 1..wanted.len() {
            while border > 0 && wanted[at] != wanted[border] {
                border = borders[border - 1];
            }
            border += usize::from(wanted[at] == wanted[border]);
            borders[at] = border;
        }
        Self {
            borders,
            matched: 0,
            places: vec![0; wanted.len()],
            next: 0,
            wanted,
            found: Found {
                query: query.to_owned(),
                starts: Vec::new(),
                is_capped: false,
            },
        }
    }

    /// `before` : octets du texte lus avant celui-ci.
    fn read(&mut self, text: &str, before: u64) {
        for (at, c) in text.char_indices() {
            let c = folded(c);
            while self.matched > 0 && c != self.wanted[self.matched] {
                self.matched = self.borders[self.matched - 1];
            }
            if c != self.wanted[self.matched] {
                continue;
            }
            self.places[self.next] = before + at as u64;
            self.next = if self.next + 1 == self.places.len() {
                0
            } else {
                self.next + 1
            };
            self.matched += 1;
            if self.matched < self.wanted.len() {
                continue;
            }
            self.matched = 0;
            if self.found.starts.len() == MAX_FOUND {
                self.found.is_capped = true;
                return;
            }
            // La plus ancienne des places retenues.
            self.found.starts.push(self.places[self.next]);
        }
    }
}
