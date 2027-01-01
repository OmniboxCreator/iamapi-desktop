//! Un script qui échoue dit d'où : son niveau, toute la pile, et les lignes autour de l'erreur.

use super::*;

#[test]
fn a_failure_tells_its_level_and_every_call() {
    let server = Server::new(|_| json("{}"));
    let bench = Bench::new();
    let code = "function nom(corps) {\n  return corps.absent.nom\n}\nfunction lire() {\n  return nom({})\n}\ntest('nom', () => lire())\nlire()";
    let indented = |spaces: &str| code.replace('\n', &format!("\n{spaces}"));
    let folder = format!(
        "info:\n  name: Clients\n  type: folder\nrequest:\n  auth: inherit\n  scripts:\n    - type: after-response\n      code: |-\n        {}\n",
        indented("        ")
    );
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        ("Clients/folder.yml", &folder),
        ("Clients/r.yml", &request("GET", &server.at("/"), "")),
    ]);
    trust(&bench, &collection);
    let exchange = play(&bench, &collection, "Clients/r.yml").unwrap();
    // Le test, puis le script lui-même.
    assert_eq!(exchange.checks.len(), 2);
    for check in &exchange.checks {
        let shown = check.failure.as_deref().unwrap();
        let lines: Vec<_> = shown.lines().map(str::trim).collect();
        assert!(lines[0].starts_with("TypeError"), "{shown}");
        assert_eq!(lines[1], bench.shell.say("ui.scripts.of_folder"), "{shown}");
        let calls: Vec<_> = lines
            .iter()
            .filter_map(|line| line.strip_prefix("Clients/folder.yml:"))
            .map(|place| place.split(':').next().unwrap())
            .collect();
        assert_eq!(calls[..2], ["2", "5"], "{shown}");
        assert!(calls.len() > 2, "{shown}");
        assert!(shown.contains("2 |   return corps.absent.nom"), "{shown}");
    }
}

/// Une vérification sans code n'a pas de script à montrer.
#[test]
fn a_failed_assertion_shows_no_call() {
    let server = Server::new(|_| json("{}"));
    let bench = Bench::new();
    let file = request("GET", &server.at("/"), "")
        + "runtime:\n  assertions:\n    - expression: res.status\n      operator: eq\n      value: '500'\n";
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    trust(&bench, &collection);
    let exchange = play(&bench, &collection, "r.yml").unwrap();
    let shown = exchange.checks[0].failure.as_deref().unwrap();
    assert_eq!(shown.lines().count(), 1, "{shown}");
}
