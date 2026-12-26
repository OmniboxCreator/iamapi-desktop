//! Placer un élément : l'ordre obtenu est celui demandé, avec le moins de fichiers écrits.
//!
//! Le juge est [`order::sort`], relevé dans Bruno.

use super::*;
use crate::store::order;
use crate::store::rank::insert;
use proptest::prelude::*;

fn node(name: &str, kind: Kind, seq: Option<f64>) -> Node {
    Node {
        path: RelPath::default().child(name),
        name: name.to_owned(),
        kind,
        seq,
        error: None,
    }
}

fn request(name: &str, seq: Option<f64>) -> Node {
    typed("http", name, seq)
}

fn typed(protocol: &str, name: &str, seq: Option<f64>) -> Node {
    let kind = Kind::Request {
        protocol: protocol.to_owned(),
        method: String::new(),
        address: String::new(),
    };
    node(name, kind, seq)
}

fn folder(name: &str, seq: Option<f64>) -> Node {
    node(name, Kind::Folder(Vec::new()), seq)
}

fn copy(node: &Node) -> Node {
    let kind = match &node.kind {
        Kind::Request { protocol, .. } => return typed(protocol, &node.name, node.seq),
        Kind::Folder(_) => Kind::Folder(Vec::new()),
        Kind::Environment => Kind::Environment,
    };
    self::node(&node.name, kind, node.seq)
}

/// Rangé comme à l'écran, à partir de l'ordre du disque : ici, celui des noms.
fn shown(mut nodes: Vec<Node>) -> Vec<Node> {
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    order::sort(nodes)
}

fn names(nodes: &[Node]) -> Vec<&str> {
    nodes.iter().map(|node| node.name.as_str()).collect()
}

/// Le niveau une fois `item` placé, et ce qui a été écrit pour cela en plus de lui.
fn placed(level: &[Node], item: &Node, before: usize) -> (Vec<Node>, Vec<(String, i64)>) {
    let ranks = insert(level, item, &item.name, before);
    let mut after: Vec<_> = level.iter().map(copy).collect();
    let mut written = Vec::new();
    for (other, seq) in ranks.others {
        written.push((other.name.clone(), seq));
        let other = after.iter_mut().find(|node| node.name == other.name);
        other.unwrap().seq = Some(seq as f64);
    }
    let mut item = copy(item);
    item.seq = Some(ranks.own as f64);
    after.push(item);
    written.sort();
    (shown(after), written)
}

/// `seq` pris par l'élément seul.
fn alone(level: &[Node], item: Node, before: usize) -> i64 {
    let ranks = insert(level, &item, &item.name, before);
    let others: Vec<_> = ranks
        .others
        .iter()
        .map(|(node, seq)| (&node.name, seq))
        .collect();
    assert!(others.is_empty(), "{others:?}");
    ranks.own
}

fn requests(seqs: &[i64]) -> Vec<Node> {
    let nodes = seqs.iter().enumerate();
    nodes
        .map(|(index, seq)| request(&format!("r{index}"), Some(*seq as f64)))
        .collect()
}

fn folders(seqs: &[Option<i64>]) -> Vec<Node> {
    let nodes = seqs.iter().enumerate();
    let nodes = nodes.map(|(index, seq)| folder(&format!("d{index}"), seq.map(|seq| seq as f64)));
    nodes.collect()
}

/// D-GIT-01 : un seul fichier écrit, le nouveau.
#[test]
fn an_element_takes_the_middle_and_writes_only_itself() {
    let new = || request("x", None);
    assert_eq!(alone(&[], new(), 0), 1_000);
    let level = requests(&[1_000, 2_000, 3_000]);
    assert_eq!(alone(&level, new(), 0), 500);
    assert_eq!(alone(&level, new(), 1), 1_500);
    assert_eq!(alone(&level, new(), 3), 4_000);
    // À la suite d'un dossier numéroté par Bruno.
    let bruno = requests(&(1..=50).collect::<Vec<_>>());
    assert_eq!(alone(&bruno, new(), 50), 1_050);
    // Aucun nombre négatif ni nul : Bruno refuserait ensuite d'enregistrer la requête.
    assert_eq!(alone(&requests(&[-5, 2]), new(), 1), 1);

    let new = || folder("x", None);
    assert_eq!(alone(&[], new(), 0), 1_000);
    let level = folders(&[Some(1_000), Some(2_000)]);
    assert_eq!(alone(&level, new(), 0), 500);
    assert_eq!(alone(&level, new(), 1), 1_500);
    assert_eq!(alone(&level, new(), 2), 3_000);
    // Parmi des dossiers sans `seq`, le sien est la place voulue ; après eux, 1000.
    let level = folders(&[None, None, None]);
    assert_eq!(alone(&level, new(), 0), 1);
    assert_eq!(alone(&level, new(), 2), 3);
    assert_eq!(alone(&level, new(), 3), 1_000);
}

#[test]
fn an_exhausted_interval_moves_the_nearest_neighbours_only() {
    let written = |level: &[Node], item: Node, before| {
        let mut expected = names(level);
        expected.insert(before, "x");
        let (after, written) = placed(level, &item, before);
        assert_eq!(names(&after), expected);
        written
    };
    let level = requests(&[1_000, 1_001, 1_002, 2_000]);
    let new = || request("x", None);
    // Le premier recule, ou les deux du milieu avancent : un seul fichier contre deux.
    assert_eq!(written(&level, new(), 1), [("r0".to_owned(), 333)]);
    assert_eq!(written(&level, new(), 2), [("r2".to_owned(), 1_667)]);
    // Sans `seq`, toutes sont à égalité : celles qui suivent avancent.
    let level: Vec<_> = (0..5)
        .map(|index| request(&format!("r{index}"), None))
        .collect();
    assert_eq!(written(&level, new(), 4), [("r4".to_owned(), 2_001)]);
    // Rien ne passe devant 1 : mettre une requête en tête déplace toutes les autres, une fois pour toutes.
    let first = written(&level, new(), 0);
    assert_eq!((first.len(), first[0].1, first[4].1), (5, 2_000, 6_000));

    let new = || folder("x", None);
    let level = folders(&[Some(1), Some(2), Some(3), Some(5)]);
    let expected = [("d1".to_owned(), 3), ("d2".to_owned(), 4)];
    assert_eq!(written(&level, new(), 1), expected);
}

/// Bruno numérote de 1 à N, puis deux dossiers arrivent par Git, sans `seq` : ils sont montrés à la fin. Déplacer le
/// premier derrière le trentième ne doit pas réécrire les trente.
#[test]
fn numbering_the_last_folders_can_cost_less_than_moving_the_others() {
    let mut level: Vec<_> = (2..=30)
        .map(|seq| folder(&format!("d{seq:02}"), Some(f64::from(seq))))
        .collect();
    level.extend(["y", "z"].map(|name| folder(name, None)));
    let (after, written) = placed(&level, &folder("x", Some(1.0)), 29);
    assert_eq!(names(&after)[28..], ["d30", "x", "y", "z"]);
    let written: Vec<_> = written.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(written, ["y", "z"]);
}

/// Une requête demandée parmi les dossiers se met en tête des siennes, et inversement.
#[test]
fn a_place_in_another_group_is_the_edge_of_its_own() {
    let level = [
        folder("d", Some(1.0)),
        typed("app", "a", Some(1.0)),
        request("r", Some(1.0)),
        typed("script", "s", Some(1.0)),
    ];
    let after = |item: Node, before| names(&placed(&level, &item, before).0).join(" ");
    assert_eq!(after(request("x", None), 0), "d a x r s");
    assert_eq!(after(request("x", None), 4), "d a r x s");
    assert_eq!(after(folder("x", None), 4), "d x a r s");
    assert_eq!(after(typed("app", "x", None), 1), "d x a r s");
    assert_eq!(after(typed("script", "x", None), 1), "d a r x s");
}

/// Le processus peut être tué entre deux écritures : aucun voisin ne passe alors devant un autre.
#[test]
fn neighbours_come_down_from_the_first_one_and_go_up_from_the_last_one() {
    let order = |seqs: &[i64], before| {
        let (level, item) = (requests(seqs), request("x", None));
        let others = insert(&level, &item, "x", before).others.into_iter();
        let others: Vec<_> = others.map(|(node, _)| node.name.clone()).collect();
        others.join(" ")
    };
    assert_eq!(order(&[1, 5, 6, 7, 8, 9], 3), "r1 r2");
    assert_eq!(order(&[1, 2, 3], 1), "r2 r1");
}

/// Un fichier que YAML refuse ne peut pas être réécrit. Rien n'entre entre deux d'entre eux.
#[test]
fn an_unreadable_file_is_worked_around() {
    let broken = |name: &str| Node {
        error: Some(yaml::too_large()),
        ..request(name, None)
    };
    let level = [
        request("a", None),
        broken("b"),
        broken("c"),
        request("d", None),
    ];
    // Avant eux ou entre eux : la première place libre est après le dernier.
    for before in 0..4 {
        let ranks = insert(&level, &request("x", None), "x", before);
        let [(node, seq)] = ranks.others.as_slice() else {
            panic!("un seul voisin attendu");
        };
        assert_eq!(node.name, "d");
        assert!(1 < ranks.own && ranks.own < *seq, "{before}");
    }
    let last = insert(&level, &request("x", None), "x", 4);
    assert!(last.others.is_empty());
    // Le dossier illisible garde sa place sans `seq` : les autres se numérotent autour.
    let mut level = folders(&[Some(1), None, None]);
    level[1].error = Some(yaml::too_large());
    let ranks = insert(&level, &folder("x", None), "x", 0);
    assert!(ranks.others.iter().all(|(node, _)| node.name == "d0"));
}

/// `seq` tels qu'on en trouve : absents, de 1 à N, de 1000 à N, égaux, décimaux, négatifs, démesurés.
fn seq() -> impl Strategy<Value = Option<f64>> {
    prop_oneof![
        3 => Just(None),
        4 => (1..7_i32).prop_map(|seq| Some(f64::from(seq))),
        3 => (1..5_i32).prop_map(|seq| Some(f64::from(seq * 1_000))),
        1 => (-3..9_i32).prop_map(|seq| Some(f64::from(seq) / 2.0)),
        1 => prop::sample::select(vec![Some(1e300), Some(-1e300), Some(9_007_199_254_740_992.0)]),
    ]
}

fn level() -> impl Strategy<Value = Vec<Node>> {
    let element = (0..8_u8, seq()).prop_map(|(kind, seq)| match kind {
        0..=3 => folder("", seq),
        4 => typed("app", "", seq),
        5 => typed("script", "", seq),
        _ => request("", seq),
    });
    prop::collection::vec(element, 0..9).prop_map(|mut nodes| {
        for (index, node) in nodes.iter_mut().enumerate() {
            // Un nom qui n'est pas dans l'ordre de création.
            node.name = format!("{}{index}", ["m", "c", "x", "a"][index % 4]);
            node.path = RelPath::default().child(&node.name);
        }
        shown(nodes)
    })
}

/// Un dossier lié garde son rang. Un niveau numéroté de 1 à N n'a plus de nombre libre avant lui : deux voisins en
/// partagent un, et l'élément est là où il est demandé.
#[test]
fn a_folder_is_placed_before_one_that_cannot_change() {
    let placed_among = |seqs: &[Option<i64>], fixed: usize, name: &str, before| {
        let mut level = folders(seqs);
        level[fixed].error = Some(yaml::too_large());
        let (after, written) = placed(&level, &folder(name, None), before);
        (names(&after).join(" "), written)
    };
    let own = |level: &[Option<i64>], fixed, before| {
        let (shown, written) = placed_among(level, fixed, "x", before);
        assert!(written.is_empty(), "{written:?}");
        shown
    };
    let bruno: Vec<_> = (1..=5).map(Some).collect();
    assert_eq!(own(&bruno, 2, 1), "d0 x d1 d2 d3 d4");
    assert_eq!(own(&bruno, 2, 2), "d0 d1 x d2 d3 d4");
    assert_eq!(own(&bruno, 4, 1), "d0 x d1 d2 d3 d4");
    // Aucun nom ne l'accepte à côté du sien : `d1`, plus loin, cède son rang.
    let level = [
        folder("m", Some(1.0)),
        folder("c", Some(2.0)),
        Node {
            error: Some(yaml::too_large()),
            ..folder("d", Some(3.0))
        },
    ];
    let (after, written) = placed(&level, &folder("k", None), 1);
    assert_eq!(names(&after), ["m", "k", "c", "d"]);
    assert_eq!(written, [("c".to_owned(), 3)]);
    // Aucun nom ne convient nulle part avant lui : juste après la place demandée.
    let level = [
        folder("m", Some(1.0)),
        Node {
            error: Some(yaml::too_large()),
            ..folder("c", Some(2.0))
        },
        folder("z", Some(3.0)),
    ];
    let (after, written) = placed(&level, &folder("x", None), 0);
    assert_eq!(names(&after), ["m", "x", "c", "z"]);
    assert!(written.is_empty());
    // Parmi des dossiers sans `seq`, le lien garde aussi la place que son rang désigne.
    let (shown, written) = placed_among(&[None, Some(2), None, None], 1, "x", 1);
    assert_eq!(shown, "d0 x d1 d2 d3");
    assert_eq!(written, [("d0".to_owned(), 1)]);
}

/// `x` tenait une place avant `c`. Parti derrière, il ferait passer `m` devant `c`, et ni l'un ni l'autre ne peut être
/// réécrit : il s'arrête juste avant.
#[test]
fn a_folder_that_holds_a_place_for_another_does_not_leave_it() {
    let fixed = |name: &str, seq| Node {
        error: Some(yaml::too_large()),
        ..folder(name, seq)
    };
    let level = [folder("a", None), fixed("c", Some(3.0)), fixed("m", None)];
    let (after, written) = placed(&level, &folder("x", Some(1.0)), 3);
    assert_eq!(names(&after), ["a", "x", "c", "m"]);
    assert!(written.is_empty());
}

/// JavaScript confond les entiers au-delà de 2^53 : rien ne s'écrit après un dossier qui en porte un, s'il faut le garder.
#[test]
fn nothing_is_numbered_beyond_what_bruno_can_read() {
    let level = [
        folder("a", Some(1.0)),
        Node {
            error: Some(yaml::too_large()),
            ..folder("b", Some(1e300))
        },
    ];
    let ranks = insert(&level, &folder("x", None), "x", 2);
    assert!(ranks.others.is_empty() && (2..1 << 52).contains(&ranks.own));
}

/// `level` rangé comme à l'écran, moins l'élément `removed`, à déplacer. `fixed` : ceux qu'on ne peut pas réécrire.
fn without(
    seqs: &[Option<i32>],
    fixed: usize,
    removed: Option<usize>,
    is_folder: bool,
) -> (Vec<Node>, Node) {
    let nodes = seqs.iter().enumerate().map(|(index, seq)| {
        let (name, seq) = (
            format!("{}{index}", ["m", "c", "x", "a"][index % 4]),
            seq.map(f64::from),
        );
        let error = (fixed >> index & 1 == 1).then(yaml::too_large);
        let node = if is_folder {
            folder(&name, seq)
        } else {
            request(&name, seq)
        };
        Node { error, ..node }
    });
    let mut level = shown(nodes.collect());
    let new = if is_folder {
        folder("k", None)
    } else {
        request("k", None)
    };
    match removed.filter(|index| level.get(*index).is_some_and(|node| node.error.is_none())) {
        Some(index) => {
            let item = level.remove(index);
            (level, item)
        }
        None => (level, new),
    }
}

/// Toutes les façons de numéroter `wanted`, dans cet ordre, sans toucher à ceux qui sont fixes. Un `seq` n'y diminue
/// jamais.
fn numberings(wanted: &[&Node], low: i32) -> Vec<Vec<Option<f64>>> {
    const HIGH: i32 = 9;
    let Some((first, rest)) = wanted.split_first() else {
        return vec![Vec::new()];
    };
    let is_folder = matches!(first.kind, Kind::Folder(_));
    let mut choices: Vec<_> = (low..=HIGH).map(|seq| Some(f64::from(seq))).collect();
    if first.error.is_some() {
        choices.clear();
    }
    let own = first.seq.or((!is_folder).then_some(1.0));
    if first.name != "k" && own.is_none_or(|own| own >= f64::from(low)) {
        choices.push(own);
    }
    let all = choices.into_iter().flat_map(|own| {
        let low = own.map_or(low, |own| own as i32);
        let rest = numberings(rest, low).into_iter();
        rest.map(move |rest| [&[own], rest.as_slice()].concat())
    });
    all.collect()
}

/// `item` peut-il être montré en `at`, les autres restant dans leur ordre ?
fn is_reachable(level: &[Node], item: &Node, at: usize) -> bool {
    let mut wanted: Vec<_> = level.iter().collect();
    wanted.insert(at, item);
    let expected: Vec<_> = wanted.iter().map(|node| node.name.as_str()).collect();
    numberings(&wanted, 1).into_iter().any(|seqs| {
        let is_folder = matches!(item.kind, Kind::Folder(_));
        // Deux requêtes à égalité suivent le nom de leur fichier : celles qui y sont déjà peuvent y rester, pas plus.
        let is_kept =
            |at: usize| wanted[at].name != item.name && seqs[at] == Some(order::key(wanted[at]));
        let is_new_tie = |at: usize| seqs[at - 1] == seqs[at] && !(is_kept(at - 1) && is_kept(at));
        if !is_folder && (1..seqs.len()).any(is_new_tie) {
            return false;
        }
        let nodes = wanted
            .iter()
            .zip(seqs)
            .map(|(node, seq)| Node { seq, ..copy(node) });
        names(&shown(nodes.collect())) == expected
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]
    /// Un voisin qu'on ne peut pas réécrire garde son `seq`, et l'élément est le plus près possible de la place demandée.
    #[test]
    fn a_neighbour_that_cannot_change_is_worked_around(
        seqs in prop::collection::vec(prop_oneof![1 => Just(None), 2 => (1..5_i32).prop_map(Some)], 1..5),
        fixed in 1..16_usize, removed in prop::option::of(0..5_usize), is_folder: bool, before in 0..5_usize
    ) {
        let (level, item) = without(&seqs, fixed, removed, is_folder);
        let before = before.min(level.len());
        let ranks = insert(&level, &item, &item.name, before);
        prop_assert!(ranks.others.iter().all(|(node, _)| node.error.is_none()));
        let (after, _) = placed(&level, &item, before);
        let at = after.iter().position(|node| node.name == item.name).unwrap();
        let mut others = names(&after);
        others.remove(at);
        prop_assert_eq!(others, names(&level));
        let reachable = (0..=level.len()).filter(|at| is_reachable(&level, &item, *at));
        let nearest = reachable.map(|at| at.abs_diff(before)).min();
        prop_assert_eq!(Some(at.abs_diff(before)), nearest, "{:?}", names(&after));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]
    #[test]
    fn the_order_read_back_is_the_one_asked_for(
        level in level(), kind in 0..4_usize, before in 0..9_usize, name in "[a-z][0-9]"
    ) {
        let before = before.min(level.len());
        let name = format!("{name}n");
        let item = match kind {
            0 => typed("app", &name, None),
            1 => typed("script", &name, None),
            2 => folder(&name, None),
            _ => request(&name, None),
        };
        let mut expected = names(&level);
        // Sa place parmi ceux de sa sorte, sans quitter leur groupe.
        let group = |node: &Node| order::group(node);
        let edges = level.iter().take_while(|node| group(node) < group(&item)).count()
            ..level.iter().take_while(|node| group(node) <= group(&item)).count();
        expected.insert(before.clamp(edges.start, edges.end), &name);
        let (after, written) = placed(&level, &item, before);
        prop_assert_eq!(names(&after), expected);
        let own = after.iter().find(|node| node.name == name).and_then(|node| node.seq);
        prop_assert!(own.is_some_and(|seq| seq >= 1.0) && written.iter().all(|(_, seq)| *seq >= 1));
    }

    /// Le processus peut être tué entre deux écritures. Parmi des dossiers sans `seq`, en revanche, un rang est une place :
    /// les suivants bougent tant que l'élément n'est pas là.
    #[test]
    fn a_cut_between_two_writes_keeps_the_order_of_the_others(
        level in level(), fixed in 0..512_usize, is_folder: bool, before in 0..9_usize
    ) {
        let is_ranked = |node: &Node| order::group(node) != 0 || order::rank(node).is_some();
        let mut level: Vec<_> = level.into_iter().filter(is_ranked).collect();
        for (index, node) in level.iter_mut().enumerate() {
            node.error = (fixed >> index & 1 == 1).then(yaml::too_large);
        }
        let item = if is_folder { folder("k", None) } else { request("k", None) };
        let mut now: Vec<_> = level.iter().map(copy).collect();
        for (other, seq) in insert(&level, &item, "k", before.min(level.len())).others {
            now.iter_mut().find(|node| node.name == other.name).unwrap().seq = Some(seq as f64);
            let shown = shown(now.iter().map(copy).collect());
            prop_assert_eq!(names(&shown), names(&level));
        }
    }

    /// Le même, contre tous les choix possibles d'un petit niveau.
    #[test]
    fn nothing_more_than_needed_is_written(
        seqs in prop::collection::vec(prop_oneof![Just(None), (1..7_i32).prop_map(Some)], 1..5),
        is_folder: bool, before in 0..5_usize
    ) {
        let nodes = seqs.iter().enumerate().map(|(index, seq)| {
            let (name, seq) = (format!("e{index}"), seq.map(f64::from));
            if is_folder { folder(&name, seq) } else { request(&name, seq) }
        });
        let level = shown(nodes.collect());
        let before = before.min(level.len());
        let item = if is_folder { folder("x", None) } else { request("x", None) };
        let (_, written) = placed(&level, &item, before);
        let least = least_written(&level, &item, before);
        prop_assert_eq!(written.len(), least, "{:?} en {}", seqs, before);
    }
}

/// Force brute : le plus petit nombre de voisins à réécrire, sans compter sur une égalité départagée par le nom.
fn least_written(level: &[Node], item: &Node, before: usize) -> usize {
    let seqs: Vec<f64> = (1..=12).map(f64::from).collect();
    let subsets = 0..1_usize << level.len();
    let subset = |mask| {
        (0..level.len())
            .filter(|index| mask >> index & 1 == 1)
            .collect()
    };
    let mut subsets: Vec<Vec<usize>> = subsets.map(subset).collect();
    subsets.sort_by_key(Vec::len);
    let is_enough = |changed: &&Vec<usize>| {
        let mut picks = growing(&seqs, changed.len() + 1);
        picks.any(|pick| gives_order(level, item, before, changed, &pick))
    };
    subsets.iter().find(is_enough).unwrap().len()
}

/// Toutes les suites croissantes de `count` nombres pris dans `seqs`.
fn growing(seqs: &[f64], count: usize) -> impl Iterator<Item = Vec<f64>> {
    let mut picks: Vec<Vec<f64>> = vec![Vec::new()];
    for _ in 0..count {
        let longer = picks.iter().flat_map(|pick| {
            let last = pick.last().copied().unwrap_or(f64::MIN);
            let next = seqs.iter().filter(move |seq| **seq > last);
            next.map(move |seq| [pick.as_slice(), &[*seq]].concat())
        });
        picks = longer.collect();
    }
    picks.into_iter()
}

/// Les voisins `changed` et l'élément prennent dans l'ordre les nombres de `pick`.
fn gives_order(
    level: &[Node],
    item: &Node,
    before: usize,
    changed: &[usize],
    pick: &[f64],
) -> bool {
    let is_folder = matches!(item.kind, Kind::Folder(_));
    let mut after: Vec<_> = level.iter().map(copy).collect();
    let mut own = copy(item);
    let rank_of_item = changed.iter().filter(|index| **index < before).count();
    own.seq = Some(pick[rank_of_item]);
    for (rank, index) in changed.iter().enumerate() {
        after[*index].seq = Some(pick[rank + usize::from(rank >= rank_of_item)]);
    }
    let kept = (0..level.len()).filter(|index| !changed.contains(index));
    let mut kept = kept.filter_map(|index| level[index].seq.or((!is_folder).then_some(1.0)));
    let is_new_tie = kept.any(|seq| pick.contains(&seq));
    after.push(own);
    let mut expected = names(level);
    expected.insert(before, "x");
    !is_new_tie && names(&shown(after)) == expected
}
