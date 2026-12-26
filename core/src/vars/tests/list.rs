//! Énumération des variables : ce que montre l'interface, et l'emplacement d'une valeur manquante.

use super::*;

/// Comme un fichier : la collection, deux dossiers imbriqués, un environnement et son parent.
fn everywhere() -> Scopes {
    let mut scopes = Scopes::default();
    // Dans le désordre : seul le rang compte, puis l'ordre d'ajout à rang égal.
    for (origin, value) in [
        (Origin::Folder(document("dehors")), "2"),
        (Origin::Request, "0"),
        (Origin::Environment(document("parent")), "4"),
        (Origin::Folder(document("dedans")), "1"),
        (Origin::Collection, "5"),
        (Origin::Environment(document("enfant")), "3"),
    ] {
        scopes.add(origin, vec![template("v", value)]);
    }
    scopes
}

#[test]
fn weaker_levels_are_listed_from_the_strongest_to_the_weakest() {
    let listed = everywhere().list();

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].value.as_deref(), Some("0"));
    assert_eq!(listed[0].origin, Origin::Request);
    let expected = [
        Origin::Folder(document("dedans")),
        Origin::Folder(document("dehors")),
        Origin::Environment(document("enfant")),
        Origin::Environment(document("parent")),
        Origin::Collection,
    ];
    assert_eq!(listed[0].shadows, expected);
}

/// Deux lignes de même nom dans un document : ce n'est pas un niveau masqué.
#[test]
fn a_duplicate_in_one_document_is_not_a_weaker_level() {
    let lines = vec![template("v", "1"), secret("v", "s"), template("v", "2")];
    let listed = scope(lines).list();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].secret && listed[0].shadows.is_empty());
}

#[test]
fn values_are_resolved_and_names_sorted() {
    let vars = vec![
        template("url", "{{hote}}/x?n={{n}}&{{absente}}"),
        template("hote", "http://h"),
        template("n", json!([1, 2.0])),
        literal("brut", "{{hote}}"),
    ];
    let listed = scope(vars).list();
    let shown: Vec<_> = listed
        .iter()
        .map(|one| (one.name.as_str(), one.value.as_deref().unwrap()))
        .collect();
    assert_eq!(
        shown,
        [
            ("brut", "{{hote}}"),
            ("hote", "http://h"),
            ("n", "[1,2.0]"),
            ("url", "http://h/x?n=[1,2.0]&{{absente}}"),
        ]
    );
    assert!(listed.iter().all(|one| !one.secret && !one.missing));
}

/// Même court : `Redactor` ne masque « k7 » que s'il est isolé.
#[test]
fn a_secret_is_never_shown_even_inside_another_value() {
    let vars = vec![
        secret("court", "k7"),
        secret_object("compte", &json!({"mdp": "s3cr3t", "actif": true})),
        var("absent", VarValue::MissingSecret),
        template("url", "a{{court}}b{{compte.mdp}}{{compte.actif}}{{absent}}"),
    ];
    let listed = scope(vars).list();
    let of = |name: &str| listed.iter().find(|one| one.name == name).unwrap();

    assert_eq!(of("url").value.as_deref(), Some("a•••b•••true{{absent}}"));
    assert!(!of("url").secret);
    for (name, missing) in [("court", false), ("compte", false), ("absent", true)] {
        let one = of(name);
        assert_eq!(
            (&one.value, one.secret, one.missing),
            (&None, true, missing)
        );
    }
}

/// Une boucle ou un texte démesuré n'empêche pas de voir les autres variables : la valeur reste écrite.
#[test]
fn a_value_that_cannot_be_resolved_is_shown_as_written() {
    let big = "x".repeat(1 << 20);
    let mut vars = vec![
        template("a", "{{b}}"),
        template("b", "{{a}}"),
        template("mot", big),
        template("zz", "{{b}}"),
    ];
    for n in 0..8 {
        vars.push(template(&format!("v{n}"), "{{mot}}".repeat(20)));
    }
    let listed = scope(vars).list();
    let of = |name: &str| listed.iter().find(|one| one.name == name).unwrap();
    assert_eq!(of("a").value.as_deref(), Some("{{b}}"));
    assert_eq!(of("zz").value.as_deref(), Some("{{b}}"));
    // La limite vaut pour la liste entière : sans elle, 160 Mio seraient produits.
    let total: usize = listed
        .iter()
        .map(|one| one.value.as_ref().unwrap().len())
        .sum();
    assert!(total < 40 << 20, "{total} octets");
}

#[test]
fn a_missing_variable_says_where_it_is_declared() {
    let mut scopes = Scopes::default();
    let environment = Origin::Environment(document("recette"));
    scopes.add(
        environment.clone(),
        vec![var("cle", VarValue::MissingSecret)],
    );
    scopes.add(Origin::Collection, vec![secret("cle", "s3cr3t")]);

    let rendered = scopes.render("{{cle.champ}} {{inconnue}}").unwrap();

    let found: Vec<_> = rendered
        .missing
        .iter()
        .map(|one| (one.name.as_str(), one.origin.clone()))
        .collect();
    assert_eq!(found, [("cle", Some(environment)), ("inconnue", None)]);
}
