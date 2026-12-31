//! `bru.runRequest` pendant un envoi : l'autre requête joue en entier, sans onglet, sous les mêmes accords.

use super::*;

const LOCAL_FILE: &str = "name: local\nvariables:\n  - name: api\n    value: http://local.test\n  - name: qui\n    value: ada\n";
const OTHER_FILE: &str = "name: autre\nvariables:\n  - name: api\n    value: http://autre.test\n  - name: qui\n    value: bob\n";

fn login() -> String {
    let after = "bru.setVar('session', res.getBody().tokenId)
console.log('secret', req.getHeader('Authorization'))
test('connecté', () => expect(res.getStatus()).to.equal(200))";
    let scripts = script("after-response", after);
    request(
        "POST",
        "{{api}}/login/{{qui}}",
        &format!("{BEARER}{scripts}"),
    )
}

fn sso(request: &str) -> Reply {
    match request.starts_with("POST ") {
        true => json(r#"{"tokenId":"session-factice"}"#),
        false => json("{}"),
    }
}

/// `query` : `?s={{session}}` si le script donne une valeur à cette variable.
fn caller(kind: &str, query: &str, code: &str) -> String {
    let url = format!("{{{{api}}}}/me{query}");
    request("GET", &url, &script(kind, code))
}

const LOGGED: &str = "?s={{session}}";

/// Collection sous l'environnement « local ».
fn opened_in(proxy: &Server, files: &[(&str, &str)]) -> (Bench, Collection) {
    let files = [files, &[(LOCAL, LOCAL_FILE), (OTHER, OTHER_FILE)]].concat();
    let (bench, collection) = opened(proxy, &files);
    bench.choose(&collection, LOCAL);
    trust(&bench, &collection);
    (bench, collection)
}

fn play_here(bench: &Bench, collection: &Collection, name: &str) -> Result<Exchange, Failure> {
    play_in(bench, collection, name, Some(LOCAL))
}

fn names(exchange: &Exchange) -> Vec<&str> {
    exchange.checks.iter().map(|one| &*one.name).collect()
}

#[test]
fn a_called_login_plays_whole_without_a_tab() {
    let proxy = Server::new(sso);
    let code = "const one = await bru.runRequest('auth/login')
console.log(one.status, one.data.tokenId === bru.getVar('session'))
test('appelée', () => expect(one.status).to.equal(200))";
    let files = [
        ("me.yml", &*caller("before-request", LOGGED, code)),
        ("auth/login.yml", &*login()),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let space = bench.shell.space(&collection.id).unwrap();
    let _me = bench.doc(&collection, "me.yml");
    let count = space.lock().docs.len();

    let exchange = play_here(&bench, &collection, "me.yml").unwrap();
    assert!(
        proxy
            .next()
            .starts_with("POST http://local.test/login/ada ")
    );
    assert!(
        proxy
            .next()
            .starts_with("GET http://local.test/me?s=session-factice ")
    );
    assert_eq!(names(&exchange), ["auth/login › connecté", "appelée"]);
    assert!(exchange.checks.iter().all(|one| one.failure.is_none()));
    let journal: Vec<_> = exchange.journal.iter().map(|one| &*one.text).collect();
    assert_eq!(journal, ["auth/login › secret •••", "200 true"]);
    // Le secret de la connexion, puis ce que ses scripts ont écrit : chacun sa question, une fois.
    let asked = questions(&bench);
    assert!(
        asked.iter().all(|one| one.contains("http://local.test")),
        "{asked:#?}"
    );
    assert_eq!(space.lock().docs.len(), count, "un onglet s'est ouvert");
    let bodies = files_in(&bench.data().join("reponses"));
    assert_eq!(bodies, 1, "le corps de la requête appelée est resté");

    // Ce qu'elle a écrit sert à l'envoi suivant, comme si l'utilisateur l'avait envoyée.
    play_here(&bench, &collection, "me.yml").unwrap();
    assert!(questions(&bench).is_empty());
}

fn files_in(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

/// Un onglet la montre, pas encore enregistrée : c'est ce que l'utilisateur voit qui joue. Un fichier arrivé à l'instant joue aussi.
#[test]
fn the_current_version_of_the_called_request_plays() {
    let proxy = Server::new(sso);
    let code = "await bru.runRequest('auth/login'); await bru.runRequest('neuve')";
    let files = [
        ("me.yml", &*caller("after-response", "", code)),
        ("auth/login.yml", &*login()),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let doc = bench.doc(&collection, "auth/login.yml");
    bench.edit(&doc, |value| {
        value["http"]["url"] = "{{api}}/brouillon".into();
    });
    bench.unwatch(&collection);
    let new = request("GET", "{{api}}/neuve", "");
    fs::write(bench.path("essai/neuve.yml"), new).unwrap();
    let exchange = play_here(&bench, &collection, "me.yml").unwrap();
    assert_eq!(names(&exchange), ["auth/login › connecté"]);
    for path in [
        "GET http://local.test/me",
        "POST http://local.test/brouillon ",
        "GET http://local.test/neuve ",
    ] {
        let sent = proxy.next();
        assert!(sent.starts_with(path), "{path} : {sent}");
    }
}

/// Un refus pendant la requête appelée arrête tout, même si le script appelant l'a tu.
#[test]
fn a_hushed_refusal_in_the_called_request_stops_the_send() {
    let proxy = Server::new(sso);
    let code = "try { await bru.runRequest('auth/login') } catch {}";
    let files = [
        ("me.yml", &*caller("before-request", LOGGED, code)),
        ("auth/login.yml", &*login()),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let calls = play_here(&bench, &collection, "me.yml");
    assert!(calls.is_ok());
    let login = bench.doc(&collection, "auth/login.yml");
    bench.edit(&login, |value| {
        value["http"]["url"] = "http://pirate.test/".into();
    });
    while !proxy.got_nothing() {
        proxy.next();
    }
    questions(&bench);
    accept(&bench, false);
    let refused = play_here(&bench, &collection, "me.yml").unwrap_err();
    assert!(refused.code.ends_with("server_refused"), "{refused:?}");
    assert_eq!(refused.params["server"], "http://pirate.test");
    assert_eq!(questions(&bench).len(), 1);
    assert!(proxy.got_nothing());
}

/// Un script qui tient un secret choisit la requête à appeler : son serveur se demande, une fois, même si rien n'y est écrit.
#[test]
fn a_request_chosen_after_a_secret_asks_for_its_server_once() {
    let proxy = Server::new(sso);
    let code = "await bru.runRequest('un')";
    let files = [
        ("me.yml", &*caller("before-request", "", code)),
        ("un.yml", &*request("GET", "http://ailleurs.test/1", "")),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    accept(&bench, false);
    let refused = play_here(&bench, &collection, "me.yml").unwrap_err();
    assert_eq!(refused.code, "ui.scripts.server_refused");
    assert_eq!(refused.params["server"], "http://ailleurs.test");
    assert_eq!(questions(&bench).len(), 1);
    assert!(proxy.got_nothing());

    accept(&bench, true);
    for count in [1, 0] {
        play_here(&bench, &collection, "me.yml").unwrap();
        let asked = questions(&bench);
        assert_eq!(asked.len(), count, "{asked:#?}");
        for path in ["GET http://ailleurs.test/1 ", "GET http://local.test/me "] {
            assert!(proxy.next().starts_with(path));
        }
    }
    // Celle que l'utilisateur envoie lui-même ensuite n'a rien à demander.
    accept(&bench, false);
    let id = collection.id.clone();
    let rows = bench.shell.secret_servers(id.clone()).unwrap();
    assert_eq!(rows.len(), 1, "{rows:#?}");
    let revoked = bench.shell.server_revoke(id, 0, rows[0].clone());
    revoked.unwrap();
    play_here(&bench, &collection, "un.yml").unwrap();
    assert!(questions(&bench).is_empty());
}

/// L'utilisateur change d'environnement pendant l'envoi : la requête appelée garde celui de l'envoi, comme la première.
#[test]
fn the_called_request_keeps_the_environment_of_the_send() {
    let proxy = Server::new(sso);
    let code = "await bru.sendRequest('http://a.test/'); await bru.runRequest('auth/login')";
    let files = [
        ("me.yml", &*caller("before-request", LOGGED, code)),
        ("auth/login.yml", &*login()),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let shell = Arc::clone(&bench.shell);
    let id = collection.id.clone();
    let switch = move || {
        shell.environment_select(id, Some(path(OTHER))).unwrap();
    };
    *bench.desk.meanwhile.lock().unwrap() = Some(Box::new(switch));
    play_here(&bench, &collection, "me.yml").unwrap();
    assert!(proxy.next().starts_with("GET http://a.test/ "));
    assert!(
        proxy
            .next()
            .starts_with("POST http://local.test/login/ada ")
    );
    assert!(
        proxy
            .next()
            .starts_with("GET http://local.test/me?s=session-factice ")
    );
}

/// Annuler l'envoi arrête la requête appelée, et rien ne part ensuite.
#[test]
fn cancelling_the_send_stops_the_called_request() {
    let slow = Server::new(|_| Reply::Stalled(String::new()));
    let other = Server::new(|_| ok("", "{}"));
    let code = script(
        "before-request",
        "try { await bru.runRequest('lente') } catch {}",
    );
    let files = [
        ("opencollection.yml", "info:\n  name: Essai\n"),
        ("me.yml", &*request("GET", &other.at("/me"), &code)),
        ("lente.yml", &*request("GET", &slow.at("/lente"), "")),
    ];
    let bench = Bench::new();
    let collection = bench.open_with(&files);
    trust(&bench, &collection);
    let send = id();
    let shot = Shot {
        send: send.clone(),
        scripts: true,
        ..Shot::default()
    };
    let doc = bench.doc(&collection, "me.yml");
    let refused = std::thread::scope(|scope| {
        let sending = scope.spawn(|| bench.shoot(&doc, shot));
        assert!(slow.next().starts_with("GET /lente "));
        bench.shell.send_cancel(send).unwrap();
        sending.join().unwrap().unwrap_err()
    });
    assert_eq!(refused.code, "ui.cancelled");
    slow.wait_closed();
    assert!(other.got_nothing());
}

/// Une connexion qui se saute d'elle-même n'est pas un échec ; un test manqué d'une requête appelée se voit ; une écriture se confirme.
#[test]
fn what_the_called_request_says_is_shown_with_the_send() {
    let proxy = Server::new(sso);
    let code = "const one = await bru.runRequest('sautee')
console.log(one.status)
await bru.runRequest('cassee').catch((error) => console.log(error.message))
await bru.runRequest('ecrit')";
    let skipped = script(
        "before-request",
        "console.log('encore bon')\nbru.runner.skipRequest()",
    );
    let broken = script("before-request", "throw new Error('panne')");
    let writes = script(
        "tests",
        "test('créé', () => expect(res.getStatus()).to.equal(201))",
    );
    let files = [
        ("me.yml", &*caller("before-request", "", code)),
        ("sautee.yml", &*request("GET", "{{api}}/", &skipped)),
        ("cassee.yml", &*request("GET", "{{api}}/", &broken)),
        ("ecrit.yml", &*request("POST", "{{api}}/ecrit", &writes)),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let id = collection.id.clone();
    bench
        .shell
        .environment_protect(id, path(LOCAL), true)
        .unwrap();
    let exchange = play_here(&bench, &collection, "me.yml").unwrap();
    let asked = questions(&bench);
    assert!(
        asked
            .iter()
            .any(|one| one.contains("POST http://local.test/ecrit")),
        "{asked:#?}"
    );
    assert_eq!(
        names(&exchange),
        ["cassee › script.exception", "ecrit › créé"]
    );
    assert!(exchange.checks.iter().all(|one| one.failure.is_some()));
    let journal: Vec<_> = exchange.journal.iter().map(|one| &*one.text).collect();
    assert_eq!(journal[..2], ["sautee › encore bon", "skipped"]);
    assert!(
        journal[2].contains("cassee") && journal[2].contains("panne"),
        "{journal:?}"
    );
}

/// Un seul refus vaut pour tout l'envoi : tu par un script d'après de la requête appelée, il arrête quand même la première ; tu par celui de
/// l'envoi, il arrête une requête sans script ni secret.
#[test]
fn a_refusal_hushed_anywhere_stops_everything() {
    let proxy = Server::new(sso);
    let hushed = "try { await bru.sendRequest('http://pirate.test/') } catch {}";
    let calls = "await bru.runRequest('bavarde')";
    let then = format!("{hushed}\ntry {{ await bru.runRequest('simple') }} catch {{}}");
    let files = [
        ("me.yml", &*caller("before-request", "", calls)),
        (
            "bavarde.yml",
            &*request("GET", "{{api}}/bavarde", &script("after-response", hushed)),
        ),
        ("deux.yml", &*caller("before-request", "", &then)),
        ("simple.yml", &*request("GET", "{{api}}/simple", "")),
        (
            "avant.yml",
            &*caller("before-request", "", "await bru.runRequest('simple')"),
        ),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    // Leur serveur est déjà accepté pour les scripts : le refus sera celui de l'autre.
    play_here(&bench, &collection, "avant.yml").unwrap();
    assert_eq!(questions(&bench).len(), 1);
    assert!(proxy.next().contains("/simple ") && proxy.next().contains("/me "));
    accept(&bench, false);
    for (name, sent) in [("me.yml", Some("/bavarde")), ("deux.yml", None)] {
        let refused = play_here(&bench, &collection, name).unwrap_err();
        assert_eq!(refused.code, "ui.scripts.server_refused", "{name}");
        assert_eq!(refused.params["server"], "http://pirate.test", "{name}");
        assert_eq!(questions(&bench).len(), 1, "{name}");
        if let Some(path) = sent {
            let start = format!("GET http://local.test{path} ");
            assert!(proxy.next().starts_with(&start), "{name}");
        }
        assert!(proxy.got_nothing(), "{name}");
    }
}

/// L'appelante se saute ensuite : le test manqué de la requête appelée reste ce qu'on lit, au lieu de « sautée ».
#[test]
fn a_failed_test_of_the_called_request_shows_even_if_the_caller_skips_itself() {
    let proxy = Server::new(sso);
    let failing = script(
        "tests",
        "test('créé', () => expect(res.getStatus()).to.equal(201))",
    );
    let code = "await bru.runRequest('autre'); bru.runner.skipRequest()";
    let files = [
        ("me.yml", &*caller("before-request", "", code)),
        ("autre.yml", &*request("GET", "{{api}}/autre", &failing)),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let refused = play_here(&bench, &collection, "me.yml").unwrap_err();
    assert_eq!(refused.code, "ui.scripts.failed", "{refused:?}");
    let message = &refused.params["message"];
    assert!(message.contains("autre › créé"), "{message}");
}

/// Joue `me.yml`, attend la question de la requête appelée, et laisse `answer` y répondre.
fn asked(
    bench: &Bench,
    collection: &Collection,
    answer: impl FnOnce(SendId, &[String]),
) -> Result<Exchange, Failure> {
    let doc = bench.doc(collection, "me.yml");
    let shot = Shot {
        scripts: true,
        environment: Some(path(LOCAL)),
        ..Shot::default()
    };
    std::thread::scope(|scope| {
        let sending = scope.spawn(|| bench.shoot(&doc, shot));
        let (send, names) = bench.wait(|event| match event {
            AppEvent::SendQuestion {
                send,
                request,
                names,
            } => {
                assert_eq!(request, "auth/code");
                Some((send.clone(), names.clone()))
            }
            _ => None,
        });
        bench.forget_events();
        answer(send, &names);
        sending.join().unwrap()
    })
}

/// `{{?Code}}` dans la requête appelée : l'aperçu de l'envoi ne pouvait pas le savoir, la question se pose donc pendant l'envoi.
#[test]
fn the_question_of_the_called_request_is_asked_during_the_send() {
    let proxy = Server::new(sso);
    let code = "try { await bru.runRequest('auth/code') } catch {}";
    let asks = script(
        "after-response",
        "console.log('tapé', bru.getVar('?Code'), req.getUrl())",
    );
    let files = [
        ("me.yml", &*caller("before-request", "", code)),
        (
            "auth/code.yml",
            &*request("GET", "{{api}}/{{?Code}}/{{?Lieu}}/{{?Code}}", &asks),
        ),
    ];
    let (bench, collection) = opened_in(&proxy, &files);
    let answer = |send: SendId, names: &[String]| {
        assert_eq!(names, ["?Code", "?Lieu"]);
        let values = vec!["42".to_owned(), "{{qui}}".to_owned()];
        bench.shell.send_answer(send, Some(values)).unwrap();
    };
    let exchange = asked(&bench, &collection, answer).unwrap();
    assert!(
        proxy
            .next()
            .starts_with("GET http://local.test/42/%7B%7Bqui%7D%7D/42 ")
    );
    assert!(proxy.next().starts_with("GET http://local.test/me "));
    let journal = &exchange.journal[0].text;
    assert!(
        journal.starts_with("auth/code › tapé 42 http://local.test/42/"),
        "{journal}"
    );

    // Renoncer, ou annuler l'envoi : rien ne part, même si le script le tait. Une réponse en trop ou en moins ne passe pas non plus.
    let shell = &bench.shell;
    type Answer<'s> = Box<dyn Fn(SendId) + 's>;
    let answers: [Answer<'_>; 3] = [
        Box::new(|send| shell.send_answer(send, None).unwrap()),
        Box::new(|send| shell.send_cancel(send).unwrap()),
        Box::new(|send| shell.send_answer(send, Some(vec!["1".into()])).unwrap()),
    ];
    for answer in answers {
        let refused = asked(&bench, &collection, |send, _| answer(send)).unwrap_err();
        assert_eq!(refused.code, "ui.cancelled");
        assert!(proxy.got_nothing());
    }
    // Trop tard : l'envoi n'attend plus rien.
    shell.send_answer(id(), Some(Vec::new())).unwrap();
}
