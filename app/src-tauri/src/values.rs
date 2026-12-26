//! Valeurs en clair d'un contenu, et l'empreinte qui les remplace là où elles ne doivent pas être écrites.

use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use iamapi_core::sensitive::{in_clear, mask};
use serde_json::Value;
use std::sync::Arc;

/// Début d'une valeur dont seule l'empreinte est connue. Le reste du code la prend pour une valeur en clair, donc à cacher.
const HELD: &str = "\u{1}empreinte:";

/// Clé des empreintes de valeurs, propre au poste.
pub type Key = [u8; 32];

pub fn clear(value: &Value) -> impl Iterator<Item = &Value> {
    in_clear(value)
        .into_iter()
        .filter_map(|pointer| value.pointer(&pointer))
}

/// Ce qui tient la place d'une valeur, le temps de la retrouver par son empreinte.
pub fn place_of(print: &str) -> Value {
    format!("{HELD}{print}").into()
}

/// Empreinte qui tient la place de cette valeur.
pub fn held(value: &Value) -> Option<&str> {
    value.as_str()?.strip_prefix(HELD)
}

/// Un repère à la place de chaque valeur pas encore retrouvée.
pub fn without_held(whole: &Arc<Value>) -> Arc<Value> {
    let is_held = |pointer: &String| whole.pointer(pointer).and_then(held).is_some();
    let waiting: Vec<_> = in_clear(whole).into_iter().filter(is_held).collect();
    match waiting.is_empty() {
        true => Arc::clone(whole),
        false => marked(whole, &waiting).into(),
    }
}

/// Copie où ces champs ne montrent plus que leur repère.
pub fn marked(whole: &Value, pointers: &[String]) -> Value {
    let masked = mask(whole);
    let mut marked = whole.clone();
    for pointer in pointers {
        if let (Some(field), Some(mark)) = (marked.pointer_mut(pointer), masked.pointer(pointer)) {
            field.clone_from(mark);
        }
    }
    marked
}

/// Empreinte d'un fichier : celle de son texte puis, s'il se lit, celle de son objet sans son nom ni son ordre. Celle de
/// `store` n'a pas de forme texte, et SQLite en demande une.
pub fn print(text: &str, value: Option<&Value>) -> String {
    let text = hex(&Blake2b::<U32>::digest(text));
    match value {
        Some(value) => {
            let rest = hex(&Blake2b::<U32>::digest(unnamed(value).to_string()));
            format!("{text}-{rest}")
        }
        None => text,
    }
}

/// Ces deux versions d'un fichier disent-elles la même chose, à son nom, son ordre et sa mise en page près ?
pub fn is_same_request(one: &str, other: &str) -> bool {
    let [(text, rest), (other_text, other_rest)] =
        [one, other].map(|print| print.split_once('-').unwrap_or((print, "")));
    text == other_text || !rest.is_empty() && rest == other_rest
}

/// Sans ce que les gestes de l'arbre changent : `info.name` et `info.seq`, ou le `name` d'un environnement.
fn unnamed(value: &Value) -> Value {
    let mut rest = value.clone();
    match rest.get_mut("info") {
        Some(info) => {
            if let Some(info) = info.as_object_mut() {
                info.shift_remove("name");
                info.shift_remove("seq");
            }
        }
        None if value.get("http").is_none() => {
            if let Some(environment) = rest.as_object_mut() {
                environment.shift_remove("name");
            }
        }
        None => {}
    }
    rest
}

/// Reporte sur `draft` ce qui a changé de `before` à `after`, là où il disait encore comme avant.
pub fn carry(draft: &mut Value, before: &Value, after: &Value) {
    if before == after {
        return;
    }
    if draft == before {
        draft.clone_from(after);
        return;
    }
    let (Some(draft), Some(before), Some(after)) =
        (draft.as_object_mut(), before.as_object(), after.as_object())
    else {
        return;
    };
    for (key, after) in after {
        match (draft.get_mut(key), before.get(key)) {
            (Some(draft), Some(before)) => carry(draft, before, after),
            (None, None) => drop(draft.insert(key.clone(), after.clone())),
            // Le brouillon l'a ajouté ou retiré lui-même : il garde son choix.
            _ => {}
        }
    }
}

/// Empreinte d'une valeur masquée. La clé vient d'abord, pour que le brouillon seul ne permette pas d'en essayer.
pub fn mac(key: &Key, value: &Value) -> String {
    let mac = Blake2b::<U32>::new().chain_update(key);
    hex(&mac.chain_update(value.to_string()).finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
