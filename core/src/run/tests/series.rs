//! Une requête d'une série : ce que ses scripts lisent de leur place, ce qu'ils décident de la suite, et la ligne de données.

use super::called::{Bench, text};
use super::scripts::scripted;
use super::*;
use crate::series::{Flow, Next, Turn};
use std::sync::Mutex;

fn turn(iteration: usize, row: Value) -> Turn {
    let Value::Object(row) = row else {
        panic!("une ligne est un objet")
    };
    Turn {
        iteration,
        iterations: 3,
        row,
    }
}

fn to(name: &str) -> Option<Next> {
    Some(Next::Request(name.to_owned()))
}

/// Joue cette requête à cette place, comme une file, et rend ce que ses scripts ont décidé.
async fn play(bench: &mut Bench, session: &mut Session, path: &str, turn: Turn) -> (Played, Flow) {
    session.begin(&turn);
    bench.turn = Some(turn);
    let runs = Runs::default();
    let errand = Errand {
        file: rel(path),
        session: session.clone(),
        runs: runs.clone(),
    };
    let played = bench.run(errand).await;
    session.clone_from(&played.session);
    (played, runs.flow())
}

/// Sautée, en échec avant ou après l'envoi : ce que ses scripts ont décidé reste.
#[tokio::test]
async fn a_decision_outlives_a_skip_and_a_failure() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let next = "bru.runner.setNextRequest('suite');";
    let stop = "bru.runner.stopExecution();";
    let (before, after, tests) = ("before-request", "after-response", "tests");
    let skip = format!("{next} bru.runner.skipRequest();");
    let broken = format!("{next} throw new Error('panne');");
    let failed = format!("{next} test('non', () => expect(1).to.equal(2));");
    // Le dernier qui décide l'emporte, et se taire ne décide rien.
    let cases = [
        (&[(after, "1")][..], None, false),
        (&[(before, &skip)], to("suite"), false),
        (&[(before, &broken)], to("suite"), false),
        (&[(after, &broken)], to("suite"), false),
        (&[(tests, &failed)], to("suite"), false),
        (
            &[(before, next), (after, "1"), (tests, "1")],
            to("suite"),
            false,
        ),
        (
            &[(before, next), (tests, "bru.runner.setNextRequest(null)")],
            Some(Next::End),
            false,
        ),
        (
            &[(before, "bru.runner.setNextRequest(null)"), (after, next)],
            to("suite"),
            false,
        ),
        (&[(before, stop), (after, next)], to("suite"), true),
    ];
    for (rank, (scripts, next, stop)) in cases.into_iter().enumerate() {
        let source = Memory::default().file("r.yml", scripted(&at, scripts));
        let (mut bench, _folder) = Bench::new(source);
        let turn = turn(0, json!({}));
        let (_, flow) = play(&mut bench, &mut Session::default(), "r.yml", turn).await;
        let expected = Flow {
            next,
            stop,
            ..Flow::default()
        };
        assert_eq!(flow, expected, "cas {rank}");
    }
}

/// L'envoi échoue après ses scripts : l'appelant tient encore leur décision.
#[tokio::test]
async fn a_decision_outlives_a_failed_send() {
    let at = format!("http://127.0.0.1:{}/", closed_port());
    let code = "bru.runner.setNextRequest('suite')";
    let source = Memory::default().file("r.yml", scripted(&at, &[("before-request", code)]));
    let (mut bench, _folder) = Bench::new(source);
    let turn = turn(0, json!({}));
    let (played, flow) = play(&mut bench, &mut Session::default(), "r.yml", turn).await;
    assert!(played.answer.is_err());
    assert_eq!(flow.next, to("suite"));
}

/// La requête appelée lit la même place, et ne décide pas de la suite.
#[tokio::test]
async fn a_called_request_shares_the_turn_and_decides_nothing() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let read = "const { iterationIndex, totalIterations, iterationData } = bru.runner;
        console.log(req.getName(), iterationIndex, totalIterations, iterationData.get('n'), bru.getVar('n'));";
    let mut called = scripted(
        &at,
        &[(
            "before-request",
            &format!("{read} bru.runner.setNextRequest('perdue'); bru.runner.stopExecution();"),
        )],
    );
    called["info"]["name"] = json!("appelée");
    let caller = format!(
        "bru.runner.setNextRequest('suite'); {read}
        await bru.runRequest('appelee'); bru.runner.iterationData.set('n', 0);"
    );
    let last = "console.log(bru.runner.iterationData.get('n'))";
    let scripts = [("before-request", &*caller), ("after-response", last)];
    let source = Memory::default()
        .file("appelee.yml", called)
        .file("r.yml", scripted(&at, &scripts));
    let (mut bench, _folder) = Bench::new(source);
    let turn = turn(1, json!({"n": 7}));
    let (_, flow) = play(&mut bench, &mut Session::default(), "r.yml", turn).await;
    // Le journal d'une appelée vient avant celui du script qui l'attend.
    assert_eq!(bench.told(), ["appelée 1 3 7 7", "r 1 3 7 7", "0"]);
    let next = to("suite");
    let expected = Flow {
        next,
        ..Flow::default()
    };
    assert_eq!(flow, expected);
}

/// Un script demande pour suite un secret, par mégarde : le bilan citera cette suite, introuvable.
#[tokio::test]
async fn a_secret_asked_as_the_next_request_is_hidden() {
    let source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[hidden("cle"), hidden("court")]),
        )
        .file("r.yml", {
            let code = "bru.runner.setNextRequest(bru.getCollectionVar(req.getUrl()));
                bru.runner.skipRequest();";
            scripted("cle", &[("before-request", code)])
        })
        .with_secret("collection", "cle", "S3cret-du-coffre")
        .with_secret("collection", "court", "menu");
    let mut court = source.files["r.yml"].clone();
    court["http"]["url"] = json!("court");
    let (mut bench, _folder) = Bench::new(source.file("court.yml", court));
    // Une requête peut porter ce nom : il se suit, sans se citer.
    for (path, expected) in [("r.yml", "S3cret-du-coffre"), ("court.yml", "menu")] {
        let turn = turn(0, json!({}));
        let (_, flow) = play(&mut bench, &mut Session::default(), path, turn).await;
        assert_eq!((flow.next, flow.is_hidden), (to(expected), true));
    }
}

fn adresse(context: &mut Context, session: &Session) -> String {
    context.resume(session);
    prepared(context).resolved.url.clone()
}

/// Sans aucun script : chaque colonne est une variable d'exécution, à la lettre, au-dessus de toutes les autres.
#[test]
fn columns_are_literal_variables() {
    let source = Memory::default().file(
        "opencollection.yml",
        declaring(&[plain("a", "fichier"), plain("b", "reste"), hidden("cache")]),
    );
    let mut session = Session::default();
    let row = json!({"a": "{{b}}", "n": 1.5, "o": {"x": [true]}, "cache": "vu", "password": "Ada2026", "secret": 1234, "token": ""});
    session.begin(&turn(0, row));
    let mut context = source.load("r.yml", "", &get("http://h/{{a}}/{{n}}/{{o.x.0}}/{{b}}"));
    let url = adresse(&mut context, &session);
    assert_eq!(url, "http://h/%7B%7Bb%7D%7D/1.5/true/reste");
    let listed = context.variables();
    let find = |name: &str| listed.iter().find(|one| one.name == name).unwrap();
    assert!(find("a").origin == Origin::Runtime && !find("a").secret);
    // Déclarée secrète, ou d'un nom qui le dit : masquée, comme `--var`.
    assert!(find("cache").secret && find("password").secret && find("secret").secret);
    assert!(!find("token").secret, "rien à cacher");
}

/// La ligne vient de l'utilisateur, pas d'un script : après un secret lu, elle ne demande aucun accord de plus.
#[tokio::test]
async fn columns_are_not_what_scripts_wrote() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let code = "bru.getCollectionVar('cle'); bru.setVar('ecrite', 'x');";
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .file("lit.yml", scripted(&at, &[("before-request", code)]))
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let (mut bench, _folder) = Bench::new(source);
    let mut session = Session::default();
    let row = json!({"colonne": "c"});
    play(&mut bench, &mut session, "lit.yml", turn(0, row)).await;
    let asked = |url: &str| {
        let next = bench.next(url, &session);
        next.resolved.recipients.len()
    };
    assert_eq!(asked("http://ailleurs.test/{{colonne}}"), 0);
    assert_eq!(asked("http://ailleurs.test/{{ecrite}}"), 1);
}

/// Joue ces requêtes, dans l'ordre, pour deux lignes de données. Rend les adresses reçues et le journal.
async fn iterate(files: &[(&str, &str, &str)], declared: &[Value]) -> (Vec<String>, Vec<String>) {
    let (port, received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/{{{{a}}}}/{{{{b}}}}/{{{{libre}}}}");
    let mut source = Memory::default().file("opencollection.yml", declaring(declared));
    for (path, kind, code) in files {
        source = source.file(path, scripted(&at, &[(kind, code)]));
    }
    let (mut bench, _folder) = Bench::new(source);
    let mut session = Session::default();
    for iteration in 0..2 {
        let row = json!({"a": format!("a{iteration}"), "b": format!("b{iteration}"), "n": 1});
        for (path, ..) in files {
            let turn = turn(iteration, row.clone());
            let (played, _) = play(&mut bench, &mut session, path, turn).await;
            assert!(played.answer.is_ok(), "{path}");
        }
    }
    let lines: Vec<_> = received.try_iter().map(text).collect();
    let paths = lines.iter().filter_map(|line| line.split(' ').nth(1));
    (paths.map(str::to_owned).collect(), bench.told())
}

/// Reposée au début de chaque itération, et pas entre deux requêtes de la même. Le reste passe de l'une à l'autre.
#[tokio::test]
async fn a_row_lasts_until_scripts_change_it_or_the_next_iteration() {
    let change = "bru.setVar('a', 'script'); console.log(typeof bru.getVar('n'));
        bru.setVar('libre', (bru.getVar('libre') ?? 0) + 1);";
    // Une variable supprimée découvre la colonne, comme celle d'un environnement.
    let remove = "bru.deleteVar('a');";
    let files = [
        ("change.yml", "after-response", change),
        ("retire.yml", "after-response", remove),
        ("nu.yml", "after-response", "console.log(bru.getVar('a'))"),
    ];
    let (paths, told) = iterate(&files, &[plain("libre", "0")]).await;
    let expected = [
        ["/a0/b0/0", "/script/b0/1", "/a0/b0/1"],
        ["/a1/b1/1", "/script/b1/2", "/a1/b1/2"],
    ];
    assert_eq!(paths, expected.concat());
    assert_eq!(told, ["number", "a0", "number", "a1"]);
}

/// Un script qui fait place nette, avant l'envoi ou avant d'en appeler un autre, ne perd pas les données.
#[tokio::test]
async fn clearing_every_variable_leaves_the_columns() {
    let clear = "bru.setVar('a', 'script'); bru.deleteAllVars(); await bru.runRequest('appelee');";
    let files = [
        ("place.yml", "before-request", clear),
        ("appelee.yml", "before-request", ""),
    ];
    let (paths, _) = iterate(&files, &[plain("libre", "0")]).await;
    assert_eq!(paths, [["/a0/b0/0"; 3], ["/a1/b1/0"; 3]].concat());
}

/// Une colonne qu'un script a couverte puis découverte n'est plus à lui : rien à accepter.
#[tokio::test]
async fn an_uncovered_column_is_the_users_again() {
    let source = || {
        Memory::default()
            .file("opencollection.yml", declaring(&[hidden("cle")]))
            .with_secret("collection", "cle", "S3cret-du-coffre")
    };
    let (bench, _folder) = Bench::new(source());
    let turn = turn(0, json!({"a": "x", "password": "Ada2026"}));
    let mut session = Session::default();
    session.begin(&turn);
    let cover = (
        "before-request",
        "bru.setVar('a', 'script'); bru.setVar('password', 'un-autre-mot')",
    );
    let uncover = (
        "before-request",
        "bru.deleteVar('a'); bru.deleteVar('password')",
    );
    for (scripts, expected) in [(&[cover][..], 1), (&[cover, uncover], 0)] {
        let request = scripted("http://ailleurs.test/{{a}}", scripts);
        let mut context = source().scripted("r.yml", "", &request);
        context.resume(&session);
        let mut hooks = context.hooks(crate::i18n::Lang::Fr).unwrap().unwrap();
        let (shared, runs) = (Mutex::new(session.clone()), Runs::default());
        let outside = bench.outside(&shared, &runs);
        let runner = crate::script::Runner::with_program(PathBuf::new());
        let done = hooks.before(&mut context, runner, &outside, |_| ());
        assert!(done.await.unwrap());
        assert_eq!(prepared(&context).resolved.recipients.len(), expected);
        let listed = context.variables();
        let word = listed.iter().find(|one| one.name == "password").unwrap();
        assert!(word.secret, "{expected}");
    }
}

/// Le mot de passe d'une ligne reste caché dans le journal, même après qu'un script l'a couvert puis découvert.
#[tokio::test]
async fn an_uncovered_password_stays_hidden() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let cover = "bru.setVar('password', 'autre'); bru.deleteVar('password');";
    let read = "console.log('lu ' + bru.getVar('password'))";
    let scripts = [("before-request", cover), ("after-response", read)];
    let source = Memory::default().file("r.yml", scripted(&at, &scripts));
    let (mut bench, _folder) = Bench::new(source);
    let turn = turn(0, json!({"password": "Ada2026"}));
    play(&mut bench, &mut Session::default(), "r.yml", turn).await;
    assert_eq!(bench.told(), ["lu •••"]);
}

/// Bruno 4.4.0 : « Changes last for this iteration only », et `{{colonne}}` suit.
#[tokio::test]
async fn iteration_data_changes_last_for_the_iteration() {
    let change = "bru.runner.iterationData.set('a', 'neuve'); bru.runner.iterationData.unset('b');
        bru.runner.iterationData.set('libre', 5);";
    let read = "console.log(bru.runner.iterationData.stringify())";
    let files = [
        ("lit.yml", "before-request", read),
        ("change.yml", "before-request", change),
        ("relit.yml", "before-request", read),
    ];
    let declared = [plain("b", "fichier"), plain("libre", "0")];
    let (paths, told) = iterate(&files, &declared).await;
    let changed = "/neuve/fichier/5";
    assert_eq!(
        paths,
        ["/a0/b0/0", changed, changed, "/a1/b1/0", changed, changed]
    );
    let left = r#"{"a":"neuve","n":1,"libre":5}"#;
    let read = [
        r#"{"a":"a0","b":"b0","n":1}"#,
        left,
        r#"{"a":"a1","b":"b1","n":1}"#,
        left,
    ];
    assert_eq!(told, read);
}

/// Un secret qu'un script range dans les données garde ses règles : masqué, et son serveur à accepter.
#[tokio::test]
async fn a_secret_put_in_the_iteration_data_stays_a_secret() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let code = "bru.runner.iterationData.set('a', bru.getCollectionVar('cle'))";
    let read = "console.log(bru.runner.iterationData.get('a'))";
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .file("range.yml", scripted(&at, &[("after-response", code)]))
        .file("lit.yml", scripted(&at, &[("after-response", read)]))
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let (mut bench, _folder) = Bench::new(source);
    let mut session = Session::default();
    for path in ["range.yml", "lit.yml"] {
        play(&mut bench, &mut session, path, turn(0, json!({"a": "x"}))).await;
    }
    assert_eq!(bench.told(), ["•••"]);
    let next = bench.next("http://ailleurs.test/{{a}}", &session);
    assert_eq!(next.resolved.recipients.len(), 1);
    assert_eq!(
        next.redactor().redact(&next.resolved.url),
        "http://ailleurs.test/•••"
    );
}
