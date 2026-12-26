//! Nom de fichier tiré du nom affiché.

use super::*;
use crate::store::name::{file_stem, fold, is_reserved, numbered, split_number};
use proptest::prelude::*;

#[test]
fn an_ordinary_name_is_kept_as_it_is() {
    for name in [
        "Liste des clients",
        "Été à la mer",
        "日本語",
        "🚀 Lancement",
        "v1.2",
        "a_b-c",
        "50 %",
        "(p)",
    ] {
        assert_eq!(file_stem(name), name);
    }
}

#[test]
fn what_windows_refuses_or_reads_differently_is_replaced() {
    for (name, stem) in [
        ("GET /clients?page=1", "GET -clients-page=1"),
        ("a<b>c:d\"e\\f|g*h", "a-b-c-d-e-f-g-h"),
        ("un\ndeux\ttrois\u{7f}\u{85}", "un-deux-trois--"),
        // Écrit de droite à gauche, un nom peut en cacher un autre.
        ("facture\u{202e}lmy.exe", "facture-lmy.exe"),
        ("fin. . ", "fin"),
        ("  début", "début"),
        // Caché, il n'apparaîtrait pas dans l'arbre.
        (".env", "env"),
        ("-- option", "option"),
        ("con", "_con"),
        ("AUX.test", "_AUX.test"),
        ("Lpt¹", "_Lpt¹"),
        ("com1 .x", "_com1 .x"),
        ("console", "console"),
        ("...", "_"),
        ("///", "_"),
        // Le même « é », en deux caractères puis en un.
        ("e\u{301}te\u{301}", "\u{e9}t\u{e9}"),
    ] {
        assert_eq!(file_stem(name), stem, "{name:?}");
    }
}

/// Git pour Windows s'arrête à 260 caractères pour le chemin entier.
#[test]
fn a_long_name_is_cut_between_two_characters() {
    assert_eq!(file_stem(&"é".repeat(500)), "é".repeat(50));
    assert_eq!(
        file_stem(&format!("{}. fin", "a".repeat(99))),
        "a".repeat(99)
    );
    assert_eq!(file_stem(&"a".repeat(100)), "a".repeat(100));
}

#[test]
fn a_copy_takes_the_next_number_and_never_two() {
    assert_eq!(numbered("Liste", 1), "Liste");
    assert_eq!(numbered("Liste", 12), "Liste (12)");
    for (name, base, number) in [
        ("Liste (2)", "Liste", 2),
        ("Liste (12)", "Liste", 12),
        ("Liste (2) (3)", "Liste (2)", 3),
    ] {
        assert_eq!(split_number(name), (base, number));
    }
    // Un nombre qui n'est pas de nous.
    for name in [
        "Liste",
        "HTTP 404",
        "f(2)",
        "Liste (deux)",
        "Liste ()",
        "Étape (1)",
        "Étape (02)",
        "Décalage (+2)",
        "Connexion (401)",
        "Rapport (2024)",
        " (2)",
    ] {
        assert_eq!(split_number(name), (name, 1));
    }
}

#[test]
fn names_that_a_system_confuses_are_the_same() {
    for (one, other) in [
        ("Liste.yml", "LISTE.YML"),
        ("É", "e\u{301}"),
        ("straße", "STRASSE"),
        ("ΣΑΣ", "σας"),
        ("\u{212a}", "k"),
    ] {
        assert_eq!(fold(one), fold(other), "{one} {other}");
    }
    assert_ne!(fold("été"), fold("ete"));
}

/// Ces noms ont un sens dans une collection, ou en sont écartés.
#[test]
fn names_with_a_meaning_are_reserved() {
    for name in [
        "folder.yml",
        "Folder.YML",
        "opencollection.yml",
        "target",
        "node_modules",
        "Environments",
        "git~1",
        "IamApi.json",
    ] {
        assert!(is_reserved(name), "{name}");
    }
    for name in ["target.yml", "environments.yml", "folder", "Liste.yml"] {
        assert!(!is_reserved(name), "{name}");
    }
}

proptest! {
    #[test]
    fn every_name_gives_a_portable_and_visible_file_name(name in any::<String>(), n in 1_u32..2_000) {
        let stem = file_stem(&name);
        let file = format!("{}.yml", numbered(&stem, n));
        prop_assert!(RelPath::new(&file).is_ok(), "{file:?}");
        prop_assert!(RelPath::new(&numbered(&stem, n)).is_ok(), "{file:?}");
        prop_assert!(!file.starts_with('.') && file.len() <= 120);
        prop_assert!(!stem.contains(['<', '>', '"', '|', '?', '*', '/']));
        prop_assert!(!stem.chars().any(char::is_control));
        // Un nom déjà propre ne change plus : dupliquer ou déplacer ne le déforme pas.
        prop_assert_eq!(file_stem(&stem), stem);
    }

    #[test]
    fn short_strange_names_too(name in "[ .\\-_()a-cCON\u{301}é/\\\\:*?\u{202e}\t]{0,8}") {
        let stem = file_stem(&name);
        prop_assert!(RelPath::new(&stem).is_ok(), "{name:?} {stem:?}");
        prop_assert!(!stem.is_empty() && !stem.starts_with('.'));
        prop_assert_eq!(file_stem(&stem), stem);
    }
}
