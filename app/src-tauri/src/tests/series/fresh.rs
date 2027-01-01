//! Une série part à neuf, chaque file pour elle, et rien n'en reste dans les envois à la main.

use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::mpsc::channel;
use url::Url;

/// Ouvre une session à `/login/<nom>`, et redit ailleurs le cookie et l'adresse reçus.
fn site() -> Server {
    Server::new(|request| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        let cookie = request
            .lines()
            .find_map(|line| line.strip_prefix("Cookie: "));
        let who = path.rsplit('/').next().unwrap_or_default();
        let set = match path.starts_with("/login/") {
            true => format!("Set-Cookie: session={who}; Path=/\r\n"),
            false => String::new(),
        };
        let body = format!(
            r#"{{"cookie":"{}","path":"{path}"}}"#,
            cookie.unwrap_or_default()
        );
        ok(&format!("Content-Type: application/json\r\n{set}"), &body)
    })
}

/// Cookie `session` gardé des envois à la main.
fn session(bench: &Bench, collection: &Collection) -> String {
    let jar = Some(collection.id.clone());
    let [cookie] = &bench.shell.cookies_list(jar.clone()).unwrap()[..] else {
        panic!("un seul cookie");
    };
    let value = bench.shell.cookie_reveal(jar, cookie.key.clone());
    value.unwrap()
}

/// Ni cookie ni variable d'un envoi à la main n'entre dans la série, et rien n'en sort.
#[test]
fn a_series_neither_takes_nor_leaves_cookies_and_variables() {
    let server = site();
    let bench = Bench::new();
    let seen = "test('à neuf', () => {
  expect(res.getBody().cookie).to.equal('session=main')
  expect(res.getBody().path).to.equal('/moi/serie')
})
bru.setVar('trace', 'de la série')";
    let after = script("after-response", "bru.setVar('qui', 'serie')");
    let login = step(1, "GET", &server.at("/login/{{qui}}"), &after);
    let me = step(2, "GET", &server.at("/moi/{{qui}}"), &script("tests", seen));
    let environment = local("  - name: qui\n    value: main\n");
    let files = [
        ("login.yml", &*login),
        ("moi.yml", &me),
        (ENVIRONMENT, &environment),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, ENVIRONMENT);
    trust(&bench, &collection);
    let [doc, login, me] = ["", "login.yml", "moi.yml"].map(|one| bench.doc(&collection, one));
    // À la main, deux fois : la variable vaut « serie », et la session est la sienne.
    for _ in 0..2 {
        let shot = Shot {
            scripts: true,
            environment: Some(path(ENVIRONMENT)),
            ..Shot::default()
        };
        bench.shoot(&login, shot).unwrap();
    }
    let state = || (session(&bench, &collection), variables(&bench, &me));
    let before = state();
    assert_eq!(before.0, "serie");
    let own = ("qui".to_owned(), Some("serie".to_owned()));
    assert!(before.1.contains(&own), "{:?}", before.1);

    bench.forget_events();
    let summary = start(&bench, &doc, Some(ENVIRONMENT), id(), order(&bench, &doc)).unwrap();
    let is_told = |event: &AppEvent| matches!(event, AppEvent::VariablesChanged { .. });
    assert!(
        !bench.events().iter().any(is_told),
        "aucun écran n'a rien à relire"
    );
    let heard = entries(&bench);
    // `{{qui}}` est celle de l'environnement à la connexion, puis celle que le script de la file a écrite.
    assert!(summary.success, "{heard:#?}");
    assert!(heard[0].address.ends_with("/login/main"));
    assert_eq!(state(), before);
}

fn variables(bench: &Bench, doc: &Doc) -> Vec<(String, Option<String>)> {
    let all = bench
        .shell
        .variables_list(doc.id.clone())
        .unwrap()
        .into_iter();
    all.map(|one| (one.name, one.value)).collect()
}

/// De front, chaque file a sa session et ses variables : aucune ne voit celles de l'autre, et les deux sont menées ensemble.
#[test]
fn two_lanes_have_two_sessions() {
    let server = site();
    let bench = Bench::new();
    let login = "bru.setVar('nom', bru.runner.iterationData.get('qui'))";
    let seen = "test('la sienne', () => {
  const qui = bru.runner.iterationData.get('qui')
  expect(res.getBody()).to.deep.equal({ cookie: 'session=' + qui, path: '/moi/' + qui })
})";
    let files = [
        (
            "login.yml",
            &*step(
                1,
                "GET",
                &server.at("/login/{{qui}}"),
                &script("after-response", login),
            ),
        ),
        (
            "moi.yml",
            &step(2, "GET", &server.at("/moi/{{nom}}"), &script("tests", seen)),
        ),
        ("../qui.csv", "qui\nada\nbob\ncleo\ndan\neve\nfay\n"),
    ];
    let collection = bench.open_with(&files);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    *bench.desk.files.lock().unwrap() = vec![bench.path("qui.csv")];
    bench
        .shell
        .series_data_pick(doc.id.clone())
        .unwrap()
        .unwrap();
    let order = SeriesOrder {
        data: true,
        lanes: 2,
        ..order(&bench, &doc)
    };
    bench.forget_events();
    let summary = run(&bench, &doc, order);
    let heard = entries(&bench);
    assert!(summary.success && summary.passed == 12, "{heard:#?}");
    let iterations: Vec<_> = heard.iter().map(|entry| entry.iteration).collect();
    assert!(
        !iterations.is_sorted(),
        "jouées l'une après l'autre : {iterations:?}"
    );
}

/// Un jeton OAuth 2.0 déjà obtenu sert, et deux files qui en attendent un neuf n'en demandent qu'un.
#[test]
fn lanes_wait_for_one_token_and_reuse_it() {
    let server = Server::new(|request| match request.starts_with("POST /jeton ") {
        true => {
            thread::sleep(Duration::from_millis(50));
            json(r#"{"access_token":"jeton-un","token_type":"Bearer","expires_in":3600}"#)
        }
        false => ok("", ""),
    });
    let bench = Bench::new();
    let auth = format!(
        "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: {}\n    credentials:\n      clientId: moi\n      clientSecret: \"{{{{cle}}}}\"\n",
        server.at("/jeton")
    );
    let files = [
        ("r.yml", &*step(1, "GET", &server.at("/api"), &auth)),
        (ENVIRONMENT, &local("  - name: cle\n    secret: true\n")),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, ENVIRONMENT);
    let doc = bench.doc(&collection, "");
    bench.fill(
        &bench.doc(&collection, "r.yml"),
        ENVIRONMENT,
        "cle",
        "S3cret-client",
    );
    // L'écran compte la durée depuis le premier, et ne parle pas du navigateur : ce jeton s'obtient sans lui.
    let heard = [vec![Phase::Send, Phase::Token], vec![Phase::Send]];
    for (asked, heard) in [1, 0].into_iter().zip(heard) {
        bench.forget_events();
        let order = SeriesOrder {
            iterations: 4,
            lanes: 4,
            ..order(&bench, &doc)
        };
        let summary = start(&bench, &doc, Some(ENVIRONMENT), id(), order).unwrap();
        assert_eq!(summary.passed, 4);
        assert_eq!(phases(&bench), heard);
        let received: Vec<_> = (0..4 + asked).map(|_| server.next()).collect();
        let tokens = received
            .iter()
            .filter(|one| one.starts_with("POST /jeton "));
        assert_eq!(tokens.count(), asked);
        let sent = received
            .iter()
            .filter(|one| one.contains("Bearer jeton-un"));
        assert_eq!(sent.count(), 4);
    }
    assert!(server.got_nothing());
}

/// La page que des scripts préparent (`pm.visualizer`) s'ouvre aussi depuis le bilan ; une requête appelée a les cookies de sa file.
#[test]
fn a_called_request_and_a_page_work_inside_a_series() {
    let server = site();
    let bench = Bench::new();
    let code =
        "await bru.runRequest('login'); bru.visualize('html', { name: 'n', content: '<p>vu</p>' })";
    let seen = format!(
        "{}    - type: tests\n      code: test('sienne', () => expect(res.getBody().cookie).to.equal('session=ada'))\n",
        script("before-request", code)
    );
    let files = [
        ("login.yml", &*step(1, "GET", &server.at("/login/ada"), "")),
        ("moi.yml", &step(2, "GET", &server.at("/moi"), &seen)),
    ];
    let collection = bench.open_with(&files);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    let summary = run(&bench, &doc, only(&bench, &doc, "moi.yml"));
    let heard = entries(&bench);
    assert!(summary.success, "{heard:#?}");
    let shown = bench.shell.series_exchange(doc.id, heard[0].rank).unwrap();
    let shown = shown.unwrap();
    assert!(shown.page, "{shown:?}");
    bench.shell.response_open_page(shown.response).unwrap();
    assert!(
        bench
            .shell
            .cookies_list(Some(collection.id))
            .unwrap()
            .is_empty()
    );
}

/// Un cookie reçu par un script va à sa file, et nulle part ailleurs.
#[test]
fn a_session_opened_by_a_script_stays_in_its_lane() {
    let server = site();
    let bench = Bench::new();
    let code = format!("await bru.sendRequest('{}')", server.at("/login/ada"));
    let seen = format!(
        "{}    - type: tests\n      code: test('sienne', () => expect(res.getBody().cookie).to.equal('session=ada'))\n",
        script("before-request", &code)
    );
    let text = step(1, "GET", &server.at("/moi"), &seen);
    let collection = bench.open_with(&[("moi.yml", &text)]);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    let summary = run(&bench, &doc, times(&bench, &doc, 2, 2));
    assert!(summary.success, "{:#?}", entries(&bench));
    let jar = bench.shell.cookies_list(Some(collection.id)).unwrap();
    assert!(jar.is_empty(), "{jar:?}");
}

/// Un test de la requête appelée échoue, puis le script saute la sienne : c'est un échec, pas une requête sautée.
#[test]
fn skipping_does_not_hide_the_failed_test_of_a_called_request() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let call = "await bru.runRequest('appelee'); bru.runner.skipRequest();";
    let wrong = "test('jamais', () => { throw Error('non') })";
    let collection = bench.open_with(&[
        (
            "a.yml",
            &*step(1, "GET", &server.at("/a"), &script("before-request", call)),
        ),
        (
            "appelee.yml",
            &step(2, "GET", &server.at("/b"), &script("tests", wrong)),
        ),
    ]);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    let summary = run(&bench, &doc, only(&bench, &doc, "a.yml"));
    assert_eq!(
        (summary.failed, summary.skipped, summary.success),
        (1, 0, false)
    );
    let heard = entries(&bench);
    assert_eq!(heard[0].checks[0].name, "appelee › jamais");
    assert!(heard[0].checks[0].failure.is_some());
}

/// Un accord refusé dans le navigateur finit aussi cette phase : l'écran ne demande plus d'y répondre.
#[test]
fn a_refused_authorization_no_longer_waits_for_the_browser() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let auth = format!(
        "  auth:\n    type: oauth2\n    flow: authorization_code\n    authorizationUrl: {0}/accord\n    accessTokenUrl: {0}/jeton\n    credentials:\n      clientId: moi\n",
        server.at("")
    );
    let collection = bench.open_with(&[("r.yml", &step(1, "GET", &server.at("/"), &auth))]);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    thread::scope(|scope| {
        let played = scope.spawn(|| run(&bench, &doc, order(&bench, &doc)));
        bench.until(|| !bench.desk.opened.lock().unwrap().is_empty());
        let asked = Url::parse(&bench.desk.opened.lock().unwrap()[0]).unwrap();
        let field = |name: &str| {
            let mut pairs = asked.query_pairs();
            pairs.find(|(key, _)| key == name).unwrap().1.into_owned()
        };
        let back = Url::parse(&field("redirect_uri")).unwrap();
        let mut browser = TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
        let refusal = format!(
            "GET {}?error=access_denied&state={} HTTP/1.1\r\nHost: {}\r\n\r\n",
            back.path(),
            field("state"),
            back.authority()
        );
        browser.write_all(refusal.as_bytes()).unwrap();
        let _ = browser.read(&mut [0; 4096]);
        assert_eq!(played.join().unwrap().failed, 1);
    });
    let heard = [Phase::Send, Phase::Authorize, Phase::Token];
    assert_eq!(phases(&bench), heard);
    assert!(server.got_nothing());
}

/// Parties du disque depuis la dernière lecture de l'arbre, deux requêtes ne le font relire qu'une fois. Celui qui lit tient `reading` :
/// une seconde lecture attendrait ici sans fin.
#[test]
fn the_tree_is_read_again_once_for_a_whole_series() {
    let (arrived, arrivals) = channel();
    let (go, gate) = channel::<()>();
    let (arrived, gate) = (Mutex::new(arrived), Mutex::new(gate));
    let server = Server::new(move |_| {
        arrived.lock().unwrap().send(()).unwrap();
        gate.lock().unwrap().recv().unwrap();
        ok("", "")
    });
    let bench = Bench::new();
    let names = ["r1.yml", "r2.yml", "r3.yml", "r4.yml"];
    let files: Vec<_> = (1..)
        .zip(names)
        .map(|(seq, name)| (name, step(seq, "GET", &server.at("/"), "")))
        .collect();
    let files: Vec<_> = files.iter().map(|(name, text)| (*name, &**text)).collect();
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    let wanted = order(&bench, &doc);
    let space = bench.shell.space(&collection.id).unwrap();
    thread::scope(|scope| {
        let played = scope.spawn(|| run(&bench, &doc, wanted));
        arrivals.recv().unwrap();
        for name in ["r2.yml", "r4.yml"] {
            fs::remove_file(bench.path("essai").join(name)).unwrap();
        }
        bench.shell.reread(&space);
        go.send(()).unwrap();
        arrivals.recv().unwrap();
        let reading = space.reading.lock().unwrap();
        go.send(()).unwrap();
        bench.until(|| played.is_finished());
        drop(reading);
        let summary = played.join().unwrap();
        assert_eq!((summary.passed, summary.failed), (2, 2));
    });
}
