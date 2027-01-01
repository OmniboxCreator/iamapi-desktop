//! Les fichiers de rapport, et ce qu'ils ne doivent pas dire.

use super::*;

/// Les trois disent la même chose, et un ancien contenu plus long n'y laisse rien.
#[test]
fn several_reports_are_written_together() {
    let bench = corpus_bench();
    for name in ["r.json", "r.xml", "r.html"] {
        bench.write(name, &"ancien ".repeat(20_000));
    }
    let args = [
        "Échecs/Test.yml",
        "Échecs/Introuvable.yml",
        "--env",
        "Essai",
        "--scripts",
        "--reporter-json",
        "r.json",
        "--reporter-junit",
        "r.xml",
        "--reporter-html",
        "r.html",
    ];
    let shown = bench.run(&args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let json: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
    assert_eq!(json["failed"], 1);
    assert!(json["entries"][0].get("details").is_none());
    let (junit, html) = (bench.read("r.xml"), bench.read("r.html"));
    assert!(junit.contains("failures=\"1\"") && junit.ends_with("</testsuites>\n"));
    assert!(html.contains("répond 201") && html.trim_end().ends_with("</html>"));
    for report in [&junit, &html] {
        assert!(!report.contains("ancien") && !report.contains("User-Agent"));
    }
}

/// Un secret que le serveur répète, tel quel et encodé, n'est ni à l'écran, ni dans un rapport, même détaillé.
#[test]
fn no_secret_is_in_any_report() {
    let (port, _) = serve(echo);
    let bench = Bench::with_secret(SENTINEL);
    let rest = "  auth:\n    type: bearer\n    token: \"{{s}}\"\n  headers:\n    - name: X-Cle\n      value: a{{s}}b\n  \
                body:\n    type: json\n    data: '{\"a\": \"{{s}}\"}'\n";
    let code = "test('dit ' + bru.getCollectionVar('s') + res.getHeader('set-cookie') + req.getHeader('Authorization'), () => { throw new Error(bru.getCollectionVar('s')) }); \
                console.log(bru.getCollectionVar('s'), res.getBody())";
    // Le cookie que le serveur va rendre : rien ne dit encore qu'il en est un.
    let before = "test('annonce S3nt-recu', () => {})";
    let before = format!("    - type: before-request\n      code: {before:?}\n");
    let rest = format!("{rest}{}{before}", script("tests", code));
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}?q={{{{s}}}}");
    bench.request("r.yml", "POST", &url, &rest);
    let host = format!("http://127.0.0.1:{port}");
    let args = [
        "r.yml",
        "--scripts",
        "--allow-host",
        &host,
        "-v",
        "--reporter-details",
        "--reporter-json",
        "r.json",
        "--reporter-junit",
        "r.xml",
        "--reporter-html",
        "r.html",
    ];
    let shown = bench.with_passphrase(&args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    shown.hides(SENTINEL);
    for name in ["r.json", "r.xml", "r.html"] {
        let errors = bench.read(name);
        assert!(errors.contains("•••"), "{name}");
        let report = Shown {
            code: 0,
            output: Vec::new(),
            errors,
        };
        report.hides(SENTINEL);
    }
    let report: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
    let details = &report["entries"][0]["details"];
    assert_eq!(details["sentBody"], json!("{\"a\": \"•••\"}"));
    assert!(
        details["body"]
            .as_str()
            .unwrap()
            .contains("POST /•••?q=•••"),
        "{details}"
    );
}

/// À cheval sur la coupe, un secret est masqué avant d'être coupé.
#[test]
fn a_long_body_is_masked_before_it_is_cut() {
    const LIMIT: usize = 64 << 10;
    let secret = "valeur cachee de la reponse";
    let body = "é".repeat(LIMIT / 2 - 5) + secret + &"x".repeat(1000);
    let (port, _) = serve(reply(
        "Content-Type: text/plain; charset=utf-8\r\n",
        body.as_bytes(),
    ));
    let bench = Bench::with_secret(secret);
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    bench.request("r.yml", "GET", &url, "");
    let args = ["r.yml", "--reporter-details", "--reporter-json", "r.json"];
    let shown = bench.with_passphrase(&args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let report: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
    let details = &report["entries"][0]["details"];
    let kept = details["body"].as_str().unwrap();
    assert!(
        kept.len() <= LIMIT && kept.len() > LIMIT - 20,
        "{}",
        kept.len()
    );
    assert!(!kept.contains("valeur"), "{}", &kept[kept.len() - 40..]);
    assert_eq!(details["isCut"], true);
    assert_eq!(bench.temporary_files(), 0);
}

/// Ce qui n'est pas du texte n'est pas montré ; un corps ISO-8859-1 se lit dans le sien.
#[test]
fn a_body_is_shown_as_text_or_not_at_all() {
    for (kind, body, expected) in [
        (
            "application/octet-stream",
            &b"\x00\x01\xff"[..],
            Value::Null,
        ),
        ("text/plain; charset=iso-8859-1", b"\xe9t\xe9", json!("été")),
        ("text/plain", b"", json!("")),
    ] {
        let (port, _) = serve(reply(&format!("Content-Type: {kind}\r\n"), body));
        let bench = Bench::with_collection();
        bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
        let (shown, report) = play(&bench, &["r.yml", "--reporter-details"]);
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert_eq!(report["entries"][0]["details"]["body"], expected, "{kind}");
    }
}

/// Une vue coupe à l'écran une ligne démesurée : le rapport, lui, en garde le début tel quel.
#[test]
fn a_huge_line_keeps_its_beginning_as_it_is() {
    let body: String = (0..30_000).map(|rank| format!("{rank:09},")).collect();
    let (port, _) = serve(reply("Content-Type: text/plain\r\n", body.as_bytes()));
    let bench = Bench::with_collection();
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    let (shown, report) = play(&bench, &["r.yml", "--reporter-details"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let details = &report["entries"][0]["details"];
    assert_eq!(details["body"], json!(body[..64 << 10]));
    assert_eq!(details["isCut"], true);
}

/// Un fichier joint a disparu pendant l'envoi : le rapport le dit, au lieu de montrer un corps vide.
#[test]
fn a_body_that_cannot_be_read_again_is_told() {
    let bench = Bench::with_collection();
    bench.write("joint.txt", "contenu");
    let joint = bench.root().join("joint.txt");
    let (port, _) = serve(move |request| {
        // Ouvert par la commande, Windows le garde jusqu'à la fin de l'envoi.
        for _ in 0..50 {
            match std::fs::remove_file(&joint) {
                Ok(()) => break,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        ok(request)
    });
    let rest =
        "  body:\n    type: file\n    data:\n      - filePath: joint.txt\n        selected: true\n";
    bench.request("r.yml", "POST", &format!("http://127.0.0.1:{port}/"), rest);
    let (shown, report) = play(&bench, &["r.yml", "--reporter-details"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let unread = label("report.unread");
    assert_eq!(report["entries"][0]["details"]["sentBody"], json!(unread));
}

/// Le mot de passe d'une ligne de données, même court, n'est ni à l'écran, ni dans un rapport.
#[test]
fn a_short_password_of_the_data_is_hidden() {
    let (port, received) = serve(echo);
    let bench = Bench::with_collection();
    bench.write("d.csv", "login,password\nada,Ada2026\n");
    let url = format!("http://127.0.0.1:{port}/{{{{login}}}}?p={{{{password}}}}");
    bench.request("r.yml", "GET", &url, "");
    let args = [
        "r.yml",
        "--data",
        "d.csv",
        "-v",
        "--reporter-details",
        "--reporter-html",
        "r.html",
    ];
    let (shown, report) = play(&bench, &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(requests(&received)[0].contains("GET /ada?p=Ada2026"));
    for shown in [shown.errors, report.to_string(), bench.read("r.html")] {
        assert!(
            shown.contains("ada") && !shown.contains("Ada2026"),
            "{shown}"
        );
    }
}

/// Le puits du système en reçoit autant qu'on veut. Windows ne sait rien dire de `NUL`, pas même sa taille.
#[test]
fn reports_and_bodies_can_go_nowhere() {
    let sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let (port, _received) = serve(ok);
    let bench = Bench::with_collection();
    bench.request("a.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    for args in [
        &[
            ".",
            "--reporter-json",
            sink,
            "--reporter-junit",
            sink,
            "--reporter-html",
            sink,
        ][..],
        &["a.yml", "--output", sink],
    ] {
        let shown = bench.run(args);
        assert_eq!(shown.code, 0, "{}", shown.errors);
    }
}

/// Le rapport garde 128 Mio d'en-têtes et de corps, et chaque requête d'après sa seule ligne : il ne remplit ni la mémoire ni le disque.
#[test]
fn a_very_long_run_keeps_the_details_of_its_first_requests() {
    const COUNT: usize = 450;
    let (port, _received) = serve(|_| {
        reply(
            &format!("X-Long: {}\r\n", "z".repeat(200_000)),
            &[b'x'; 70_000],
        )(b"")
    });
    let bench = Bench::with_collection();
    let body = format!(
        "  body:\n    type: text\n    data: {}\n",
        "y".repeat(70_000)
    );
    bench.request("a.yml", "POST", &format!("http://127.0.0.1:{port}/"), &body);
    let count = COUNT.to_string();
    let args = [
        ".",
        "--reporter-json",
        "r.json",
        "--reporter-details",
        "--iteration-count",
        &count,
        "--parallel",
        "8",
    ];
    let shown = bench.run(&args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let report = bench.read("r.json");
    let limit = 128 << 20;
    assert!(
        (limit..limit + (4 << 20)).contains(&report.len()),
        "{}",
        report.len()
    );
    assert_eq!(report.matches("\"path\": \"a.yml\"").count(), COUNT);
}
