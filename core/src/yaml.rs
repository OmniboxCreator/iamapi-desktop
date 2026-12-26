//! Lire, retoucher et écrire un fichier OpenCollection YAML en ne changeant que les lignes concernées.
//!
//! L'analyse vient de `granit-parser` ; le texte est retouché ici, par tranches de l'original. Chaque
//! résultat est relu avant d'être rendu : s'il ne vaut pas exactement l'objet voulu, [`patch`] refuse.
//!
//! **Annuler une modification** : retoucher le texte du disque, mais garder celui d'avant nos modifications
//! et le remettre tel quel si l'objet voulu redevient le sien (docs/05, « Enregistrer »). À partir du seul
//! texte modifié, un commentaire supprimé ne peut pas revenir.
//!
//! **Refusés à la lecture** : étiquettes autres que `!!str`, clés composées, ancrées ou en bloc,
//! plusieurs documents, YAML 1.1, retour chariot isolé, caractère nul, ligne d'une collection en ligne moins
//! en retrait que son bloc (le `]` ou `}` final peut revenir à la colonne de sa clé), alias qui recopieraient
//! plus de 16 Mio. Une marque d'ordre des octets est un caractère comme un autre dans un texte ; elle est
//! refusée dans un nom d'ancre, redoublée en tête du fichier ou sous un commentaire qui précède le document.
//! `.nan`, `.inf` et les nombres hors limites restent des textes.

mod align;
mod block;
mod emit;
mod patch;
mod scalar;
#[cfg(test)]
pub(crate) mod tests;
mod tree;
mod view;

use crate::error::{Code, Error, Result};
pub use scalar::same;
use serde_json::Value;
use std::sync::atomic::AtomicUsize;

/// Imbrication maximale, celle de `serde_json` : au-delà, les parcours récursifs videraient la pile.
pub const MAX_DEPTH: usize = 128;

/// Taille maximale d'un texte lu ou écrit, en octets. À vérifier avant de charger un fichier.
pub const MAX_BYTES: usize = 16 << 20;

/// Nombre maximal de valeurs, objets et listes compris. Une valeur de deux octets en occupe 300 en
/// mémoire : sans cette limite, 16 Mio de `[a,a,a…` en prendraient 2,6 Gio.
pub const MAX_VALUES: usize = 500_000;

/// Objet JSON du fichier, clés dans l'ordre du texte. Un fichier vide vaut `null`.
pub fn parse(text: &str) -> Result<Value> {
    Ok(tree::Tree::parse(text)?.to_value())
}

/// Comme [`parse`]. Ajoute à `count` les valeurs lues et celles que les alias recopient, même si la lecture
/// échoue : le temps passé en dépend.
pub(crate) fn parse_counting(text: &str, count: &AtomicUsize) -> Result<Value> {
    Ok(tree::Tree::parse_counting(text, count)?.to_value())
}

/// Texte dont la lecture donne `wanted`, en gardant tout ce qui n'a pas changé.
///
/// Sans changement, rend `text` à l'octet près. L'ordre des clés d'un objet ne compte pas ; une clé
/// nouvelle se place après celle qui la précède dans `wanted`.
pub fn patch(text: &str, wanted: &Value) -> Result<String> {
    check_depth(wanted)?;
    let tree = tree::Tree::parse(text)?;
    if same(&tree.to_value(), wanted) {
        return Ok(text.to_owned());
    }
    reread(patch::apply(&tree, wanted), wanted)
}

/// Texte d'un nouveau fichier, présenté comme le fait Bruno.
pub fn emit(value: &Value) -> Result<String> {
    check_depth(value)?;
    reread(emit::Layout::new("\n").document(value), value)
}

/// Contrôle obligatoire : aucun texte ne sort d'ici sans avoir été relu.
fn reread(text: String, wanted: &Value) -> Result<String> {
    let not_reproduced = || Error::new(Code::YamlNotReproduced, []);
    let value = parse(&text).map_err(|e| match e.code {
        Code::YamlTooLarge => e,
        _ => not_reproduced().caused_by(e),
    })?;
    if same(&value, wanted) {
        Ok(text)
    } else {
        Err(not_reproduced())
    }
}

/// Marque d'ordre des octets, en tête de certains fichiers et de certains textes copiés.
const BOM: char = '\u{feff}';

pub(crate) fn too_large() -> Error {
    let limits = [
        ("size", (MAX_BYTES >> 20).to_string()),
        ("values", MAX_VALUES.to_string()),
    ];
    Error::new(Code::YamlTooLarge, limits)
}

fn too_deep() -> Error {
    Error::new(Code::YamlTooDeep, [("max", MAX_DEPTH.to_string())])
}

/// Parcours sans récursion : un objet construit en mémoire peut être plus profond que la pile.
fn check_depth(value: &Value) -> Result<()> {
    let mut pending = vec![(value, 0)];
    while let Some((value, depth)) = pending.pop() {
        if depth > MAX_DEPTH {
            return Err(too_deep());
        }
        match value {
            Value::Array(items) => pending.extend(items.iter().map(|v| (v, depth + 1))),
            Value::Object(map) => pending.extend(map.values().map(|v| (v, depth + 1))),
            _ => {}
        }
    }
    Ok(())
}
