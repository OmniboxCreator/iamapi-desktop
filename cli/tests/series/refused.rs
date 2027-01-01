//! Ce qui empêche une série de commencer, de finir, ou de réussir.

use super::*;
use crate::bench::PASSPHRASE;
use crate::token::oauth2;
use std::sync::mpsc::Receiver;

const BEARER: &str = "  auth:\n    type: bearer\n    token: \"{{s}}\"\n";

/// Le secret est nommé, et les requêtes qui s'en passent jouent quand même.
#[test]
fn a_missing_secret_is_named_and_gives_its_own_code() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.write(
        "environments/e.yml",
        "variables:\n  - name: jeton\n    secret: true\n",
    );
    let url = format!("http://127.0.0.1:{port}/");
    bench.request("a.yml", "GET", &format!("{url}{{{{jeton}}}}"), "");
    bench.request("b.yml", "GET", &format!("{url}b"), "");
    let (shown, report) = play(&bench, &[".", "--env", "e"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert_eq!(outcomes(&report), ["0 a.yml failed", "0 b.yml passed"]);
    let expected = text(Code::RequestMissingVariables, [("names", "jeton")]);
    assert_eq!(report["entries"][0]["error"], json!(expected));
    assert!(shown.errors.contains(&format!("    {expected}\n")));
    assert_eq!(requests(&received).len(), 1);

    // Une variable ordinaire sans valeur n'est qu'un échec.
    bench.request("a.yml", "GET", &format!("{url}{{{{autre}}}}"), "");
    assert_eq!(bench.run(&[".", "--env", "e"]).code, 1);
}

/// Un accord manque : rien d'autre ne part, et la commande dit quoi écrire.
#[test]
fn a_refusal_stops_the_whole_series() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret(SENTINEL);
    let url = format!("http://127.0.0.1:{port}/");
    for (name, url, rest) in [
        ("a.yml", &*url, ""),
        ("b.yml", "http://api.test/", BEARER),
        ("c.yml", &*url, ""),
    ] {
        bench.request(name, "GET", url, rest);
    }
    let args = [".", "--iteration-count", "2", "--reporter-json", "r.json"];
    let shown = bench.with_passphrase(&args);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    let report: Value = serde_json::from_str(&bench.read("r.json")).unwrap();
    let expected = [
        "0 a.yml passed",
        "0 b.yml failed",
        "0 c.yml notRun",
        "1 a.yml notRun",
        "1 b.yml notRun",
        "1 c.yml notRun",
    ];
    assert_eq!(outcomes(&report), expected);
    let why = [("name", "s"), ("server", "http://api.test")];
    let why = text(Code::CliServer, why);
    assert_eq!(report["stop"], json!({"reason": "refused", "message": why}));
    let hint = text(Code::CliHost, [("server", "http://api.test")]);
    assert_eq!(
        report["entries"][1]["error"],
        json!(format!("{why}\n{hint}"))
    );
    assert_eq!(requests(&received).len(), 1);
    shown.hides(SENTINEL);
}

/// Le script qui tait le refus d'un serveur n'y change rien.
#[test]
fn a_hushed_refusal_of_a_script_stops_the_series_too() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/");
    let hushed = "try { await bru.sendRequest('http://pirate.test/') } catch {}";
    let before = script("before-request", hushed);
    bench.request("a.yml", "GET", &url, &before);
    bench.request("b.yml", "GET", &url, "");
    let (shown, report) = play(&bench, &[".", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert_eq!(outcomes(&report), ["0 a.yml failed", "0 b.yml notRun"]);
    let why = text(Code::ScriptServer, [("server", "http://pirate.test")]);
    let hint = text(Code::CliHost, [("server", "http://pirate.test")]);
    assert_eq!(
        report["entries"][0]["error"],
        json!(format!("{why}\n{hint}"))
    );
    assert!(requests(&received).is_empty());
}

/// Un accord que personne ne peut donner dans un navigateur arrête tout ; un jeton que sa requête interdit de demander n'arrête qu'elle.
#[test]
fn a_token_that_cannot_be_had_gives_the_code_of_a_missing_agreement() {
    let (port, received) = serve(ok);
    let forbidden = "    settings:\n      autoFetchToken: false\n";
    for (flow, fields, expected) in [
        ("authorization_code", "", "0 b.yml notRun"),
        ("client_credentials", forbidden, "0 b.yml passed"),
    ] {
        let bench = Bench::with_collection();
        let auth = oauth2(flow, port, fields);
        bench.request("a.yml", "GET", &format!("http://127.0.0.1:{port}/a"), &auth);
        bench.request("b.yml", "GET", &format!("http://127.0.0.1:{port}/b"), "");
        let (shown, report) = play(&bench, &[".", "--var", "s=x"]);
        assert_eq!(shown.code, 6, "{flow} : {}", shown.errors);
        assert_eq!(outcomes(&report), ["0 a.yml failed", expected], "{flow}");
        assert_eq!(bench.run(&["a.yml", "--var", "s=x"]).code, 6, "{flow}");
        let sent = requests(&received);
        assert!(
            !sent.iter().any(|one| one.starts_with("GET /a")),
            "{sent:?}"
        );
    }
}

/// La mauvaise phrase de passe se dit une fois, avant le premier envoi ; une série sans secret s'en passe.
#[test]
fn a_wrong_passphrase_stops_the_series_before_it_starts() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("valeur");
    let url = format!("http://127.0.0.1:{port}/");
    bench.request("sans/a.yml", "GET", &url, "");
    bench.request("avec/b.yml", "GET", &format!("{url}{{{{s}}}}"), "");
    let wrong = [("IAMAPI_PASSPHRASE", "autre")];
    assert_eq!(bench.run_with(&["sans"], &wrong).code, 0);
    assert_eq!(requests(&received).len(), 1);
    let shown = bench.run_with(&["."], &wrong);
    let expected = text(Code::SecretsPassphraseWrong, []);
    assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
    assert!(requests(&received).is_empty());
    let right = [("IAMAPI_PASSPHRASE", PASSPHRASE)];
    let shown = bench.run_with(&["."], &right);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(requests(&received).len(), 2);
}

/// Une collection, une autre dedans, un environnement dont le parent manque, et un serveur qui ne doit rien recevoir.
fn unused() -> (Bench, Receiver<Vec<u8>>) {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/");
    bench.request("d/r.yml", "GET", &url, "");
    bench.write("mal.csv", "a,b\n1\n");
    bench.write("environments/fils.yml", "extends: absent\n");
    bench.write("autre/opencollection.yml", "info:\n  name: Autre\n");
    (bench, received)
}

/// Ce que la commande refuse avant le premier envoi : code, arguments, texte.
fn refuses(cases: &[(i32, &[&str], String)]) {
    let (bench, received) = unused();
    for (code, args, expected) in cases {
        let shown = bench.run(args);
        assert_eq!((shown.code, &*shown.output), (*code, &b""[..]), "{args:?}");
        assert_eq!(shown.errors.trim_end(), expected, "{args:?}");
    }
    assert!(requests(&received).is_empty());
}

#[test]
fn an_option_out_of_place_is_refused() {
    let named = |code, name| text(code, [("name", name)]);
    let other = [("path", "autre"), ("other", "d")];
    let report = [("path", "absent/r.json")];
    refuses(&[
        (
            2,
            &["d", "--output", "o"],
            named(Code::CliOptionSingle, "--output"),
        ),
        (
            2,
            &["d/r.yml", "--tags", "a"],
            named(Code::CliOptionSeries, "--tags"),
        ),
        (
            2,
            &["d/r.yml", "--bail"],
            named(Code::CliOptionSeries, "--bail"),
        ),
        (2, &["d", "autre"], text(Code::CliCollections, other)),
        (
            2,
            &[
                "d",
                "--reporter-html",
                "r.html",
                "--reporter-json",
                "absent/r.json",
            ],
            text(Code::StoreWrite, report),
        ),
    ]);
}

#[test]
fn an_unreadable_path_environment_or_data_file_is_refused() {
    let path = |code, path| text(code, [("path", path)]);
    let absent = [("name", "absent")];
    let parent = [("name", "absent"), ("child", "fils")];
    let columns = [("line", "2"), ("found", "1"), ("expected", "2")];
    refuses(&[
        (3, &["d", "absent"], path(Code::SeriesAbsent, "absent")),
        (3, &[".."], path(Code::CliNoCollection, "..")),
        (
            4,
            &["d", "--env", "absent"],
            text(Code::RunEnvironment, absent),
        ),
        (
            4,
            &["d", "--env", "fils"],
            text(Code::RunEnvironmentParent, parent),
        ),
        (
            5,
            &["d", "--data", "mal.csv"],
            text(Code::SeriesDataColumns, columns),
        ),
        (
            5,
            &["d", "--data", "absent.csv"],
            text(Code::SeriesDataRead, []),
        ),
    ]);
}

/// Un rapport refusé n'en laisse pas un autre, vide, qui passerait pour un bilan.
#[test]
fn a_refused_report_leaves_no_empty_one() {
    let (bench, _received) = unused();
    let args = [
        "d",
        "--reporter-html",
        "r.html",
        "--reporter-json",
        "absent/r.json",
    ];
    assert_eq!(bench.run(&args).code, 2);
    assert!(!bench.root().join("r.html").exists());
}

/// La requête d'après partirait sans la valeur que celle-ci croit lui laisser.
#[test]
fn a_request_that_writes_too_much_fails() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/");
    let code = "bru.setVar('tout', 'x'.repeat(1200000)); bru.setVar('suite', 'y')";
    bench.request("a.yml", "GET", &url, &script("after-response", code));
    bench.request("b.yml", "GET", &url, "");
    let (shown, report) = play(&bench, &[".", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(outcomes(&report), ["0 a.yml failed", "0 b.yml passed"]);
    assert_eq!(
        report["entries"][0]["error"],
        json!(text(Code::ScriptSession, []))
    );
    assert_eq!(requests(&received).len(), 2);
    // Seule, elle ne laisse rien à personne.
    assert_eq!(bench.run(&["a.yml", "--scripts"]).code, 0);
    // Se sauter ensuite n'y change rien.
    let code = format!("{code}; bru.runner.skipRequest()");
    bench.request("a.yml", "GET", &url, &script("before-request", &code));
    let (shown, report) = play(&bench, &[".", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(outcomes(&report), ["0 a.yml failed", "0 b.yml passed"]);
}

/// Le second effacerait le premier.
#[test]
fn two_reports_do_not_share_a_file() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.request("a.yml", "GET", &format!("http://127.0.0.1:{port}/"), "");
    let args = [".", "--reporter-json", "r", "--reporter-html", "./r"];
    let shown = bench.run(&args);
    let expected = text(Code::CliOptionSameFile, [("path", "./r")]);
    assert_eq!((shown.code, shown.errors.trim_end()), (2, &*expected));
    assert!(requests(&received).is_empty() && !bench.root().join("r").exists());
}
