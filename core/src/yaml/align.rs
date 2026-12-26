//! Rapproche une liste du fichier et la liste voulue, pour déplacer les lignes au lieu de les réécrire.

use super::tree::Entry;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};

/// Pour chaque élément voulu, l'élément du fichier dont il vient. Coût proportionnel à la taille.
///
/// Dans l'ordre : débuts et fins identiques, éléments égaux, même identité (nom, type, expression),
/// puis même place entre deux voisins déjà rapprochés.
pub(super) fn align(old: &[Entry], wanted: &[Value]) -> Vec<Option<usize>> {
    let shortest = old.len().min(wanted.len());
    let is_same = |i: usize, j: usize| old[i].node.is(&wanted[j]);
    let head = (0..shortest).take_while(|&i| is_same(i, i)).count();
    let tail = (1..=shortest - head)
        .take_while(|&i| is_same(old.len() - i, wanted.len() - i))
        .count();

    let from_ends = |j: usize| match wanted.len() - j {
        _ if j < head => Some(j),
        left if left <= tail => Some(old.len() - left),
        _ => None,
    };
    let mut found: Vec<Option<usize>> = (0..wanted.len()).map(from_ends).collect();
    let mut free = vec![false; old.len()];
    free[head..old.len() - tail].fill(true);

    let values: Vec<Option<Value>> = old
        .iter()
        .zip(&free)
        .map(|(e, free)| free.then(|| e.node.to_value()))
        .collect();
    pair_by(
        |v| Some(canonical(v)),
        &values,
        wanted,
        &mut free,
        &mut found,
    );
    pair_by(identity, &values, wanted, &mut free, &mut found);
    for j in 0..wanted.len() {
        let next = if j == 0 {
            Some(0)
        } else {
            found[j - 1].map(|i| i + 1)
        };
        if found[j].is_none()
            && let Some(i) = next.filter(|&i| free.get(i) == Some(&true))
        {
            free[i] = false;
            found[j] = Some(i);
        }
    }
    found
}

/// Même texte pour deux valeurs que `same` confond.
fn canonical(value: &Value) -> String {
    match value {
        // `-0.0 + 0.0` vaut `0.0`.
        Value::Number(n) => format!("{:?}", n.as_f64().map(|n| n + 0.0)),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let pair = |(k, v): (&String, _)| format!("{}:{}", json!(k), canonical(v));
            let mut pairs: Vec<_> = map.iter().map(pair).collect();
            pairs.sort_unstable();
            format!("{{{}}}", pairs.join(","))
        }
        _ => value.to_string(),
    }
}

/// Rapproche, dans l'ordre, les éléments libres de même clé.
fn pair_by(
    key: impl Fn(&Value) -> Option<String>,
    old: &[Option<Value>],
    wanted: &[Value],
    free: &mut [bool],
    found: &mut [Option<usize>],
) {
    let mut places: HashMap<String, VecDeque<usize>> = HashMap::new();
    for (i, value) in old.iter().enumerate().filter(|(i, _)| free[*i]) {
        if let Some(key) = value.as_ref().and_then(&key) {
            places.entry(key).or_default().push_back(i);
        }
    }
    for (value, slot) in wanted.iter().zip(found).filter(|(_, slot)| slot.is_none()) {
        *slot = key(value).and_then(|k| places.get_mut(&k)?.pop_front());
        if let Some(i) = *slot {
            free[i] = false;
        }
    }
}

/// Ce qui désigne un en-tête, un paramètre, un script ou une assertion quand le reste change.
// shortcut: sans ces clés, un élément à la fois déplacé et modifié est vu comme supprimé puis ajouté et
// perd ses commentaires ; à lever si le format gagne des listes désignées par une autre clé.
fn identity(value: &Value) -> Option<String> {
    let parts = ["name", "type", "expression"].map(|key| value.get(key));
    parts
        .iter()
        .any(Option::is_some)
        .then(|| format!("{parts:?}"))
}
