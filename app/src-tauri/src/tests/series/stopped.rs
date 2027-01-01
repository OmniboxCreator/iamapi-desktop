//! Arrêter : l'utilisateur, l'onglet, l'application. Rien ne tourne encore ensuite, et le bilan dit ce qui n'a pas joué.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;

fn slow(bench: &Bench, server: &Server) -> (Collection, Doc) {
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/a"), "")),
        ("b.yml", &step(2, "GET", &server.at("/b"), "")),
        ("c.yml", &step(3, "GET", &server.at("/c"), "")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "");
    (collection, doc)
}

/// Joue pendant que `act` s'en mêle.
fn during(
    bench: &Bench,
    doc: &Doc,
    order: SeriesOrder,
    act: impl FnOnce(&SendId),
) -> Result<SeriesSummary, Failure> {
    let send = id();
    bench.forget_events();
    thread::scope(|scope| {
        let played = scope.spawn(|| start(bench, doc, None, send.clone(), order));
        act(&send);
        played.join().unwrap()
    })
}

fn wait_entry(bench: &Bench, name: &str) -> SeriesEntry {
    bench.wait(|event| match event {
        AppEvent::SeriesEntry { entry, .. } if entry.path.0 == name => Some(entry.clone()),
        _ => None,
    })
}

/// En plein délai, puis en pleine requête : elle rend son bilan tout de suite, la connexion se ferme, rien ne part plus.
#[test]
fn stopping_gives_the_report_at_once() {
    let server = Server::new(|request| match request.starts_with("GET /b ") {
        true => Reply::Stalled(String::new()),
        false => ok("", "ok"),
    });
    let bench = Bench::new();
    let (_, doc) = slow(&bench, &server);
    let clock = Instant::now();
    let long = SeriesOrder {
        delay: 3_600_000,
        iterations: 2,
        ..order(&bench, &doc)
    };
    let summary = during(&bench, &doc, long, |send| {
        wait_entry(&bench, "a.yml");
        bench.shell.send_cancel(send.clone()).unwrap();
    });
    let summary = summary.unwrap();
    assert!(clock.elapsed() < Duration::from_secs(60));
    assert_eq!(summary.stop, Some(SeriesStop::Cancelled));
    assert_eq!((summary.passed, summary.not_run), (1, 5));
    // Seules les requêtes de l'itération commencée ont leur ligne.
    assert_eq!(told(&entries(&bench)), ["b NotRun", "c NotRun"]);
    server.next();
    assert!(server.got_nothing());

    let summary = during(&bench, &doc, order(&bench, &doc), |send| {
        assert!(server.next().starts_with("GET /a ") && server.next().starts_with("GET /b "));
        bench.shell.send_cancel(send.clone()).unwrap();
    });
    assert_eq!(summary.unwrap().not_run, 2);
    server.wait_closed();
    let heard = entries(&bench);
    assert_eq!(told(&heard), ["a", "b NotRun", "c NotRun"]);
    assert!(
        heard[1].error.is_some() && heard[2].error.is_none(),
        "le serveur l'a peut-être reçue : {heard:#?}"
    );
    assert!(server.got_nothing());
    // Une seule réponse, et rien d'incomplet.
    assert_eq!(stored(&bench).len(), 1);
}

/// Annulée avant d'être connue, ou pendant la question du départ : rien n'a joué, et il n'y a pas de bilan.
#[test]
fn a_series_cancelled_before_it_starts_never_plays() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let (_, doc) = slow(&bench, &server);
    let send = id();
    bench.shell.send_cancel(send.clone()).unwrap();
    let all = order(&bench, &doc);
    assert_eq!(
        start(&bench, &doc, None, send.clone(), all.clone())
            .unwrap_err()
            .code,
        "ui.cancelled"
    );
    assert!(server.got_nothing());
    // Partie, elle ne se rejoue pas sous le même identifiant.
    start(&bench, &doc, None, send.clone(), all.clone()).unwrap();
    assert_eq!(
        start(&bench, &doc, None, send, all).unwrap_err().code,
        "ui.internal"
    );
}

/// Fermer l'onglet l'arrête et oublie tout : réponses, bilan, données. L'application aussi, et plus rien ne reste sur le disque.
#[test]
fn closing_the_tab_or_the_application_leaves_nothing() {
    for quits in [false, true] {
        let server = Server::new(|request| match request.starts_with("GET /b ") {
            true => {
                Reply::Stalled("HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nmoitié".to_owned())
            }
            false => ok("", "ok"),
        });
        let bench = Bench::new();
        let (_, doc) = slow(&bench, &server);
        fs::write(bench.path("d.csv"), "a\n1\n2\n").unwrap();
        *bench.desk.files.lock().unwrap() = vec![bench.path("d.csv")];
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
        let summary = during(&bench, &doc, order, |_| {
            (0..4).for_each(|_| drop(server.next()));
            match quits {
                true => assert!(bench.shell.may_quit(true)),
                false => bench.shell.doc_close(doc.id.clone()).unwrap(),
            }
        });
        assert_eq!(summary.unwrap().stop, Some(SeriesStop::Cancelled));
        server.wait_closed();
        assert!(server.got_nothing());
        bench.until(|| stored(&bench).is_empty());
        if !quits {
            assert!(bench.shell.series.lock().unwrap().is_empty());
            let exchange = bench.shell.series_exchange(doc.id.clone(), 0);
            assert!(exchange.unwrap().is_none());
        }
    }
}

/// Finie, puis son onglet fermé : rien n'en reste non plus. Une requête jamais montrée par la série garde, elle, ses envois.
#[test]
fn closing_a_finished_series_forgets_it() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let (collection, doc) = slow(&bench, &server);
    run(&bench, &doc, order(&bench, &doc));
    let alone = bench.send(&bench.doc(&collection, "a.yml")).unwrap();
    assert_eq!(stored(&bench).len(), 4);
    bench.shell.doc_close(doc.id.clone()).unwrap();
    assert_eq!(stored(&bench).len(), 1);
    assert!(bench.shell.kept(&alone.response).is_ok());
    assert!(bench.shell.series.lock().unwrap().is_empty());
}

/// Le bilan vient après la fin de tout ce qui travaillait pour elle.
#[test]
fn nothing_runs_any_more_once_the_report_is_there() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let auth = "  auth:\n    type: ntlm\n    domain: \"negotiate:\"\n";
    let manifest = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";
    let text = step(1, "GET", &server.at("/"), auth);
    let collection = bench.open_with(&[("opencollection.yml", manifest), ("r.yml", &text)]);
    let doc = bench.doc(&collection, "");
    let (read, is_read) = channel();
    let is_over = Arc::new(AtomicBool::new(false));
    let over = Arc::clone(&is_over);
    meanwhile(&bench, move || {
        read.send(()).unwrap();
        thread::sleep(Duration::from_millis(700));
        over.store(true, Ordering::SeqCst);
    });
    let summary = during(&bench, &doc, order(&bench, &doc), |send| {
        is_read.recv().unwrap();
        bench.shell.send_cancel(send.clone()).unwrap();
    });
    assert!(is_over.load(Ordering::SeqCst), "un fil travaillait encore");
    assert_eq!(summary.unwrap().stop, Some(SeriesStop::Cancelled));
}

/// La collection retirée de l'application pendant qu'elle joue : la série s'arrête, et rien n'en reste.
#[test]
fn closing_the_collection_stops_its_series() {
    let server = Server::new(|request| match request.starts_with("GET /b ") {
        true => Reply::Stalled(String::new()),
        false => ok("", "ok"),
    });
    let bench = Bench::new();
    let (collection, doc) = slow(&bench, &server);
    let summary = during(&bench, &doc, order(&bench, &doc), |_| {
        (0..2).for_each(|_| drop(server.next()));
        bench.shell.collection_close(collection.id.clone()).unwrap();
    });
    let summary = summary.unwrap();
    assert_eq!(summary.stop, Some(SeriesStop::Cancelled));
    assert_eq!((summary.passed, summary.not_run), (1, 2));
    server.wait_closed();
    assert!(server.got_nothing() && stored(&bench).is_empty());
    assert!(bench.shell.series.lock().unwrap().is_empty());
}

/// Arrêtée pendant qu'une question attend : le bilan n'attend pas la réponse, et aucune autre question ne suit.
#[test]
fn stopping_does_not_wait_for_a_question_already_asked() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let auth = "  auth:\n    type: ntlm\n    domain: \"negotiate:\"\n";
    let collection = bench.open_with(&[
        (
            "opencollection.yml",
            "opencollection: 1.0.0\ninfo:\n  name: Essai\n",
        ),
        ("r.yml", &step(1, "GET", &server.at("/"), auth)),
    ]);
    let doc = bench.doc(&collection, "");
    let ((read, is_read), (answer, answered)) = (channel(), channel::<()>());
    meanwhile(&bench, move || {
        read.send(()).unwrap();
        answered.recv().unwrap();
    });
    let order = SeriesOrder {
        iterations: 3,
        lanes: 3,
        ..order(&bench, &doc)
    };
    let clock = Instant::now();
    let summary = during(&bench, &doc, order, |send| {
        is_read.recv().unwrap();
        bench.shell.send_cancel(send.clone()).unwrap();
    });
    assert!(clock.elapsed() < Duration::from_secs(30));
    assert_eq!(summary.unwrap().stop, Some(SeriesStop::Cancelled));
    answer.send(()).unwrap();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(questions(&bench).len(), 1);
    assert!(server.got_nothing());
}

/// Changer d'environnement pendant qu'elle joue n'y touche pas ; avant, elle refuse de commencer.
#[test]
fn a_series_keeps_the_environment_it_started_under() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let (one, other) = (
        local("  - name: qui\n    value: un\n"),
        local("  - name: qui\n    value: autre\n"),
    );
    let files = [
        ("a.yml", &*step(1, "GET", &server.at("/a/{{qui}}"), "")),
        ("b.yml", &step(2, "GET", &server.at("/b/{{qui}}"), "")),
        (ENVIRONMENT, &one),
        ("environments/autre.yml", &other),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, ENVIRONMENT);
    let doc = bench.doc(&collection, "");
    let slow = SeriesOrder {
        delay: 300,
        ..order(&bench, &doc)
    };
    let stale = start(&bench, &doc, None, id(), slow.clone()).unwrap_err();
    assert_eq!(stale.code, "ui.environment_changed");
    let send = id();
    thread::scope(|scope| {
        let played = scope.spawn(|| start(&bench, &doc, Some(ENVIRONMENT), send.clone(), slow));
        assert!(server.next().starts_with("GET /a/un "));
        bench.choose(&collection, "environments/autre.yml");
        assert!(server.next().starts_with("GET /b/un "));
        assert!(played.join().unwrap().unwrap().success);
    });
}

/// Le dossier de la collection disparaît en route : ce qui reste échoue en le disant, et la série finit.
#[test]
fn a_collection_that_vanishes_fails_what_is_left() {
    let server = Server::new(|_| ok("", "ok"));
    let bench = Bench::new();
    let (collection, doc) = slow(&bench, &server);
    bench.unwatch(&collection);
    let order = SeriesOrder {
        delay: 300,
        ..order(&bench, &doc)
    };
    let summary = during(&bench, &doc, order, |_| {
        server.next();
        rename(&bench.path("essai"), &bench.path("ailleurs"));
    });
    let summary = summary.unwrap();
    assert_eq!(
        (summary.passed, summary.failed, summary.success),
        (1, 2, false)
    );
    let heard = entries(&bench);
    assert!(
        heard[1..].iter().all(|entry| entry.error.is_some()),
        "{heard:#?}"
    );
    assert!(server.got_nothing());
}
