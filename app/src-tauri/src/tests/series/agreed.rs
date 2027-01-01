//! Les accords : ceux d'un envoi, chacun une fois pour toute la série, et un refus qui arrête tout.

use super::*;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const MANIFEST: &str = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";

/// Sous l'environnement `local`, protégé.
fn protected(files: &[(&str, &str)]) -> (Bench, Collection, Doc) {
    let bench = Bench::new();
    let environment = local("  - name: a\n    value: b\n");
    let files = [files, &[(ENVIRONMENT, &*environment)]].concat();
    let collection = bench.open_with(&files);
    bench.choose(&collection, ENVIRONMENT);
    let environment = path(ENVIRONMENT);
    bench
        .shell
        .environment_protect(collection.id.clone(), environment, true)
        .unwrap();
    let doc = bench.doc(&collection, "");
    (bench, collection, doc)
}

fn play(bench: &Bench, doc: &Doc, order: SeriesOrder) -> SeriesSummary {
    bench.forget_events();
    start(bench, doc, Some(ENVIRONMENT), id(), order).unwrap()
}

/// Une lecture, puis douze écritures.
fn writing(server: &Server) -> (Bench, Collection, Doc) {
    let files = (1..14).map(|seq| {
        let method = match seq {
            1 => "GET",
            2 => "POST",
            _ => "PUT",
        };
        (
            format!("r{seq}.yml"),
            step(seq, method, &server.at("/"), ""),
        )
    });
    let files: Vec<_> = files.collect();
    let files: Vec<_> = files
        .iter()
        .map(|(name, text)| (&**name, &**text))
        .collect();
    protected(&files)
}

/// Une question au départ, qui nomme ce qui écrit ; refusée, rien ne part et le bilan le dit.
#[test]
fn a_protected_environment_asks_before_the_first_request() {
    let server = Server::new(|_| ok("", "ok"));
    let (bench, _, doc) = writing(&server);
    let summary = play(&bench, &doc, times(&bench, &doc, 2, 1));
    let asked = questions(&bench);
    assert_eq!(asked.len(), 1, "{asked:#?}");
    for part in ["local", "Essai", " 12\n", "POST r2\n", "PUT r11\n…"] {
        assert!(asked[0].contains(part), "{part} : {}", asked[0]);
    }
    let (read, last) = (asked[0].contains("GET"), asked[0].contains("r12"));
    assert!(!read && !last, "{}", asked[0]);
    assert_eq!(refused(&summary), "ui.environment_protected");
    assert_eq!((summary.not_run, summary.passed), (26, 0));
    assert!(!summary.success && server.got_nothing());
    let report = saved(&bench, &doc, ReportFormat::Json, false);
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["stop"]["reason"], "refused");
    let told = bench.shell.say("ui.environment_protected");
    assert_eq!(report["stop"]["message"], told);
}

/// Le temps passé à lire la question n'est pas celui de la série : l'écran ne compte qu'une fois la réponse donnée.
#[test]
fn the_clock_starts_once_the_question_is_answered() {
    let server = Server::new(|_| ok("", "ok"));
    let (bench, _, doc) = writing(&server);
    accept(&bench, true);
    let shell = Arc::clone(&bench.shell);
    // Un repère au milieu des événements, le temps de la question.
    let mark = AppEvent::SendProgress {
        send: id(),
        phase: Phase::Dns,
        at: 0.0,
    };
    meanwhile(&bench, move || shell.emit(mark));
    play(&bench, &doc, only(&bench, &doc, "r2.yml"));
    assert_eq!(phases(&bench), [Phase::Dns, Phase::Send]);
}

/// Elle vaut pour toute cette série, et pour elle seule. Rien n'écrit : rien à demander.
#[test]
fn the_agreement_of_the_start_is_for_one_series() {
    let server = Server::new(|_| ok("", "ok"));
    let (bench, _, doc) = writing(&server);
    accept(&bench, true);
    for _ in 0..2 {
        let summary = play(&bench, &doc, times(&bench, &doc, 2, 1));
        assert_eq!(summary.passed, 26);
        assert_eq!(questions(&bench).len(), 1);
    }
    play(&bench, &doc, only(&bench, &doc, "r1.yml"));
    assert!(questions(&bench).is_empty());
}

/// Sous un environnement protégé. `a` et `c` écrivent ; les scripts de `b`, `c` et `d` font autre chose que ce que dit leur fichier.
fn surprising(server: &Server, other: &Server) -> (Bench, Doc) {
    let more = format!(
        "await bru.sendRequest({{ method: 'POST', url: '{}' }})",
        other.at("/ajout")
    );
    let moved = format!("req.setUrl('{}')", other.at("/ailleurs"));
    let before = |code: &str| script("before-request", code);
    let after = script("after-response", &more);
    let url = |path: &str| server.at(path);
    let a = step(
        1,
        "POST",
        &url("/a/{{id}}"),
        &before("bru.setVar('id', '7')"),
    );
    let b = step(2, "GET", &url("/b"), &before("req.setMethod('DELETE')"));
    let c = step(3, "POST", &url("/c"), &before(&moved));
    let d = step(4, "GET", &url("/d"), &after);
    let files = [("a.yml", &*a), ("b.yml", &b), ("c.yml", &c), ("d.yml", &d)];
    let (bench, collection, doc) = protected(&files);
    trust(&bench, &collection);
    (bench, doc)
}

/// Ce que des scripts ajoutent n'était pas dans la question du départ : chaque serveur se demande, une fois pour toutes les files.
#[test]
fn a_write_added_by_a_script_asks_once_for_each_server() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let (bench, doc) = surprising(&server, &other);
    let summary = play(&bench, &doc, times(&bench, &doc, 6, 3));
    assert!(summary.success, "{:#?}", entries(&bench));
    let asked = questions(&bench);
    // Le départ cite a et c ; le DELETE de b, puis ce qui va chez l'autre, n'y étaient pas.
    assert_eq!(asked.len(), 3, "{asked:#?}");
    assert!(asked[0].contains("POST r1\nPOST r3"), "{}", asked[0]);
    let added = asked[1..].concat();
    assert!(added.contains(&format!("DELETE {}", server.at("/b"))));
    assert!(added.contains(&other.at("/")));
    assert!(
        !added.contains("/a/7"),
        "même serveur, même méthode : {added}"
    );
}

/// La question du départ citait ce que dit le fichier : un script qui change la méthode, ou le serveur, d'une requête citée la repose.
#[test]
fn a_cited_request_changed_by_its_script_asks_again() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let moved = format!("req.setUrl('{}')", other.at("/a"));
    for code in ["req.setMethod('DELETE')", &moved] {
        let text = step(1, "POST", &server.at("/a"), &script("before-request", code));
        let (bench, collection, doc) = protected(&[("r.yml", &text)]);
        trust(&bench, &collection);
        assert!(play(&bench, &doc, times(&bench, &doc, 2, 1)).success);
        assert_eq!(questions(&bench).len(), 2, "{code}");
    }
}

/// Ce que le script d'une requête d'avant a écrit choisit le serveur de celle-ci : la question du départ ne pouvait pas le montrer.
#[test]
fn a_cited_request_sent_elsewhere_by_an_earlier_script_asks_again() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let found = format!("bru.setVar('a', '127.0.0.1:{}')", other.port);
    let found = script("after-response", &found);
    let files = [
        ("decouvrir.yml", &*step(1, "GET", &server.at("/"), &found)),
        ("creer.yml", &step(2, "POST", "http://{{a}}/users", "")),
    ];
    let (bench, collection, doc) = protected(&files);
    trust(&bench, &collection);
    let summary = play(&bench, &doc, times(&bench, &doc, 2, 1));
    assert!(summary.success, "{:#?}", entries(&bench));
    let asked = questions(&bench);
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[1].contains(&format!("POST {}", other.at("/users"))));
}

/// Le serveur vient d'une colonne : celui de la première ligne est cité, un autre se demande à son tour.
#[test]
fn a_server_taken_from_the_data_is_cited_by_its_first_row() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let (bench, _, doc) = protected(&[("r.yml", &step(1, "POST", "http://{{hote}}/a", ""))]);
    let (own, far) = (server.port, other.port);
    let rows = format!("hote,n\n127.0.0.1:{own},1\n127.0.0.1:{own},2\n127.0.0.1:{far},3\n");
    super::data::pick(&bench, &doc, "hotes.csv", &rows).unwrap();
    accept(&bench, true);
    let wide = SeriesOrder {
        data: true,
        ..order(&bench, &doc)
    };
    let summary = play(&bench, &doc, wide);
    assert_eq!(summary.passed, 3, "{:#?}", entries(&bench));
    let asked = questions(&bench);
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[1].contains(&format!("POST {}", other.at("/a"))));
}

/// Un `git pull` pendant la série : l'accord était pour un POST, vers ce serveur. Une autre adresse du même serveur ne redemande rien.
#[test]
fn a_cited_request_whose_file_changes_asks_again() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    for (method, url, asked) in [
        ("DELETE", server.at("/b"), 2),
        ("POST", other.at("/b"), 2),
        ("POST", server.at("/c"), 1),
    ] {
        let folder = Arc::new(Mutex::new(None));
        let (place, text) = (Arc::clone(&folder), step(2, method, &url, ""));
        let first = Server::new(move |_| {
            let file: Option<PathBuf> = place.lock().unwrap().clone();
            fs::write(file.unwrap(), &text).unwrap();
            ok("", "ok")
        });
        let files = [
            ("a.yml", &*step(1, "GET", &first.at("/a"), "")),
            // Écrite à la main, en minuscules : c'est la même écriture.
            ("b.yml", &step(2, "post", &server.at("/b"), "")),
        ];
        let (bench, _, doc) = protected(&files);
        *folder.lock().unwrap() = Some(bench.path("essai/b.yml"));
        accept(&bench, true);
        assert!(play(&bench, &doc, order(&bench, &doc)).success);
        let questions = questions(&bench);
        assert_eq!(questions.len(), asked, "{questions:#?}");
        let last = format!("{method} {url}");
        assert!(asked == 1 || questions[1].contains(&last), "{questions:#?}");
    }
}

/// Ce que le script d'après d'une file demande après le refus d'une autre ne défait pas la réponse qu'elle a déjà.
#[test]
fn a_refusal_in_one_lane_leaves_a_received_response_as_it_was() {
    let server = Server::new(|_| ok("", "ok"));
    let (add, more) = (server.at("/ajout"), server.at("/suite"));
    let code = format!(
        "if (bru.runner.iterationIndex === 0) await bru.sendRequest({{ method: 'POST', url: '{add}' }})
else {{ await new Promise((done) => setTimeout(done, 500)); try {{ await bru.sendRequest('{more}') }} catch {{}} }}"
    );
    let text = step(1, "GET", &server.at("/a"), &script("after-response", &code));
    let (bench, collection, doc) = protected(&[("a.yml", &text)]);
    trust(&bench, &collection);
    accept(&bench, false);
    let summary = play(&bench, &doc, times(&bench, &doc, 2, 2));
    assert_eq!(refused(&summary), "ui.series.declined");
    assert_eq!(
        (summary.failed, summary.passed),
        (1, 1),
        "{:#?}",
        entries(&bench)
    );
}

/// Citée au départ, une requête n'emporte pas l'accord de celles que ses scripts appellent.
#[test]
fn a_called_request_that_writes_asks_for_itself() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let call = script("before-request", "await bru.runRequest('appelee')");
    let files = [
        ("a.yml", &*step(1, "POST", &server.at("/a"), &call)),
        ("appelee.yml", &step(2, "POST", &other.at("/b"), "")),
    ];
    let (bench, collection, doc) = protected(&files);
    trust(&bench, &collection);
    let summary = play(
        &bench,
        &doc,
        SeriesOrder {
            iterations: 3,
            ..only(&bench, &doc, "a.yml")
        },
    );
    assert!(summary.success, "{:#?}", entries(&bench));
    let asked = questions(&bench);
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[0].contains("POST r1") && asked[1].contains(&other.at("/b")));
    assert!((0..3).all(|_| other.next().starts_with("POST /b ")));
}

/// Refusée en route, elle arrête tout, et la requête d'après ne part pas.
#[test]
fn a_refusal_halfway_stops_everything() {
    let (server, other) = (Server::new(|_| ok("", "ok")), Server::new(|_| ok("", "ok")));
    let (bench, doc) = surprising(&server, &other);
    let desk = Arc::clone(&bench.desk);
    // Oui à la première question, non à la suivante.
    meanwhile(&bench, move || {
        let own = Arc::clone(&desk);
        let refuse = move || *own.accepts.lock().unwrap() = false;
        *desk.meanwhile.lock().unwrap() = Some(Box::new(refuse));
    });
    let summary = play(&bench, &doc, order(&bench, &doc));
    assert_eq!(refused(&summary), "ui.series.declined");
    let heard = told(&entries(&bench));
    assert_eq!(heard, ["a", "b Failed", "c NotRun", "d NotRun"]);
    assert_eq!(questions(&bench).len(), 2);
    assert!(server.next().starts_with("POST /a/7 "));
    assert!(server.got_nothing() && other.got_nothing());
}

/// Deux files veulent le même accord au même instant : une question. Un refus dans l'une arrête l'autre, sans la poser de nouveau.
#[test]
fn lanes_that_want_the_same_agreement_ask_once() {
    let proxy = Server::new(|_| ok("", "ok"));
    let code = "await bru.sendRequest({ method: 'GET', url: 'http://tiers.test/' })";
    let bench = Bench::new();
    let settings = Settings {
        proxy: ProxySettings {
            mode: ProxyMode::Manual,
            host: "127.0.0.1".to_owned(),
            port: Some(proxy.port),
            ..ProxySettings::default()
        },
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        (
            "r.yml",
            &step(
                1,
                "GET",
                "http://api.test/",
                &script("before-request", code),
            ),
        ),
        ("s.yml", &step(2, "GET", "http://api.test/suite", "")),
    ]);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    let wide = || times(&bench, &doc, 8, 4);
    accept(&bench, false);
    let summary = run(&bench, &doc, wide());
    assert_eq!(refused(&summary), "ui.scripts.server_refused");
    assert_eq!(questions(&bench).len(), 1);
    // Celle qui a posé la question ; les autres n'y sont pour rien.
    assert_eq!((summary.failed, summary.not_run), (1, 15));
    assert!(proxy.got_nothing(), "rien ne part après un refus");

    accept(&bench, true);
    let summary = run(&bench, &doc, wide());
    assert!(summary.success);
    let asked = questions(&bench);
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert!(asked[0].contains("http://tiers.test"));
}

/// L'utilisateur prend son temps : le script d'une autre file, qui attend son tour de demander, n'en meurt pas.
#[test]
fn a_slow_answer_does_not_end_the_scripts_that_wait_for_their_turn() {
    let server = Server::new(|_| ok("", "ok"));
    let code = format!(
        "await bru.sendRequest({{ method: 'POST', url: '{}' }})",
        server.at("/ajout")
    );
    let more = script("before-request", &code);
    let (bench, collection, doc) = protected(&[("r.yml", &step(1, "GET", &server.at("/"), &more))]);
    trust(&bench, &collection);
    let patience = iamapi_core::script::DEFAULT_TIMEOUT + Duration::from_secs(2);
    meanwhile(&bench, move || thread::sleep(patience));
    let summary = play(&bench, &doc, times(&bench, &doc, 2, 2));
    assert!(summary.success, "{:#?}", entries(&bench));
    assert_eq!(questions(&bench).len(), 1);
}

/// Refusée à une file, la question arrête aussi celle qui préparait sa requête : pas encore partie, elle n'a pas joué, et n'est pas en échec.
#[test]
fn a_refusal_in_one_lane_is_not_a_failure_of_the_other() {
    let server = Server::new(|_| ok("", "ok"));
    // Ensuite, elle envoie sa requête, ou son script veut d'abord en envoyer une autre.
    for then in ["", &format!("await bru.sendRequest('{}')", server.at("/b"))] {
        let code = format!(
            "if (bru.runner.iterationIndex === 0) await bru.sendRequest({{ method: 'POST', url: '{}' }})
else {{ await new Promise((done) => setTimeout(done, 500)); {then} }}",
            server.at("/ajout")
        );
        let text = step(1, "GET", &server.at("/a"), &script("before-request", &code));
        let (bench, collection, doc) = protected(&[("a.yml", &text)]);
        trust(&bench, &collection);
        accept(&bench, false);
        let summary = play(&bench, &doc, times(&bench, &doc, 2, 2));
        assert_eq!(refused(&summary), "ui.series.declined");
        assert_eq!((summary.failed, summary.not_run), (1, 1), "{then}");
        let heard = entries(&bench);
        let other = heard.iter().find(|entry| entry.iteration == 1).unwrap();
        assert_eq!(
            (other.outcome, &other.error),
            (SeriesOutcome::NotRun, &None)
        );
        assert_eq!(questions(&bench).len(), 1);
        assert!(server.got_nothing());
    }
}

/// Refusé à un script d'après la réponse, qui le tait : la requête est quand même en échec, et rien d'autre ne part.
#[test]
fn a_hushed_refusal_after_the_response_stops_the_series() {
    let server = Server::new(|_| ok("", "ok"));
    let code = format!(
        "try {{ await bru.sendRequest({{ method: 'POST', url: '{}' }}) }} catch {{}}",
        server.at("/ajout")
    );
    let after = script("after-response", &code);
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/a"), &after)),
        ("b.yml", &step(2, "GET", &server.at("/b"), "")),
    ];
    let (bench, collection, doc) = protected(&files);
    trust(&bench, &collection);
    accept(&bench, false);
    let summary = play(&bench, &doc, order(&bench, &doc));
    assert_eq!(refused(&summary), "ui.series.declined");
    let heard = entries(&bench);
    assert_eq!(told(&heard), ["a Failed", "b NotRun"]);
    assert!(heard[0].status == Some(200) && heard[0].kept && heard[0].error.is_some());
    assert!(server.next().starts_with("GET /a ") && server.got_nothing());
}

/// La session ouverte sur ce poste, demandée par plusieurs files : une question aussi. Sans ticket, l'envoi échoue ensuite sous Linux.
#[test]
fn lanes_ask_once_about_the_open_session() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let auth = "  auth:\n    type: ntlm\n    domain: \"negotiate:\"\n";
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        ("r.yml", &step(1, "GET", &server.at("/"), auth)),
    ]);
    let doc = bench.doc(&collection, "");
    let wide = || times(&bench, &doc, 6, 6);
    let summary = run(&bench, &doc, wide());
    assert_eq!(refused(&summary), "ui.session_refused");
    assert_eq!(questions(&bench).len(), 1);
    assert!(server.got_nothing());
    accept(&bench, true);
    let summary = run(&bench, &doc, wide());
    assert!(summary.stop.is_none(), "{:?}", summary.stop);
    assert_eq!(questions(&bench).len(), 1);
}

/// Un script changé par un `git pull` : la question cite les fichiers, chacun sur sa ligne, et ne revient pas à chaque file.
#[test]
fn scripts_changed_outside_ask_once_and_list_their_files() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let file = |code: &str| step(1, "GET", &server.at("/"), &script("before-request", code));
    let folder = |code: &str| {
        format!(
            "info:\n  name: api\n  type: folder\nrequest:\n  scripts:\n    - type: before-request\n      code: {code}\n"
        )
    };
    let collection = bench.open_with(&[
        ("api/folder.yml", &folder("'let a'")),
        ("api/r.yml", &file("let b")),
    ]);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    run(&bench, &doc, order(&bench, &doc));
    bench.unwatch(&collection);
    bench.write(
        "essai",
        &[
            ("api/folder.yml", &folder("'let c'")),
            ("api/r.yml", &file("let d")),
        ],
    );
    bench
        .shell
        .reread(&bench.shell.space(&collection.id).unwrap());
    accept(&bench, false);
    let wide = || times(&bench, &doc, 4, 4);
    let summary = run(&bench, &doc, wide());
    assert_eq!(refused(&summary), "ui.series.declined");
    let asked = questions(&bench);
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert!(
        asked[0].contains("\n\napi/folder.yml\napi/r.yml\n\n"),
        "{}",
        asked[0]
    );
    accept(&bench, true);
    assert!(run(&bench, &doc, wide()).success);
    assert_eq!(questions(&bench).len(), 1);
}

/// Répond à chaque `sendQuestion`, et rend les noms demandés.
fn answering<T>(
    bench: &Bench,
    count: usize,
    give: Option<&str>,
    play: impl FnOnce() -> T,
) -> (T, Vec<String>) {
    thread::scope(|scope| {
        let webview = scope.spawn(|| {
            let mut asked = Vec::new();
            for _ in 0..count {
                let (send, names) = bench.wait(|event| match event {
                    AppEvent::SendQuestion { send, names, .. } => {
                        Some((send.clone(), names.clone()))
                    }
                    _ => None,
                });
                let given = give.map(|text| {
                    names
                        .iter()
                        .map(|name| format!("{text}{}", &name[1..]))
                        .collect()
                });
                asked.extend(names);
                bench.shell.send_answer(send, given).unwrap();
            }
            asked
        });
        let done = play();
        (done, webview.join().unwrap())
    })
}

/// `{{?nom}}` : une fois pour toute la série, avec ou sans l'accord des scripts ; y renoncer l'arrête, sans échec.
#[test]
fn a_value_asked_by_name_is_asked_once() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/a?c={{?code}}"), "")),
        (
            "b.yml",
            &step(2, "GET", &server.at("/b?c={{?code}}&v={{?ville}}"), ""),
        ),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    for is_trusted in [false, true] {
        if is_trusted {
            trust(&bench, &collection);
        }
        let wide = times(&bench, &doc, 3, 3);
        let (summary, asked) = answering(&bench, 2, Some("x-"), || run(&bench, &doc, wide));
        assert!(summary.success);
        assert_eq!(asked, ["?code", "?ville"]);
        let received: Vec<_> = (0..6).map(|_| server.next()).collect();
        assert!(
            received.iter().all(|one| one.contains("c=x-code")),
            "{received:#?}"
        );
    }
    // Renoncer dans une file vaut pour les autres : elles ne redemandent rien.
    let wide = times(&bench, &doc, 3, 3);
    bench.forget_events();
    let (summary, _) = answering(&bench, 1, None, || run(&bench, &doc, wide));
    assert_eq!(summary.stop, Some(SeriesStop::Cancelled));
    assert_eq!((summary.not_run, summary.failed), (6, 0));
    assert!(server.got_nothing());
}

/// Coffre fermé : la question se pose avant la première requête, et seulement si l'une d'elles a besoin d'un secret.
#[test]
fn a_closed_vault_is_asked_before_anything_plays() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::with(Ring::absent());
    let secret = "runtime:\n  variables:\n    - name: cle\n      secret: true\n";
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/a"), "")),
        ("b.yml", &step(2, "GET", &server.at("/b?c={{cle}}"), secret)),
    ];
    let collection = bench.open_with(&files);
    let own = bench.doc(&collection, "b.yml");
    let unlock = |bench: &Bench| bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    // Le premier refus fait proposer la phrase de passe.
    let to = VariableTarget(None);
    let (name, value) = ("cle".to_owned(), "S3cret-de-b".to_owned());
    let refused = bench
        .shell
        .variable_save(own.id.clone(), to, name, value, true, None);
    assert_eq!(refused.unwrap_err().code, "secrets.no_key");
    unlock(&bench);
    bench.save_own_secret(&own, "cle", "S3cret-de-b");
    let bench = bench.restarted();
    bench.wait(|event| match event {
        AppEvent::VaultChanged { vault } => (*vault == Vault::Locked).then_some(()),
        _ => None,
    });
    let collection = bench.open(&bench.path("essai"));
    let doc = bench.doc(&collection, "");
    let only = only(&bench, &doc, "a.yml");
    assert!(run(&bench, &doc, only).success);
    server.next();
    let send = id();
    let all = order(&bench, &doc);
    let locked = start(&bench, &doc, None, send.clone(), all.clone()).unwrap_err();
    assert_eq!(locked.code, "secrets.passphrase_required");
    assert!(server.got_nothing());
    unlock(&bench);
    // La webview refait la même commande, sous le même identifiant.
    assert!(start(&bench, &doc, None, send, all).unwrap().success);
    assert!(server.next().starts_with("GET /a") && server.next().contains("S3cret-de-b"));
}

/// Ouvert au départ, le coffre tombe en panne ensuite. Le trousseau n'est plus demandé : rien ne change. Le fichier abîmé, lui, arrête la
/// lecture des secrets : chaque requête qui en a besoin échoue en le disant, les autres jouent.
#[test]
fn a_vault_that_breaks_on_the_way_fails_only_what_needs_it() {
    for is_file in [false, true] {
        let bench = Arc::new(Bench::new());
        let (own, seen) = (Arc::downgrade(&bench), AtomicUsize::new(0));
        let server = Server::new(move |_| {
            if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                let bench = own.upgrade().unwrap();
                match is_file {
                    true => std::fs::write(bench.shell.vault_file(), "abîmé").unwrap(),
                    false => bench.ring.fails(true),
                }
            }
            ok("", "ok")
        });
        let secret = "runtime:\n  variables:\n    - name: cle\n      secret: true\n";
        let files = [
            (
                "a.yml",
                &*step(1, "GET", &server.at("/a?c={{cle}}"), secret),
            ),
            ("b.yml", &step(2, "GET", &server.at("/b"), "")),
            ("c.yml", &step(3, "GET", &server.at("/c?c={{cle}}"), secret)),
        ];
        let collection = bench.open_with(&files);
        for name in ["a.yml", "c.yml"] {
            bench.save_own_secret(&bench.doc(&collection, name), "cle", "S3cret-de-serie");
        }
        let doc = bench.doc(&collection, "");
        bench.forget_events();
        let summary = run(&bench, &doc, order(&bench, &doc));
        let heard = entries(&bench);
        assert_eq!(summary.stop, None);
        let (shown, error) = (told(&heard), heard[2].error.clone());
        match is_file {
            false => assert_eq!(shown, ["a", "b", "c"]),
            true => {
                assert_eq!(shown, ["a", "b", "c Failed"], "{error:?}");
                assert!(error.unwrap().contains("coffre.bin"));
            }
        }
    }
}

/// L'accord des scripts retiré pendant la série : rien d'autre ne joue, et elle le dit.
#[test]
fn an_agreement_withdrawn_stops_the_series() {
    let count = Arc::new(AtomicUsize::new(0));
    let bench = Arc::new(Bench::new());
    let (seen, own, all) = (
        Arc::clone(&count),
        Arc::downgrade(&bench),
        Arc::new(std::sync::Mutex::new(None)),
    );
    let known = Arc::clone(&all);
    let server = Server::new(move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 1 {
            let id: CollectionId = known.lock().unwrap().clone().unwrap();
            own.upgrade()
                .unwrap()
                .shell
                .scripts_forget(id, false)
                .unwrap();
        }
        ok("", "ok")
    });
    let code = script("tests", "test('a', () => {})");
    let texts: Vec<_> = (1..5)
        .map(|seq| step(seq, "GET", &server.at("/"), &code))
        .collect();
    let names = ["a.yml", "b.yml", "c.yml", "d.yml"];
    let files: Vec<_> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (*name, &**text))
        .collect();
    let collection = bench.open_with(&files);
    *all.lock().unwrap() = Some(collection.id.clone());
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "");
    bench.forget_events();
    let summary = run(&bench, &doc, order(&bench, &doc));
    assert_eq!(refused(&summary), "ui.doc_stale");
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert_eq!(told(&entries(&bench))[2..], ["c Failed", "d NotRun"]);
}

/// Trois requêtes attendent le même accord pour leur jeton : refusé une fois, il ne se redemande pas, et rien ne part.
#[test]
fn a_refused_token_stops_the_series() {
    let (proxy, bench, collection) = crate::tests::given::public_client();
    let doc = bench.doc(&collection, "");
    accept(&bench, false);
    questions(&bench);
    let summary = run(&bench, &doc, order(&bench, &doc));
    assert_eq!(questions(&bench).len(), 1);
    assert_eq!(refused(&summary), "ui.token.server_refused");
    assert!(!summary.success && proxy.got_nothing());
}
