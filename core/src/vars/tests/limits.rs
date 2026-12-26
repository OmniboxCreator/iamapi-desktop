//! Cycles, expansion démesurée, temps de calcul.

use super::*;

#[test]
fn a_cycle_is_an_error_naming_its_members_only() {
    let vars = || {
        vec![
            template("entrée", "{{a}}"),
            template("a", "{{b}}"),
            template("b", "x{{o.k}}"),
            template("o", json!({"k": "{{a}}"})),
            template("soi", "{{soi}}"),
        ]
    };
    for (gabarit, chain) in [("{{entrée}}", "a → b → o.k → a"), ("{{soi}}", "soi → soi")] {
        let error = error(vars(), gabarit);
        assert_eq!(error.code, Code::VarsCycle);
        assert_eq!(error.params["names"], chain);
    }
}

/// `v0` cite deux fois `v1`, qui cite deux fois `v2`…
fn doubling(levels: usize, last: &str) -> Vec<Var> {
    let mut vars: Vec<_> = (0..levels)
        .map(|n| {
            template(
                &format!("v{n}"),
                "{{vN}}{{vN}}".replace('N', &(n + 1).to_string()),
            )
        })
        .collect();
    vars.push(template(&format!("v{levels}"), last));
    vars
}

/// L'erreur cite la variable écrite dans le champ, seule que l'utilisateur ait sous les yeux.
#[test]
fn an_explosive_expansion_is_refused() {
    // 40 Mo : à peine plus que la limite.
    let word = template("mot", "x".repeat(10_000));
    let list = template("liste", "{{mot}}".repeat(4_000));
    let cases = [
        (doubling(50, "x"), "{{v0}}".to_owned(), "v0"),
        (doubling(50, "{{inconnu}}"), "{{v0}}".to_owned(), "v0"),
        (vec![list, word.clone()], "{{liste}}".to_owned(), "liste"),
        (vec![word], "{{mot}}".repeat(4_000), "mot"),
    ];
    for (vars, gabarit, culprit) in cases {
        let error = error(vars, &gabarit);
        assert_eq!(error.code, Code::VarsTooLarge);
        assert_eq!(error.params["name"], culprit);
    }
}

/// Sans mémoire des textes déjà rendus, ce test demanderait 2^50 substitutions.
#[test]
fn an_expansion_that_stays_small_is_accepted() {
    assert_eq!(text(doubling(50, ""), "{{v0}}"), "");
    assert_eq!(text(doubling(3, "x"), "{{v0}}"), "x".repeat(8));
}

#[test]
fn a_very_long_chain_is_refused_without_overflowing_the_stack() {
    let vars = (0..100_000)
        .map(|n| template(&format!("v{n}"), format!("{{{{v{}}}}}", n + 1)))
        .collect();

    let error = error(vars, "{{v0}}");

    assert_eq!(error.code, Code::VarsTooLarge);
    assert_eq!(error.params["name"], "v0");
}

/// La limite porte sur ce que les variables ajoutent, pas sur le texte de l'utilisateur.
#[test]
fn a_large_text_adding_little_is_accepted() {
    let plain = "x".repeat(40 << 20) + "{{v}}";
    let unknown = "{{inconnu}}".repeat(4 << 20) + "{{v}}";
    for gabarit in [plain, unknown] {
        let rendered = scope(vec![template("v", "!")]).render(&gabarit).unwrap();
        assert_eq!(rendered.text.len(), gabarit.len() - "{{v}}".len() + 1);
    }
}

/// Le texte ajouté est vide : seul le texte relu trahit le travail fait.
#[test]
fn reading_the_same_value_through_many_paths_is_refused() {
    let empty = "e".repeat(1_000);
    let leaf = format!("{{{{{empty}}}}}").repeat(500);
    let vars = vec![
        template(&empty, ""),
        template("o", json!({"a": {"a": {"a": {"a": leaf}}}})),
    ];
    // 3^4 écritures d'un même chemin, d'un demi-Mio chacune.
    let mut paths = vec!["o".to_owned()];
    for _ in 0..4 {
        paths = paths
            .iter()
            .flat_map(|path| [".a", "['a']", "[\"a\"]"].map(|key| format!("{path}{key}")))
            .collect();
    }
    let gabarit: String = paths.iter().map(|path| format!("{{{{{path}}}}}")).collect();

    assert_eq!(error(vars, &gabarit).code, Code::VarsTooLarge);
}

/// Un secret est relu en entier à chaque chemin, un long texte jusqu'à l'indice demandé : cela compte
/// même si le chemin ne mène nulle part.
#[test]
fn reading_through_a_long_value_many_times_is_refused() {
    let long = "x".repeat(1 << 20);
    let vars = [
        secret_object("v", &json!({"mdp": long})),
        literal("v", long.as_str()),
    ];
    for var in vars {
        let gabarit: String = (0..40)
            .map(|n| format!("{{{{v[{}]}}}}", (1 << 20) + n))
            .collect();

        let error = error(vec![var], &gabarit);

        assert_eq!(error.code, Code::VarsTooLarge);
        assert_eq!(error.params["name"], "v");
    }
}

/// Seules les variables ouvertes comptent comme imbriquées, pas celles déjà rendues.
#[test]
fn variables_cited_one_after_the_other_are_not_nested() {
    let vars = (0..70).map(|n| template(&format!("v{n}"), "x")).collect();
    let gabarit: String = (0..70).map(|n| format!("{{{{v{n}}}}}")).collect();

    assert_eq!(text(vars, &gabarit), "x".repeat(70));
}

/// Trois secondes quand chaque nom se trouve d'un coup, plusieurs minutes si l'on relit à chaque nom
/// les portées, ou les variables déjà rangées dans `uses` ou dans `missing`.
#[test]
fn many_names_are_found_without_reading_every_list_again() {
    const NAMES: usize = 210_000;
    let gabarit: String = (0..NAMES)
        .map(|n| format!("{{{{v{n}}}}}{{{{o{n}.a}}}}"))
        .collect();
    let (done, waiting) = std::sync::mpsc::channel();

    // À part, pour échouer à la limite au lieu d'attendre la fin.
    std::thread::spawn(move || {
        let vars = (0..NAMES)
            .map(|n| match n % 3 {
                0 => var(&format!("v{n}"), VarValue::MissingSecret),
                _ => template(&format!("v{n}"), "x"),
            })
            .collect();
        done.send(scope(vars).render(&gabarit))
    });
    let rendered = waiting
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap()
        .unwrap();

    assert_eq!(rendered.uses.len(), NAMES / 3 * 2);
    assert_eq!(rendered.missing.len(), NAMES / 3 + NAMES);
}
