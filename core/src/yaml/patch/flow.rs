//! Collections en ligne : `{a: 1}` et `[1, 2]`.
//!
//! Étalée sur plusieurs lignes, une collection suit la règle des blocs : un élément part avec les
//! commentaires collés au-dessus de lui à sa colonne, celui de sa ligne et ceux, plus en retrait, qui le
//! suivent. Les lignes vides et les autres commentaires gardent leur place. Les espaces gardent leur rang.

use super::gaps::{Chunk, Gaps};
use super::replace::split_comment;
use super::{Patcher, Slot, blank_between, leading_eol};
use crate::yaml::emit::column;
use crate::yaml::tree::{Collection, Edit, Entry, Kind, Node, line_end, skip_trivia};
use serde_json::Value;
use std::ops::Range;

impl<'t, 'w> Patcher<'t, 'w> {
    pub(super) fn flow(
        &mut self,
        node: &Node<'t>,
        c: &Collection<'t>,
        slots: &[Slot<'w>],
    ) -> Option<Edit> {
        let range = node.start..node.end;
        let is_rearranged = slots.len() != c.entries.len()
            || slots.iter().enumerate().any(|(i, s)| s.old != Some(i));
        if is_rearranged {
            // `[a: 1]` : cet objet n'a pas d'accolades, on ne peut rien y ajouter.
            let is_bare_pair = !self.text[range.clone()].starts_with(['{', '[']);
            return (!is_bare_pair).then(|| (range, self.rearranged(node, c, slots)));
        }
        let (mut out, mut at) = (String::new(), node.start);
        for (entry, slot) in c.entries.iter().zip(slots) {
            let own = entry.start..entry.node.end;
            out.push_str(&self.text[at..own.start]);
            out.push_str(&self.entry(entry, &own, slot.value, 0, true));
            at = own.end;
        }
        out.push_str(&self.text[at..node.end]);
        Some((range, out))
    }

    /// Éléments ajoutés, retirés ou déplacés.
    fn rearranged(&mut self, node: &Node<'t>, c: &Collection<'t>, slots: &[Slot<'w>]) -> String {
        let mut start = c.entries.first().map_or(node.end, |e| e.start);
        let mut col = 0;
        // Sur une seule ligne, rien ne dépend de la colonne : la compter prendrait un temps quadratique.
        if self.text[node.start..node.end].contains('\n') {
            col = column(self.text, start);
            start = self.leading(start, line_end(self.text, node.start), col);
        }
        let gaps = self.flow_gaps(node, c, col);
        let starts = std::iter::once((start, "")).chain(gaps.iter().map(|g| (g.next, &*g.between)));
        let chunks: Vec<Chunk> = starts
            .zip(&c.entries)
            .map(|((start, gap), entry)| Chunk {
                range: start..entry.node.end,
                gap: gap.into(),
                is_open: false,
            })
            .collect();
        let mut kept = Gaps::new(&chunks, slots);
        let blanks = match blank_between(c, &chunks, false)("") {
            true => self.layout.eol,
            false => "",
        };
        let items = slots.iter().map(|slot| Item {
            between: slot
                .old
                .and_then(|_| kept.next(false))
                .unwrap_or_else(|| blanks.to_owned()),
            text: match slot.old {
                Some(i) => self.entry(&c.entries[i], &chunks[i].range, slot.value, 0, true),
                None if c.is_map => self.layout.flow_pair(slot.key, slot.value),
                None => self.layout.flow(slot.value),
            },
            after: slot.old.map(|i| &gaps[i]),
        });
        let items: Vec<Item> = items.collect();
        let assembly = Assembly {
            opening: &self.text[node.start..start],
            closing: &self.text[node.end - 1..node.end],
            eol: self.layout.eol,
            pad: &" ".repeat(col),
            gaps: &gaps,
        };
        assembly.write(items, &kept.orphan)
    }

    /// Ce qui suit chaque élément, jusqu'au crochet fermant.
    fn flow_gaps(&self, node: &Node, c: &Collection, col: usize) -> Vec<FlowGap> {
        let nexts = c.entries.iter().skip(1).map(|e| (e.start, None));
        let nexts = nexts.chain([(node.end - 1, Some(col))]);
        let entries = c.entries.iter().zip(nexts);
        entries
            .map(|(e, (next, closing_col))| self.flow_gap(e.node.end..next, closing_col))
            .collect()
    }

    /// `closing_col` : colonne des éléments, si l'écart s'arrête au crochet fermant.
    fn flow_gap(&self, gap: Range<usize>, closing_col: Option<usize>) -> FlowGap {
        let comma = skip_trivia(self.text, gap.start);
        let has_comma = self.text[comma..].starts_with(',');
        let without_comma = |range: Range<usize>| {
            if has_comma && range.contains(&comma) {
                self.text[range.start..comma].to_owned() + &self.text[comma + 1..range.end]
            } else {
                self.text[range].to_owned()
            }
        };
        if !self.text[gap.clone()].contains('\n') {
            return FlowGap {
                comma: has_comma.then_some(0),
                note: String::new(),
                eol: "",
                between: String::new(),
                lead: without_comma(gap.clone()),
                next: gap.end,
            };
        }
        let col = closing_col.unwrap_or_else(|| column(self.text, gap.end));
        let end = self.chunk_end(gap.start, col);
        let next = match closing_col {
            Some(_) => gap.end,
            None => self.leading(gap.end, end, col),
        };
        let (eol, line) = (self.eol_after(end), self.line_start(next));
        FlowGap {
            comma: has_comma.then(|| if comma < end { comma - gap.start } else { 0 }),
            note: without_comma(gap.start..end),
            eol,
            between: without_comma(end + eol.len()..line),
            lead: without_comma(line..next),
            next,
        }
    }

    pub(super) fn replace_in_flow(
        &self,
        entry: &Entry,
        chunk: &Range<usize>,
        wanted: &Value,
    ) -> String {
        let new = self.layout.flow(wanted);
        let Some(from) = entry.value_from else {
            return format!("{}: {new}", &self.text[chunk.start..entry.node.end]);
        };
        if entry.node.start == entry.node.end {
            return format!("{} {new}", &self.text[chunk.start..from]);
        }
        let node = &entry.node;
        let mut head = self.text[chunk.start..skip_trivia(self.text, from).max(from)].to_owned();
        if matches!(&node.kind, Kind::Collection(c) if c.entries.is_empty()) {
            for line in self.text[node.start..node.end].split('\n') {
                if let Some((_, comment)) = split_comment(line) {
                    let pad = " ".repeat(column(self.text, entry.start));
                    head.push_str(&format!("{comment}{}{pad}", self.layout.eol));
                }
            }
        }
        format!("{head}{new}{}", &self.text[node.end..chunk.end])
    }
}

/// Ce qui sépare un élément du suivant, ou du crochet fermant. Sans la virgule.
struct FlowGap {
    /// Place de la virgule dans `note`.
    comma: Option<usize>,
    /// Fin de la ligne de l'élément, puis commentaires qui partent avec lui.
    note: String,
    /// Vide si le suivant est sur la même ligne.
    eol: &'static str,
    /// Lignes vides et commentaires isolés.
    between: String,
    /// Espaces devant le suivant, sur sa ligne.
    lead: String,
    /// Début du suivant, commentaires collés au-dessus compris.
    next: usize,
}

struct Item<'g> {
    /// Lignes vides et commentaires isolés à mettre devant.
    between: String,
    text: String,
    /// Ce qui le suivait dans le fichier, s'il en vient.
    after: Option<&'g FlowGap>,
}

struct Assembly<'a> {
    opening: &'a str,
    closing: &'a str,
    eol: &'a str,
    /// Retrait d'un élément seul sur sa ligne.
    pad: &'a str,
    gaps: &'a [FlowGap],
}

impl Assembly<'_> {
    /// `orphan` : commentaires isolés restés sans élément derrière eux.
    fn write(&self, items: Vec<Item>, orphan: &str) -> String {
        let Some((last, inner)) = self.gaps.split_last() else {
            return format!("{}{}", self.opening, self.closing);
        };
        let usual = match inner.first() {
            Some(gap) => self.space(gap),
            None if self.opening.contains('\n') => (None, self.pad),
            None => (Some(" "), self.pad),
        };
        let (mut out, mut after) = (String::new(), None);
        for (rank, item) in items.into_iter().enumerate() {
            if rank == 0 {
                out = self.first(&item);
            } else {
                let (same_line, pad) = inner.get(rank - 1).map_or(usual, |gap| self.space(gap));
                let same_line =
                    same_line.filter(|_| item.between.is_empty() && !item.text.starts_with('#'));
                out.push_str(&self.join(after, true, same_line, &(item.between + pad)));
                out.push_str(&item.text);
            }
            after = item.after;
        }
        let kept = orphan.trim_end_matches([' ', '\t', '\r', '\n']);
        let between = format!(
            "{kept}{}{}",
            leading_eol(&orphan[kept.len()..]),
            last.between
        );
        // Entre une valeur d'objet et un commentaire en première colonne, npm `yaml` exige la virgule.
        let has_comma = last.comma.is_some() || between.lines().any(|l| l.starts_with('#'));
        let (same_line, pad) = self.space(last);
        let same_line = same_line.filter(|_| between.is_empty());
        out + &self.join(after, has_comma, same_line, &(between + pad)) + self.closing
    }

    /// Du crochet ouvrant à la fin du premier élément.
    fn first(&self, item: &Item) -> String {
        let above = match item.between.contains('#') {
            true => item.between.trim_start_matches(['\r', '\n']),
            false => "",
        };
        if above.is_empty() && !item.text.starts_with('#') {
            return format!("{}{}", self.opening, item.text);
        }
        // Un commentaire occupe sa propre ligne.
        let bracket = match self.opening.rfind('\n') {
            Some(newline) => self.opening[..=newline].to_owned(),
            None => self.opening.trim_end().to_owned() + self.eol,
        };
        format!("{bracket}{above}{}{}", self.pad, item.text)
    }

    /// Ce qui précède un élément s'il reste sur la ligne du précédent, puis son retrait s'il a la sienne.
    fn space<'g>(&'g self, gap: &'g FlowGap) -> (Option<&'g str>, &'g str) {
        if gap.eol.is_empty() {
            (Some(&gap.lead), self.pad)
        } else {
            (None, &gap.lead)
        }
    }

    /// De la fin d'un élément au début du suivant. `lines` : ce qui se place sous l'élément, s'il le faut.
    fn join(
        &self,
        after: Option<&FlowGap>,
        has_comma: bool,
        same_line: Option<&str>,
        lines: &str,
    ) -> String {
        let comma = if has_comma { "," } else { "" };
        let (note, eol, at) = after.map_or(("", "", 0), |gap| {
            (gap.note.as_str(), gap.eol, gap.comma.unwrap_or(0))
        });
        match same_line {
            // Un commentaire court jusqu'à la fin de sa ligne : la suite doit passer à la ligne.
            Some(space) if !note.contains('#') => format!("{comma}{space}"),
            _ => {
                let eol = if eol.is_empty() { self.eol } else { eol };
                format!("{}{comma}{}{eol}{lines}", &note[..at], &note[at..])
            }
        }
    }
}
