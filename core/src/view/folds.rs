//! Passages repliés, et numéros des rangées qui restent visibles.

use std::collections::BTreeMap;
use std::ops::Range;

/// Passages fermés, par la rangée qui les ouvre. Un passage fermé dans un autre le reste quand celui-ci se rouvre.
///
/// Les rangées y sont comptées comme si rien n'était replié ; [`Self::base`] et [`Self::visible`] convertissent.
#[derive(Default)]
pub(super) struct Folds(BTreeMap<usize, Hidden>);

pub(super) struct Hidden {
    pub rows: Range<usize>,
    pub lines: u32,
}

impl Folds {
    /// Passages fermés qui se voient : aucun n'est dans un autre.
    fn outer(&self) -> impl Iterator<Item = (usize, &Hidden)> {
        let mut end = 0;
        self.0.iter().filter_map(move |(row, hidden)| {
            let is_visible = *row >= end;
            if is_visible {
                end = hidden.rows.end;
            }
            is_visible.then_some((*row, hidden))
        })
    }

    /// Nombre de rangées cachées.
    pub fn hidden(&self) -> usize {
        self.outer().map(|(_, hidden)| hidden.rows.len()).sum()
    }

    pub fn base(&self, visible: usize) -> usize {
        let mut base = visible;
        for (row, hidden) in self.outer() {
            if row >= base {
                break;
            }
            base += hidden.rows.len();
        }
        base
    }

    /// `base` ne doit pas être cachée, voir [`Self::reveal`].
    pub fn visible(&self, base: usize) -> usize {
        let before = self.outer().take_while(|(row, _)| *row < base);
        base - before.map(|(_, hidden)| hidden.rows.len()).sum::<usize>()
    }

    /// Lignes cachées par le passage fermé qui s'ouvre à cette rangée.
    pub fn closed(&self, row: usize) -> Option<u32> {
        self.0.get(&row).map(|hidden| hidden.lines)
    }

    /// Première rangée, à partir de `row`, qui ouvre un passage fermé et visible.
    pub fn next_closed(&self, row: usize) -> Option<usize> {
        self.outer()
            .map(|(closed, _)| closed)
            .find(|closed| *closed >= row)
    }

    pub fn close(&mut self, row: usize, hidden: Hidden) {
        self.0.insert(row, hidden);
    }

    /// `false` si aucun passage fermé ne s'ouvre là.
    pub fn open(&mut self, row: usize) -> bool {
        self.0.remove(&row).is_some()
    }

    /// Rouvre tout ce qui cache cette rangée.
    pub fn reveal(&mut self, row: usize) {
        self.0.retain(|_, hidden| !hidden.rows.contains(&row));
    }
}
