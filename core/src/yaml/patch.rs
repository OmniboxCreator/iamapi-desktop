//! Réécrit un texte vers une valeur voulue en recopiant tel quel tout ce qui n'a pas changé.
//!
//! Dans une collection en bloc, chaque élément possède ses lignes : les commentaires collés au-dessus,
//! à la même colonne, son contenu, et les commentaires plus en retrait qui suivent. Ces lignes se
//! déplacent ou disparaissent avec lui. Les lignes vides et commentaires isolés gardent leur place.

mod flow;
mod gaps;
mod replace;

use super::BOM;
use super::align::align;
use super::block::{Shape, is_blank, respread, trim_eol};
use super::emit::{self, Layout, OpenBlock, column};
use super::scalar::{self, same};
use super::tree::{
    Block, Chomp, Collection, Edit, Entry, Kind, Node, Scalar, Style, Tree, line_end,
};
use gaps::{Chunk, Gaps};
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;

pub(super) fn apply(tree: &Tree, wanted: &Value) -> String {
    let text = tree.text;
    let mut patcher = Patcher {
        text,
        layout: Layout::of(tree),
        has_alias: tree.has_alias,
        anchors: HashMap::new(),
        last: Last::default(),
    };
    let eol = patcher.layout.eol;
    let Some(root) = &tree.root else {
        return first_value(text, wanted, eol);
    };
    let place = Place {
        col: 0,
        in_flow: false,
        is_root: true,
        after: 0,
        until: text.len(),
    };
    let (range, new) = patcher
        .in_place(root, wanted, &place)
        .unwrap_or_else(|| patcher.replace_root(root, wanted, &place));
    let rest = patcher.tail(range.end..text.len());
    // Un bloc `|+` finit par des lignes vides : sans saut de ligne final, la dernière serait perdue.
    let is_cut = rest.is_empty() && new.ends_with('\n');
    let end = if is_cut { eol } else { "" };
    format!("{}{new}{rest}{end}", &text[..range.start])
}

/// Écrit dans un fichier vide ou fait de commentaires. Il peut finir par `...` : écrire avant.
fn first_value(text: &str, wanted: &Value, eol: &'static str) -> String {
    let after_bom = text.len() - text.trim_start_matches(BOM).len();
    let is_ended = text[after_bom..].starts_with("...");
    let at = if is_ended {
        after_bom
    } else {
        text.find("\n...").map_or(text.len(), |i| i + 1)
    };
    let (before, rest) = text.split_at(at);
    let new = Layout::new(eol).document(wanted);
    format!("{before}{}{new}{rest}", document_break(before, eol))
}

/// Saut de ligne à ajouter après `before` pour qu'un document commence en première colonne.
fn document_break<'e>(before: &str, eol: &'e str) -> &'e str {
    if before.trim_start_matches(BOM).is_empty() || before.ends_with('\n') {
        ""
    } else {
        eol
    }
}

/// Fin de ligne qui commence `rest`, vide s'il n'y en a pas.
fn leading_eol(rest: &str) -> &'static str {
    ["\r\n", "\n"]
        .into_iter()
        .find(|eol| rest.starts_with(eol))
        .unwrap_or_default()
}

struct Patcher<'t, 'w> {
    text: &'t str,
    layout: Layout,
    has_alias: bool,
    /// Valeur des ancres déjà écrites, dans l'ordre où un lecteur les rencontre.
    anchors: HashMap<&'t str, &'w Value>,
    last: Last,
}

/// Fin du dernier élément écrit, dont dépend la présentation de ce qui le suit.
#[derive(Default)]
struct Last {
    /// Fin de ligne que sa dernière ligne avait dans le fichier. Vide : ligne neuve, ou fin du fichier.
    eol: &'static str,
    /// Bloc encore ouvert.
    block: Option<OpenBlock>,
}

/// Où se trouve un nœud.
struct Place {
    /// Colonne de l'élément qui le contient.
    col: usize,
    in_flow: bool,
    is_root: bool,
    /// Fin du `:` ou du `-` qui le précède.
    after: usize,
    /// Fin des lignes de cet élément.
    until: usize,
}

/// Élément à écrire : repris du fichier (`old`) ou neuf.
struct Slot<'w> {
    old: Option<usize>,
    key: &'w str,
    value: &'w Value,
}

impl<'t, 'w> Patcher<'t, 'w> {
    /// Retouche un nœud sans changer sa nature. `None` : il faut le remplacer en entier.
    fn in_place(&mut self, node: &Node<'t>, wanted: &'w Value, place: &Place) -> Option<Edit> {
        let edit = match (&node.kind, wanted) {
            _ if !self.has_alias && node.is(wanted) => {
                let region = self.region(node, place);
                self.leave(node, region.end, place);
                (region.clone(), self.text[region].to_owned())
            }
            (Kind::Alias(name, _), _) => {
                self.anchors.get(name).filter(|v| same(v, wanted))?;
                self.leave(node, node.end, place);
                (
                    node.start..node.end,
                    self.text[node.start..node.end].to_owned(),
                )
            }
            (Kind::Scalar(_), Value::Array(_) | Value::Object(_)) => return None,
            (Kind::Scalar(old), _) => self.scalar(node, old, wanted, place)?,
            (Kind::Collection(c), Value::Object(map)) if c.is_map => {
                if c.entries.is_empty() != map.is_empty() {
                    return None;
                }
                self.collection(node, c, key_slots(c, map), place)?
            }
            (Kind::Collection(c), Value::Array(items)) if !c.is_map => {
                if c.entries.is_empty() != items.is_empty() {
                    return None;
                }
                let slots = align(&c.entries, items).into_iter().zip(items);
                self.collection(
                    node,
                    c,
                    slots
                        .map(|(old, value)| Slot {
                            old,
                            key: "",
                            value,
                        })
                        .collect(),
                    place,
                )?
            }
            (Kind::Collection(_), _) => return None,
        };
        if let Some(name) = node.anchor {
            self.anchors.insert(name, wanted);
        }
        Some(edit)
    }

    fn scalar(&mut self, node: &Node, old: &Scalar, wanted: &Value, place: &Place) -> Option<Edit> {
        let range = node.start..node.end;
        self.leave(node, node.end, place);
        if same(&old.value, wanted) {
            return Some((range.clone(), self.text[range].to_owned()));
        }
        self.last.block = None;
        let needs_space = range.is_empty()
            && !self.text[..node.start].ends_with([' ', '\t', '\n'])
            && node.start > 0;
        let (range, new) = match (&old.style, wanted) {
            (Style::Block(block), _) => {
                (range, self.replace_block(node, old, block, wanted, place)?)
            }
            (_, Value::String(new)) => self.replace_text(node, old, new, wanted, place),
            _ if old.is_tagged => return None,
            _ => (range, wanted.to_string()),
        };
        Some((range, if needs_space { format!(" {new}") } else { new }))
    }

    /// Nouvelle valeur d'un bloc `|` ou `>`, suivie du commentaire de son en-tête.
    fn replace_block(
        &mut self,
        node: &Node,
        old: &Scalar,
        block: &Block,
        wanted: &Value,
        place: &Place,
    ) -> Option<String> {
        let note = &self.text[block.header_end..line_end(self.text, block.header_end)];
        let Value::String(new) = wanted else {
            return (!old.is_tagged).then(|| format!("{wanted}{note}"));
        };
        if self.is_usual(node, old, place, note) {
            return Some(self.rewrite(node, wanted, place, note));
        }
        let edited = self.block(
            node,
            block,
            old.value.as_str().unwrap_or_default(),
            new,
            place,
        );
        Some(edited.unwrap_or_else(|| self.layout.quoted(new, place.col) + note))
    }

    /// Nouveau texte à la place d'une valeur nue ou entre guillemets.
    fn replace_text(
        &mut self,
        node: &Node,
        old: &Scalar,
        new: &str,
        wanted: &Value,
        place: &Place,
    ) -> Edit {
        let is_spread = self.text[node.start..node.end].contains('\n');
        let is_usual = self.is_usual(node, old, place, "");
        let becomes_block = new.contains('\n') && scalar::fits_block(new) && !is_spread;
        if !place.in_flow && !place.is_root && (is_usual || becomes_block) {
            let end = line_end(self.text, node.end);
            let note = &self.text[node.end..end];
            return (node.start..end, self.rewrite(node, wanted, place, note));
        }
        let edited = if is_usual {
            self.layout.flow(wanted)
        } else {
            let spread = is_spread.then(|| self.respread(node, old, new, place));
            spread
                .flatten()
                .unwrap_or_else(|| self.restyle(old, new, place))
        };
        (node.start..node.end, edited)
    }

    /// Écrit une valeur simple comme nous le ferions dans un fichier neuf, à la place de `node`.
    fn rewrite(&mut self, node: &Node, wanted: &Value, place: &Place, note: &str) -> String {
        let next = &self.text[line_end(self.text, node.end)..place.until];
        let layout = self.layout.before(next);
        self.last.block = layout.last_block(wanted, place.col, None);
        layout.after(wanted, place.col, None, note)[1..].to_owned()
    }

    /// Cette valeur est-elle écrite comme nous l'écririons ?
    fn is_usual(&self, node: &Node, old: &Scalar, place: &Place, note: &str) -> bool {
        !old.is_tagged
            && !place.is_root
            && self.text[node.start..node.end] == self.usual(&old.value, place, note)
    }

    /// Ce que nous écririons pour cette valeur dans un fichier neuf.
    ///
    /// Un texte déjà écrit ainsi le reste, quelle que soit la valeur : `a` devient `"{{a}}"` puis
    /// redevient `a`. Un style différent est un choix de l'auteur, donc conservé.
    fn usual(&self, value: &Value, place: &Place, note: &str) -> String {
        if place.in_flow {
            self.layout.flow(value)
        } else {
            self.layout.after(value, place.col, None, note)[1..].to_owned()
        }
    }

    /// Réécrit un bloc `|` ou `>` en gardant l'en-tête et les lignes intactes.
    fn block(
        &mut self,
        node: &Node,
        block: &Block,
        old: &str,
        new: &str,
        place: &Place,
    ) -> Option<String> {
        if !scalar::fits_block(new) {
            return None;
        }
        let first_end = line_end(self.text, block.header_end);
        let eol = leading_eol(&self.text[first_end..]);
        let lines = self.text.get(first_end + eol.len()..node.end);
        let raw = lines.unwrap_or_default();
        let indent = if raw.is_empty() {
            place.col + self.layout.step
        } else {
            block.indent
        };
        let chomp = block.chomp.fitting(new);
        let note = &self.text[block.header_end..first_end];
        let header = if chomp == block.chomp && (block.has_digit || !emit::needs_digit(new)) {
            self.text[node.start..block.header_end].to_owned()
        } else {
            block_header(block, chomp, new, indent.checked_sub(place.col)?)?
        };
        let shape = Shape {
            eol: self.layout.eol,
            indent,
            folded: block.folded,
        };
        let lines = shape.rewrite(
            &header,
            raw,
            block.chomp.core(old),
            chomp.core(new),
            new,
            place.col,
        )?;
        self.last.block = Some(OpenBlock {
            indent,
            keeps: chomp == Chomp::Keep,
        });
        let eol = if eol.is_empty() { shape.eol } else { eol };
        Some(format!("{header}{note}{eol}{lines}"))
    }

    /// Texte nu ou entre guillemets étalé sur plusieurs lignes : ne réécrit que les lignes touchées.
    fn respread(&self, node: &Node, old: &Scalar, new: &str, place: &Place) -> Option<String> {
        let quote = match old.style {
            Style::Plain => "",
            Style::Single => "'",
            _ => "\"",
        };
        if quote.is_empty() && place.in_flow && !scalar::is_plain(new, true) {
            return None;
        }
        let raw = &self.text[node.start..node.end];
        respread(
            raw,
            quote,
            old.value.as_str()?,
            new,
            self.layout.eol,
            place.col,
        )
    }

    /// Nouveau texte dans le style de l'ancien, sinon avec les guillemets qu'aurait mis Bruno.
    fn restyle(&self, old: &Scalar, new: &str, place: &Place) -> String {
        let same_style = match old.style {
            Style::Plain if old.is_tagged => {
                scalar::is_plain_text(new, place.in_flow).then(|| new.to_owned())
            }
            Style::Plain if place.is_root && scalar::is_marker(new) => None,
            Style::Plain => scalar::is_plain(new, place.in_flow).then(|| new.to_owned()),
            Style::Single => scalar::single_quoted(new),
            Style::Double => Some(scalar::double_quoted(new)),
            Style::Block(_) => None,
        };
        same_style.unwrap_or_else(|| match place.in_flow {
            true => scalar::quoted(new),
            false => self.layout.quoted(new, place.col),
        })
    }

    /// Texte occupé par un nœud. Un bloc commence aux commentaires de son premier élément.
    fn region(&self, node: &Node, place: &Place) -> Range<usize> {
        match &node.kind {
            Kind::Collection(c) if !c.flow => {
                let col = column(self.text, node.start);
                let start = if c.is_map {
                    node.start
                } else {
                    self.leading(node.start, place.after, col)
                };
                let end = c
                    .entries
                    .last()
                    .map_or(node.end, |e| self.chunk_end(e.node.end, col));
                start..end
            }
            _ => node.start..node.end,
        }
    }

    /// Remonte aux commentaires collés au-dessus de `start` et à la même colonne, sans passer `floor`.
    fn leading(&self, start: usize, floor: usize, col: usize) -> usize {
        let mut found = start;
        loop {
            let line = self.line_start(found);
            let Some(above_end) = line.checked_sub(1).filter(|end| *end > floor) else {
                return found;
            };
            let above = self.line_start(above_end);
            let comment = above + col;
            let is_comment = above >= floor
                && self.text.as_bytes().get(comment) == Some(&b'#')
                && self.text[above..comment].bytes().all(|b| b == b' ');
            // `found` au milieu d'une ligne (« - nom: ») : rien au-dessus ne lui appartient.
            if !is_comment || !self.text[line..found].bytes().all(|b| b == b' ') {
                return found;
            }
            found = comment;
        }
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Fin des lignes d'un élément : la sienne, plus les commentaires plus en retrait qui suivent.
    fn chunk_end(&self, content_end: usize, col: usize) -> usize {
        let mut end = line_end(self.text, content_end);
        let mut at = end;
        while let Some(newline) = self.text[at..].find('\n') {
            let line = at + newline + 1;
            at = line_end(self.text, line);
            let content = self.text[line..at].trim_start_matches([' ', '\t']);
            let is_deeper = at - line - content.len() > col;
            match content.as_bytes().first() {
                None => {}
                Some(b'#') if is_deeper => end = at,
                _ => break,
            }
        }
        end
    }

    fn collection(
        &mut self,
        node: &Node<'t>,
        c: &Collection<'t>,
        slots: Vec<Slot<'w>>,
        place: &Place,
    ) -> Option<Edit> {
        if !c.flow {
            return Some(self.lines(node, c, &slots, place));
        }
        let edit = self.flow(node, c, &slots)?;
        self.leave(node, node.end, place);
        Some(edit)
    }

    fn lines(
        &mut self,
        node: &Node<'t>,
        c: &Collection<'t>,
        slots: &[Slot<'w>],
        place: &Place,
    ) -> Edit {
        let mut region = self.region(node, place);
        let col = column(self.text, node.start);
        let pad = " ".repeat(col);
        let chunks = self.chunks(c, &region, col);
        let mut gaps = Gaps::new(&chunks, slots);
        let blank_between = blank_between(c, &chunks, place.is_root);
        let (mut out, mut is_after_empty) = (String::new(), false);
        for (index, slot) in slots.iter().enumerate() {
            let is_open = self.last.block.is_some_and(|b| b.keeps);
            let gap = slot.old.and_then(|_| gaps.next(is_open));
            let blanks = if blank_between(slot.key) {
                self.layout.eol
            } else {
                ""
            };
            let mut gap = gap.unwrap_or_else(|| blanks.to_owned());
            if is_after_empty {
                gap = without_tabs(&gap, col);
            }
            if index > 0 {
                out.push_str(&self.new_line(&gap));
                out.push_str(&pad);
            } else if gap.contains('#') {
                let (start, above) = self.above_first(region.start, &gap);
                region.start = start;
                out = format!("{above}{pad}");
            }
            self.last = Last::default();
            out.push_str(&match slot.old {
                Some(i) => self.entry(&c.entries[i], &chunks[i].range, slot.value, col, false),
                None => self.new_entry(c, slot, col),
            });
            let node = slot.old.map(|i| &c.entries[i].node);
            is_after_empty = c.is_map && node.is_some_and(|n| n.start == n.end && n.is(slot.value));
        }
        let orphan = gaps.orphan.trim_end_matches([' ', '\t', '\r', '\n']);
        if !orphan.is_empty() {
            out.push_str(&self.new_line(orphan));
            self.last.eol = leading_eol(&gaps.orphan[orphan.len()..]);
        }
        (region, out)
    }

    /// Commentaires isolés qui passent devant le premier élément, et début du bloc : celui de sa ligne si
    /// rien d'autre ne l'occupe, pour qu'ils gardent leur retrait.
    fn above_first<'g>(&self, start: usize, gap: &'g str) -> (usize, &'g str) {
        let line = self.line_start(start);
        if self.text[line..start].bytes().all(|b| b == b' ') {
            (line, gap.trim_start_matches(['\r', '\n']))
        } else {
            (start, gap.trim_start())
        }
    }

    /// Retient la fin d'un nœud recopié jusqu'à `end`. Dans une collection en ligne, rien n'en dépend, et
    /// chercher la fin de la ligne à chaque élément prendrait un temps quadratique.
    fn leave(&mut self, node: &Node, end: usize, place: &Place) {
        if !place.in_flow {
            self.last = self.last_of(node, end);
        }
    }

    /// Fin du nœud quand son texte est recopié jusqu'à `end`.
    fn last_of(&self, node: &Node, end: usize) -> Last {
        // Un commentaire placé ensuite a déjà fermé le bloc ; sans contenu, il n'a pas encore de retrait.
        let is_open = |b: &&Block| {
            !self.text[node.end..end].contains('#')
                && (b.chomp == Chomp::Keep || line_end(self.text, b.header_end) < node.end)
        };
        let block = node.last_block().filter(is_open).map(|b| OpenBlock {
            indent: b.indent,
            keeps: b.chomp == Chomp::Keep,
        });
        Last {
            eol: self.eol_after(end),
            block,
        }
    }

    /// Fin de la ligne contenant `at`.
    fn eol_after(&self, at: usize) -> &'static str {
        leading_eol(&self.text[line_end(self.text, at)..])
    }

    /// Passe à la ligne après le dernier élément écrit, puis écrit des lignes blanches ou de commentaires.
    ///
    /// L'élément garde sa propre fin de ligne. Derrière un bloc, npm `yaml` refuse une tabulation dans le
    /// retrait. Une ligne blanche qui en contient, ou qui entrerait dans le bloc, est donc vidée, et même
    /// retirée après un `|+` ; le retrait d'un commentaire passe en espaces.
    fn new_line(&mut self, lines: &str) -> String {
        let eol = match self.last.eol {
            "" => self.layout.eol,
            eol => eol,
        };
        let mut out = eol.to_owned();
        for line in lines.split_inclusive('\n') {
            let content = trim_eol(line);
            let comment = content.trim_start_matches([' ', '\t']);
            let margin = &content[..content.len() - comment.len()];
            let Some(block) = self.last.block else {
                out.push_str(line);
                continue;
            };
            if !comment.is_empty() {
                self.last.block = None;
                let width = margin.len().min(block.indent.saturating_sub(1));
                out.push_str(&" ".repeat(width));
                out.push_str(&line[margin.len()..]);
            } else if !block.keeps {
                let is_inside = margin.len() > block.indent || margin.contains('\t');
                out.push_str(if is_inside {
                    &line[margin.len()..]
                } else {
                    line
                });
            }
        }
        out
    }

    /// Recopie la suite du dernier élément écrit : commentaires de sa ligne et lignes suivantes.
    fn tail(&mut self, range: Range<usize>) -> String {
        let next = &self.text[range.clone()];
        let eol = leading_eol(next);
        let out = if eol.is_empty() {
            next.to_owned()
        } else {
            self.new_line(&next[eol.len()..])
        };
        if !next.is_empty() {
            self.last.eol = self.eol_after(range.end);
        }
        out
    }

    fn chunks(&self, c: &Collection, region: &Range<usize>, col: usize) -> Vec<Chunk<'t>> {
        let mut chunks: Vec<Chunk> = Vec::with_capacity(c.entries.len());
        for entry in &c.entries {
            let end = self.chunk_end(entry.node.end, col);
            let (start, gap) = match chunks.last() {
                None => (region.start, ""),
                Some(previous) => {
                    let above = previous.range.end;
                    let start = self.leading(entry.start, above, col);
                    let from = above + self.eol_after(above).len();
                    (start, &self.text[from..self.line_start(start)])
                }
            };
            chunks.push(Chunk {
                range: start..end,
                gap: gap.into(),
                is_open: self
                    .last_of(&entry.node, end)
                    .block
                    .is_some_and(|b| b.keeps),
            });
        }
        chunks
    }

    /// Élément du fichier, valeur retouchée ou remplacée.
    fn entry(
        &mut self,
        entry: &Entry<'t>,
        chunk: &Range<usize>,
        wanted: &'w Value,
        col: usize,
        in_flow: bool,
    ) -> String {
        let after = entry.value_from.unwrap_or(entry.node.end);
        let place = Place {
            col,
            in_flow,
            is_root: false,
            after,
            until: chunk.end,
        };
        let has_place = entry.value_from.is_some() || entry.node.is(wanted);
        if let Some((range, new)) = has_place
            .then(|| self.in_place(&entry.node, wanted, &place))
            .flatten()
        {
            let head = &self.text[chunk.start..range.start];
            return format!("{head}{new}{}", self.tail(range.end..chunk.end));
        }
        if in_flow {
            self.replace_in_flow(entry, chunk, wanted)
        } else {
            self.replace_in_block(entry, chunk, wanted, &place)
        }
    }
}

/// Lignes placées entre une clé sans valeur, en colonne `col`, et la suivante. Juste sous la clé, ou sous un
/// commentaire plus en retrait, npm `yaml` refuse une tabulation qui ne dépasse pas `col` : la ligne est vidée.
fn without_tabs(gap: &str, col: usize) -> String {
    let mut is_exposed = true;
    let lines = gap.split_inclusive('\n').map(|line| {
        let content = trim_eol(line);
        let after_spaces = content.trim_start_matches(' ');
        let is_deeper = content.len() - after_spaces.len() > col;
        let is_tab = after_spaces.starts_with('\t') && is_blank(content);
        let is_refused = is_exposed && is_tab && !is_deeper;
        is_exposed = is_deeper && after_spaces.starts_with('#');
        if is_refused {
            &line[content.len()..]
        } else {
            line
        }
    });
    lines.collect()
}

/// En-tête d'un bloc réécrit. `shift` : retrait de ses lignes sous sa clé, qu'un seul chiffre peut annoncer.
fn block_header(block: &Block, chomp: Chomp, text: &str, shift: usize) -> Option<String> {
    let style = if block.folded { ">" } else { "|" };
    let digit = match shift {
        _ if !block.has_digit && !emit::needs_digit(text) => String::new(),
        1..10 => shift.to_string(),
        _ => return None,
    };
    Some(format!("{style}{digit}{}", chomp.sign()))
}

/// Clés du fichier dans leur ordre, chaque clé neuve après celle qui la précède dans l'objet voulu.
fn key_slots<'w>(c: &Collection, wanted: &'w serde_json::Map<String, Value>) -> Vec<Slot<'w>> {
    let places: HashMap<&str, usize> = c
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.key.as_str(), i))
        .collect();
    let mut kept: Vec<Option<Slot>> = c.entries.iter().map(|_| None).collect();
    let mut added: Vec<Vec<Slot>> = c.entries.iter().map(|_| Vec::new()).collect();
    let mut first = Vec::new();
    let mut previous = None;
    for (key, value) in wanted {
        let old = places.get(key.as_str()).copied();
        let slot = Slot { old, key, value };
        match (old, previous) {
            (Some(i), _) => {
                kept[i] = Some(slot);
                previous = Some(i);
            }
            (None, Some(i)) => added[i].push(slot),
            (None, None) => first.push(slot),
        }
    }
    first.extend(
        kept.into_iter()
            .zip(added)
            .flat_map(|(kept, added)| kept.into_iter().chain(added)),
    );
    first
}

/// Faut-il une ligne vide avant un nouvel élément ? Suit l'habitude du fichier, sinon celle de Bruno.
fn blank_between(c: &Collection, chunks: &[Chunk], is_root: bool) -> impl Fn(&str) -> bool + use<> {
    let has_blank = |i: usize| !chunks[i].gap.is_empty();
    // Après un bloc `|+`, l'absence de ligne vide ne dit rien de l'habitude du fichier.
    let mut neighbours = (1..chunks.len()).filter(|&i| !chunks[i - 1].is_open);
    let always = neighbours.clone().next().is_some() && neighbours.clone().all(has_blank);
    let before_blocks = neighbours
        .rfind(|&i| emit::is_block_key(&c.entries[i].key))
        .is_none_or(has_blank);
    move |key| {
        if is_root {
            before_blocks && emit::is_block_key(key)
        } else {
            always
        }
    }
}
