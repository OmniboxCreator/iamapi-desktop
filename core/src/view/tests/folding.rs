//! Repli et copie.

use super::*;
use proptest::prelude::*;

/// 14 lignes : `a` va de 2 à 8, `b` de 3 à 6, `d` de 9 à 13.
const NESTED: &str = r#"{"a":{"b":[1,2],"c":{}},"d":[{"e":1}]}"#;

fn lines(shown: &mut Shown) -> Vec<u32> {
    shown.all().iter().map(|row| row.line).collect()
}

fn closed(shown: &mut Shown) -> Vec<(usize, u32)> {
    let rows = shown.all().into_iter().enumerate();
    let lines = rows.filter_map(|(at, row)| match row.fold {
        Some(Fold::Closed { lines }) => Some((at, lines)),
        _ => None,
    });
    lines.collect()
}

#[test]
fn folding_hides_the_inside_and_renumbers_the_rows() {
    let mut shown = show(NESTED, JSON);
    assert_eq!(shown.summary().rows, 14);
    assert_eq!(shown.fold(8).unwrap(), 11);
    assert_eq!(lines(&mut shown), [1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 14]);
    assert_eq!(shown.fold(1).unwrap(), 6);
    assert_eq!(lines(&mut shown), [1, 2, 8, 9, 13, 14]);
    assert_eq!(closed(&mut shown), [(1, 5), (3, 3)]);
    assert_eq!(shown.rows(2, 2).unwrap(), shown.all()[2..4]);
    assert_eq!(shown.fold(0).unwrap(), 2);
    assert_eq!(shown.texts(), ["{", "}"]);
    // Rouvrir rend les passages intérieurs comme ils étaient.
    assert_eq!(shown.fold(0).unwrap(), 6);
    assert_eq!(shown.fold(3).unwrap(), 9);
    assert_eq!(shown.fold(1).unwrap(), 14);
    assert_eq!(closed(&mut shown), []);
}

#[test]
fn a_row_that_opens_nothing_changes_nothing() {
    let mut shown = show(NESTED, JSON);
    for row in [3, 6, 13, 14, usize::MAX] {
        assert_eq!(shown.fold(row).unwrap(), 14);
    }
    let mut raw = show("{\n  \"a\": [\n    1\n  ]\n}", RAW);
    assert_eq!(raw.fold(0).unwrap(), 5);
    assert!(raw.all().iter().all(|row| row.fold.is_none()));
}

/// Le contenu d'une chaîne ne trompe pas le repli, ni un nom si long que sa ligne est coupée.
#[test]
fn folding_is_not_fooled_by_the_content() {
    let name = "n".repeat(1000);
    let items = format!("{{\"{name}\":{{\"a\":\"}}\",\"b\":\"{{\",\"c\":\"]\"}}}},").repeat(200);
    let mut shown = show(format!("[{items}0]"), JSON);
    let rows = shown.rows(0, 40).unwrap();
    let opener = rows
        .iter()
        .rposition(|row| row.fold.is_some() && row.line == 0);
    let opener = opener.expect("la ligne coupée s'ouvre sur sa dernière rangée");
    let total = shown.summary().rows;
    assert_eq!(shown.fold(opener).unwrap(), total - 3);
    let rows = shown.rows(opener, 2).unwrap();
    assert_eq!(rows[0].fold, Some(Fold::Closed { lines: 3 }));
    assert_eq!((rows[1].text.as_str(), rows[1].line), ("    }", 7));
    assert_eq!(shown.fold(0).unwrap(), 2);
}

/// Ligne qui ferme le passage ouvert au bout de la ligne `line`, d'après les seuls signes du JSON.
fn closing_line(text: &str, line: usize) -> usize {
    let (mut depth, mut number, mut is_text, mut is_escaped) = (1, line + 1, false, false);
    for c in text
        .split('\n')
        .skip(line)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
    {
        number += usize::from(c == '\n');
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => is_text = !is_text,
            '[' | '{' if !is_text => depth += 1,
            ']' | '}' if !is_text => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    number
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    /// Même quand le retrait dépasse la largeur du volet, et que des lignes sont coupées.
    #[test]
    fn a_passage_folds_up_to_the_line_that_closes_it(
        levels in prop::collection::vec((0..5_usize, 0..5_usize, any::<bool>()), 1..60),
        picks in prop::collection::vec(any::<prop::sample::Index>(), 1..6),
    ) {
        let long = format!("\"{}\"", "x[".repeat(300));
        let items = ["1", &long, "[]", "[2,3]", "{\"k\":[4]}"];
        // De quoi dépasser la taille d'une vue chargée en entier.
        let mut body = format!("\"{}\"", "a".repeat(100_000));
        for (before, after, is_list) in levels {
            let (before, after) = (items[before], items[after]);
            body = if is_list { format!("[{before},{body},{after}]") } else { format!("{{\"b\":{before},\"c\":{body},\"d\":{after}}}") };
        }
        let mut shown = show(&body, JSON);
        let (text, rows) = (shown.text(), shown.all());
        let openers: Vec<_> = (0..rows.len()).filter(|row| rows[*row].fold.is_some()).collect();
        for pick in picks {
            let opener = openers[pick.index(openers.len())];
            let line = rows[..=opener].iter().map(|row| row.line).max().unwrap();
            let closing = closing_line(&text, line as usize) as u32;
            shown.fold(opener).unwrap();
            let folded = shown.rows(opener, 2).unwrap();
            prop_assert_eq!(folded[0].fold, Some(Fold::Closed { lines: closing - line - 1 }));
            prop_assert_eq!(folded[1].line, closing);
            prop_assert_eq!(shown.fold(opener).unwrap(), rows.len());
        }
    }
}

/// Contenu mêlé de texte : la balise fermante peut être au bout d'une ligne coupée en rangées.
#[test]
fn an_xml_element_folds_up_to_the_whole_line_that_closes_it() {
    let words: String = (0..120).map(|rank| format!(" mot{rank:03}")).collect();
    let padding = "p".repeat(100_000);
    let mut shown = show(
        format!("<r><p>\nligne 1\nDEBUT{words}</p><q>{padding}</q></r>"),
        XML,
    );
    assert_eq!(shown.rows(1, 1).unwrap()[0].text, "  <p>");
    shown.fold(1).unwrap();
    let rows = shown.rows(1, 2).unwrap();
    assert_eq!(rows[0].fold, Some(Fold::Closed { lines: 1 }));
    assert_eq!(rows[1].line, 4);
    assert!(rows[1].text.starts_with("DEBUT mot000"), "{}", rows[1].text);
}

#[test]
fn an_xml_element_folds_up_to_its_closing_tag() {
    let body = "<a><a x='>'><b>1</b><!-- </a> --></a><p>texte <b/>\nsuite</p><c/></a>";
    let mut shown = show(body, XML);
    let texts = [
        "<a>",
        "  <a x='>'>",
        "    <b>1</b>",
        "    <!-- </a> -->",
        "  </a>",
        "  <p>texte <b/>",
        "suite</p>",
        "  <c/>",
        "</a>",
    ];
    assert_eq!(shown.texts(), texts);
    let folds: Vec<_> = shown.all().iter().map(|row| row.fold.is_some()).collect();
    assert_eq!(
        folds,
        [true, true, false, false, false, false, false, false, false]
    );
    assert_eq!(shown.fold(1).unwrap(), 7);
    assert_eq!(lines(&mut shown), [1, 2, 5, 6, 7, 8, 9]);
    assert_eq!(shown.fold(0).unwrap(), 2);
    assert_eq!(shown.texts(), ["<a>", "</a>"]);
    assert_eq!(shown.text(), texts.join("\n"));
}

/// Un secret peut emporter un signe de ponctuation : le repli reste juste, ou renonce.
#[test]
fn a_mask_over_the_markup_does_not_break_the_folds() {
    let mut json = masked(r#"{"a":["x","s3cr3t"],"b":[1]}"#, JSON, &["s3cr3t\"\n  ]"]);
    assert_eq!(json.texts()[3], "    \"•••,");
    assert_eq!(json.fold(1).unwrap(), 6);
    let mut xml = masked("<a><b><c/>\n</b></a>", XML, &["</b>"]);
    assert_eq!(xml.fold(1).unwrap(), 5);
}

#[test]
fn a_copy_includes_what_is_folded() {
    let mut shown = show(NESTED, JSON);
    let whole = shown.text();
    shown.fold(8).unwrap();
    shown.fold(1).unwrap();
    assert_eq!(shown.text(), whole);
    // De la fin de la rangée repliée au début de celle qui ferme.
    let copied = shown
        .copy(Some((place(1, 7), place(2, 2))))
        .unwrap()
        .unwrap();
    assert_eq!(
        copied,
        "{\n    \"b\": [\n      1,\n      2\n    ],\n    \"c\": {}\n  "
    );
    let end = 1_000_000_000;
    assert_eq!(
        shown
            .copy(Some((place(0, 0), place(5, end))))
            .unwrap()
            .unwrap(),
        whole
    );
    assert_eq!(
        shown
            .copy(Some((place(0, 0), place(end, 0))))
            .unwrap()
            .unwrap(),
        whole
    );
    assert_eq!(
        shown
            .copy(Some((place(3, 2), place(3, end))))
            .unwrap()
            .unwrap(),
        "\"d\": ["
    );
    assert_eq!(
        shown
            .copy(Some((place(3, 2), place(1, 0))))
            .unwrap()
            .unwrap(),
        ""
    );
    let size = whole.len() as u64;
    assert_eq!(shown.copy_up_to(size, None).unwrap(), Some(whole));
    assert_eq!(shown.copy_up_to(size - 1, None).unwrap(), None);
}
