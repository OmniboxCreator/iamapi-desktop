//! Types du format OpenCollection (`@opencollection/types` 0.15), en lecture tolérante.
//!
//! - **Lire** : `X::from_value` rend toujours un objet, plus la liste des problèmes. Un champ de
//!   mauvais type vaut un champ absent, sauf dans une authentification ou un corps HTTP : ceux-ci
//!   deviennent `Unknown`. Un champ inconnu est ignoré : il reste dans le fichier.
//! - **Créer** : `X::to_value` donne l'objet d'un nouveau fichier, clés dans l'ordre de Bruno,
//!   champs absents omis. Un fichier existant se modifie par `yaml::patch`, jamais par ici.
//!
//! L'analyseur doit borner la profondeur du fichier (128 niveaux, comme `serde_json`) : la copie d'un
//! `Value` est récursive et déborderait la pile.
//!
//! Un mot de passe écrit en clair dans un fichier l'est aussi dans ces types. `{:?}` masque tout
//! texte du fichier ; ne journaliser ni un `Text` lu comme `&str`, ni le résultat de `to_value`.

#[macro_use]
mod node;
mod auth;
mod collection;
mod common;
mod request;
#[cfg(test)]
mod tests;
mod variables;

pub use auth::*;
pub use collection::*;
pub use common::*;
pub use node::{Masked, Parsed, Text, TextList};
pub use request::*;
pub use variables::*;

use crate::error::{Code, Error};
use node::{Node, Reader};
use serde_json::{Map, Value};
