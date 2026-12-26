//! Recherche de tous les secrets à la fois (Aho et Corasick, 1975), octet par octet, sans jamais revenir en arrière.
//!
//! **Pourquoi pas le paquet `aho-corasick`.** Un serveur choisit ses cookies : `aaaa`, `aaaaa`, `aaaaaa`… Le paquet rend
//! alors une occurrence par secret à chaque octet du texte, et en garde la liste dans chaque état. Ici, de toutes les
//! occurrences qui finissent au même endroit, seule la plus longue de chaque forme est retenue : elle couvre les
//! autres. Deux formes qu'un voisin peut faire refuser en gardent un peu plus, voir [`Matcher::add_hits`]. Le temps suit
//! la taille du texte et la mémoire celle des secrets, quels qu'ils soient.

use super::Form;
use super::patterns::Pattern;
use zeroize::Zeroizing;

/// Les états sont numérotés par longueur croissante, 0 pour « rien en cours ».
pub(super) struct Matcher {
    /// Dernier octet de chaque état. Ce sont les secrets : effacés à la libération.
    labels: Zeroizing<Vec<u8>>,
    /// États qui prolongent l'état `s` : de `nexts[s]` à `nexts[s + 1]`, rangés par octet.
    nexts: Vec<u32>,
    /// État le plus long qui finit pareil : celui où reprendre si l'octet suivant ne convient pas.
    fallbacks: Vec<u32>,
    /// Première occurrence qui finit sur chaque état : son rang dans `hits`.
    first_hits: Vec<u32>,
    /// La première ne sert pas : 0 veut dire « aucune ».
    hits: Vec<Hit>,
    /// Premier état de chaque longueur.
    lengths: Vec<u32>,
    /// État où mène chaque octet quand rien n'est en cours.
    starts: [u32; 256],
    /// Un bit par paire d'octets : elle peut commencer un motif.
    pairs: Vec<u64>,
}

#[derive(Clone, Copy)]
struct Hit {
    length: u32,
    form: Form,
    /// Occurrence suivante, plus courte et d'une autre forme.
    next: u32,
}

/// Place d'une paire dans [`Matcher::pairs`].
fn pair(first: u8, second: u8) -> (usize, u64) {
    let rank = usize::from(first) << 2 | usize::from(second >> 6);
    (rank, 1 << (second & 63))
}

impl Matcher {
    /// Aucun motif n'est vide.
    pub fn new(mut patterns: Vec<Pattern>) -> Self {
        // La plupart des secrets s'écrivent pareil d'un encodeur à l'autre.
        patterns.sort_unstable_by(|a, b| (&*a.0, a.1).cmp(&(&*b.0, b.1)));
        patterns.dedup();
        // Un état par octet, sauf ceux que le motif d'avant a déjà en commun.
        let (mut size, mut previous) = (1, &[][..]);
        for (bytes, _) in &patterns {
            let both = bytes.iter().zip(previous);
            size += bytes.len() - both.take_while(|(a, b)| a == b).count();
            previous = bytes;
        }
        let mut matcher = Self {
            // Assez grand pour ne pas être agrandi : l'ancien tampon ne serait pas effacé.
            labels: Zeroizing::new(Vec::with_capacity(size)),
            nexts: Vec::with_capacity(size + 1),
            fallbacks: Vec::with_capacity(size),
            first_hits: Vec::with_capacity(size),
            hits: vec![Hit {
                length: 0,
                form: Form::Whole,
                next: 0,
            }],
            lengths: Vec::new(),
            starts: [0; 256],
            pairs: vec![0; 1024],
        };
        matcher.labels.push(0);
        matcher.fallbacks.push(0);
        // Pour chaque état de la longueur en cours, les motifs qui passent par lui : ils se suivent.
        let mut states = vec![(0, patterns.len())];
        while !states.is_empty() {
            matcher.lengths.push(matcher.nexts.len() as u32);
            let mut longer = Vec::new();
            for (from, to) in states {
                matcher.add_state(&patterns, from, to, &mut longer);
            }
            states = longer;
        }
        matcher.nexts.push(matcher.labels.len() as u32);
        for (pattern, _) in &patterns {
            let seconds = match pattern.get(1) {
                Some(second) => *second..=*second,
                None => 0..=u8::MAX,
            };
            for second in seconds {
                let (rank, bit) = pair(pattern[0], second);
                matcher.pairs[rank] |= bit;
            }
        }
        matcher
    }

    /// Termine l'état suivant, par lequel passent les motifs de `from` à `to`, et crée ceux qui le prolongent.
    fn add_state(
        &mut self,
        patterns: &[Pattern],
        mut from: usize,
        to: usize,
        longer: &mut Vec<(usize, usize)>,
    ) {
        let state = self.nexts.len();
        let length = self.lengths.len() - 1;
        self.nexts.push(self.labels.len() as u32);
        let fallback = self.fallbacks[state];
        let whole = patterns[from..to].partition_point(|(bytes, _)| bytes.len() == length);
        let own = patterns[from..from + whole].iter().map(|(_, form)| *form);
        // Sans aucun motif, il reste l'état 0.
        let read = patterns
            .get(from)
            .map_or(&[][..], |(bytes, _)| &bytes[..length]);
        self.add_hits(read, own, fallback);
        from += whole;
        while from < to {
            let byte = patterns[from].0[length];
            let same = patterns[from..to].partition_point(|(bytes, _)| bytes[length] == byte);
            let next = self.labels.len() as u32;
            self.labels.push(byte);
            if state == 0 {
                self.starts[usize::from(byte)] = next;
                self.fallbacks.push(0);
            } else {
                self.fallbacks.push(self.step(fallback, byte));
            }
            longer.push((from, from + same));
            from += same;
        }
    }

    /// Occurrences qui finissent sur un nouvel état, par lequel on arrive en lisant `bytes` : les siennes, puis celles de
    /// `fallback` qu'elles ne couvrent pas.
    fn add_hits(&mut self, bytes: &[u8], own: impl Iterator<Item = Form>, fallback: u32) {
        let mut first = match self.first_hits.get(fallback as usize) {
            Some(first) => *first,
            None => 0,
        };
        let mut kept: Vec<Hit> = own
            .map(|form| Hit {
                length: bytes.len() as u32,
                form,
                next: 0,
            })
            .collect();
        if !kept.is_empty() {
            while first != 0 {
                let hit = self.hits[first as usize];
                let longer = kept.iter().filter(|kept| kept.form == hit.form).count();
                let is_kept = match hit.form {
                    // Un secret court peut être refusé là où un plus court encore ne l'est pas. Ils sont trois au plus.
                    Form::Isolated => true,
                    // De même ici. Un seul de plus suffit : `bytes` montre qu'il ne sera pas refusé à son début.
                    Form::Misread(true, _) if longer == 1 => {
                        !bytes[bytes.len() - hit.length as usize - 1].is_ascii()
                    }
                    _ => longer == 0,
                };
                if is_kept {
                    kept.push(hit);
                }
                first = hit.next;
            }
            for hit in kept.into_iter().rev() {
                self.hits.push(Hit { next: first, ..hit });
                first = self.hits.len() as u32 - 1;
            }
        }
        self.first_hits.push(first);
    }

    fn step(&self, mut state: u32, byte: u8) -> u32 {
        while state != 0 {
            let next = self.nexts[state as usize];
            let nexts = next as usize..self.nexts[state as usize + 1] as usize;
            if let Ok(rank) = self.labels[nexts].binary_search(&byte) {
                return next + rank as u32;
            }
            state = self.fallbacks[state as usize];
        }
        self.starts[usize::from(byte)]
    }

    /// Lit `bytes` à partir de `state` et rend l'état où cela mène. `found` reçoit la fin de chaque occurrence dans
    /// `bytes`, sa longueur et sa forme ; elle peut avoir commencé avant `bytes`.
    pub fn search(
        &self,
        mut state: u32,
        bytes: &[u8],
        mut found: impl FnMut(usize, usize, Form),
    ) -> u32 {
        let mut at = 0;
        while at < bytes.len() {
            if state == 0 {
                // Rien en cours : passer d'un coup ce qui ne commence aucun motif, sauf le dernier octet, dont on ne
                // sait pas ce qui le suit.
                let is_start = |near: &[u8]| {
                    let (rank, bit) = pair(near[0], near[1]);
                    self.pairs[rank] & bit != 0
                };
                let start = bytes[at..].windows(2).position(is_start);
                at = start.map_or(bytes.len() - 1, |skipped| at + skipped);
            }
            state = self.step(state, bytes[at]);
            at += 1;
            let mut hit = self.first_hits[state as usize];
            while hit != 0 {
                let Hit { length, form, next } = self.hits[hit as usize];
                found(at, length as usize, form);
                hit = next;
            }
        }
        state
    }

    /// Octets, juste lus, par lesquels une occurrence a pu commencer.
    pub fn length(&self, state: u32) -> usize {
        self.lengths.partition_point(|first| *first <= state) - 1
    }

    pub fn is_empty(&self) -> bool {
        self.labels.len() == 1
    }

    #[cfg(test)]
    pub fn memory(&self) -> usize {
        let states = self.nexts.capacity()
            + self.fallbacks.capacity()
            + self.first_hits.capacity()
            + self.lengths.capacity();
        self.labels.capacity() + 4 * states + size_of::<Hit>() * self.hits.capacity()
    }
}
