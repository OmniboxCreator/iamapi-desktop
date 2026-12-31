//! Les vérifications sans code rendent le verdict de Bruno 4.4.0, relevé dans `fixtures/scripts/releve-assertions.json`, sauf là où le
//! nôtre est meilleur : le cas dit alors pourquoi.

use super::*;
use std::fmt::Write as _;

/// Expression, opérateur, valeur écrite, et pourquoi le verdict diffère s'il le doit.
#[derive(serde::Deserialize)]
struct Case(
    String,
    String,
    Option<String>,
    #[serde(default)] Option<String>,
);

#[derive(serde::Deserialize)]
struct Cases {
    corps: serde_json::Value,
    cas: Vec<Case>,
}

#[test]
fn assertions_reach_the_verdict_of_bruno_or_say_why_not() {
    let cases = include_str!("../../../fixtures/scripts/assertions.json");
    let cases: Cases = serde_json::from_str(cases).unwrap();
    let verdicts = include_str!("../../../fixtures/scripts/releve-assertions.json");
    let verdicts: Vec<Option<String>> = serde_json::from_str(verdicts).unwrap();
    assert_eq!(cases.cas.len(), verdicts.len());

    let body = cases.corps.to_string();
    let (port, _) = serve(reply("Content-Type: application/json\r\n", body.as_bytes()));
    let bench = Bench::new();
    let mut runtime = String::from("runtime:\n  assertions:\n");
    for (rank, Case(expression, operator, value, _)) in cases.cas.iter().enumerate() {
        let quoted = |text: &str| serde_json::to_string(text).unwrap();
        let (expression, value) = (quoted(expression), value.as_deref().map(quoted));
        let value = value
            .map(|value| format!(", value: {value}"))
            .unwrap_or_default();
        writeln!(runtime, "    - {{expression: {expression}, operator: {operator}{value}, description: 'cas {rank}.'}}").unwrap();
    }
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        &runtime,
    );
    let shown = bench.run(&["r.yml", "--scripts", "--var", "cinq=5", "--var", "nom=Ada"]);

    let mut wrong = Vec::new();
    for (rank, (case, bruno)) in cases.cas.iter().zip(&verdicts).enumerate() {
        let passes = shown.errors.contains(&format!("✓ cas {rank}."));
        assert_ne!(
            passes,
            shown.errors.contains(&format!("✗ cas {rank}.")),
            "{}",
            shown.errors
        );
        if (passes == bruno.is_none()) == case.3.is_some() {
            let Case(expression, operator, value, _) = case;
            wrong.push(format!(
                "{expression} {operator} {value:?} : {passes}, Bruno : {bruno:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
