//! `seq` à écrire pour placer un élément entre deux autres, en touchant le moins de fichiers possible (D-GIT-01).
//!
//! Les deux règles d'[`order`] demandent deux calculs :
//!
//! - **Requêtes** : des clés de tri. L'élément prend le milieu de l'intervalle ; s'il est épuisé, juste ce qu'il
//!   faut de voisins cède la place.
//! - **Dossiers** : des rangs. Jusqu'au dernier dossier sans `seq`, un rang est exactement la place occupée. Après
//!   lui, et partout s'ils en ont tous un, il suffit qu'ils croissent.
//!
//! Tout `seq` écrit vaut 1 ou plus : Bruno 4.4.0 range une requête dont le `seq` est négatif, mais refuse ensuite de
//! l'enregistrer (« seq must be greater than or equal to 1 »). Placer une requête en tête d'une suite 1 à N la
//! renumérote donc en entier, une fois.

use super::order;
use super::tree::{Kind, Node};
use std::iter::once;

/// Écart entre deux éléments ajoutés à la suite.
const STEP: i128 = 1_000;

/// Au-delà, JavaScript ne distingue plus tous les entiers.
const MAX: f64 = (1_u64 << 52) as f64;

/// Ce qu'il faut écrire.
pub(super) struct Ranks<'n> {
    /// `seq` de l'élément placé.
    pub own: i64,
    /// Voisins qui cèdent leur place, dans l'ordre où les écrire : ceux qui descendent, le premier d'abord, puis ceux qui
    /// montent, le dernier d'abord. Coupé en route, aucun n'en a dépassé un autre.
    pub others: Vec<(&'n Node, i64)>,
}

/// Place `item`, qui s'appellera `name`, après les `before` premiers éléments de `level`, rangé comme à l'écran et sans
/// lui. Les dossiers passent toujours avant les requêtes : une place parmi eux vaut, pour une requête, le début des
/// siennes.
///
/// Un voisin en erreur, illisible ou au bout d'un lien, n'est jamais réécrit. S'il ne laisse pas entrer l'élément là où il
/// est demandé, la place est la plus proche possible.
pub(super) fn insert<'n>(level: &'n [Node], item: &Node, name: &str, before: usize) -> Ranks<'n> {
    let is_mate = |node: &&Node| order::group(node) == order::group(item);
    let mates: Vec<_> = level.iter().filter(is_mate).collect();
    let at = level[..before].iter().filter(is_mate).count();
    let is_folder = matches!(item.kind, Kind::Folder(_));
    let places = mates.iter().enumerate().map(|(index, node)| Place {
        index: Some(index),
        key: match is_folder {
            true => order::rank(node).map(|rank| rank as f64),
            false => Some(order::key(node)),
        },
        is_fixed: node.error.is_some(),
    });
    let places: Vec<_> = places.collect();
    let name = |index: Option<usize>| index.map_or(name, |index| &mates[index].name);
    let collator = order::collator();
    let is_before = |a, b| collator.compare(name(a), name(b)).is_lt();
    let mut numbers = nearest(at, places.len()).filter_map(|at| {
        let wanted = with_item(&places, at);
        match is_folder {
            true => folders(&wanted).or_else(|| ties(&wanted, is_before)),
            false => fill(&wanted, None),
        }
    });
    let numbers = numbers.next().unwrap_or_default();
    let own = numbers.iter().find(|(index, _)| index.is_none());
    let own = own.map_or(STEP as i64, |(_, seq)| *seq);
    let others = numbers.into_iter();
    let mut others: Vec<_> = others.filter_map(|(at, seq)| Some((at?, seq))).collect();
    others.sort_by_key(|(at, seq)| {
        let is_rising = places[*at].key.is_none_or(|key| key < *seq as f64);
        (is_rising, if is_rising { mates.len() - at } else { *at })
    });
    let others = others.into_iter().map(|(at, seq)| (mates[at], seq));
    Ranks {
        own,
        others: others.collect(),
    }
}

/// Les places de 0 à `last`, de la plus proche de `at` à la plus lointaine. À distance égale, celle d'après d'abord.
fn nearest(at: usize, last: usize) -> impl Iterator<Item = usize> {
    let mut places: Vec<_> = (0..=last).collect();
    places.sort_by_key(|place| (place.abs_diff(at), *place < at));
    places.into_iter()
}

#[derive(Clone, Copy)]
struct Place {
    /// `None` : l'élément à placer.
    index: Option<usize>,
    /// `None` : pas de `seq` qui compte. Il faut alors lui en donner un.
    key: Option<f64>,
    is_fixed: bool,
}

const ITEM: Place = Place {
    index: None,
    key: None,
    is_fixed: false,
};

impl Place {
    /// Dossier sans `seq`.
    fn is_free(&self) -> bool {
        self.key.is_none() && self.index.is_some()
    }
}

/// `seq` à écrire.
type Numbers = Vec<(Option<usize>, i64)>;

fn with_item(places: &[Place], at: usize) -> Vec<Place> {
    let mut places = places.to_vec();
    places.insert(at, ITEM);
    places
}

/// Essaie de laisser sans `seq` tous les dossiers qui n'en ont pas, puis d'en donner un au dernier, aux deux
/// derniers… et retient ce qui écrit le moins de fichiers. `None` : un voisin qu'on ne peut pas réécrire l'empêche.
fn folders(wanted: &[Place]) -> Option<Numbers> {
    let free = (0..wanted.len()).rev();
    let free = free.filter(|index| wanted[*index].is_free());
    let mut best: Option<Numbers> = None;
    for (given, cut) in once(wanted.len()).chain(free).enumerate() {
        let is_hopeless = best.as_ref().is_some_and(|best| best.len() <= given);
        if is_hopeless || wanted.get(cut).is_some_and(|place| place.is_fixed) {
            break;
        }
        let numbers = number(wanted, cut);
        let is_better = |numbers: &Numbers| {
            let best = best.as_ref();
            best.is_none_or(|best| numbers.len() < best.len())
        };
        best = numbers.filter(is_better).or(best);
    }
    best
}

/// Rangs à écrire si, à partir de `cut`, tous les dossiers en ont un.
fn number(wanted: &[Place], cut: usize) -> Option<Numbers> {
    let last_free = wanted[..cut].iter().rposition(Place::is_free);
    let (exact, growing) = wanted.split_at(last_free.map_or(0, |index| index + 1));
    let mut numbers = Vec::new();
    let mut occupied = 0;
    let mut last = None;
    for place in exact {
        // Deux dossiers de même rang occupent une seule place.
        if last.is_some() && place.key == last {
            continue;
        }
        occupied += 1;
        last = place.key.filter(|rank| *rank == occupied as f64);
        if last.is_none() && !place.is_free() {
            if place.is_fixed {
                return None;
            }
            numbers.push((place.index, occupied));
        }
    }
    numbers.extend(fill(growing, Some(occupied as f64))?);
    Some(numbers)
}

/// Comme [`folders`], quand aucune suite de rangs croissants ne convient : deux dossiers qui se suivent peuvent aussi
/// prendre le même, et leur nom les départage. En dernier recours seulement : renommé, un dossier passerait de l'autre côté
/// de son voisin.
///
/// `is_before` : le nom du premier précède-t-il celui du second ?
///
/// shortcut: seules les [`WIDTH`] suites les moins chères sont suivies. Au-delà, l'élément pourrait se mettre un peu plus
/// loin que nécessaire : les suivre toutes si le cas se présente.
fn ties(
    wanted: &[Place],
    is_before: impl Fn(Option<usize>, Option<usize>) -> bool,
) -> Option<Numbers> {
    let mut paths = vec![Path {
        rank: 0,
        has_number: false,
        is_exact: true,
        numbers: Vec::new(),
    }];
    for (position, place) in wanted.iter().enumerate() {
        let is_sorted = position > 0 && is_before(wanted[position - 1].index, place.index);
        let next = paths.iter().flat_map(|path| path.next(place, is_sorted));
        paths = next.collect();
        let end = |path: &Path| (path.rank, path.has_number, path.is_exact);
        paths.sort_by_key(|path| (end(path), path.numbers.len()));
        paths.dedup_by_key(|path| end(path));
        paths.sort_by_key(|path| path.numbers.len());
        paths.truncate(WIDTH);
    }
    paths.into_iter().next().map(|path| path.numbers)
}

const WIDTH: usize = 32;

/// Rangs donnés aux premiers dossiers d'une liste.
struct Path {
    /// Celui du dernier.
    rank: i64,
    /// Le dernier a un `seq`. Sinon personne ne peut partager sa place.
    has_number: bool,
    /// Aucun rang n'est sauté : le suivant peut rester sans `seq`.
    is_exact: bool,
    numbers: Numbers,
}

impl Path {
    /// Ce que `place` peut prendre ensuite. `is_sorted` : son nom suit celui du dernier.
    fn next(&self, place: &Place, is_sorted: bool) -> Vec<Self> {
        let free = self.rank.saturating_add(1);
        let shared = (is_sorted && self.has_number).then_some(self.rank);
        let path = |rank, has_number| Self {
            rank,
            has_number,
            is_exact: self.is_exact && rank <= free,
            numbers: self.numbers.clone(),
        };
        let written = shared.into_iter().chain([free]);
        let written = written.filter(|rank| !place.is_fixed && (*rank as f64) < MAX);
        let mut next: Vec<_> = written.map(|rank| path(rank, true)).collect();
        for path in &mut next {
            path.numbers.push((place.index, path.rank));
        }
        let kept = match place.key {
            Some(key) => Some(key as i64).filter(|key| *key >= free || shared == Some(*key)),
            None => (place.is_free() && self.is_exact).then_some(free),
        };
        next.extend(kept.map(|rank| path(rank, place.key.is_some())));
        next
    }
}

/// Donne un `seq` à chaque place qui n'en a pas, pour qu'ils croissent, en gardant le plus possible de ceux qui
/// existent. `floor` : tous doivent le dépasser. `None` : des places qu'on ne peut pas réécrire l'empêchent.
fn fill(places: &[Place], floor: Option<f64>) -> Option<Numbers> {
    // Pour chaque place gardée : nombre de `seq` écrits avant elle, et place gardée qui la précède. Une place de plus
    // au bout, pour la fin de la liste.
    let mut paths: Vec<Option<(usize, Option<usize>)>> = Vec::with_capacity(places.len() + 1);
    for end in 0..=places.len() {
        let high = places.get(end).map(|place| place.key);
        let path = match high {
            Some(None) => None,
            high => cheapest(places, &paths, end, floor, high.flatten()),
        };
        paths.push(path);
    }
    let mut numbers = Vec::new();
    let mut end = places.len();
    loop {
        let (_, start) = paths[end]?;
        let run = &places[start.map_or(0, |start| start + 1)..end];
        let high = places.get(end).and_then(|place| place.key);
        let low = match start {
            Some(start) => places[start].key,
            // Après des dossiers sans `seq` : 1000, pas leur nombre plus 1000.
            None if high.is_none() => floor.map(|floor| floor - floor % STEP as f64),
            None => floor,
        };
        let seqs = between(low, high, run.len())?;
        numbers.extend(run.iter().map(|place| place.index).zip(seqs));
        match start {
            Some(start) => end = start,
            None => return Some(numbers),
        }
    }
}

/// Meilleure place gardée avant `end`, si tout ce qui les sépare reçoit un nouveau `seq`. À égalité, ce sont les
/// éléments suivants qui changent, pas les précédents.
fn cheapest(
    places: &[Place],
    paths: &[Option<(usize, Option<usize>)>],
    end: usize,
    floor: Option<f64>,
    high: Option<f64>,
) -> Option<(usize, Option<usize>)> {
    let mut best: Option<(usize, Option<usize>)> = None;
    for start in (0..end).rev().map(Some).chain([None]) {
        let count = end - start.map_or(0, |start| start + 1);
        if best.is_some_and(|(cost, _)| count > cost) {
            break;
        }
        let before = match start {
            Some(start) => paths[start].map(|(cost, _)| cost),
            None => Some(0),
        };
        let low = start.map_or(floor, |start| places[start].key);
        // Deux voisins à égalité le restent.
        let fits = match (low, high) {
            (Some(low), Some(high)) if count == 0 => low < high || start.is_some() && low == high,
            _ => count == 0 || room(low, high, count).is_some(),
        };
        if let Some(cost) = before.map(|before| before + count).filter(|_| fits)
            && best.is_none_or(|(best, _)| cost <= best)
        {
            best = Some((cost, start));
        }
        if start.is_some_and(|start| places[start].is_fixed) {
            break;
        }
    }
    best
}

/// `count` entiers positifs et croissants, régulièrement espacés, strictement entre `low` et `high`. `None` : pas
/// assez de place.
fn between(low: Option<f64>, high: Option<f64>, count: usize) -> Option<Vec<i64>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let (low, high) = room(low, high, count)?;
    let count = count as i128;
    let numbers = (1..=count).map(|nth| low + (high - low) * nth / (count + 1));
    numbers.map(|number| i64::try_from(number).ok()).collect()
}

/// Intervalle ouvert où placer `count` entiers positifs. `None` : ils n'y tiennent pas.
fn room(low: Option<f64>, high: Option<f64>, count: usize) -> Option<(i128, i128)> {
    let count = count as i128;
    let low = low.unwrap_or_default().max(0.0);
    if low >= MAX {
        return None;
    }
    let low = low.floor() as i128;
    let high = high.map(|high| high.clamp(-MAX, MAX).ceil() as i128);
    let high = high.unwrap_or(low + STEP * (count + 1));
    (high - low > count).then_some((low, high))
}
