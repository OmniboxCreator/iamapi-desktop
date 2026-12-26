//! Éléments de bloc neufs, ou dont la valeur change de nature.

use super::{Last, Patcher, Place, Slot, document_break};
use crate::yaml::block::{is_blank, trim_eol};
use crate::yaml::emit::{Layout, note_after};
use crate::yaml::scalar;
use crate::yaml::tree::{Block, Collection, Edit, Entry, Kind, Node, Scalar, Style, line_end};
use serde_json::Value;
use std::ops::Range;

impl<'t, 'w> Patcher<'t, 'w> {
    /// Remplace tout ce qui suit `clé:` ou `-`, sauf les commentaires qui ne partent pas avec la valeur.
    pub(super) fn replace_in_block(
        &mut self,
        entry: &Entry,
        chunk: &Range<usize>,
        wanted: &Value,
        place: &Place,
    ) -> String {
        let is_item = entry.value_from.is_some() && self.text[..place.after].ends_with('-');
        let dash = is_item.then_some(2);
        let end = line_end(self.text, self.region(&entry.node, place).end).min(chunk.end);
        let layout = self.layout.before(&self.text[end..chunk.end]);
        let mut head = self.text[chunk.start..place.after].to_owned();
        if entry.value_from.is_none() {
            head.push_str(&format!("{}{}:", self.layout.eol, " ".repeat(place.col)));
        }
        let notes = self.notes(&entry.node, place);
        let is_nested = match wanted {
            Value::Object(map) => !map.is_empty(),
            Value::Array(items) => !items.is_empty(),
            _ => false,
        };
        let new = if is_nested || !notes.contains('\n') {
            layout.after(wanted, place.col, dash, &notes)
        } else {
            // Une valeur simple se place sous des commentaires qui occupent leurs propres lignes.
            let value = layout.after(wanted, place.col, dash, "");
            format!("{notes}{}{}", self.own_line(place.col), &value[1..])
        };
        self.last = Last {
            eol: self.eol_after(end),
            block: layout.last_block(wanted, place.col, dash),
        };
        format!("{head}{new}{}", self.tail(end..chunk.end))
    }

    /// Remplace toute la racine, qui commence alors en première colonne.
    pub(super) fn replace_root(&mut self, root: &Node, wanted: &Value, place: &Place) -> Edit {
        let region = self.region(root, place);
        let end = line_end(self.text, region.end);
        let is_empty = matches!(&root.kind, Kind::Collection(c) if c.entries.is_empty());
        let from = if is_empty { region.start } else { region.end };
        let mut new = document_break(&self.text[..region.start], self.layout.eol).to_owned();
        for line in self.text[from..end].split('\n') {
            if let Some((_, comment)) = split_comment(line) {
                new.push_str(comment);
                new.push_str(self.layout.eol);
            }
        }
        let layout = Layout::new(self.layout.eol).before(&self.text[end..]);
        let document = layout.document(wanted);
        new.push_str(document.strip_suffix(layout.eol).unwrap_or(&document));
        self.last = Last {
            eol: self.eol_after(end),
            block: layout.last_block_of_entries(wanted, 0),
        };
        (region.start..end, new)
    }

    /// Passage à la ligne sous une clé en colonne `col`, retrait compris.
    fn own_line(&self, col: usize) -> String {
        format!("{}{}", self.layout.eol, " ".repeat(col + self.layout.step))
    }

    /// Commentaires à garder autour d'une valeur remplacée, prêts à suivre `clé:`. Ceux qui sont dans une
    /// collection non vide partent avec ses éléments.
    fn notes(&self, node: &Node, place: &Place) -> String {
        let first = note_after(self.text, place.after);
        let (until, header_end) = match &node.kind {
            Kind::Collection(c) if !c.flow => return first.to_owned(),
            Kind::Collection(c) if c.entries.is_empty() => (node.end, node.end),
            Kind::Scalar(Scalar {
                style: Style::Block(Block { header_end, .. }),
                ..
            }) => (node.start, *header_end),
            _ => (node.start, node.end),
        };
        let mut notes = String::new();
        for (index, line) in self.text[place.after..until].split('\n').enumerate() {
            let Some((before, comment)) = split_comment(line) else {
                continue;
            };
            if index == 0 {
                notes.push_str(&before[before.trim_end().len()..]);
            } else if is_blank(before) && !before.is_empty() {
                notes.push_str(&format!("{}{before}", self.layout.eol));
            } else {
                notes.push_str(&self.own_line(place.col));
            }
            notes.push_str(comment);
        }
        let trailing = note_after(self.text, header_end);
        if notes.is_empty() || trailing.is_empty() {
            return notes + trailing;
        }
        notes + &self.own_line(place.col) + trailing.trim_start()
    }

    pub(super) fn new_entry(&mut self, c: &Collection, slot: &Slot, col: usize) -> String {
        self.last = Last::default();
        if c.is_map {
            self.last.block = self.layout.last_block(slot.value, col, None);
            return format!(
                "{}:{}",
                scalar::key(slot.key, false),
                self.layout.after(slot.value, col, None, "")
            );
        }
        let model = c.entries.first();
        if let Some(Node {
            kind:
                Kind::Collection(Collection {
                    flow: true,
                    entries,
                    ..
                }),
            ..
        }) = model.map(|e| &e.node)
            && !entries.is_empty()
            && matches!(slot.value, Value::Object(_) | Value::Array(_))
        {
            return format!("- {}", self.layout.flow(slot.value));
        }
        let width = model.filter(|e| {
            !self.text[e.start..e.node.start].contains('\n') && e.node.anchor.is_none()
        });
        let width = width.map_or(2, |e| (e.node.start - e.start).max(2));
        self.last.block = self.layout.last_block(slot.value, col, Some(width));
        format!("-{}", self.layout.after(slot.value, col, Some(width), ""))
    }
}

/// Sépare le commentaire de ce qui le précède, dans une ligne sans texte entre guillemets.
pub(super) fn split_comment(line: &str) -> Option<(&str, &str)> {
    let line = trim_eol(line);
    let starts_comment = |at: &usize| *at == 0 || line[..*at].ends_with([' ', '\t']);
    let mut marks = line.match_indices('#').map(|(at, _)| at);
    marks.find(starts_comment).map(|at| line.split_at(at))
}
