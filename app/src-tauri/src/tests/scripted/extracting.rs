//! Valeurs gardées sans script : ce que l'écran écrit, joué, puis employé par la requête suivante.

use super::*;

#[test]
fn a_kept_value_serves_the_next_request() {
    let server = Server::new(|_| json(r#"{"token":"recu-42","rows":[{"id":7}]}"#));
    let bench = Bench::new();
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        ("login.yml", &request("GET", &server.at("/login"), "")),
        (
            "suite.yml",
            &request("GET", &server.at("/{{premier}}?t={{recu}}"), ""),
        ),
    ]);
    trust(&bench, &collection);
    let keep = |expression: &str, name: &str, scope: &str| {
        serde_json::json!({
            "type": "set-variable",
            "phase": "after-response",
            "selector": { "expression": expression, "method": "jsonq" },
            "variable": { "name": name, "scope": scope },
        })
    };
    let login = bench.doc(&collection, "login.yml");
    bench.edit(&login, |value| {
        value["runtime"]["actions"] = serde_json::json!([
            keep("res.body.token", "recu", "collection"),
            keep("res.body.rows[0].id", "premier", "runtime"),
        ]);
    });
    play(&bench, &collection, "login.yml").unwrap();
    server.next();
    play(&bench, &collection, "suite.yml").unwrap();
    let received = server.next();
    assert!(received.starts_with("GET /7?t=recu-42 "), "{received}");
    // En mémoire seulement.
    let written = std::fs::read_to_string(bench.path("essai/opencollection.yml")).unwrap();
    assert_eq!(written, MANIFEST);
}
