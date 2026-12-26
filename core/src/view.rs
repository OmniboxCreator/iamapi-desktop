//! Une réponse à l'écran, quelle que soit sa taille (F-RESP-02, F-RESP-04, F-RESP-08, D-RESP-01).
//!
//! **Une vue se construit une fois, puis se lit par rangées.** Octets reçus → texte → mise en forme → masquage →
//! fichier privé, le tout par blocs : jamais le corps entier en mémoire. Rangées, repli, recherche et copie lisent
//! ensuite ce seul fichier, déjà masqué : aucun ne peut montrer un secret que la vue cache.
//!
//! **Rangées.** Une par ligne. Dans une vue qui n'est pas chargée en entier, une ligne de plus de [`LONG_LINE`] octets
//! est coupée à la largeur du volet, entre deux caractères. Toute position dans une rangée compte des unités UTF-16,
//! comme les chaînes JavaScript.
//!
//! Tout est bloquant, à appeler depuis un fil de travail ; rien n'est récursif.

mod build;
mod decode;
mod folds;
mod image;
mod kind;
mod rows;
mod search;
#[cfg(test)]
mod tests;

pub(crate) use decode::charset;
pub use image::image_type;
pub use kind::{BodyKind, body_kind};
pub use search::Found;

use crate::convert::{Syntax, closing_tag, is_opening_tag};
use crate::error::{Code, Error, Result};
use crate::vault::Redactor;
use build::{Built, Stoppable};
use decode::Stop;
use folds::{Folds, Hidden};
use rows::{Cut, Index, Piece};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Octets d'une ligne au-delà desquels elle est coupée en rangées.
const LONG_LINE: usize = 500;
/// Octets d'une réponse, et d'une ligne, au-delà desquels l'éditeur ne la charge plus en entier.
const WHOLE_BODY: u64 = 100_000;
/// Même chose pour la vue : mise en forme, une petite réponse peut devenir énorme.
const WHOLE_VIEW: u64 = 250_000;
/// Octets rendus par un appel à [`View::rows`], et ce que pèse une rangée vide dans le message.
const MAX_ROWS: usize = 1 << 20;
const ROW_WEIGHT: usize = 32;
/// Texte rendu par [`View::copy`].
const MAX_COPY: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResponseFormat {
    Pretty,
    Raw,
}

pub struct Wanted<'a> {
    /// Corps reçu, déjà décompressé.
    pub body: &'a Path,
    pub content_type: Option<&'a str>,
    /// Voir [`body_kind`]. Seuls le JSON et le XML se mettent en forme.
    pub kind: BodyKind,
    pub format: ResponseFormat,
    /// Caractères d'une rangée, pour une ligne coupée ; ramené entre 40 et 400.
    pub columns: usize,
    /// `None` : vue démasquée, sur geste explicite.
    pub redactor: Option<&'a Redactor>,
    /// Dossier privé où écrire la vue.
    pub folder: &'a Path,
}

/// Ce que l'interface doit savoir d'une vue avant de la lire.
#[derive(Clone, Debug)]
pub struct Summary {
    /// `Raw` si la mise en forme a été refusée, ou n'existe pas pour ce type.
    pub format: ResponseFormat,
    /// Pourquoi la mise en forme a été refusée : `convert.syntax` ou `convert.too_large`.
    pub failure: Option<Error>,
    /// Rangées visibles, passages repliés déduits.
    pub rows: usize,
    /// Assez petite pour être chargée en entier : aucune ligne n'est coupée.
    pub whole: bool,
    /// Au moins un passage est masqué.
    pub masked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub text: String,
    /// Numéro de ligne, à partir de 1. 0 : suite de la rangée précédente.
    pub line: u32,
    pub fold: Option<Fold>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Fold {
    Open,
    /// `lines` : nombre de lignes cachées.
    Closed {
        lines: u32,
    },
}

/// Rangée visible, à partir de 0, puis unités UTF-16 ; au-delà de la fin, la fin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct RowPlace {
    pub row: usize,
    pub start: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Match {
    /// Rang du résultat, de 0 à `total - 1`.
    pub index: usize,
    pub total: usize,
    /// Il y en a d'autres : le compte s'est arrêté au plafond.
    pub capped: bool,
    pub row: usize,
    pub start: usize,
    /// Peut dépasser la rangée, si la ligne est coupée.
    pub length: usize,
    /// Nouveau nombre de rangées : le passage a pu être déplié.
    pub rows: usize,
}

/// Fichier privé et de quoi s'y repérer. Abandonnée, la vue l'efface.
pub struct View {
    built: Built,
    index: Index,
    folds: Folds,
    found: Option<Found>,
}

/// Recherche menée sur son propre accès au fichier : la vue peut servir pendant ce temps. Voir [`View::searching`].
pub struct Searching {
    file: File,
    query: String,
}

impl Searching {
    /// Lit tout le texte. Le résultat est à donner à [`View::remember`]. `stop`, levé par un autre fil : `view.cancelled`.
    pub fn run(self, stop: &AtomicBool) -> Result<Found> {
        let stop = || stop.load(Relaxed);
        let text = Stoppable {
            inner: self.file,
            stop: &stop,
        };
        search::find(text, &self.query).map_err(|error| build::failed(error, &stop))
    }
}

impl View {
    /// `stop`, levé par un autre fil, interrompt la construction : `view.cancelled`, et aucun fichier ne reste.
    pub fn build(wanted: &Wanted, stop: &AtomicBool) -> Result<Self> {
        Self::build_until(wanted, &|| stop.load(Relaxed))
    }

    fn build_until(wanted: &Wanted, stop: Stop) -> Result<Self> {
        let mut built = build::build(wanted, stop)?;
        let cut = Cut {
            long: if built.is_whole {
                WHOLE_VIEW as usize
            } else {
                LONG_LINE
            },
            columns: wanted.columns.clamp(40, 400),
        };
        let index = Index::new(&mut built.file, cut, stop);
        Ok(Self {
            index: index.map_err(|error| build::failed(error, stop))?,
            built,
            folds: Folds::default(),
            found: None,
        })
    }

    pub fn summary(&self) -> Summary {
        Summary {
            format: match self.built.syntax {
                Some(_) => ResponseFormat::Pretty,
                None => ResponseFormat::Raw,
            },
            failure: self.built.failure.clone(),
            rows: self.visible_rows(),
            whole: self.built.is_whole,
            masked: self.built.is_masked,
        }
    }

    /// Texte de la vue, masqué, en UTF-8 : pour l'aperçu d'une page HTML. Le fichier disparaît avec la vue.
    pub fn path(&self) -> &Path {
        self.built.file.path()
    }

    fn visible_rows(&self) -> usize {
        self.index.rows - self.folds.hidden()
    }

    /// Rangées visibles à partir de `from`. Moins de `count` à la fin, ou au-delà de 1 Mio : redemander la suite.
    pub fn rows(&mut self, from: usize, count: usize) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        let last = from.saturating_add(count).min(self.visible_rows());
        let mut left = MAX_ROWS;
        while from + rows.len() < last && left > 0 {
            let known = rows.len();
            let next = from + known;
            self.read_rows(next, last - next, &mut left, &mut rows)
                .map_err(unreadable)?;
            if rows.len() == known {
                break;
            }
        }
        Ok(rows)
    }

    /// Même chose, jusqu'au prochain passage replié. `left` : octets encore permis.
    fn read_rows(
        &mut self,
        from: usize,
        count: usize,
        left: &mut usize,
        rows: &mut Vec<Row>,
    ) -> io::Result<()> {
        let first = self.folds.base(from);
        // La rangée qui ouvre un passage replié reste visible.
        let closed = self.folds.next_closed(first);
        let count = closed.map_or(count, |closed| count.min(closed + 1 - first));
        let mut pieces = self.index.rows_from(&mut self.built.file, first)?;
        for row in first..first + count {
            let Some(piece) = pieces.next()?.filter(|_| *left > 0) else {
                break;
            };
            *left = left.saturating_sub(piece.text.len() + ROW_WEIGHT);
            let is_opener = self
                .built
                .syntax
                .is_some_and(|syntax| is_opener(syntax, &piece));
            rows.push(Row {
                text: piece.text(),
                line: if piece.starts_line { piece.line } else { 0 },
                fold: match self.folds.closed(row) {
                    Some(lines) => Some(Fold::Closed { lines }),
                    None => is_opener.then_some(Fold::Open),
                },
            });
        }
        Ok(())
    }

    /// Replie ou déplie le passage ouvert par cette rangée. Rend le nouveau nombre de rangées, le même si elle n'en
    /// ouvre aucun.
    pub fn fold(&mut self, row: usize) -> Result<usize> {
        if row < self.visible_rows() {
            let row = self.folds.base(row);
            if !self.folds.open(row)
                && let Some(hidden) = self.inside(row).map_err(unreadable)?
            {
                self.folds.close(row, hidden);
            }
        }
        Ok(self.visible_rows())
    }

    /// Rangées entre celle qui ouvre un passage et la ligne qui le ferme.
    fn inside(&mut self, row: usize) -> io::Result<Option<Hidden>> {
        let Some(syntax) = self.built.syntax else {
            return Ok(None);
        };
        let file = &mut self.built.file;
        let mut rows = self.index.rows_from(&mut *file, row)?;
        let Some(opener) = rows.next()?.filter(|piece| is_opener(syntax, piece)) else {
            return Ok(None);
        };
        let (line, start) = (opener.line, opener.offset + opener.indent() as u64);
        let closing = match syntax {
            Syntax::Json => rows::closing_line(rows)?,
            Syntax::Xml => {
                file.seek(SeekFrom::Start(start))?;
                let Some(at) = closing_tag(&mut *file)? else {
                    return Ok(None);
                };
                let mut rows = self.index.rows_from(&mut *file, row)?;
                rows.next()?;
                rows::line_at(rows, start + at)?
            }
        };
        let hidden = closing.map(|(count, last)| Hidden {
            rows: row + 1..row + count,
            lines: last.saturating_sub(line + 1),
        });
        Ok(hidden.filter(|hidden| hidden.lines > 0))
    }

    /// Ce que [`View::search`] aurait à lire pour ce texte : 0,4 s pour 100 Mo. `None` : son résultat est déjà connu.
    pub fn searching(&self, query: &str) -> Result<Option<Searching>> {
        if self
            .found
            .as_ref()
            .is_some_and(|found| found.query == query)
        {
            return Ok(None);
        }
        let file = self.built.file.reopen().map_err(unreadable)?;
        let query = query.to_owned();
        Ok(Some(Searching { file, query }))
    }

    pub fn remember(&mut self, found: Found) {
        self.found = Some(found);
    }

    /// Cherche un texte simple, sans tenir compte de la casse, voir [`search`]. `index` : rang voulu ; avant le
    /// premier vient le dernier, et après le dernier le premier. Un passage replié est rouvert.
    pub fn search(&mut self, query: &str, index: i64) -> Result<Option<Match>> {
        if self.found.as_ref().is_none_or(|found| found.query != query) {
            let file = &mut self.built.file;
            let found = file.rewind().and_then(|()| search::find(file, query));
            self.found = Some(found.map_err(unreadable)?);
        }
        let Some(found) = self.found.as_ref().filter(|found| !found.starts.is_empty()) else {
            return Ok(None);
        };
        let total = found.starts.len();
        let rank = usize::try_from(index.rem_euclid(total as i64)).unwrap_or(0);
        let (at, capped) = (found.starts[rank], found.is_capped);
        let place = self
            .index
            .place(&mut self.built.file, at)
            .map_err(unreadable)?;
        self.folds.reveal(place.row);
        Ok(Some(Match {
            index: rank,
            total,
            capped,
            row: self.folds.visible(place.row),
            start: place.start,
            // Aucun caractère ne change de longueur en UTF-16 avec sa casse, telle qu'elle est comparée ici.
            length: query.encode_utf16().count(),
            rows: self.visible_rows(),
        }))
    }

    /// Texte entre deux positions, ou toute la vue : masques compris, lignes coupées rejointes, passages repliés en
    /// entier. `None` au-delà de 64 Mio.
    pub fn copy(&mut self, range: Option<(RowPlace, RowPlace)>) -> Result<Option<String>> {
        self.copy_up_to(MAX_COPY, range)
    }

    fn copy_up_to(
        &mut self,
        max: u64,
        range: Option<(RowPlace, RowPlace)>,
    ) -> Result<Option<String>> {
        let (from, to) = match range {
            Some((from, to)) => (self.offset(from)?, self.offset(to)?),
            None => (0, self.built.size),
        };
        let size = to.saturating_sub(from);
        if size > max {
            return Ok(None);
        }
        let mut read = || {
            let mut bytes = Vec::new();
            self.built.file.seek(SeekFrom::Start(from))?;
            let file = &mut self.built.file;
            file.take(size).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let bytes = read().map_err(unreadable)?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// Place dans le fichier d'une position de l'écran.
    fn offset(&mut self, place: RowPlace) -> Result<u64> {
        if place.row >= self.visible_rows() {
            return Ok(self.built.size);
        }
        let row = self.folds.base(place.row);
        let mut read = || {
            let mut rows = self.index.rows_from(&mut self.built.file, row)?;
            Ok(rows.next()?.map(|piece| piece.at(place.start)))
        };
        Ok(read().map_err(unreadable)?.unwrap_or(self.built.size))
    }
}

/// Vrai si cette rangée ouvre un passage à replier.
///
/// shortcut: une balise de plus de 500 octets, coupée en rangées, ne se replie pas ; à lever si des enveloppes SOAP
/// chargées d'espaces de noms le demandent.
fn is_opener(syntax: Syntax, piece: &Piece) -> bool {
    match syntax {
        // Une chaîne finit par un guillemet : ce signe ne peut qu'ouvrir.
        Syntax::Json => piece.ends_line && matches!(piece.text.last(), Some(b'{' | b'[')),
        Syntax::Xml => {
            piece.starts_line
                && piece.ends_line
                && std::str::from_utf8(piece.text).is_ok_and(is_opening_tag)
        }
    }
}

fn unreadable(cause: io::Error) -> Error {
    Error::new(Code::ViewFile, []).caused_by(cause)
}
