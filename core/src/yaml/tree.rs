//! Arbre du fichier : chaque nœud connaît sa place exacte dans le texte, en octets.

use super::block::trim_eol;
use super::emit::column;
use super::scalar::{self, Plain};
use super::view::{self, View};
use super::{BOM, MAX_BYTES, MAX_DEPTH, MAX_VALUES, too_deep, too_large};
use crate::error::{Code, Error, Result};
use granit_parser::{
    BlockScalarSyntax, Chomping, Event, Marker, Parser, ScalarStyle, ScanError, Span,
    StructureStyle, Tag,
};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Volume maximal recopié par les alias, en octets de texte plus [`NODE_COST`] par nœud.
const ALIAS_BUDGET: usize = 16 << 20;
const NODE_COST: usize = 64;

pub(super) struct Tree<'t> {
    pub text: &'t str,
    /// Absent : fichier vide ou fait de commentaires.
    pub root: Option<Node<'t>>,
    pub has_alias: bool,
}

/// `start..end` couvre le contenu seul : ni ancre, ni étiquette, ni commentaire, ni saut de ligne final.
pub(super) struct Node<'t> {
    pub start: usize,
    pub end: usize,
    pub anchor: Option<&'t str>,
    pub kind: Kind<'t>,
}

pub(super) enum Kind<'t> {
    Scalar(Scalar),
    /// Copie de la valeur désignée.
    Alias(&'t str, Value),
    Collection(Collection<'t>),
}

pub(super) struct Collection<'t> {
    pub is_map: bool,
    pub flow: bool,
    pub entries: Vec<Entry<'t>>,
}

pub(super) struct Entry<'t> {
    /// Premier octet de l'élément : `-`, `?` ou début de la clé.
    pub start: usize,
    /// Vide dans une liste.
    pub key: String,
    /// Juste après le `:` ou le `-`. Absent pour une clé sans valeur ni `:`.
    pub value_from: Option<usize>,
    pub node: Node<'t>,
}

pub(super) struct Scalar {
    pub value: Value,
    pub style: Style,
    /// Porte `!!str` : un texte nu n'a pas de type à deviner.
    pub is_tagged: bool,
}

pub(super) enum Style {
    Plain,
    Single,
    Double,
    Block(Block),
}

/// En-tête d'un bloc `|` ou `>`.
#[derive(Clone, Copy)]
pub(super) struct Block {
    pub folded: bool,
    pub header_end: usize,
    /// Espaces retirés au début de chaque ligne.
    pub indent: usize,
    pub has_digit: bool,
    pub chomp: Chomp,
}

/// Sauts de ligne gardés à la fin d'un bloc : aucun, un, ou tous.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Chomp {
    Strip,
    Clip,
    Keep,
}

impl<'t> Tree<'t> {
    pub fn parse(text: &'t str) -> Result<Self> {
        Self::parse_counting(text, &AtomicUsize::new(0))
    }

    /// `count` : voir [`parse_counting`](super::parse_counting).
    pub fn parse_counting(text: &'t str, count: &AtomicUsize) -> Result<Self> {
        if text.len() > MAX_BYTES {
            return Err(too_large());
        }
        reject_ambiguous(text)?;
        let strict = Self::read(text, &View::new(text, &[]), count);
        match strict {
            Err(e) if e.code == Code::YamlSyntax => match view::hanging_closers(text) {
                closers if closers.is_empty() => Err(e),
                closers => Self::read(text, &View::new(text, &closers), count),
            },
            read => read,
        }
    }

    fn read(text: &'t str, view: &View, count: &AtomicUsize) -> Result<Self> {
        let mut builder = Builder::new(text, view);
        let mut parser = Parser::new_from_str_with_options(&view.text, view::limits(true));
        let done = parser.try_for_each(|item| {
            let (event, span) = item.map_err(|e| builder.scan_error(e))?;
            builder.event(event, span)
        });
        count.fetch_add(builder.count + builder.spent / NODE_COST, Ordering::Relaxed);
        done?;
        Ok(Self {
            text,
            root: builder.root,
            has_alias: builder.has_alias,
        })
    }

    pub fn to_value(&self) -> Value {
        self.root.as_ref().map_or(Value::Null, Node::to_value)
    }
}

impl Node<'_> {
    pub fn to_value(&self) -> Value {
        match &self.kind {
            Kind::Scalar(scalar) => scalar.value.clone(),
            Kind::Alias(_, value) => value.clone(),
            Kind::Collection(c) if c.is_map => Value::Object(
                c.entries
                    .iter()
                    .map(|e| (e.key.clone(), e.node.to_value()))
                    .collect::<Map<_, _>>(),
            ),
            Kind::Collection(c) => c.entries.iter().map(|e| e.node.to_value()).collect(),
        }
    }

    /// Même chose que `same(&self.to_value(), other)`, sans copie.
    pub fn is(&self, other: &Value) -> bool {
        match (&self.kind, other) {
            (Kind::Scalar(scalar), _) => scalar::same(&scalar.value, other),
            (Kind::Alias(_, value), _) => scalar::same(value, other),
            (Kind::Collection(c), Value::Object(map)) if c.is_map => {
                c.entries.len() == map.len()
                    && c.entries
                        .iter()
                        .all(|e| map.get(&e.key).is_some_and(|v| e.node.is(v)))
            }
            (Kind::Collection(c), Value::Array(items)) if !c.is_map => {
                c.entries.len() == items.len()
                    && c.entries.iter().zip(items).all(|(e, v)| e.node.is(v))
            }
            _ => false,
        }
    }

    pub fn is_block_collection(&self) -> bool {
        matches!(&self.kind, Kind::Collection(c) if !c.flow)
    }

    /// Bloc `|` ou `>` en dernière position.
    pub fn last_block(&self) -> Option<&Block> {
        match &self.kind {
            Kind::Scalar(Scalar {
                style: Style::Block(block),
                ..
            }) => Some(block),
            Kind::Collection(c) if !c.flow => c.entries.last()?.node.last_block(),
            _ => None,
        }
    }
}

fn placed(code: Code, line: usize, column: usize) -> Error {
    Error::new(
        code,
        [("line", line.to_string()), ("column", column.to_string())],
    )
}

/// `why` est notre propre texte : il précise la cause sans citer le fichier.
fn unsupported(mark: &Marker, why: &'static str) -> Error {
    placed(Code::YamlUnsupported, mark.line(), mark.col() + 1).caused_by(why)
}

/// Textes dont le sens dépendrait du lecteur. Un retour chariot isolé est un simple caractère pour le paquet
/// npm `yaml`. Une marque d'ordre des octets (BOM) en est un partout dans le document, mais se perd en tête
/// d'une ligne qui le précède ; de deux qui se suivent au début du fichier, npm garde la seconde.
fn reject_ambiguous(text: &str) -> Result<()> {
    let is_alone = |(i, _): &(usize, &str)| text.as_bytes().get(i + 1) != Some(&b'\n');
    let lone = text
        .match_indices('\r')
        .find(is_alone)
        .map(|(at, _)| (at, "retour chariot isolé"));
    let is_marked = |at: usize| text[at..].starts_with(BOM);
    let start = skip_trivia(text, if is_marked(0) { BOM.len_utf8() } else { 0 });
    let mark = (is_marked(start) && text[..start].ends_with([BOM, '\n']))
        .then_some((start, "BOM avant le document"));
    let Some((at, why)) = lone.or(mark) else {
        return Ok(());
    };
    let (line, column) = place(text, at);
    Err(placed(Code::YamlUnsupported, line, column).caused_by(why))
}

/// Ligne et colonne de `at`, à partir de 1.
fn place(text: &str, at: usize) -> (usize, usize) {
    (text[..at].matches('\n').count() + 1, column(text, at) + 1)
}

/// Avance au-delà des espaces, sauts de ligne et commentaires.
pub(super) fn skip_trivia(text: &str, mut at: usize) -> usize {
    let bytes = text.as_bytes();
    loop {
        match bytes.get(at) {
            Some(b' ' | b'\t' | b'\r' | b'\n') => at += 1,
            Some(b'#') => at = line_end(text, at),
            _ => return at,
        }
    }
}

/// Fin de la ligne contenant `at`, saut de ligne exclu.
pub(super) fn line_end(text: &str, at: usize) -> usize {
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    if end > at && text.as_bytes()[end - 1] == b'\r' {
        end - 1
    } else {
        end
    }
}

struct Frame<'t> {
    node: Node<'t>,
    anchor_id: usize,
    keys: HashSet<String>,
    key: Option<PendingKey>,
    /// Début de l'élément en cours et place de sa valeur.
    slot: (usize, Option<usize>),
    cost: usize,
}

struct PendingKey {
    start: usize,
    end: usize,
    text: String,
}

struct Builder<'t, 'v> {
    text: &'t str,
    view: &'v View<'v>,
    stack: Vec<Frame<'t>>,
    root: Option<Node<'t>>,
    has_document: bool,
    has_alias: bool,
    /// Fin du dernier élément lu.
    cursor: usize,
    /// Valeur de chaque ancre terminée, et son coût.
    anchors: HashMap<usize, (Value, usize)>,
    /// Volume recopié par les ancres et les alias.
    spent: usize,
    /// Nombre de valeurs lues.
    count: usize,
}

impl<'t, 'v> Builder<'t, 'v> {
    fn new(text: &'t str, view: &'v View<'v>) -> Self {
        Self {
            text,
            view,
            stack: Vec::new(),
            root: None,
            has_document: false,
            has_alias: false,
            cursor: 0,
            anchors: HashMap::new(),
            spent: 0,
            count: 0,
        }
    }

    /// Place dans le fichier d'une position donnée par granit.
    fn byte(&self, mark: &Marker) -> Result<usize> {
        self.byte_before(mark, 0)
    }

    /// Place dans le fichier de ce qui précède une position de `bytes` octets, comptés par granit.
    fn byte_before(&self, mark: &Marker, bytes: usize) -> Result<usize> {
        mark.byte_offset()
            .and_then(|at| at.checked_sub(bytes))
            .map(|at| self.view.origin(at))
            .ok_or_else(|| unsupported(mark, "position absente"))
    }

    fn scan_error(&self, error: ScanError) -> Error {
        if matches!(
            error.kind(),
            granit_parser::ErrorKind::RecursionLimitExceeded
        ) {
            return too_deep().caused_by(error);
        }
        match self.byte(error.marker()) {
            Ok(at) => {
                let (line, column) = place(self.text, at);
                placed(Code::YamlSyntax, line, column).caused_by(error)
            }
            Err(e) => e,
        }
    }

    fn event(&mut self, event: Event<'_>, span: Span) -> Result<()> {
        match event {
            Event::DocumentStart { version, .. } => {
                let is_old = version.is_some_and(|v| v.major != 1 || v.minor < 2);
                self.document(is_old, &span)?;
            }
            Event::Scalar {
                value,
                style,
                anchor_id,
                tag,
                ..
            } => {
                let value = self.view.restore(value);
                if self.expects_key() {
                    let has_properties = anchor_id != 0 || tag.is_some();
                    return self.key(value, style, has_properties, &span);
                }
                self.open_value();
                let anchor = self.properties(anchor_id, tag.as_deref(), &span)?;
                let cost = NODE_COST + value.len();
                let node = self.scalar(value, style, anchor, tag.is_some(), &span)?;
                self.cursor = node.end;
                self.complete(node, anchor_id, cost, &span)?;
            }
            Event::Alias { anchor_id, .. } => {
                self.reject_key(&span)?;
                self.open_value();
                let node = self.alias(anchor_id, &span)?;
                self.cursor = node.end;
                self.complete(node, 0, 0, &span)?;
            }
            Event::SequenceStart {
                style,
                anchor_id,
                tag,
                ..
            } => self.open(false, style, anchor_id, tag.as_deref(), &span)?,
            Event::MappingStart {
                style,
                anchor_id,
                tag,
                ..
            } => self.open(true, style, anchor_id, tag.as_deref(), &span)?,
            Event::SequenceEnd { .. } | Event::MappingEnd { .. } => self.close(&span)?,
            _ => {}
        }
        Ok(())
    }

    fn document(&mut self, is_old: bool, span: &Span) -> Result<()> {
        if self.has_document {
            return Err(unsupported(&span.start, "second document"));
        }
        if is_old {
            return Err(unsupported(&span.start, "YAML 1.1"));
        }
        self.has_document = true;
        let start = self.byte(&span.start)?;
        let after = self.text[start..].strip_prefix("---");
        let is_marker =
            after.is_some_and(|t| t.is_empty() || t.starts_with([' ', '\t', '\r', '\n']));
        self.cursor = if is_marker { start + 3 } else { start };
        Ok(())
    }

    fn expects_key(&self) -> bool {
        self.stack.last().is_some_and(|f| {
            f.key.is_none() && matches!(&f.node.kind, Kind::Collection(c) if c.is_map)
        })
    }

    fn reject_key(&self, span: &Span) -> Result<()> {
        if self.expects_key() {
            Err(unsupported(&span.start, "clé composée"))
        } else {
            Ok(())
        }
    }

    /// Début du prochain élément de la collection ouverte.
    fn next_entry(&self) -> usize {
        let at = skip_trivia(self.text, self.cursor);
        let in_flow = matches!(self.stack.last(), Some(Frame { node: Node { kind: Kind::Collection(c), .. }, .. }) if c.flow);
        if in_flow && self.text.as_bytes().get(at) == Some(&b',') {
            skip_trivia(self.text, at + 1)
        } else {
            at
        }
    }

    fn key(
        &mut self,
        value: String,
        style: ScalarStyle,
        has_properties: bool,
        span: &Span,
    ) -> Result<()> {
        let is_block = matches!(
            style,
            ScalarStyle::Literal { .. } | ScalarStyle::Folded { .. }
        );
        if has_properties || is_block {
            return Err(unsupported(
                &span.start,
                "ancre, étiquette ou bloc sur une clé",
            ));
        }
        let start = self.next_entry();
        let (text, end) = match style {
            // Clé vide : `: x` ou `? ` seul.
            ScalarStyle::Plain { implicit: true, .. } => (
                String::new(),
                start + usize::from(self.text[start..].starts_with('?')),
            ),
            ScalarStyle::Plain { .. } => (key_text(&value), self.byte(&span.end)?),
            _ => (value, self.byte(&span.end)?),
        };
        let Some(frame) = self.stack.last_mut() else {
            return Ok(());
        };
        if !frame.keys.insert(text.clone()) {
            return Err(placed(
                Code::YamlDuplicateKey,
                span.start.line(),
                span.start.col() + 1,
            )
            .caused_by("clé en double"));
        }
        frame.cost += NODE_COST + text.len();
        frame.key = Some(PendingKey {
            start,
            end: end.max(self.cursor),
            text,
        });
        self.cursor = self.cursor.max(end);
        Ok(())
    }

    /// Repère la place d'une valeur dans la collection ouverte, juste avant de la lire.
    fn open_value(&mut self) {
        let has_key = self.stack.last().is_some_and(|f| f.key.is_some());
        let at = if has_key {
            skip_trivia(self.text, self.cursor)
        } else {
            self.next_entry()
        };
        let Some(frame) = self.stack.last_mut() else {
            return;
        };
        let Kind::Collection(collection) = &frame.node.kind else {
            return;
        };
        frame.slot = match &frame.key {
            Some(key) => (
                key.start,
                has_colon(self.text, key, at, collection.flow).then_some(at + 1),
            ),
            None if collection.flow => (at, Some(at)),
            None => (at, Some(at + 1)),
        };
        self.cursor = match (&frame.key, frame.slot.1) {
            (Some(key), None) => key.end,
            (_, value_from) => value_from.unwrap_or(at),
        };
    }

    /// Franchit l'ancre et l'étiquette placées devant un nœud.
    fn properties(
        &mut self,
        anchor_id: usize,
        tag: Option<&Tag>,
        span: &Span,
    ) -> Result<Option<&'t str>> {
        let mut anchor = None;
        for _ in 0..usize::from(anchor_id != 0) + usize::from(tag.is_some()) {
            let at = skip_trivia(self.text, self.cursor);
            let rest = &self.text[at..];
            let length = rest
                .find([' ', '\t', '\r', '\n', ',', '[', ']', '{', '}'])
                .unwrap_or(rest.len());
            let token = &rest[..length];
            if token.contains(BOM) {
                // granit arrête le nom avant ce caractère, npm `yaml` l'y inclut.
                return Err(unsupported(&span.start, "BOM dans une ancre"));
            } else if let Some(name) = token.strip_prefix('&') {
                anchor = Some(name);
            } else if token != "!"
                && !(token == "!!str" && tag.is_some_and(|t| t.is_yaml_core_schema()))
            {
                return Err(unsupported(
                    &span.tag_start().unwrap_or(span.start),
                    "étiquette",
                ));
            }
            self.cursor = at + length;
        }
        Ok(anchor)
    }

    fn scalar(
        &self,
        value: String,
        style: ScalarStyle,
        anchor: Option<&'t str>,
        is_tagged: bool,
        span: &Span,
    ) -> Result<Node<'t>> {
        let (mut start, mut end) = (self.byte(&span.start)?, self.byte(&span.end)?);
        let style = match style {
            // Valeur absente : granit donne `~`, ou un texte vide derrière une étiquette.
            ScalarStyle::Plain { implicit: true, .. } => {
                (start, end) = (self.cursor, self.cursor);
                Style::Plain
            }
            ScalarStyle::Plain { .. } => Style::Plain,
            ScalarStyle::SingleQuoted { .. } => Style::Single,
            ScalarStyle::DoubleQuoted { .. } => Style::Double,
            ScalarStyle::Literal {
                syntax: Some(syntax),
                ..
            }
            | ScalarStyle::Folded {
                syntax: Some(syntax),
                ..
            } => {
                start = self.byte_before(&span.start, syntax.header_bytes_before_span as usize)?;
                let block = Block::new(self.text, start, &syntax);
                end = block.content_end(self.text, end);
                Style::Block(block)
            }
            _ => return Err(unsupported(&span.start, "style inconnu")),
        };
        let value = match (&style, is_tagged) {
            (Style::Plain, false) => match scalar::resolve(&value) {
                Plain::Typed(typed) => typed,
                Plain::Text | Plain::NonFinite => Value::String(value),
            },
            _ => Value::String(value),
        };
        let kind = Kind::Scalar(Scalar {
            value,
            style,
            is_tagged,
        });
        Ok(node(start, end, anchor, kind))
    }

    fn alias(&mut self, anchor_id: usize, span: &Span) -> Result<Node<'t>> {
        let Some((value, cost)) = self.anchors.get(&anchor_id) else {
            return Err(unsupported(&span.start, "alias contenu dans son ancre"));
        };
        let (value, cost) = (value, *cost);
        self.spent += cost;
        if self.spent > ALIAS_BUDGET {
            return Err(unsupported(&span.start, "alias trop volumineux"));
        }
        let value = value.clone();
        if let Some(frame) = self.stack.last_mut() {
            frame.cost += cost;
        }
        self.has_alias = true;
        let (start, end) = (self.byte(&span.start)?, self.byte(&span.end)?);
        Ok(node(
            start,
            end,
            None,
            Kind::Alias(&self.text[start + 1..end], value),
        ))
    }

    fn open(
        &mut self,
        is_map: bool,
        style: StructureStyle,
        anchor_id: usize,
        tag: Option<&Tag>,
        span: &Span,
    ) -> Result<()> {
        self.reject_key(span)?;
        if self.stack.len() >= MAX_DEPTH {
            return Err(too_deep());
        }
        if tag.is_some() {
            return Err(unsupported(
                &span.tag_start().unwrap_or(span.start),
                "étiquette",
            ));
        }
        self.open_value();
        let anchor = self.properties(anchor_id, None, span)?;
        let flow = style == StructureStyle::Flow;
        let start = if flow {
            self.byte(&span.start)?
        } else {
            skip_trivia(self.text, self.cursor)
        };
        if flow && start < self.byte(&span.end)? {
            self.cursor = self.byte(&span.end)?;
        }
        let kind = Kind::Collection(Collection {
            is_map,
            flow,
            entries: Vec::new(),
        });
        self.stack.push(Frame {
            node: node(start, start, anchor, kind),
            anchor_id,
            keys: HashSet::new(),
            key: None,
            slot: (0, None),
            cost: NODE_COST,
        });
        Ok(())
    }

    fn close(&mut self, span: &Span) -> Result<()> {
        let Some(mut frame) = self.stack.pop() else {
            return Ok(());
        };
        if matches!(&frame.node.kind, Kind::Collection(c) if c.flow) {
            self.cursor = self.cursor.max(self.byte(&span.end)?);
        }
        frame.node.end = self.cursor;
        self.complete(frame.node, frame.anchor_id, frame.cost, span)
    }

    fn complete(
        &mut self,
        node: Node<'t>,
        anchor_id: usize,
        cost: usize,
        span: &Span,
    ) -> Result<()> {
        self.count += 1;
        if self.count > MAX_VALUES {
            return Err(too_large());
        }
        if anchor_id != 0 {
            self.spent += cost;
            if self.spent > ALIAS_BUDGET {
                return Err(unsupported(&span.start, "ancres trop volumineuses"));
            }
            self.anchors.insert(anchor_id, (node.to_value(), cost));
        }
        let Some(frame) = self.stack.last_mut() else {
            self.root = Some(node);
            return Ok(());
        };
        frame.cost += cost;
        let (start, value_from) = frame.slot;
        let key = frame.key.take().map(|k| k.text).unwrap_or_default();
        if let Kind::Collection(collection) = &mut frame.node.kind {
            collection.entries.push(Entry {
                start,
                key,
                value_from,
                node,
            });
        }
        Ok(())
    }
}

/// Le `:` trouvé à `at` appartient-il à cette clé ? En bloc, `:x` est un texte, et le `:` qui suit
/// une clé `? a` sans valeur peut être celui d'un objet parent.
fn has_colon(text: &str, key: &PendingKey, at: usize, in_flow: bool) -> bool {
    let Some(rest) = text[at..].strip_prefix(':') else {
        return false;
    };
    let is_alone = rest.is_empty() || rest.starts_with([' ', '\t', '\r', '\n']);
    in_flow
        || is_alone
            && (!text[key.end..at].contains('\n') || column(text, at) == column(text, key.start))
}

impl Block {
    /// `start` : place du `|` ou du `>`.
    fn new(text: &str, start: usize, syntax: &BlockScalarSyntax) -> Self {
        let chomp = match syntax.chomping {
            Chomping::Strip => Chomp::Strip,
            Chomping::Clip => Chomp::Clip,
            _ => Chomp::Keep,
        };
        let has_digit = syntax.indentation_indicator.is_some();
        Self {
            folded: text[start..].starts_with('>'),
            header_end: start + 1 + usize::from(has_digit) + usize::from(chomp != Chomp::Clip),
            indent: syntax.content_indent as usize,
            has_digit,
            chomp,
        }
    }

    /// Retire les lignes vides de la fin, qui ne comptent pas, puis le dernier saut de ligne.
    fn content_end(&self, text: &str, span_end: usize) -> usize {
        let first = line_end(text, self.header_end);
        let mut end = span_end;
        let partial = &text[text[..end].rfind('\n').map_or(0, |i| i + 1)..end];
        let above = trim_eol(&text[..end - partial.len()]);
        // Seule ligne d'un `|+` qui finit le fichier : sa valeur en dépend.
        let is_value = self.chomp == Chomp::Keep && end == text.len() && above.len() == first;
        // granit s'arrête parfois après le retrait de la ligne suivante.
        if partial.len() <= self.indent && partial.bytes().all(|b| b == b' ') && !is_value {
            end -= partial.len();
        }
        while end > first {
            let trimmed = text[..end]
                .strip_suffix('\n')
                .map_or(end, |t| t.strip_suffix('\r').unwrap_or(t).len());
            if trimmed <= first {
                return first;
            }
            let line = &text[text[..trimmed].rfind('\n').map_or(0, |i| i + 1)..trimmed];
            let is_blank = line.len() <= self.indent && line.bytes().all(|b| b == b' ');
            if self.chomp == Chomp::Keep || !is_blank {
                return trimmed;
            }
            end = trimmed - line.len();
        }
        first
    }
}

fn node<'t>(start: usize, end: usize, anchor: Option<&'t str>, kind: Kind<'t>) -> Node<'t> {
    Node {
        start,
        end,
        anchor,
        kind,
    }
}

/// Nom de la propriété qu'en ferait JavaScript : `1.0` donne `1`, `null` donne un texte vide.
fn key_text(plain: &str) -> String {
    match scalar::resolve(plain) {
        Plain::Typed(Value::Null) => String::new(),
        Plain::Typed(Value::Number(n)) => n
            .as_f64()
            .map_or_else(|| plain.to_owned(), |n| n.to_string()),
        Plain::Typed(Value::Bool(b)) => b.to_string(),
        _ => plain.to_owned(),
    }
}

pub(super) type Edit = (Range<usize>, String);
