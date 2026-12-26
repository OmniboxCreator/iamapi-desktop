//! Ce qui sépare deux éléments : lignes vides et commentaires isolés.

use super::Slot;
use std::borrow::Cow;
use std::ops::Range;

/// Lignes d'un élément.
pub(super) struct Chunk<'t> {
    pub range: Range<usize>,
    /// Lignes entières qui le séparent de l'élément précédent.
    pub gap: Cow<'t, str>,
    /// Finit par un bloc `|+` : les lignes vides qui suivent sont dans sa valeur, pas dans l'écart.
    pub is_open: bool,
}

/// Écarts entre éléments : ils gardent leur rang quand la liste est réordonnée.
pub(super) struct Gaps {
    /// Avec, pour chaque écart, s'il suivait un bloc `|+` : ce bloc tenait alors lieu de ligne vide.
    queue: std::vec::IntoIter<Option<(String, bool)>>,
    /// Commentaires isolés qui suivaient le dernier élément gardé.
    pub orphan: String,
}

impl Gaps {
    pub fn new(chunks: &[Chunk], slots: &[Slot]) -> Self {
        let mut kept = vec![false; chunks.len()];
        for i in slots.iter().filter_map(|s| s.old) {
            kept[i] = true;
        }
        let mut queue = Vec::new();
        let mut orphan = String::new();
        for (index, chunk) in chunks.iter().enumerate() {
            let comments = std::mem::take(&mut orphan);
            if !kept[index] {
                orphan = if chunk.gap.contains('#') {
                    comments + &chunk.gap
                } else {
                    comments
                };
                continue;
            }
            // Le premier élément du fichier n'a pas d'écart : ailleurs, il prendra l'écart habituel.
            let after_open = index > 0 && comments.is_empty() && chunks[index - 1].is_open;
            queue.push((index > 0).then(|| (comments + &chunk.gap, after_open)));
        }
        Self {
            queue: queue.into_iter(),
            orphan,
        }
    }

    /// Lignes à placer avant le prochain élément gardé. `None` : l'écart habituel convient.
    /// `is_open` : l'élément qui vient d'être écrit finit par un bloc `|+`.
    pub fn next(&mut self, is_open: bool) -> Option<String> {
        let (gap, after_open) = self.queue.next().flatten()?;
        (is_open || !after_open || !gap.is_empty()).then_some(gap)
    }
}
