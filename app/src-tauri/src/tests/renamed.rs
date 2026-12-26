//! Noms : une variable secrète renommée emporte sa valeur au coffre, et deux environnements n'ont jamais le même.

use super::bench::*;
use super::servers::{Server, ok};
use super::shots::request;
use crate::api::*;
use iamapi_core::vault::Secret;
use serde_json::{Value, json};
use std::fs;

fn path(path: &str) -> RelPath {
    RelPath(path.to_owned())
}

/// Donne ces noms aux variables de la requête, un brouillon par étape, comme en tapant.
fn typed(bench: &Bench, doc: &Doc, steps: &[&[&str]]) -> u32 {
    let row = |name: &&str| json!({ "name": name, "secret": true });
    let mut revision = doc.revision;
    for names in steps {
        let Content::Value { mut value } = doc.content.clone() else {
            panic!()
        };
        value["runtime"] = json!({ "variables": names.iter().map(row).collect::<Vec<_>>() });
        revision += 1;
        let content = Content::Value { value };
        let draft = (bench.shell).doc_draft(doc.id.clone(), revision, doc.base.clone(), content);
        draft.unwrap();
    }
    revision
}

fn own(bench: &Bench, collection: &Collection) -> Vec<(String, String)> {
    bench.until(|| bench.is_settled());
    let kept = bench.kept(collection).into_iter();
    let own = kept.filter(|(scope, _)| scope == "request/Bonjour.yml");
    let value = |name: &str| bench.secret(collection, "request/Bonjour.yml", name);
    let mut own: Vec<_> = own
        .map(|(_, name)| (name.clone(), value(&name).unwrap()))
        .collect();
    own.sort();
    own
}

/// Requête qui a ces secrets, enregistrés.
fn with_secrets(bench: &Bench, names: &[&str]) -> (Collection, Doc) {
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    for name in names {
        bench.save_own_secret(&doc, name, &format!("sentinelle-{name}"));
    }
    let revision = typed(bench, &doc, &[names]);
    let doc = bench.save(&doc, revision).unwrap();
    (collection, doc)
}

fn with_two_secrets(bench: &Bench) -> (Collection, Doc) {
    with_secrets(bench, &["a", "b"])
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let pairs = pairs.iter();
    pairs
        .map(|(a, b)| ((*a).to_owned(), format!("sentinelle-{b}")))
        .collect()
}

#[test]
fn a_renamed_secret_takes_its_value_along_when_it_is_saved() {
    let bench = Bench::new();
    let (collection, doc) = with_two_secrets(&bench);
    let revision = typed(&bench, &doc, &[&["ab", "b"], &["abc", "b"]]);
    let before = [("a", "a"), ("b", "b")];
    assert_eq!(
        own(&bench, &collection),
        pairs(&before),
        "rien avant d'enregistrer"
    );
    let doc = bench.save(&doc, revision).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("abc", "a"), ("b", "b")]));

    // Échangés, chacun suit sa ligne ; retirée, une ligne ne donne la sienne à personne.
    let revision = typed(&bench, &doc, &[&["x", "b"], &["x", "abc"], &["b", "abc"]]);
    let doc = bench.save(&doc, revision).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("abc", "b"), ("b", "a")]));
    let revision = typed(&bench, &doc, &[&["abc"], &["abc", "neuf"]]);
    bench.save(&doc, revision).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("abc", "b"), ("b", "a")]));
}

/// Requête, ou environnement, dont une variable secrète change de nom : la valeur est encore au coffre sous l'ancien, et c'est elle qui
/// part. Des noms échangés donnent chacun la valeur de sa ligne.
#[test]
fn a_secret_renamed_in_a_draft_is_sent_before_it_is_saved() {
    const LOCAL: &str = "environments/local.yml";
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let headers = "  headers:\n    - name: X-A\n      value: \"{{a}}\"\n    - name: X-B\n      value: \"{{b}}\"\n    \
                   - name: X-Cle\n      value: \"{{neuve}}\"\n";
    let own = "runtime:\n  variables:\n    - name: a\n      secret: true\n    - name: b\n      secret: true\n";
    let text = request("GET", &server.at("/"), headers) + own;
    let environment = "name: local\nvariables:\n  - name: cle\n    secret: true\n";
    let collection = bench.open_with(&[("r.yml", &text), (LOCAL, environment)]);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "r.yml");
    bench.save_own_secret(&doc, "a", "sentinelle-a");
    bench.save_own_secret(&doc, "b", "sentinelle-b");
    bench.fill(&doc, LOCAL, "cle", "sentinelle-cle");

    typed(&bench, &doc, &[&["x", "b"], &["x", "a"], &["b", "a"]]);
    let missing = |doc: &Doc| {
        let shown = bench.preview(doc, Some(LOCAL)).unwrap();
        let missing = shown.missing.into_iter();
        missing.map(|one| one.name).collect::<Vec<_>>()
    };
    assert_eq!(missing(&doc), ["neuve"]);
    let open = bench.doc(&collection, LOCAL);
    bench.edit(&open, |value| {
        value["variables"][0]["name"] = "neuve".into()
    });
    assert_eq!(missing(&doc), [""; 0]);
    bench.send_in(&doc, LOCAL).unwrap();
    let received = server.next().to_lowercase();
    for line in [
        "x-a: sentinelle-b",
        "x-b: sentinelle-a",
        "x-cle: sentinelle-cle",
    ] {
        assert!(
            received.contains(&format!("\r\n{line}\r\n")),
            "{line} : {received}"
        );
    }
    let revealed = |name: &str| bench.shell.secret_reveal(doc.id.clone(), name.to_owned());
    assert_eq!(revealed("a").unwrap(), "sentinelle-b");

    // Oubliée sous son nouveau nom, elle l'est vraiment, et l'autre reste.
    let forgotten =
        (bench.shell).secret_forget(doc.id.clone(), VariableTarget(None), "a".to_owned());
    forgotten.unwrap();
    assert_eq!(missing(&doc), ["a"]);
    assert_eq!(revealed("b").unwrap(), "sentinelle-a");
}

/// Une valeur saisie sous le nouveau nom, avant d'enregistrer, n'est pas remplacée par l'ancienne.
#[test]
fn a_value_typed_under_the_new_name_wins() {
    let bench = Bench::new();
    let (collection, doc) = with_two_secrets(&bench);
    let revision = typed(&bench, &doc, &[&["c", "b"]]);
    bench.save_own_secret(&doc, "c", "sentinelle-neuve");
    bench.save(&doc, revision).unwrap();
    let kept = own(&bench, &collection);
    assert!(kept.contains(&pairs(&[("c", "neuve")])[0]), "{kept:?}");

    // Renommée encore ensuite, c'est cette valeur-là qui la suit, pas la première.
    let doc = bench.shell.doc_read(doc.id).unwrap();
    typed(&bench, &doc, &[&["d", "b"]]);
    bench.save_own_secret(&doc, "d", "sentinelle-dernière");
    let doc = bench.shell.doc_read(doc.id).unwrap();
    let revision = typed(&bench, &doc, &[&["e", "b"]]);
    let shown = bench.shell.secret_reveal(doc.id.clone(), "e".to_owned());
    assert_eq!(shown.unwrap(), "sentinelle-dernière");
    bench.save(&doc, revision).unwrap();
    let kept = own(&bench, &collection);
    assert!(kept.contains(&pairs(&[("e", "dernière")])[0]), "{kept:?}");
}

/// Valeur que ce nom a dans ce brouillon.
fn shown(bench: &Bench, doc: &Doc, name: &str) -> Option<String> {
    let value = bench.shell.secret_reveal(doc.id.clone(), name.to_owned());
    value.ok()
}

/// Noms donnés dans un brouillon aux secrets d'un fichier, puis une valeur saisie pour l'un d'eux ; les secrets avant, et après
/// l'enregistrement ; et le nom qu'avait, dans le fichier, la ligne qui a reçu cette valeur.
type Case<'a> = (
    &'a [&'a str],
    &'a [&'a [&'a str]],
    &'a str,
    &'a [(&'a str, &'a str)],
    Option<&'a str>,
);

/// Noms échangés, qui tournent, repris d'une ligne renommée ou retirée : une valeur saisie avant d'enregistrer ne va qu'à sa ligne, et
/// chaque autre garde la sienne.
const CASES: [Case; 5] = [
    (
        &["a", "b"],
        &[&["x", "b"], &["x", "a"], &["b", "a"]],
        "b",
        &[("a", "b"), ("b", "neuve")],
        Some("a"),
    ),
    (
        &["a", "b", "c"],
        &[
            &["x", "b", "c"],
            &["x", "b", "a"],
            &["x", "c", "a"],
            &["b", "c", "a"],
        ],
        "b",
        &[("a", "c"), ("b", "neuve"), ("c", "b")],
        Some("a"),
    ),
    // La ligne neuve n'est déclarée qu'après, comme le fait la webview.
    (
        &["a", "b"],
        &[&["c", "b"]],
        "a",
        &[("a", "neuve"), ("b", "b"), ("c", "a")],
        None,
    ),
    (
        &["a", "b"],
        &[&["c", "b"], &["c", "b", "a"]],
        "a",
        &[("a", "neuve"), ("b", "b"), ("c", "a")],
        None,
    ),
    (
        &["a", "b"],
        &[&["a"], &["b"]],
        "b",
        &[("b", "neuve")],
        Some("a"),
    ),
];

fn retyped_in_a_draft(bench: &Bench, case: Case) -> (Collection, Doc, u32) {
    let (names, steps, name, wanted, _) = case;
    let (collection, doc) = with_secrets(bench, names);
    typed(bench, &doc, steps);
    bench.save_own_secret(&doc, name, "sentinelle-neuve");
    let doc = bench.shell.doc_read(doc.id).unwrap();
    let last = steps.last().unwrap();
    let declared: Vec<&str> = match last.contains(&name) {
        true => last.to_vec(),
        false => last.iter().copied().chain([name]).collect(),
    };
    // Le nom continue de se taper après, et y revient.
    let mut longer = declared.clone();
    let at = declared.iter().position(|one| *one == name).unwrap();
    longer[at] = "nom plus long";
    let revision = typed(bench, &doc, &[&declared, &longer, &declared]);
    for (name, value) in wanted {
        let value = format!("sentinelle-{value}");
        assert_eq!(shown(bench, &doc, name), Some(value), "{name} de {case:?}");
    }
    (collection, doc, revision)
}

#[test]
fn a_value_typed_in_a_draft_never_takes_the_place_of_another() {
    for case in CASES {
        for is_restarted in [false, true] {
            let mut bench = Bench::new();
            let (collection, doc, revision) = retyped_in_a_draft(&bench, case);
            if is_restarted {
                bench = bench.restarted();
            }
            let doc = bench.save(&doc, revision).unwrap();
            let kept = own(&bench, &collection);
            for (name, value) in pairs(case.3) {
                assert_eq!(shown(&bench, &doc, &name), Some(value.clone()), "{case:?}");
                assert!(kept.contains(&(name, value)), "{case:?}, {kept:?}");
            }
            assert!(
                kept.iter().all(|(name, _)| !name.starts_with('$')),
                "{kept:?}"
            );
        }
    }
}

#[test]
fn a_value_that_reaches_the_vault_after_its_draft_ended_is_not_lost() {
    for (is_saved, wanted) in [(true, "neuve"), (false, "a")] {
        let bench = Bench::new();
        let (collection, doc) = with_secrets(&bench, &["a"]);
        let revision = typed(&bench, &doc, &[&["c"]]);
        let space = bench.shell.space(&collection.id).unwrap();
        let place = (space.lock().docs.get_mut(&doc.id).unwrap()).place_secret("c");
        let place = place.unwrap();
        // Pendant que le coffre écrit, Ctrl+S ou « Abandonner » finit le brouillon.
        let name = match is_saved {
            true => bench.save(&doc, revision).map(|_| "c"),
            false => bench.shell.doc_revert(doc.id.clone()).map(|_| "a"),
        };
        bench.until(|| bench.is_settled());
        let value = Secret::new("sentinelle-neuve");
        let put = (bench.shell).put(&space, "request/Bonjour.yml", &place.0, Some(value));
        let done = (bench.shell).placed(&space, &doc.id, "c", &place, put.map(drop));
        done.unwrap();
        let kept = own(&bench, &collection);
        assert!(
            kept.contains(&(name.unwrap().to_owned(), format!("sentinelle-{wanted}"))),
            "{kept:?}"
        );
        assert!(
            kept.iter().all(|(name, _)| !name.starts_with('$')),
            "{kept:?}"
        );
    }
}

/// Abandonné, fermé sans enregistrer, ou défait par Ctrl+Z, d'un coup ou pas à pas : le coffre a ce qu'il avait.
#[test]
fn a_draft_given_up_leaves_the_vault_as_it_was() {
    for case in CASES {
        let (names, steps, .., origin) = case;
        for way in [
            "abandon",
            "fermeture",
            "retour",
            "retour pas à pas",
            "abandon après un arrêt",
        ] {
            let mut bench = Bench::new();
            let (collection, doc, _) = retyped_in_a_draft(&bench, case);
            if way == "abandon après un arrêt" {
                bench = bench.restarted();
            }
            let doc = bench.shell.doc_read(doc.id).unwrap();
            let back = match way {
                "retour pas à pas" => steps
                    .iter()
                    .rev()
                    .skip(1)
                    .chain([&names])
                    .copied()
                    .collect(),
                _ => vec![names],
            };
            match way {
                "fermeture" => bench.shell.doc_close(doc.id).unwrap(),
                "retour" | "retour pas à pas" => drop(typed(&bench, &doc, &back)),
                _ => drop(bench.shell.doc_revert(doc.id).unwrap()),
            }
            let doc = bench.doc(&collection, "Bonjour.yml");
            assert_eq!(doc.state, DocState::Saved, "{way}");
            // Pas à pas, la ligne qui avait la valeur saisie a retrouvé son nom : cette valeur est à elle.
            let retyped = origin.filter(|_| way == "retour pas à pas");
            let value = |name: &&str| match retyped == Some(*name) {
                true => "neuve".to_owned(),
                false => (*name).to_owned(),
            };
            let wanted: Vec<_> = names.iter().map(|name| (*name, value(name))).collect();
            let wanted: Vec<_> = wanted.iter().map(|(a, b)| (*a, &**b)).collect();
            assert_eq!(own(&bench, &collection), pairs(&wanted), "{way}, {case:?}");
        }
    }
}

/// Retirée, puis déclarée de nouveau sous le même nom, avec une autre valeur : c'est la sienne, sauf si tout le brouillon est
/// abandonné.
#[test]
fn a_secret_removed_then_declared_again_has_its_new_value() {
    let bench = Bench::new();
    let (collection, doc) = with_two_secrets(&bench);
    for (others, value) in [(&["a", "z"][..], "b"), (&["a"], "neuve")] {
        typed(&bench, &doc, &[&["a"], others]);
        bench.save_own_secret(&doc, "b", "sentinelle-neuve");
        let open = bench.shell.doc_read(doc.id.clone()).unwrap();
        let again: Vec<_> = others.iter().copied().chain(["b"]).collect();
        typed(&bench, &open, &[&again]);
        assert_eq!(
            shown(&bench, &doc, "b").as_deref(),
            Some("sentinelle-neuve")
        );
        // Avec « z », le brouillon dit autre chose que le fichier ; sans lui, il ne dit rien de plus.
        let reverted = bench.shell.doc_revert(doc.id.clone()).unwrap();
        assert_eq!(reverted.state, DocState::Saved);
        assert_eq!(own(&bench, &collection), pairs(&[("a", "a"), ("b", value)]));
    }
}

/// Le nom d'une variable retirée garde sa valeur au coffre. Une autre qui le prend n'y trouve pas celle-là, mais la sienne.
#[test]
fn a_secret_that_takes_the_name_of_a_removed_one_keeps_its_own_value() {
    let bench = Bench::new();
    let (collection, doc) = with_two_secrets(&bench);
    typed(&bench, &doc, &[&["a"], &["b"]]);
    assert_eq!(shown(&bench, &doc, "b").as_deref(), Some("sentinelle-a"));
    let doc = bench.shell.doc_read(doc.id).unwrap();
    bench.save(&doc, doc.revision).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("b", "a")]));
}

/// Retirée puis remise par Ctrl+Z, une ligne renommée retrouve la valeur de son ancien nom.
#[test]
fn a_renamed_row_removed_then_restored_still_has_its_value() {
    let bench = Bench::new();
    let (collection, doc) = with_two_secrets(&bench);
    let revision = typed(&bench, &doc, &[&["c", "b"], &["b"], &["c", "b"]]);
    assert_eq!(shown(&bench, &doc, "c").as_deref(), Some("sentinelle-a"));
    bench.save(&doc, revision).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("b", "b"), ("c", "a")]));
}

/// Le fichier a déjà le nom que ce brouillon lui donnait, par un `git pull`, ou parce que l'application est morte juste après l'avoir
/// écrit : la valeur suit aussi.
#[test]
fn a_rename_already_in_the_file_takes_its_value_along() {
    for is_killed in [false, true] {
        let mut bench = Bench::new();
        let (collection, doc) = with_two_secrets(&bench);
        typed(&bench, &doc, &[&["c", "b"]]);
        let file = bench.path("minimale/Bonjour.yml");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("name: a\n"), "{text}");
        let write = || fs::write(&file, text.replace("name: a\n", "name: c\n")).unwrap();
        match is_killed {
            true => bench = bench.restarted_after(write),
            false => write(),
        }
        bench.until(|| bench.shell.doc_read(doc.id.clone()).unwrap().state == DocState::Saved);
        let kept = || bench.secret(&collection, "request/Bonjour.yml", "c");
        bench.until(|| kept().is_some());
        assert_eq!(own(&bench, &collection), pairs(&[("b", "b"), ("c", "a")]));
    }
}

/// Renommée, puis l'application s'arrête ; le coffre est fermé à l'enregistrement : la valeur suit quand il s'ouvre.
#[test]
fn a_rename_survives_a_restart_and_waits_for_the_vault() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let to = VariableTarget(None);
    let refused = bench.shell.variable_save(
        doc.id.clone(),
        to,
        "a".to_owned(),
        "x".to_owned(),
        true,
        None,
    );
    refused.unwrap_err();
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    bench.save_own_secret(&doc, "a", "sentinelle-a");
    let revision = typed(&bench, &doc, &[&["a"]]);
    let doc = bench.save(&doc, revision).unwrap();
    typed(&bench, &doc, &[&["ab"]]);

    let bench = bench.restarted();
    let doc = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!(doc.state, DocState::Draft);
    let revision = typed(&bench, &doc, &[&["abc"]]);
    let doc = bench.save(&doc, revision).unwrap();
    assert_eq!(doc.state, DocState::Saved);
    assert!(!bench.is_settled(), "noté, pas encore fait");
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    assert_eq!(own(&bench, &collection), pairs(&[("abc", "a")]));
}

/// Modifie le texte montré, comme en tapant, et l'enregistre s'il le faut. Rend le document tel qu'il est ensuite.
fn retyped(bench: &Bench, shown: &Doc, (from, to): (&str, &str)) -> Doc {
    let Content::Text { text } = &shown.content else {
        panic!("{:?}", shown.content)
    };
    assert!(text.contains(from), "{text}");
    let text = text.replacen(from, to, 1);
    bench.confide(shown, Content::Text { text });
    bench.shell.doc_read(shown.id.clone()).unwrap()
}

/// Renommée dans le formulaire, elle peut l'être encore dans le texte, ou y reprendre son nom : seul compte ce qui s'enregistre.
#[test]
fn a_secret_renamed_as_text_takes_its_value_along_too() {
    // Ce qui se tape dans le texte, par étapes, puis le nom enregistré.
    let cases: [(&[(&str, &str)], &str); 4] = [
        (&[("name: x", "name: a")], "a"),
        (&[("name: x", "name: xy"), ("name: xy", "name: z")], "z"),
        // Illisible un instant, le texte ne fait rien oublier.
        (&[("name: x", "name: [a"), ("name: [a", "name: a")], "a"),
        (&[("name: x", "name: [z"), ("name: [z", "name: z")], "z"),
    ];
    for (steps, name) in cases {
        for (ends_as_form, is_restarted) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut bench = Bench::new();
            let (collection, doc) = with_two_secrets(&bench);
            typed(&bench, &doc, &[&["x", "b"]]);
            let mut shown = bench.shell.doc_as_text(doc.id.clone()).unwrap();
            for step in steps {
                shown = retyped(&bench, &shown, *step);
            }
            shown = retyped(&bench, &shown, ("8080/", "8080/autre"));
            if ends_as_form {
                shown = bench.shell.doc_as_form(doc.id.clone()).unwrap();
            }
            if is_restarted {
                bench = bench.restarted();
                shown = bench.shell.doc_read(doc.id.clone()).unwrap();
            }
            let saved = bench.save(&shown, shown.revision).unwrap();
            assert_eq!(saved.state, DocState::Saved);
            let mut expected = pairs(&[(name, "a"), ("b", "b")]);
            expected.sort();
            assert_eq!(
                own(&bench, &collection),
                expected,
                "{steps:?}, {ends_as_form}, {is_restarted}"
            );
        }
    }
}

/// Créés, renommés ou dupliqués, à la casse près, sur tous les systèmes : le menu et `extends` ne les connaissent que par leur nom.
#[test]
fn two_environments_never_have_the_same_name() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let id = || collection.id.clone();
    let shell = &bench.shell;
    let create = |name: &str| {
        let made = shell.item_create(id(), path(""), None, NewItem::Environment, name.to_owned());
        made.unwrap().0
    };
    assert_eq!(create("RECETTE"), "environments/RECETTE (2).yml");
    let other = create("Autre");
    let renamed = shell
        .item_rename(id(), path(&other), "recette".to_owned())
        .unwrap();
    assert_eq!(renamed.0, "environments/recette (3).yml");
    let twin = shell
        .item_duplicate(id(), path("environments/Recette.yml"))
        .unwrap();
    assert_eq!(twin.0, "environments/Recette (4).yml");
    // Changer la seule casse du sien n'est pas prendre le nom d'un autre.
    let own = shell
        .item_rename(id(), renamed, "RECETTE (3)".to_owned())
        .unwrap();
    assert_eq!(own.0, "environments/RECETTE (3).yml");

    let space = shell.space(&collection.id).unwrap();
    let shown = space.lock().environments.clone();
    let mut names: Vec<_> = shown.iter().map(|one| one.name.to_lowercase()).collect();
    names.sort();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count);
    for one in shown {
        let text = fs::read_to_string(bench.path("boutique").join(&one.path.0)).unwrap();
        let file: Value = iamapi_core::yaml::parse(&text).unwrap();
        if one.name.to_lowercase().starts_with("recette") {
            assert_eq!(
                file["name"],
                one.name.as_str(),
                "le nom écrit est celui du menu"
            );
        }
    }
}
