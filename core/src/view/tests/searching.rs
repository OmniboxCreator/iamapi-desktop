use super::*;
use proptest::prelude::*;

/// Rangée et position de chaque résultat.
fn found(shown: &mut Shown, query: &str) -> Vec<(usize, usize)> {
    let total = shown
        .search(query, 0)
        .unwrap()
        .map_or(0, |found| found.total);
    let all = (0..total as i64).map(|index| shown.search(query, index).unwrap().unwrap());
    all.map(|found| (found.row, found.start)).collect()
}

#[test]
fn a_search_ignores_case_but_not_accents() {
    let mut shown = show("Été ETE été\nÉTÉ 𝄞é", RAW);
    assert_eq!(found(&mut shown, "été"), [(0, 0), (0, 8), (1, 0)]);
    assert_eq!(found(&mut shown, "ete"), [(0, 4)]);
    // Unités UTF-16 : 𝄞 en compte deux.
    assert_eq!(
        found(&mut shown, "É"),
        [(0, 0), (0, 2), (0, 8), (0, 10), (1, 0), (1, 2), (1, 6)]
    );
    assert_eq!(found(&mut shown, "é\nÉ"), [(0, 10)]);
    assert_eq!(found(&mut shown, "absent"), []);
    assert_eq!(found(&mut shown, ""), []);
}

/// Des caractères dont l'autre casse n'a pas la même longueur, en octets ou en caractères.
#[test]
fn a_letter_whose_case_changes_length_does_not_shift_the_matches() {
    let mut shown = show("\u{212a}g İi ıI ẞß SS ΣΟΣ σος ȺⱥX", RAW);
    for (query, expected) in [
        // Le signe kelvin, trois octets, vaut `k`.
        ("kg", vec![(0, 0)]),
        ("i", vec![(0, 4), (0, 7)]),
        ("İ", vec![(0, 3)]),
        ("ı", vec![(0, 6)]),
        ("ß", vec![(0, 9), (0, 10)]),
        ("ss", vec![(0, 12)]),
        ("σο", vec![(0, 15), (0, 19)]),
        ("ⱥx", vec![(0, 24)]),
    ] {
        assert_eq!(found(&mut shown, query), expected, "{query}");
    }
}

/// Menée à part, la recherche laisse la vue répondre, et son résultat sert ensuite comme s'il venait d'elle.
#[test]
fn a_search_runs_apart_from_the_view() {
    let mut shown = show("a\nb a\na", RAW);
    let searching = shown.searching("A").unwrap().unwrap();
    // La vue a bougé dans son fichier entre-temps.
    assert_eq!(shown.rows(2, 1).unwrap()[0].text, "a");
    let found = searching.run(&AtomicBool::new(false)).unwrap();
    shown.remember(found);
    assert!(shown.searching("A").unwrap().is_none());
    let expected = shown.search("A", 1).unwrap().unwrap();
    assert_eq!((expected.row, expected.start, expected.total), (1, 2, 3));

    let stopped = shown.searching("b").unwrap().unwrap();
    let error = stopped.run(&AtomicBool::new(true)).err().unwrap();
    assert_eq!(error.code, Code::ViewCancelled);
}

#[test]
fn the_wanted_rank_goes_round() {
    let mut shown = show("a a a", RAW);
    for (index, expected) in [
        (0, 0),
        (2, 2),
        (3, 0),
        (-1, 2),
        (-4, 2),
        (i64::MAX, 1),
        (i64::MIN, 1),
    ] {
        let found = shown.search("A", index).unwrap().unwrap();
        assert_eq!(
            (found.index, found.total, found.start),
            (expected, 3, 2 * expected),
            "{index}"
        );
    }
    assert_eq!(
        found(&mut show("aaaaa", RAW), "aa"),
        [(0, 0), (0, 2)],
        "sans chevauchement"
    );
}

/// La ligne est coupée tous les 40 caractères ; ses rangées se cherchent comme une seule.
#[test]
fn a_match_across_two_rows_of_a_line_is_found() {
    let line = format!("{}Aiguille{}", "é".repeat(35), "x".repeat(600));
    let mut shown = show(format!("{line}\n").repeat(200), RAW);
    let first = shown.search("aiguille", 0).unwrap().unwrap();
    assert_eq!(
        (first.row, first.start, first.length, first.total),
        (0, 35, 8, 200)
    );
    let second = shown.search("aiguille", 1).unwrap().unwrap();
    assert_eq!((second.row, second.start), (17, 35));
    assert_eq!(shown.search("xÉ", 0).unwrap(), None, "deux lignes");
    // Juste au début de la seconde rangée.
    let edge = shown.search("lle", 0).unwrap().unwrap();
    assert_eq!((edge.row, edge.start), (1, 0));
}

#[test]
fn a_folded_match_is_unfolded() {
    let mut shown = show(r#"{"a":{"b":["cible"],"c":[1]},"d":[2]}"#, JSON);
    for row in [9, 5, 2, 1] {
        shown.fold(row).unwrap();
    }
    let rows = shown.summary().rows;
    let found = shown.search("CIBLE", 0).unwrap().unwrap();
    assert_eq!((found.row, found.start, found.rows), (3, 7, 11));
    assert!(found.rows > rows);
    let closed = shown
        .all()
        .iter()
        .filter(|row| matches!(row.fold, Some(Fold::Closed { .. })))
        .count();
    assert_eq!(closed, 2, "les autres passages restent repliés");
    assert_eq!(shown.search("cible", 0).unwrap(), Some(found));
}

#[test]
fn the_count_stops_at_the_limit() {
    let exact = show("a ".repeat(100_000), RAW)
        .search("a", 0)
        .unwrap()
        .unwrap();
    assert_eq!((exact.total, exact.capped), (100_000, false));
    let more = show("a ".repeat(100_001), RAW)
        .search("a", -1)
        .unwrap()
        .unwrap();
    assert_eq!(
        (more.total, more.capped, more.index),
        (100_000, true, 99_999)
    );
}

proptest! {
    /// Mêmes places qu'une recherche naïve, y compris à cheval sur deux blocs de lecture.
    #[test]
    fn finds_what_a_naive_search_finds(
        before in 65_500..65_540_usize,
        text in "[abAéÉ\u{212a}k𝄞]{0,60}",
        query in "[abAéÉ\u{212a}k𝄞]{1,4}",
    ) {
        let text = "-".repeat(before) + &text;
        let folded = |text: &str| -> Vec<char> { text.chars().map(|c| c.to_lowercase().next().unwrap()).collect() };
        let (chars, wanted) = (folded(&text), folded(&query));
        let bytes: Vec<u64> = text.char_indices().map(|(at, _)| at as u64).collect();
        let (mut expected, mut at) = (Vec::new(), before);
        while at + wanted.len() <= chars.len() {
            let is_found = chars[at..].starts_with(&wanted);
            if is_found {
                expected.push(bytes[at]);
            }
            at += if is_found { wanted.len() } else { 1 };
        }
        prop_assert_eq!(search::find(text.as_bytes(), &query).unwrap().starts, expected);
    }
}
