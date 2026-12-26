//! Ce qu'un brouillon change aux secrets de son document, et que le coffre ne saura qu'à l'enregistrement : une variable renommée, une
//! valeur qu'il porte encore lui-même.

use super::renames::Moves;
use super::{Body, Document, Rows};
use crate::secrets::{lines, list_at};
use iamapi_core::sensitive::{in_clear, is_secret};
use iamapi_core::vault::Secret;
use std::collections::HashMap;
use std::mem;

impl Document {
    /// Compare les variables de ce nouveau brouillon à celles du précédent, ou du fichier.
    pub(super) fn follow_rows(&mut self, body: &Body) {
        if self.draft.is_none() {
            let before = self.value().unwrap_or_default();
            self.rows = Rows::new(lines(self.kind, &before));
        }
        // Un texte illisible n'en dit rien : la suite se compare au dernier qui se lisait.
        if let Some(whole) = body.value() {
            self.rows.follow(lines(self.kind, &whole));
        }
    }

    /// Variables secrètes que ce brouillon a renommées : ancien nom, puis nouveau.
    pub fn renames(&self) -> Vec<(String, String)> {
        match self.draft {
            Some(_) => self.rows.moves(),
            None => self.left.renamed.clone(),
        }
    }

    /// Nom sous lequel ranger une valeur saisie pour cette variable, et de quoi le défaire. `None` : deux lignes secrètes de ce nom
    /// ont chacune la leur.
    pub fn place_secret(&mut self, name: &str) -> Option<(String, Option<String>)> {
        match self.draft {
            Some(_) => self.rows.place(name),
            None => Some((name.to_owned(), None)),
        }
    }

    pub fn unplace_secret(&mut self, (place, before): &(String, Option<String>)) {
        self.rows.unplace(place, before.as_ref());
    }

    /// La valeur saisie vient d'entrer au coffre, sous `place`. Le brouillon qui l'attendait a pu finir pendant l'écriture, et son trajet
    /// se jouer à vide : elle rejoint sa variable, ou s'oublie avec elle.
    pub fn secret_placed(&mut self, place: &str, name: &str) {
        if place == name || (self.draft.is_some() && self.rows.has_slot(place)) {
            return;
        }
        let whole = self.value().unwrap_or_default();
        let mut named = lines(self.kind, &whole).iter();
        let place = place.to_owned();
        self.left.extend(
            match named.any(|line| line["name"] == name && is_secret(line)) {
                true => Moves {
                    renamed: vec![(place, name.to_owned())],
                    forgotten: Vec::new(),
                },
                false => Moves {
                    renamed: Vec::new(),
                    forgotten: vec![place],
                },
            },
        );
    }

    /// Noms sous lesquels le coffre a une valeur de cette variable.
    pub fn places_of(&self, name: &str) -> Vec<String> {
        match self.draft {
            Some(_) => self.rows.places_of(name),
            None => vec![name.to_owned()],
        }
    }

    /// Ce que le coffre devra suivre une fois ce brouillon enregistré.
    pub fn to_follow(&self) -> Moves {
        match self.draft {
            Some(_) => self.rows.saved(),
            None => Moves::default(),
        }
    }

    /// Le brouillon a fini sans s'enregistrer : ce que le coffre doit suivre, une seule fois.
    pub fn take_left(&mut self) -> Moves {
        mem::take(&mut self.left)
    }

    /// Le brouillon est abandonné : il n'en reste rien.
    pub fn revert(&mut self) {
        if self.draft.take().is_some() {
            self.left.extend(self.rows.given_up());
        }
        self.rows = Rows::default();
    }

    /// Son brouillon est ce que dit le fichier : l'utilisateur est revenu en arrière, ou quelqu'un a fait la même modification.
    pub(super) fn leave_draft(&mut self) {
        let from = self.draft.take().and_then(|draft| draft.file);
        let is_undone = self.file().map(|file| &file.print) == from.as_ref();
        self.left.extend(match is_undone {
            true => self.rows.undone(),
            false => self.rows.saved(),
        });
        self.rows = Rows::default();
        self.rebase(from.as_ref());
    }

    /// Secrets que ce brouillon porte lui-même, et que son fichier n'a pas : ceux d'une commande curl collée, coffre fermé. De deux
    /// lignes du même nom, la dernière, comme le cœur.
    pub fn typed_secrets(&self) -> HashMap<String, Secret> {
        let whole = self.draft.as_ref().and_then(|draft| draft.body.value());
        let whole = whole.unwrap_or_default();
        let (list, clear) = (list_at(self.kind), in_clear(&whole));
        let typed = lines(self.kind, &whole).iter().enumerate();
        let typed = typed.filter(|(rank, line)| {
            let is_clear = clear.contains(&format!("{list}/{rank}/value"));
            is_clear && line["disabled"] != true && !self.known.contains(&line["value"])
        });
        let typed = typed.filter_map(|(_, line)| {
            let value = Secret::new(line["value"].as_str()?);
            Some((line["name"].as_str()?.to_owned(), value))
        });
        typed.collect()
    }
}
