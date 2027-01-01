//! Ce qu'il y a à jouer : la liste que montre l'écran, et ce qui joue vraiment, brouillons compris.

use super::*;
use iamapi_core::error::{Code, Error};

/// Chemin, méthode, étiquettes ; `t` : des tests, `s` : des scripts, `!` : illisible.
fn line(one: &SeriesItem) -> String {
    let marks = [
        (one.tested, 't'),
        (one.scripted, 's'),
        (one.failure.is_some(), '!'),
    ];
    let marks: String = marks
        .iter()
        .filter(|(is_it, _)| *is_it)
        .map(|(_, mark)| mark)
        .collect();
    format!(
        "{} {} [{}] {marks}",
        one.path.0,
        one.method,
        one.tags.join(" ")
    )
}

/// Sans qu'aucun onglet ne montre les requêtes : étiquettes des dossiers, tests, scripts hérités, fichier illisible.
#[test]
fn the_list_tells_what_the_files_say_in_the_order_of_the_tree() {
    let bench = Bench::new();
    let tagged = "info:\n  name: api\n  type: folder\n  seq: 1\n  tags: [interne]\nrequest:\n  auth: inherit\n";
    let scripted = "info:\n  name: sous\n  type: folder\n  seq: 1\nrequest:\n  scripts:\n    - type: before-request\n      code: 'let a = 1'\n";
    let own = step(1, "GET", "http://a.test/", "");
    let own = own.replace("  seq: 1\n", "  seq: 1\n  tags: [lent, interne]\n");
    let checked = "runtime:\n  assertions:\n    - expression: res.status\n      operator: eq\n      value: '200'\n";
    let off = script("tests", "test('a', () => {})");
    let off = off.replace("      code:", "      disabled: true\n      code:");
    let files = [
        ("api/folder.yml", tagged),
        ("api/sous/folder.yml", scripted),
        ("api/sous/a.yml", &own),
        ("api/b.yml", &step(2, "POST", "http://a.test/", checked)),
        ("api/c.yml", &step(3, "GET", "http://a.test/", &off)),
        ("casse.yml", "info: [\n"),
    ];
    let collection = bench.open_with(&files);
    let lines = |folder: &str| -> Vec<String> {
        let doc = bench.doc(&collection, folder);
        series(&bench, &doc).iter().map(line).collect()
    };
    let expected = [
        "api/sous/a.yml GET [lent interne] s",
        "api/b.yml POST [interne] ts",
        "api/c.yml GET [interne] ",
        "casse.yml  [] !",
    ];
    assert_eq!(lines(""), expected);
    assert_eq!(lines("api/sous"), expected[..1]);
    let request = bench.doc(&collection, "api/b.yml");
    let refused = bench.shell.series_items(request.id).unwrap_err();
    assert_eq!(refused.code, "ui.internal");
}

/// Une page ou un script seuls ne s'envoient pas : la liste les nomme à part, et la série joue sans eux.
#[test]
fn what_cannot_be_sent_is_named_apart() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let page = "info:\n  name: Page\n  type: app\n  seq: 1\ncode: <p>vu</p>\n";
    let files = [
        ("api/page.yml", page),
        ("api/r.yml", &step(2, "GET", &server.at("/"), "")),
        ("commun.yml", "type: script\nscript: x()\n"),
    ];
    let collection = bench.open_with(&files);
    let content = |folder: &str| {
        let doc = bench.doc(&collection, folder);
        let SeriesContent { items, aside } = bench.shell.series_items(doc.id).unwrap();
        (
            items.len(),
            aside.into_iter().map(|path| path.0).collect::<Vec<_>>(),
        )
    };
    let both = ["api/page.yml", "commun.yml"].map(str::to_owned).to_vec();
    assert_eq!(content(""), (1, both.clone()));
    assert_eq!(content("api"), (1, both[..1].to_vec()));
    let doc = bench.doc(&collection, "");
    let summary = run(&bench, &doc, order(&bench, &doc));
    assert!(summary.success && summary.passed == 1);
}

/// Ce que l'onglet montre joue, pas le fichier, et de même pour un parent.
#[test]
fn drafts_play() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/fichier"), "")),
        ("c.yml", &step(2, "GET", &server.at("/{{chemin}}"), "")),
    ];
    let collection = bench.open_with(&files);
    let [root, draft] = ["", "a.yml"].map(|name| bench.doc(&collection, name));
    bench.edit(&root, |value| {
        let variable = serde_json::json!({ "name": "chemin", "value": "herite" });
        value["request"]["variables"] = vec![variable].into();
    });
    let url = server.at("/brouillon");
    bench.edit(&draft, |value| value["http"]["url"] = url.into());
    assert!(run(&bench, &root, order(&bench, &root)).success);
    assert!(server.next().starts_with("GET /brouillon "));
    assert!(server.next().starts_with("GET /herite "));
}

/// Illisible, retirée du disque, ou de l'arbre depuis que l'écran l'a lu : chacune échoue à son tour, et la série continue.
#[test]
fn what_cannot_be_read_fails_in_its_turn() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let files = [
        ("a.yml", "info: [\n"),
        ("b.yml", &*step(1, "GET", &server.at("/b"), "")),
        ("c.yml", &step(2, "GET", &server.at("/c"), "")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    let mut order = order(&bench, &doc);
    order.items.sort();
    order.items.push(path("partie.yml"));
    bench.unwatch(&collection);
    fs::remove_file(bench.path("essai/b.yml")).unwrap();
    bench.forget_events();
    let summary = run(&bench, &doc, order);
    let heard = entries(&bench);
    let shown = told(&heard);
    assert_eq!(shown, ["a Failed", "b Failed", "c", "partie Failed"]);
    assert_eq!((&*heard[3].name, &*heard[3].method), ("partie", ""));
    assert_eq!((summary.failed, summary.success), (3, false));
    for entry in [&heard[0], &heard[1], &heard[3]] {
        let error = entry.error.clone().unwrap();
        assert!(!error.is_empty() && !error.contains("ui."), "{error}");
        assert_eq!((entry.status, &*entry.address), (None, ""));
    }
    assert!(server.next().starts_with("GET /c ") && server.got_nothing());
}

/// Sans l'accord des scripts, ni scripts ni tests : les requêtes partent, et un statut en échec reste à signaler.
#[test]
fn without_the_agreement_neither_scripts_nor_tests_play() {
    let server =
        Server::new(|_| Reply::Whole("HTTP/1.1 404 X\r\nContent-Length: 0\r\n\r\n".to_owned()));
    let bench = Bench::new();
    let code = script(
        "tests",
        "test('200', () => expect(res.status).to.equal(200))",
    );
    let collection = bench.open_with(&[("r.yml", &step(1, "GET", &server.at("/"), &code))]);
    let doc = bench.doc(&collection, "");
    let summary = run(&bench, &doc, order(&bench, &doc));
    assert_eq!(
        (summary.passed, summary.unchecked, summary.success),
        (1, 1, true)
    );
    let strict = SeriesOrder {
        fail_on_status: true,
        ..order(&bench, &doc)
    };
    bench.forget_events();
    assert_eq!(run(&bench, &doc, strict).failed, 1);
    let heard = entries(&bench);
    let why = Error::new(Code::SeriesStatus, [("status", "404".to_owned())]);
    let why = bench.shell.text_of(&why.into());
    assert_eq!((heard[0].status, &heard[0].error), (Some(404), &Some(why)));

    // L'écran montrait un accord que Rust n'a pas, ou l'inverse.
    let wrong = SeriesOrder {
        scripts: true,
        ..order(&bench, &doc)
    };
    assert_eq!(
        start(&bench, &doc, None, id(), wrong).unwrap_err().code,
        "ui.doc_stale"
    );
    trust(&bench, &collection);
    bench.forget_events();
    assert_eq!(run(&bench, &doc, order(&bench, &doc)).failed, 1);
    assert!(entries(&bench)[0].checks[0].failure.is_some());
}

/// Un script qui s'arrête n'est pas un test : il se lit dans l'erreur, et son journal reste.
#[test]
fn a_broken_script_is_an_error_and_not_a_test() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let broken = "console.log('avant'); test('vu', () => {}); throw Error('coupé')";
    let files = [
        (
            "a.yml",
            &*step(1, "GET", &server.at("/"), &script("before-request", broken)),
        ),
        (
            "b.yml",
            &step(2, "GET", &server.at("/"), &script("after-response", broken)),
        ),
        ("c.yml", &step(3, "GET", "http://127.0.0.1:1/seul", "")),
    ];
    let collection = bench.open_with(&files);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    run(&bench, &doc, order(&bench, &doc));
    let heard = entries(&bench);
    for entry in &heard[..2] {
        assert_eq!(entry.outcome, SeriesOutcome::Failed);
        let names: Vec<_> = entry.checks.iter().map(|check| &*check.name).collect();
        assert_eq!(names, ["vu"]);
        assert!(entry.error.as_ref().unwrap().contains("coupé"), "{entry:?}");
        assert_eq!(entry.journal[0].text, "avant");
    }
    assert_eq!([heard[0].status, heard[1].status], [None, Some(200)]);
    // Personne n'a répondu, mais elle est partie : son adresse le dit.
    assert_eq!(heard[2].address, "http://127.0.0.1:1/seul");
    assert!(
        heard[2].error.as_ref().unwrap().contains("127.0.0.1"),
        "{:?}",
        heard[2]
    );
    let server_seen = server.next();
    assert!(server_seen.starts_with("GET / ") && server.got_nothing());
}
