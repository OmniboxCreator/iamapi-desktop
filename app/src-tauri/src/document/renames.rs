//! Une variable secrète renommée : sa valeur est au coffre sous le nom qu'elle avait, et doit la suivre à l'enregistrement.
//!
//! **Une valeur du coffre n'est qu'à une ligne**, et n'est remplacée que par ce qui se saisit pour cette ligne-là. Une variable
//! renommée, ou qui reprend le nom d'une autre, reçoit donc sa nouvelle valeur à part ([`SLOT`]), jusqu'à l'enregistrement : le
//! brouillon abandonné, le coffre a encore tout ce que le fichier cite.
//!
//! Rien, dans un fichier, ne dit qu'une ligne est la même qu'avant. Chaque brouillon se compare donc au précédent, vieux de
//! quelques frappes : une ligne qui n'y a pas d'égale est celle qui occupait cette place.
//!
//! shortcut: une ligne retirée et une autre déclarée secrète à sa place entre deux brouillons (300 ms) passent pour un
//! renommage. Faire dire par la webview d'où vient chaque ligne si le cas se présente. De même, un texte illisible au moment d'un
//! arrêt ne dit plus ce qui y était renommé : la valeur reste sous l'ancien nom.

use iamapi_core::sensitive::is_secret;
use serde_json::{Value, json};
use std::mem;
use uuid::Uuid;

/// Début du nom d'une valeur rangée à part : `$` ouvre les noms qu'aucune variable ne peut porter.
const SLOT: &str = "$draft:";

/// Est-ce la même ligne ?
type Way<'a> = &'a dyn Fn(&Row, &Value) -> bool;

/// Ce que le coffre doit suivre : noms à quitter et à prendre, puis ceux à oublier.
#[derive(Default)]
pub struct Moves {
    pub renamed: Vec<(String, String)>,
    pub forgotten: Vec<String>,
}

impl Moves {
    pub fn is_empty(&self) -> bool {
        self.renamed.is_empty() && self.forgotten.is_empty()
    }

    pub fn extend(&mut self, other: Self) {
        self.renamed.extend(other.renamed);
        self.forgotten.extend(other.forgotten);
    }
}

#[derive(Clone)]
struct Row {
    line: Value,
    /// Nom sous lequel le coffre la connaît depuis le dernier enregistrement. `None` : il n'en a rien.
    known_as: Option<String>,
    /// Où attend la valeur saisie depuis, si ce n'est pas sous ce nom.
    typed: Option<String>,
}

/// Variables du dernier brouillon.
#[derive(Default)]
pub(super) struct Rows {
    here: Vec<Row>,
    /// Lignes retirées, que Ctrl+Z peut rendre, et celles dont la valeur est arrivée avant leur déclaration.
    absent: Vec<Row>,
}

fn name_of(line: &Value) -> &str {
    line["name"].as_str().unwrap_or_default()
}

fn is_slot(name: &str) -> bool {
    name.starts_with(SLOT)
}

impl Row {
    fn saved(line: &Value) -> Self {
        Self {
            line: line.clone(),
            known_as: is_secret(line).then(|| name_of(line).to_owned()),
            typed: None,
        }
    }

    fn name(&self) -> &str {
        name_of(&self.line)
    }

    /// Nom sous lequel sa valeur est au coffre maintenant.
    fn source(&self) -> Option<&str> {
        self.typed.as_deref().or(self.known_as.as_deref())
    }

    fn is_at_home(&self) -> bool {
        is_secret(&self.line) && self.source() == Some(self.name())
    }

    /// La même ligne, telle qu'elle est maintenant.
    fn turned(self, line: &Value) -> Self {
        Self {
            line: line.clone(),
            ..self
        }
    }
}

impl Rows {
    pub fn new(list: &[Value]) -> Self {
        Self {
            here: list.iter().map(Row::saved).collect(),
            absent: Vec::new(),
        }
    }

    /// Reprend les noms que [`Rows::names`] avait donnés à garder.
    pub fn resumed(list: &[Value], names: Vec<Option<String>>) -> Self {
        let mut rows = Self::new(list);
        if rows.here.len() == names.len() {
            for (row, name) in rows.here.iter_mut().zip(names) {
                // Rien ne dit plus de quelle variable du fichier vient une ligne dont la valeur attend à part.
                row.typed = name.clone().filter(|name| is_slot(name));
                row.known_as = name;
            }
        }
        rows
    }

    pub fn follow(&mut self, now: &[Value]) {
        let mut before: Vec<_> = mem::take(&mut self.here).into_iter().map(Some).collect();
        let mut after: Vec<Option<Row>> = now.iter().map(|_| None).collect();
        let is_same = |old: &Row, line: &Value| old.line == *line;
        let is_edited = |old: &Row, line: &Value| old.name() == name_of(line);
        let ways: [Way; 2] = [&is_same, &is_edited];
        // À leur rang d'abord : une ligne voisine peut porter un instant le même nom.
        let places = [true, false].into_iter();
        for (is_here, is_it) in places.flat_map(|is_here| ways.map(|way| (is_here, way))) {
            for (at, line) in now.iter().enumerate() {
                if after[at].is_some() {
                    continue;
                }
                let from = before.iter().enumerate().position(|(from, old)| {
                    let is_place = !is_here || from == at;
                    is_place && old.as_ref().is_some_and(|old| is_it(old, line))
                });
                after[at] = from.and_then(|from| before[from].take());
            }
        }
        let mut left: Vec<_> = before.into_iter().flatten().collect();
        if left.len() == after.iter().filter(|row| row.is_none()).count() {
            let mut left = mem::take(&mut left).into_iter();
            let missing = after.iter_mut().filter(|row| row.is_none());
            missing.for_each(|row| *row = left.next());
        }
        self.absent.extend(left);
        let arrived: Vec<_> = after.iter().map(Option::is_none).collect();
        let rows = after.into_iter().zip(now).map(|(row, line)| match row {
            Some(row) => row.turned(line),
            None => Row {
                line: line.clone(),
                known_as: None,
                typed: None,
            },
        });
        self.here = rows.collect();
        for (at, is_new) in arrived.into_iter().enumerate() {
            self.arrive(at, is_new);
        }
    }

    /// Une ligne neuve, ou qui devient secrète, sans valeur connue : celle qui l'attendait, ou celle que le coffre a sous ce nom si
    /// aucune autre ligne ne l'y a laissée.
    fn arrive(&mut self, at: usize, is_new: bool) {
        let row = &self.here[at];
        if row.source().is_some() || !(is_new || is_secret(&row.line)) {
            return;
        }
        let name = row.name().to_owned();
        let waiting = self.absent.iter().rposition(|row| row.name() == name);
        let (known_as, typed) = match waiting.map(|at| self.absent.remove(at)) {
            Some(row) => (row.known_as, row.typed),
            None if is_secret(&row.line) && !self.is_left(&name) => (Some(name), None),
            None => (None, None),
        };
        let row = &mut self.here[at];
        (row.known_as, row.typed) = (known_as, typed);
    }

    /// La valeur que le coffre a sous ce nom est-elle celle d'une ligne qui ne le porte plus, retirée depuis peut-être ?
    fn is_left(&self, name: &str) -> bool {
        let is_own = |row: &Row| row.name() == name && row.is_at_home();
        let left = |row: &Row| row.name() != name && row.known_as.as_deref() == Some(name);
        self.here.iter().chain(&self.absent).any(left) && !self.here.iter().any(is_own)
    }

    /// Où ranger la valeur saisie pour cette variable, déclarée ou qui va l'être, et de quoi le défaire ([`Rows::unplace`]). `None` :
    /// deux lignes de ce nom ont chacune la leur, rien ne dit laquelle changerait.
    pub fn place(&mut self, name: &str) -> Option<(String, Option<String>)> {
        let named = || self.here.iter().filter(|row| row.name() == name);
        let has_secret = named().any(|row| is_secret(&row.line));
        let own = named().filter(|row| !has_secret || is_secret(&row.line));
        let own: Vec<_> = own
            .map(|row| (row.known_as.clone(), row.typed.clone()))
            .collect();
        if own.windows(2).any(|two| two[0] != two[1]) {
            return None;
        }
        let (known_as, before) = own.first().cloned().unwrap_or_default();
        let is_home = match &known_as {
            Some(known) => known == name && before.is_none(),
            None => {
                // Retirée dans ce brouillon seulement : son fichier la cite encore.
                let mut removed = self.absent.iter();
                let is_removed = removed.any(|row| row.known_as.as_deref() == Some(name));
                before.is_none() && !is_removed && !self.is_left(name)
            }
        };
        let slot = (!is_home).then(|| {
            let known = before.clone();
            known.unwrap_or_else(|| format!("{SLOT}{}", Uuid::new_v4()))
        });
        if own.is_empty() && !is_home {
            self.absent.push(Row {
                line: json!({ "name": name }),
                known_as: None,
                typed: slot.clone(),
            });
        }
        let named = self.here.iter_mut().filter(|row| row.name() == name);
        for row in named.filter(|row| !has_secret || is_secret(&row.line)) {
            match &slot {
                Some(slot) => row.typed = Some(slot.clone()),
                None => row.known_as = Some(name.to_owned()),
            }
        }
        Some((slot.unwrap_or_else(|| name.to_owned()), before))
    }

    /// Le coffre a refusé : `before` est ce que [`Rows::place`] avait rendu avec cette place.
    pub fn unplace(&mut self, place: &str, before: Option<&String>) {
        for row in self.here.iter_mut().chain(&mut self.absent) {
            if row.typed.as_deref() == Some(place) {
                row.typed = before.cloned();
            }
        }
    }

    /// Noms sous lesquels le coffre a une valeur de cette variable.
    pub fn places_of(&self, name: &str) -> Vec<String> {
        let own = self.here.iter().filter(|row| row.name() == name);
        let places = own.flat_map(|row| [row.typed.clone(), row.known_as.clone()]);
        let own_name = (!self.is_left(name)).then(|| name.to_owned());
        places.flatten().chain(own_name).collect()
    }

    /// Noms qu'une valeur du coffre doit quitter, et prendre. Un nom qu'une autre ligne emploie encore garde sa valeur.
    pub fn moves(&self) -> Vec<(String, String)> {
        let mut moves: Vec<(String, String)> = Vec::new();
        for row in self.here.iter().filter(|row| is_secret(&row.line)) {
            let new = row.name();
            let Some(old) = row.source().filter(|old| *old != new) else {
                continue;
            };
            let mut others = self.here.iter().filter(|row| row.is_at_home());
            let is_used = others.any(|row| [old, new].contains(&row.name()));
            let is_twice = moves.iter().any(|(from, to)| from == old || to == new);
            if !new.is_empty() && !is_used && !is_twice {
                moves.push((old.to_owned(), new.to_owned()));
            }
        }
        moves
    }

    /// Ce brouillon est dans son fichier.
    pub fn saved(&self) -> Moves {
        let renamed = self.moves();
        let mut forgotten = self.slots();
        forgotten.retain(|slot| !renamed.iter().any(|(from, _)| from == slot));
        Moves { renamed, forgotten }
    }

    /// Il est abandonné.
    pub fn given_up(&self) -> Moves {
        Moves {
            renamed: Vec::new(),
            forgotten: self.slots(),
        }
    }

    /// Il redit ce que dit son fichier. Une valeur saisie reste à la variable qui a retrouvé son nom, ou qui est déclarée de nouveau.
    /// Plusieurs Ctrl+Z reçus d'un coup peuvent la montrer sous le nom d'une autre, dont elle prendrait la place : elle s'oublie.
    pub fn undone(&self) -> Moves {
        let own = |row: &&Row| match &row.known_as {
            Some(known) => known == row.name(),
            None => !self.is_left(row.name()),
        };
        let own = self.here.iter().filter(own);
        let own = own.filter_map(|row| Some((row.typed.clone()?, row.name().to_owned())));
        let renamed: Vec<_> = own.collect();
        let mut forgotten = self.slots();
        forgotten.retain(|slot| !renamed.iter().any(|(from, _)| from == slot));
        Moves { renamed, forgotten }
    }

    /// Une ligne attend-elle encore sa valeur à cette place ?
    pub fn has_slot(&self, place: &str) -> bool {
        self.slots().iter().any(|slot| slot == place)
    }

    /// Valeurs rangées à part.
    fn slots(&self) -> Vec<String> {
        let rows = self.here.iter().chain(&self.absent);
        rows.filter_map(|row| row.typed.clone()).collect()
    }

    /// Pour SQLite. Vide : chaque valeur est sous le nom de sa ligne.
    pub fn names(&self) -> Vec<Option<String>> {
        let is_plain = |row: &Row| row.is_at_home() || !is_secret(&row.line);
        if self.here.iter().all(is_plain) {
            return Vec::new();
        }
        let names = self.here.iter().map(|row| row.source());
        names.map(|name| name.map(str::to_owned)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(names: &[&str]) -> Vec<Value> {
        let row = |name: &&str| json!({ "name": name, "secret": true });
        names.iter().map(row).collect()
    }

    /// Trajets après cette suite de brouillons.
    fn moves(drafts: &[&[&str]]) -> Vec<(String, String)> {
        let mut known = Rows::new(&rows(drafts[0]));
        for draft in &drafts[1..] {
            known.follow(&rows(draft));
        }
        known.moves()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        let pairs = pairs
            .iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
        pairs.collect()
    }

    #[test]
    fn a_name_typed_letter_by_letter_is_one_rename() {
        assert_eq!(
            moves(&[&["a", "b"], &["a1", "b"], &["a12", "b"]]),
            pairs(&[("a", "a12")])
        );
        assert_eq!(moves(&[&["a"], &["a1"], &["a"]]), []);
        // Il passe par le nom d'une autre.
        assert_eq!(
            moves(&[&["t", "tok"], &["tok", "tok"], &["toke", "tok"]]),
            pairs(&[("t", "toke")])
        );
        assert_eq!(
            moves(&[&["a", "b"], &["x", "b"], &["x", "a"], &["b", "a"]]),
            pairs(&[("a", "b"), ("b", "a")])
        );
    }

    #[test]
    fn a_row_moved_added_or_removed_is_not_a_rename() {
        assert_eq!(moves(&[&["a", "b", "c"], &["c", "a", "b"]]), []);
        assert_eq!(moves(&[&["a", "b"], &["b"], &["b", "c"]]), []);
        assert_eq!(moves(&[&["a", "b"], &["a", "n", "b"]]), []);
        // Renommée, puis déplacée.
        assert_eq!(
            moves(&[&["a", "b"], &["c", "b"], &["b", "c"]]),
            pairs(&[("a", "c")])
        );
        // Une ligne neuve reprend le nom quitté : la valeur suit quand même la ligne d'avant.
        assert_eq!(moves(&[&["a"], &["c"], &["c", "a"]]), pairs(&[("a", "c")]));
    }

    /// Deux lignes secrètes du même nom, dont l'une vient de le prendre : ranger une valeur en écraserait une. Une voisine en clair, elle,
    /// n'a rien au coffre.
    #[test]
    fn a_value_is_refused_while_two_secrets_share_a_name() {
        let mut known = Rows::new(&rows(&["a", "b"]));
        known.follow(&rows(&["b", "b"]));
        assert_eq!(known.place("b"), None);
        assert_eq!(known.moves(), []);
        let plain = json!({ "name": "b", "value": "x" });
        let mut known = Rows::new(&[rows(&["b"]).remove(0), plain]);
        assert_eq!(known.place("b"), Some(("b".to_owned(), None)));
    }

    /// Refusée par le coffre, la valeur saisie ne prend la place de rien : la ligne garde celle qu'elle avait.
    #[test]
    fn a_value_the_vault_refused_leaves_its_row_as_it_was() {
        let mut known = Rows::new(&rows(&["a"]));
        known.follow(&rows(&["c"]));
        let (place, before) = known.place("c").unwrap();
        assert_eq!(known.moves(), pairs(&[(&place, "c")]));
        known.unplace(&place, before.as_ref());
        assert_eq!(known.moves(), pairs(&[("a", "c")]));
        assert_eq!(known.given_up().forgotten, [""; 0]);
    }

    #[test]
    fn a_public_variable_has_nothing_to_take_along() {
        let public = |name: &str| json!({ "name": name, "value": "x" });
        let mut known = Rows::new(&[public("a")]);
        known.follow(&[public("b")]);
        assert_eq!(known.moves(), []);
        // Rendue secrète, elle se range sous le nom qu'elle a alors.
        known.follow(&rows(&["b"]));
        known.follow(&rows(&["c"]));
        assert_eq!(known.moves(), pairs(&[("b", "c")]));
        let resumed = Rows::resumed(&rows(&["c"]), known.names());
        assert_eq!(resumed.moves(), pairs(&[("b", "c")]));
    }
}
