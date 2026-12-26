//! Texte soumis à `granit-parser` : celui du fichier, retouché là où granit refuse ce que npm `yaml` lit.
//!
//! Deux retouches, rares, sans lesquelles un fichier que Bruno ouvre serait illisible ici :
//!
//! - un caractère de contrôle, U+FFFE ou U+FFFF, que granit refuse même entre guillemets, y est remplacé ;
//! - une ligne qui ferme `[` ou `{` à la colonne de sa clé est décalée d'un espace.
//!
//! Les positions rendues par granit sont ramenées au texte d'origine, seul utilisé ensuite.

use super::MAX_DEPTH;
use super::block::is_blank;
use super::scalar::is_control;
use granit_parser::{Event, Options, Parser, StructureStyle, options};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

/// Usage privé : de simples lettres pour granit.
const STAND_INS: RangeInclusive<char> = '\u{e000}'..='\u{f8ff}';

pub(super) struct View<'t> {
    pub text: Cow<'t, str>,
    /// Après chaque retouche : place dans `text`, et nombre d'octets ajoutés jusque-là.
    shifts: Vec<(usize, usize)>,
    /// Caractère d'origine, caractère qui en tient lieu.
    swaps: Vec<(char, char)>,
}

impl<'t> View<'t> {
    /// `closers` : débuts de lignes à décaler, dans l'ordre. Voir [`hanging_closers`].
    pub fn new(text: &'t str, closers: &[usize]) -> Self {
        let swaps = swaps(text);
        let mut shifts = Vec::new();
        if swaps.is_empty() && closers.is_empty() {
            let text = Cow::Borrowed(text);
            return Self {
                text,
                shifts,
                swaps,
            };
        }
        let mut out = String::with_capacity(text.len() + closers.len());
        let mut closers = closers.iter().peekable();
        for (at, c) in text.char_indices() {
            if closers.next_if(|closer| **closer == at).is_some() {
                out.push(' ');
                shifts.push((out.len(), out.len() - at));
            }
            let swap = is_refused(c).then(|| swaps.iter().find(|(from, _)| *from == c));
            if let Some((_, to)) = swap.flatten() {
                out.push(*to);
                shifts.push((out.len(), out.len() - at - c.len_utf8()));
            } else {
                out.push(c);
            }
        }
        let text = Cow::Owned(out);
        Self {
            text,
            shifts,
            swaps,
        }
    }

    /// Place dans le texte d'origine.
    pub fn origin(&self, at: usize) -> usize {
        let before = self.shifts.partition_point(|(end, _)| *end <= at);
        at - before.checked_sub(1).map_or(0, |i| self.shifts[i].1)
    }

    /// Rend à une valeur lue ses caractères d'origine.
    pub fn restore(&self, value: Cow<'_, str>) -> String {
        if self.swaps.is_empty() {
            return value.into_owned();
        }
        let original = |c| self.swaps.iter().find(|(_, to)| *to == c);
        value
            .chars()
            .map(|c| original(c).map_or(c, |(from, _)| *from))
            .collect()
    }
}

/// Caractère que npm `yaml` lit et que granit refuse. Un caractère nul reste refusé : c'est la marque d'un
/// fichier abîmé, pas d'un texte.
fn is_refused(c: char) -> bool {
    matches!(c, '\u{fffe}' | '\u{ffff}') || is_control(c) && !matches!(c, '\0' | '\r')
}

/// Un caractère provisoire ne figure pas dans le fichier et aucun échappement ne le produit : sa présence
/// dans une valeur ne peut venir que d'ici. S'il n'en reste pas assez, granit refusera le fichier.
fn swaps(text: &str) -> Vec<(char, char)> {
    let refused: BTreeSet<char> = text.chars().filter(|c| is_refused(*c)).collect();
    if refused.is_empty() {
        return Vec::new();
    }
    let escaped = |mark: &'static str, digits: usize| {
        text.match_indices(mark).filter_map(move |(at, _)| {
            let code = text.get(at + mark.len()..at + mark.len() + digits)?;
            char::from_u32(u32::from_str_radix(code, 16).ok()?)
        })
    };
    let taken: HashSet<char> = text
        .chars()
        .chain(escaped("\\u", 4))
        .chain(escaped("\\U", 8))
        .filter(|c| STAND_INS.contains(c))
        .collect();
    let free = STAND_INS.filter(|c| !taken.contains(c));
    refused.into_iter().zip(free).collect()
}

pub(super) fn limits(strict_indentation: bool) -> Options {
    options! {
        strict_indentation: strict_indentation,
        flow_nesting_limit: MAX_DEPTH,
        block_nesting_limit: MAX_DEPTH,
        // Bruno écrit et lit ce caractère comme un autre, en tête d'un texte aussi.
        bom_inside_document_as_content: true,
    }
}

/// Débuts des lignes qui ferment une collection en ligne posée dans un bloc, comme `]` sous `tags: [`.
///
/// npm `yaml` admet ce crochet à la colonne du bloc, et lui seul. Un espace de plus le fait admettre à
/// l'analyse stricte dans ce cas exact ; tout ce qui est plus à gauche reste refusé.
pub(super) fn hanging_closers(text: &str) -> Vec<usize> {
    let view = View::new(text, &[]);
    let (mut depth, mut found) = (0usize, Vec::new());
    // Une erreur arrête la recherche : l'analyse stricte la rencontrera aussi, et la rapportera mieux.
    for (event, span) in
        Parser::new_from_str_with_options(&view.text, limits(false)).map_while(Result::ok)
    {
        match event {
            Event::SequenceStart { style, .. } | Event::MappingStart { style, .. } => {
                depth += usize::from(depth > 0 || style == StructureStyle::Flow);
            }
            Event::SequenceEnd { .. } | Event::MappingEnd { .. } if depth > 0 => {
                depth -= 1;
                let end = span.end.byte_offset().filter(|_| depth == 0);
                let Some(closer) = end.and_then(|end| view.origin(end).checked_sub(1)) else {
                    continue;
                };
                let line = text[..closer].rfind('\n').map_or(0, |i| i + 1);
                if line > 0 && is_blank(&text[line..closer]) {
                    found.push(line);
                }
            }
            _ => {}
        }
    }
    found
}
