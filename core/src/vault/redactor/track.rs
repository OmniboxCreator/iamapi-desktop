//! Lectures d'un texte reçu par morceaux.
//!
//! Chaque lecture garde d'un morceau au suivant où en est sa recherche : aucun texte n'est relu, et couper ailleurs ne
//! change rien. Elle ne retient que l'occurrence peut-être en cours et ses voisins.

use super::matcher::Matcher;
use super::reading::{LONGEST_ESCAPE, Reading, sextet};
use super::{Form, NEAR, cover, union};
use std::ops::Range;

/// Lectures d'un texte.
pub(super) const READINGS: [Reading; 6] = [
    Reading::Plain,
    Reading::Json,
    Reading::Percent,
    Reading::Latin,
    Reading::Form,
    Reading::Entity,
];
/// Lectures de ce qu'un base64 contient.
pub(super) const ENCODED: [Reading; 4] = [
    Reading::Plain,
    Reading::Json,
    Reading::Percent,
    Reading::Form,
];
/// Caractères base64 qu'il faut pour écrire en entier le plus petit secret qui n'est pas court.
const SHORTEST_RUN: usize = 6;

/// Un texte et toutes ses lectures. Une place se compte en octets depuis le début du texte.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Layer {
    /// Fin du texte reçu, à compléter par l'appelant.
    pub text: Vec<u8>,
    /// Place de `text[0]`.
    start: usize,
    tracks: Vec<(Reading, Track)>,
    /// Ce texte vient d'un base64 : les secrets courts n'y sont pas cherchés.
    is_decoded: bool,
}

/// Où en est une lecture.
#[derive(Clone, PartialEq, Eq)]
struct Track {
    /// Place du prochain octet à lire.
    at: usize,
    /// Octets lus : ce qui peut être le début d'une occurrence, et ses voisins, puis ce qui n'est pas encore cherché.
    bytes: Vec<u8>,
    searched: usize,
    /// Après chaque échappement : position dans `bytes`, et place dans le texte. D'abord celles de `bytes[0]`.
    jumps: Vec<(usize, usize)>,
    /// État de l'automate après `bytes[..searched]`.
    state: u32,
    /// `None` si le base64 n'est pas à décoder.
    run: Option<Box<Run>>,
}

impl Layer {
    pub fn new(reads_base64: bool) -> Self {
        Self::with(&READINGS, reads_base64.then(|| Box::new(Run::new())))
    }

    fn with(readings: &[Reading], run: Option<Box<Run>>) -> Self {
        let track = Track {
            at: 0,
            bytes: Vec::new(),
            searched: 0,
            jumps: vec![(0, 0)],
            state: 0,
            run,
        };
        let tracks = readings.iter().map(|reading| (*reading, track.clone()));
        Self {
            text: Vec::new(),
            start: 0,
            tracks: tracks.collect(),
            is_decoded: false,
        }
    }

    /// Passages que le texte ajouté permet de juger : triés, disjoints, même bout à bout. `is_last` : il n'y en aura
    /// plus d'autre.
    pub fn read(&mut self, matcher: &Matcher, is_last: bool) -> Vec<Range<usize>> {
        for (reading, track) in &mut self.tracks {
            track.read(*reading, &self.text, self.start, is_last);
        }
        // La plupart du temps, il n'y a rien à décoder : les lectures sont égales, une seule recherche suffit.
        let twin = |at: usize| (0..at).find(|other| self.tracks[*other].1 == self.tracks[at].1);
        let twins: Vec<_> = (0..self.tracks.len()).map(twin).collect();
        let mut spans = Vec::new();
        for (at, twin) in twins.into_iter().enumerate() {
            match twin {
                None => {
                    let track = &mut self.tracks[at].1;
                    track.search(matcher, is_last, self.is_decoded, &mut spans);
                }
                Some(twin) if !is_last => self.tracks[at].1 = self.tracks[twin].1.clone(),
                Some(_) => {}
            }
        }
        union(spans)
    }

    /// Fin du texte reçu.
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }

    /// Place avant laquelle plus aucun passage ne peut commencer.
    pub fn settled(&self) -> usize {
        let starts = self.tracks.iter().map(|(_, track)| track.jumps[0].1);
        starts.min().unwrap_or(self.start)
    }

    /// Texte de `from` à `to`, qui n'a pas été oublié.
    pub fn slice(&self, from: usize, to: usize) -> &[u8] {
        &self.text[from - self.start..to - self.start]
    }

    /// Oublie le texte qui précède `to`, [`Self::settled`] au plus.
    pub fn forget(&mut self, to: usize) {
        self.text.drain(..to - self.start);
        self.start = to;
    }

    fn clear(&mut self) {
        self.text.clear();
        self.start = 0;
        for (_, track) in &mut self.tracks {
            track.at = 0;
            track.bytes.clear();
            track.searched = 0;
            track.jumps.clear();
            track.jumps.push((0, 0));
            track.state = 0;
        }
    }
}

impl Track {
    /// Lit `text`, qui commence à la place `start`, sauf un échappement peut-être coupé à la fin.
    fn read(&mut self, reading: Reading, text: &[u8], start: usize, is_last: bool) {
        let unsure = if is_last { 0 } else { LONGEST_ESCAPE - 1 };
        let limit = text.len().saturating_sub(unsure);
        let mut at = self.at - start;
        while at < limit {
            let escape = reading.next_escape(&text[at..limit]);
            let next = escape.map_or(limit, |skipped| at + skipped);
            self.bytes.extend_from_slice(&text[at..next]);
            at = next;
            if escape.is_none() {
                break;
            }
            if let Some(read) = reading.decode(&text[at..], &mut self.bytes) {
                at += read;
                self.jumps.push((self.bytes.len(), start + at));
            } else {
                self.bytes.push(text[at]);
                at += 1;
            }
        }
        self.at = start + at;
    }

    fn search(
        &mut self,
        matcher: &Matcher,
        is_last: bool,
        is_decoded: bool,
        spans: &mut Vec<Range<usize>>,
    ) {
        // Une occurrence ne se juge qu'avec ce qui la suit.
        let unsure = if is_last { 0 } else { NEAR };
        let to = (self.bytes.len() - unsure.min(self.bytes.len())).max(self.searched);
        let from = std::mem::replace(&mut self.searched, to);
        let mut found = Vec::new();
        self.state = matcher.search(self.state, &self.bytes[from..to], |end, length, form| {
            let end = from + end;
            if is_decoded && form == Form::Isolated {
                return;
            }
            if let Some(span) = form.span(&self.bytes, end - length..end) {
                cover(&mut found, self.origin(span));
            }
        });
        spans.append(&mut found);
        let mut kept = to - matcher.length(self.state);
        if let Some(mut run) = self.run.take() {
            for span in run.read(&self.bytes, from..to, matcher, is_last) {
                spans.push(self.origin(span));
            }
            kept = kept.min(to - run.pending());
            self.run = Some(run);
        }
        self.forget(kept.saturating_sub(NEAR));
    }

    /// Oublie les `count` premiers octets.
    fn forget(&mut self, count: usize) {
        let start = self.origin(count..count).start;
        let passed = self.jumps.partition_point(|(here, _)| *here <= count);
        self.jumps.drain(1..passed);
        for (here, _) in &mut self.jumps[1..] {
            *here -= count;
        }
        self.jumps[0] = (0, start);
        self.bytes.drain(..count);
        self.searched -= count;
    }

    /// Passage du texte où se lit `bytes[span]`.
    fn origin(&self, span: Range<usize>) -> Range<usize> {
        let origin = |at: usize| {
            let after = self.jumps.partition_point(|(here, _)| *here <= at);
            let (here, place) = self.jumps[after - 1];
            place + (at - here)
        };
        origin(span.start)..origin(span.end)
    }
}

/// Suite de caractères base64 en cours, décodée de quatre façons : le premier octet d'un secret peut commencer au
/// premier bit d'un caractère, ou deux, quatre ou six bits plus loin.
#[derive(Clone, PartialEq, Eq)]
struct Run {
    /// Nombre de caractères lus.
    length: usize,
    /// Leurs derniers bits.
    bits: u32,
    /// Texte décodé en passant les 0, 2, 4 ou 6 premiers bits.
    decoded: [Layer; 4],
}

impl Run {
    fn new() -> Self {
        Self {
            length: 0,
            bits: 0,
            decoded: std::array::from_fn(|_| Layer {
                is_decoded: true,
                ..Layer::with(&ENCODED, None)
            }),
        }
    }

    /// Passages de `bytes` trouvés en décodant `range`, où cette suite peut finir et d'autres commencer.
    fn read(
        &mut self,
        bytes: &[u8],
        range: Range<usize>,
        matcher: &Matcher,
        is_last: bool,
    ) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        let mut at = range.start;
        loop {
            let mut rest = bytes[at..range.end].iter();
            let end = rest.position(|byte| sextet(*byte).is_none());
            let is_over = end.is_some() || is_last;
            let end = end.map_or(range.end, |length| at + length);
            if !is_over || self.length + (end - at) >= SHORTEST_RUN {
                self.decode(&bytes[at..end]);
                let found = self.search(matcher, is_over);
                // Le premier caractère de la suite peut avoir été oublié : compter depuis le dernier.
                let place = |digits: usize| end + digits - self.length;
                spans.extend(found.iter().map(|span| place(span.start)..place(span.end)));
            }
            if !is_over {
                return spans;
            }
            self.length = 0;
            self.decoded.iter_mut().for_each(Layer::clear);
            let mut rest = bytes[end..range.end].iter();
            match rest.position(|byte| sextet(*byte).is_some()) {
                Some(skipped) => at = end + skipped,
                None => return spans,
            }
        }
    }

    fn decode(&mut self, digits: &[u8]) {
        for digit in digits.iter().filter_map(|digit| sextet(*digit)) {
            self.length += 1;
            self.bits = self.bits << 6 | u32::from(digit);
            for (rank, layer) in self.decoded.iter_mut().enumerate() {
                let bits = 6 * self.length - 2 * rank;
                // Un octet de plus est complet.
                if bits >= 8 && bits % 8 < 6 {
                    layer.text.push((self.bits >> (bits % 8)) as u8);
                }
            }
        }
    }

    /// Passages trouvés, en caractères depuis le début de la suite.
    fn search(&mut self, matcher: &Matcher, is_over: bool) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        for (rank, layer) in self.decoded.iter_mut().enumerate() {
            // Les caractères du bord portent aussi des bits du secret.
            let digits = |span: Range<usize>| {
                (2 * rank + 8 * span.start) / 6..(2 * rank + 8 * span.end).div_ceil(6)
            };
            spans.extend(layer.read(matcher, is_over).into_iter().map(digits));
            layer.forget(layer.settled());
        }
        spans
    }

    /// Nombre de caractères, les derniers lus, où un passage peut avoir commencé.
    fn pending(&self) -> usize {
        let starts = self.decoded.iter().enumerate();
        let starts = starts.map(|(rank, layer)| (2 * rank + 8 * layer.settled()) / 6);
        self.length - starts.min().unwrap_or(0).min(self.length)
    }
}
