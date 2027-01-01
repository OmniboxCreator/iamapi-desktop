use super::super::{Check, Details};
use super::*;
use crate::convert::{Syntax, format};
use std::time::{Duration, SystemTime};

fn check(name: &str, failure: Option<&str>) -> Check {
    Check {
        name: name.into(),
        failure: failure.map(Into::into),
    }
}

/// `http://localhost/<nom>`, 12 ms.
fn entry(name: &str, outcome: Outcome, status: Option<u16>, checks: Vec<Check>) -> Entry {
    Entry {
        path: format!("dossier/{name}.yml"),
        name: name.into(),
        iteration: 0,
        outcome,
        method: "GET".into(),
        address: format!("http://localhost/{name}"),
        status,
        duration: Duration::from_millis(12),
        size: 0,
        checks,
        error: None,
        details: None,
    }
}

fn passed(name: &str) -> Entry {
    entry(
        name,
        Outcome::Passed,
        Some(200),
        vec![check("statut", None)],
    )
}

fn report(entries: Vec<Entry>, stop: Option<Stop>) -> Report {
    let last = entries.iter().map(|one| one.iteration).max();
    Report {
        name: "Boutique".into(),
        environment: None,
        started_at: SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_757_549),
        duration: Duration::from_millis(1_250),
        iterations: last.unwrap_or_default() + 1,
        entries,
        unlisted: 0,
        stop,
    }
}

/// Tout ce qu'un bilan peut montrer, en deux itérations.
fn sample() -> Report {
    let details = |body: Option<&str>| {
        let header = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        Some(Details {
            sent_headers: vec![
                header("Accept", "*/*"),
                header("Authorization", "Bearer •••"),
            ],
            sent_body: Some("{\n  \"titre\": \"Dune\"\n}".into()),
            headers: vec![header("Content-Type", "application/json")],
            body: body.map(Into::into),
            is_cut: body.is_none(),
        })
    };
    let failure = "expected 500 to equal 201\n\n- 500\n+ 201";
    let first = [
        Entry {
            method: "POST".into(),
            ..passed("Se connecter")
        },
        Entry {
            method: "PUT".into(),
            size: 17,
            details: details(Some("{\"message\":\"non\"}")),
            ..entry(
                "Modifier",
                Outcome::Failed,
                Some(500),
                vec![
                    check("res.status eq 201", Some(failure)),
                    check("un corps", None),
                ],
            )
        },
        Entry {
            method: "DELETE".into(),
            address: "http://127.0.0.1:9/".into(),
            error: Some("Le serveur 127.0.0.1:9 refuse la connexion.".into()),
            ..entry("Supprimer", Outcome::Failed, None, vec![])
        },
        Entry {
            size: 4096,
            details: details(None),
            ..entry("Perdue", Outcome::Passed, Some(404), vec![])
        },
        entry("Sautée", Outcome::Skipped, None, vec![]),
    ];
    let second = first.iter().map(|one| Entry {
        iteration: 1,
        ..match one.name.as_str() {
            "Se connecter" => one.clone(),
            name => entry(name, Outcome::NotRun, None, vec![]),
        }
    });
    Report {
        environment: Some("Recette".into()),
        ..report(first.iter().cloned().chain(second).collect(), None)
    }
}

/// Un document XML bien formé, d'après `convert`, écrit par un autre.
fn is_well_formed(xml: &str) -> bool {
    format(xml, Syntax::Xml).is_ok()
}

/// Valeur de cet attribut du premier élément qui commence ainsi.
fn read<'a>(xml: &'a str, element: &str, attribute: &str) -> &'a str {
    let (_, rest) = xml.split_once(&format!("<{element} ")).unwrap();
    let (_, rest) = rest.split_once(&format!("{attribute}=\"")).unwrap();
    rest.split_once('"').unwrap().0
}

#[test]
fn the_json_says_first_whether_the_series_passed() {
    let report = report(
        vec![entry("a", Outcome::Passed, Some(404), vec![])],
        Some(Stop::Cancelled),
    );
    let read: serde_json::Value = serde_json::from_str(&json(&report).unwrap()).unwrap();
    assert_eq!(
        read,
        serde_json::json!({
            "success": false, "passed": 1, "failed": 0, "skipped": 0, "notRun": 0, "unchecked": 1,
            "name": "Boutique", "environment": null, "startedAt": 1_798_757_549_000_u64, "duration": 1250, "iterations": 1, "unlisted": 0,
            "entries": [{
                "path": "dossier/a.yml", "name": "a", "iteration": 0, "outcome": "passed", "method": "GET",
                "address": "http://localhost/a", "status": 404, "duration": 12, "size": 0, "checks": [], "error": null
            }],
            "stop": { "reason": "cancelled" }
        })
    );
}

#[test]
fn a_junit_file_has_a_suite_per_iteration_and_a_case_per_check() {
    let xml = junit(&sample(), Lang::En);
    let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="Boutique" tests="11" failures="1" errors="1" time="1.250">
<testsuite name="Boutique #1" tests="6" failures="1" errors="1" skipped="1" time="0.060" timestamp="2026-12-31T22:52:29">
<properties><property name="environment" value="Recette"/></properties>
<testcase classname="dossier.Se connecter" name="statut" time="0.012"><system-out>POST http://localhost/Se connecter
HTTP 200, 12 ms</system-out></testcase>
<testcase classname="dossier.Modifier" name="res.status eq 201" time="0.012"><failure message="expected 500 to equal 201&#10;&#10;- 500&#10;+ 201">expected 500 to equal 201

- 500
+ 201</failure><system-out>PUT http://localhost/Modifier
HTTP 500, 12 ms

&gt; Accept: */*
&gt; Authorization: Bearer •••

{
  &quot;titre&quot;: &quot;Dune&quot;
}

&lt; Content-Type: application/json

{&quot;message&quot;:&quot;non&quot;}</system-out></testcase>
<testcase classname="dossier.Modifier" name="un corps" time="0.000"></testcase>
<testcase classname="dossier.Supprimer" name="Supprimer" time="0.012"><error message="Le serveur 127.0.0.1:9 refuse la connexion.">"#;
    assert!(xml.starts_with(expected), "{xml}");
    let skipped = r#"<testcase classname="dossier.Sautée" name="Sautée" time="0.012"><skipped message="Skipped by one of its scripts.">"#;
    assert!(xml.contains(skipped), "{xml}");
    assert!(xml.contains("HTTP 404, 12 ms\nNo test checks this status."));
    assert!(xml.contains(
        r#"<testsuite name="Boutique #2" tests="5" failures="0" errors="0" skipped="4""#
    ));
    assert!(is_well_formed(&xml));
}

/// Les cas de `a_series_passes_only_if_something_played_and_nothing_failed`, et le nombre de problèmes attendu.
fn endings() -> Vec<(Vec<Entry>, Option<Stop>, usize)> {
    let failed = |checks, error: Option<&str>| Entry {
        error: error.map(Into::into),
        ..entry("f", Outcome::Failed, Some(200), checks)
    };
    let good = || check("t", None);
    let bad = || check("t", Some("x"));
    let skipped = || entry("s", Outcome::Skipped, None, vec![]);
    let not_run = || Entry {
        error: Some("Abandonnée en route.".into()),
        ..entry("n", Outcome::NotRun, None, vec![])
    };
    let refused = || Some(Stop::Refused("Étape inconnue".into()));
    vec![
        (vec![passed("a")], None, 0),
        (vec![passed("a"), skipped()], None, 0),
        (vec![passed("a"), not_run()], Some(Stop::Script), 0),
        (vec![], None, 1),
        (vec![skipped()], None, 1),
        (vec![skipped(), not_run()], Some(Stop::Script), 1),
        (vec![passed("a"), not_run()], Some(Stop::Cancelled), 1),
        (vec![passed("a")], refused(), 1),
        (vec![failed(vec![bad()], None)], refused(), 2),
        // Un seul problème, le sien : l'arrêt au premier échec n'en est pas un autre.
        (vec![failed(vec![bad()], None)], Some(Stop::Bail), 1),
        (vec![failed(vec![], Some("panne"))], None, 1),
        (vec![failed(vec![], None)], None, 1),
        // Le script de tests s'arrête après un test réussi.
        (vec![failed(vec![good()], Some("panne"))], None, 1),
        (vec![failed(vec![good()], None)], None, 1),
        (vec![failed(vec![bad()], Some("panne"))], None, 2),
    ]
}

/// Un outil d'intégration continue ne lit que ceci.
#[test]
fn a_junit_file_has_a_problem_exactly_when_the_series_did_not_pass() {
    for (at, (entries, stop, problems)) in endings().into_iter().enumerate() {
        let report = report(entries, stop);
        let xml = junit(&report, Lang::Fr);
        let found = xml.matches("<failure ").count() + xml.matches("<error ").count();
        assert_eq!(found, problems, "cas {at} : {xml}");
        assert_eq!(found == 0, report.has_passed(), "cas {at}");
        let told = |name| read(&xml, "testsuites", name).parse::<usize>().unwrap();
        assert_eq!(told("failures") + told("errors"), problems, "cas {at}");
        assert_eq!(told("tests"), xml.matches("<testcase ").count(), "cas {at}");
        assert!(is_well_formed(&xml), "cas {at}");
        let cut = report.count(Outcome::NotRun);
        let told = xml.matches("<skipped message=\"Abandonnée en route.\">");
        assert_eq!(told.count(), cut, "cas {at} : {xml}");
        let suites = xml.split("<testsuite ").skip(1);
        let suites: Vec<_> = suites.map(|suite| suite.split('"').nth(1)).collect();
        let names: std::collections::BTreeSet<_> = suites.iter().collect();
        assert_eq!(names.len(), suites.len(), "cas {at} : {suites:?}");
        if matches!(report.stop, Some(Stop::Refused(_))) {
            assert!(xml.contains("message=\"Étape inconnue\""), "{xml}");
        }
    }
}

/// Au-delà de ce qu'un bilan liste, les pas jouées se comptent encore.
#[test]
fn requests_too_many_to_be_listed_are_still_told() {
    let cut = Report {
        unlisted: 7,
        ..report(
            vec![entry("a", Outcome::Failed, None, vec![])],
            Some(Stop::Bail),
        )
    };
    let told = say_with(Lang::Fr, "report.unlisted", [("count", 7)]);
    assert!(told.contains('7'), "{told}");
    let json: serde_json::Value = serde_json::from_str(&json(&cut).unwrap()).unwrap();
    assert_eq!(json["notRun"], 7);
    assert!(html(&cut, Lang::Fr).contains(&escaped(&told)));
    let junit = junit(&cut, Lang::Fr);
    assert!(is_well_formed(&junit) && junit.contains(&format!(">{}</skipped>", escaped(&told))));
    assert!(!super::junit(&report(vec![passed("a")], None), Lang::Fr).contains("<skipped"));
}

/// GitLab n'en garderait qu'un, Azure DevOps aucun.
#[test]
fn every_junit_case_has_a_name_of_its_own() {
    let entry = |checks: &[&str]| {
        let checks = checks.iter().map(|name| check(name, None));
        entry("a", Outcome::Passed, Some(200), checks.collect())
    };
    let names = [&["t", "t", "t (2)"][..], &["t", " "], &[]];
    let xml = junit(&report(names.map(entry).into(), None), Lang::Fr);
    let cases = xml.split("<testcase ").skip(1);
    let names: Vec<_> = cases.map(|case| case.split('"').nth(3).unwrap()).collect();
    assert_eq!(names, ["t", "t (2)", "t (2) (2)", "t (3)", "a", "a (2)"]);
}

/// `text` dans chacun des 16 textes d'un bilan, après leur rang.
fn filled(text: &str) -> Report {
    let text = |rank: usize| format!("champ{rank:02}{text}");
    let entry = |outcome| Entry {
        path: text(1),
        name: text(2),
        method: text(3),
        address: text(4),
        checks: vec![check(&text(5), Some(&text(6)))],
        error: Some(text(7)),
        details: Some(Details {
            sent_headers: vec![(text(8), text(9))],
            sent_body: Some(text(10)),
            headers: vec![(text(11), text(12))],
            body: Some(text(13)),
            is_cut: true,
        }),
        ..entry("a", outcome, Some(200), vec![])
    };
    Report {
        name: text(14),
        environment: Some(text(15)),
        ..report(
            vec![entry(Outcome::Failed), entry(Outcome::Skipped)],
            Some(Stop::Refused(text(16))),
        )
    }
}

/// Chaque page doit être celle d'un texte ordinaire, où ce texte serait remplacé par la valeur hostile échappée : elle n'a donc rien pu y
/// changer d'autre.
#[test]
fn no_text_of_a_request_or_a_response_becomes_markup() {
    let hostile = "</title></style></pre>]]>\"' onload=x><script>alert(1)</script><!--&lt;\0\u{1b}[2J\u{ffff}";
    let safe = "&lt;/title&gt;&lt;/style&gt;&lt;/pre&gt;]]&gt;&quot;&#39; onload=x&gt;&lt;script&gt;alert(1)&lt;/script&gt;&lt;!--&amp;lt;[2J";
    assert_eq!(escaped(hostile), safe);
    // JUnit change les « / » d'un chemin en points.
    let flat = |text: &str| text.replace('/', "");
    for (write, hostile, safe) in [
        (
            html as fn(&Report, Lang) -> String,
            hostile.to_owned(),
            safe.to_owned(),
        ),
        (junit, flat(hostile), flat(safe)),
    ] {
        let page = write(&filled(&hostile), Lang::Fr);
        let ordinary = write(&filled("ZZZ"), Lang::Fr);
        assert!(page == ordinary.replace("ZZZ", &safe), "{page}");
        for rank in 1..=16 {
            let field = format!("champ{rank:02}ZZZ");
            assert!(ordinary.contains(&field), "{field} absent : {ordinary}");
        }
    }
    assert!(is_well_formed(&junit(&filled(hostile), Lang::Fr)));
}

#[test]
fn the_page_needs_nothing_from_outside() {
    let page = html(&sample(), Lang::Fr);
    let forbidden = ["default-src 'none'; style-src 'unsafe-inline'"];
    assert!(forbidden.iter().all(|policy| page.contains(policy)));
    for outside in [
        "<script", "<link", "<img", "url(", "@import", "src=", "href=",
    ] {
        let own = page.replace(forbidden[0], "");
        assert!(!own.contains(outside), "{outside}");
    }
}

#[test]
fn the_page_opens_what_failed_or_was_not_checked() {
    let page = html(&sample(), Lang::Fr);
    let is_open = |name: &str| {
        let (before, _) = page
            .split_once(&format!("<bdi class=\"name\">{name}</bdi>"))
            .unwrap();
        let (_, tag) = before.rsplit_once("<details ").unwrap();
        tag.split_once('>').unwrap().0.ends_with(" open")
    };
    let names = ["Se connecter", "Modifier", "Supprimer", "Perdue", "Sautée"];
    assert_eq!(names.map(is_open), [false, true, true, true, false]);
    assert!(page.contains(
        "<details class=\"iteration failed\" open>\n<summary><h2>Itération 1</h2> <span>2/5</span>"
    ));
    assert!(
        page.contains(
            "<details class=\"iteration\">\n<summary><h2>Itération 2</h2> <span>1/5</span>"
        )
    );
    assert!(page.contains("qu’aucun test ne vérifie\u{a0}: 1."));
    assert!(page.contains("<html lang=\"fr\">") && page.contains("Série en échec"));
    let page = html(&sample(), Lang::En);
    assert!(page.contains("<html lang=\"en\">") && page.contains("Run failed"));
}

#[test]
fn the_filter_shows_only_when_it_would_hide_something() {
    let failed = || entry("f", Outcome::Failed, None, vec![]);
    for (entries, expected) in [
        (vec![passed("a")], false),
        (vec![failed()], false),
        (vec![passed("a"), failed()], true),
    ] {
        let page = html(&report(entries, None), Lang::Fr);
        assert_eq!(
            page.contains("<input type=\"checkbox\" id=\"only\">"),
            expected
        );
    }
}

#[test]
fn a_duration_reads_in_its_usual_unit() {
    for (millis, fr, en) in [
        (0, "0 ms", "0 ms"),
        (999, "999 ms", "999 ms"),
        (1_000, "1,0 s", "1.0 s"),
        (59_949, "59,9 s", "59.9 s"),
        (59_950, "1 min 00 s", "1 min 00 s"),
        (3_725_000, "62 min 05 s", "62 min 05 s"),
    ] {
        let shown = |lang| html::span(Duration::from_millis(millis), lang).replace('\u{a0}', " ");
        assert_eq!(
            (shown(Lang::Fr).as_str(), shown(Lang::En).as_str()),
            (fr, en)
        );
    }
}

/// Des réponses trop nombreuses pour être toutes jointes : le rapport dit lesquelles manquent, sans prétendre que ce n'était pas du texte.
#[test]
fn details_that_were_not_kept_are_told() {
    let entry = Entry {
        size: 3,
        details: Some(Details::unkept()),
        ..passed("Lire")
    };
    let done = report(vec![entry], None);
    for text in [html(&done, Lang::Fr), junit(&done, Lang::Fr)] {
        assert!(text.contains("Ses en-têtes et ses corps n’ont pas été gardés."));
        assert!(!text.contains("pas du texte") && !text.contains("Corps trop long"));
    }
}

/// Un texte manquant montrerait sa clé, un texte en trop ne se verrait pas.
#[test]
fn every_text_of_the_reports_exists_and_serves() {
    let sources = [
        include_str!("../report.rs"),
        include_str!("html.rs"),
        include_str!("junit.rs"),
    ]
    .concat();
    let keys = sources.split('"').filter(|word| {
        let name = word.strip_prefix("report.");
        name.is_some_and(|name| {
            name.chars()
                .all(|one| one.is_ascii_lowercase() || one == '_')
        })
    });
    let used: std::collections::BTreeSet<_> = keys.collect();
    let catalog = include_str!("../../../../locales/fr.json");
    let catalog: BTreeMap<String, String> = serde_json::from_str(catalog).unwrap();
    let written = catalog.keys().map(String::as_str);
    let written: std::collections::BTreeSet<_> =
        written.filter(|key| key.starts_with("report.")).collect();
    assert_eq!(used, written);
}

/// `IAMAPI_ECRIRE=<dossier> cargo test -p iamapi-core writes_the_reports -- --ignored`
#[test]
#[ignore = "écrit les trois rapports, à regarder"]
fn writes_the_reports() {
    let folder = std::env::var("IAMAPI_ECRIRE").unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let stop = Stop::Refused("Étape introuvable : « Payer ».".into());
    let refused = report(vec![passed("Se connecter")], Some(stop));
    let report = sample();
    for (name, text) in [
        ("rapport.json", json(&report).unwrap()),
        ("rapport.xml", junit(&report, Lang::Fr)),
        ("rapport.html", html(&report, Lang::Fr)),
        ("rapport-en.html", html(&report, Lang::En)),
        ("refus.xml", junit(&refused, Lang::Fr)),
        ("refus.html", html(&refused, Lang::Fr)),
    ] {
        std::fs::write(format!("{folder}/{name}"), text).unwrap();
    }
}
