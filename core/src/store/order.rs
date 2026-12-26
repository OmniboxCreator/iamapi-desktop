//! Ordre d'affichage de Bruno 4.4.0, relevé dans l'application le 23 décembre 2026.
//!
//! Dossiers, puis applications, requêtes et scripts. Les deux règles de `seq` diffèrent :
//!
//! - **Requête** : clé de tri. Absent, nul, faux, zéro ou `""` vaut 1, mais `"0"` vaut 0. À égalité, ordre des
//!   fichiers sur le disque : celui des octets de leur nom sous Unix (`10.yml` avant `2.yml`, `B.yml` avant
//!   `a.yml`).
//! - **Dossier** : rang. Un dossier dont le `seq` est un entier positif se place à ce rang parmi ceux qui n'en
//!   ont pas, rangés par nom affiché dans l'ordre alphabétique (`a A à b`, mais `10` avant `2`).
//!
//! Écarts voulus : un `seq` en lettres, ou un fichier illisible, mélange toute la liste de Bruno. Il vaut ici 1.
//! `"Infinity"` aussi, que Bruno met en dernier : aucun rang ne pourrait plus suivre.

use super::tree::{Kind, Node};
use icu_collator::CollatorBorrowed;
use icu_collator::options::CollatorOptions;

/// `nodes` : dans l'ordre où le disque les rend, qui départage les requêtes.
pub(super) fn sort(nodes: Vec<Node>) -> Vec<Node> {
    let is_folder = |node: &Node| matches!(node.kind, Kind::Folder(_));
    let (folders, mut requests): (Vec<_>, Vec<_>) = nodes.into_iter().partition(is_folder);
    requests.sort_by(|a, b| group(a).cmp(&group(b)).then(key(a).total_cmp(&key(b))));
    let mut sorted = place(folders);
    sorted.append(&mut requests);
    sorted
}

pub(super) fn by_name(nodes: &mut [Node]) {
    let collator = collator();
    nodes.sort_by(|a, b| collator.compare(&a.name, &b.name));
}

/// Ordre alphabétique de toutes les langues, sans réglage propre à l'une d'elles.
pub(super) fn collator() -> CollatorBorrowed<'static> {
    CollatorBorrowed::new_root(CollatorOptions::default())
}

/// Un élément ne quitte pas son groupe : dossiers, puis applications, requêtes et scripts.
pub(super) fn group(node: &Node) -> u8 {
    match &node.kind {
        Kind::Folder(_) => 0,
        Kind::Request { protocol, .. } if protocol == "app" => 1,
        Kind::Request { protocol, .. } if protocol == "script" => 3,
        _ => 2,
    }
}

/// Ajouter zéro confond `-0` et `0`, comme Bruno.
pub(super) fn key(request: &Node) -> f64 {
    request.seq.unwrap_or(1.0) + 0.0
}

pub(super) fn rank(folder: &Node) -> Option<usize> {
    let seq = folder.seq.filter(|seq| *seq > 0.0 && seq.fract() == 0.0)?;
    Some(seq as usize)
}

fn place(mut folders: Vec<Node>) -> Vec<Node> {
    by_name(&mut folders);
    let (mut ranked, free): (Vec<_>, Vec<_>) = folders
        .into_iter()
        .partition(|folder| rank(folder).is_some());
    ranked.sort_by_key(rank);
    // Des dossiers de même rang occupent une seule place.
    let mut places: Vec<Vec<Node>> = free.into_iter().map(|folder| vec![folder]).collect();
    for folder in ranked {
        let at = rank(&folder).map_or(0, |rank| rank - 1).min(places.len());
        match places.get_mut(at) {
            Some(same) if same.first().and_then(rank) == rank(&folder) => same.push(folder),
            _ => places.insert(at, vec![folder]),
        }
    }
    places.into_iter().flatten().collect()
}
