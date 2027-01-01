//! Le moteur, contre un joueur factice : une règle de docs/05, « Exécution en série », par essai.

use super::*;
use crate::series::Row;
use crate::store::RelPath;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Ne sert qu'à faire échouer un essai au lieu de le bloquer.
const PATIENCE: Duration = Duration::from_secs(20);
/// Aucun essai ne l'attend.
const FOREVER: Duration = Duration::from_secs(3600);

/// Ce que fait une requête factice. D'office, elle réussit tout de suite.
#[derive(Default)]
struct Act {
    outcome: Option<Outcome>,
    flow: Flow,
    refusal: Option<&'static str>,
    time: Duration,
}

struct Call<'c> {
    name: &'c str,
    turn: &'c Turn,
    /// Requêtes que cette file a déjà jouées.
    before: usize,
}

struct Fake<F> {
    act: F,
    lanes: AtomicUsize,
    /// En vol maintenant, et au plus en même temps.
    flying: AtomicUsize,
    most: AtomicUsize,
    told: Mutex<Vec<String>>,
}

struct Flying<'f>(&'f AtomicUsize);

impl Drop for Flying<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl<F: Fn(Call<'_>) -> Act + Sync> Player for Fake<F> {
    type Lane = usize;

    fn lane(&self) -> usize {
        self.lanes.fetch_add(1, Ordering::SeqCst);
        0
    }

    async fn play(&self, lane: &mut usize, item: &Item, turn: &Turn) -> Played {
        let flying = self.flying.fetch_add(1, Ordering::SeqCst) + 1;
        let _flying = Flying(&self.flying);
        self.most.fetch_max(flying, Ordering::SeqCst);
        let act = (self.act)(Call {
            name: &item.name,
            turn,
            before: *lane,
        });
        *lane += 1;
        // Même nulle, une attente prend une milliseconde.
        if !act.time.is_zero() {
            tokio::time::sleep(act.time).await;
        }
        Played {
            entry: Entry {
                outcome: act.outcome.unwrap_or(Outcome::Passed),
                ..unplayed(item, usize::MAX, None)
            },
            flow: act.flow,
            refusal: act.refusal.map(str::to_owned),
        }
    }

    fn tell(&self, entry: &Entry) {
        let line = format!("{} {}{}", entry.iteration, entry.name, mark(entry));
        self.told.lock().unwrap().push(line);
    }

    fn text(&self, error: &Error) -> String {
        error.to_string()
    }
}

fn fake<F: Fn(Call<'_>) -> Act + Sync>(act: F) -> Fake<F> {
    Fake {
        act,
        lanes: AtomicUsize::new(0),
        flying: AtomicUsize::new(0),
        most: AtomicUsize::new(0),
        told: Mutex::default(),
    }
}

/// Chaque requête : son chemin, sans `.yml`, et son nom après `=` s'il diffère.
fn plan(items: &[&str], iterations: usize) -> Plan {
    let item = |text: &&str| {
        let (path, name) = text.split_once('=').unwrap_or((text, text));
        Item {
            path: RelPath::new(&format!("{path}.yml")).unwrap(),
            name: name.to_owned(),
            method: "GET".to_owned(),
            tags: Vec::new(),
            is_tested: false,
        }
    };
    Plan {
        name: "essai".to_owned(),
        items: items.iter().map(item).collect(),
        rows: Vec::new(),
        iterations,
        delay: Duration::ZERO,
        bail: false,
        lanes: 1,
    }
}

/// `!` : échec, `~` : sautée, `-` : pas jouée, `/` : coupée en vol.
fn mark(entry: &Entry) -> &'static str {
    match (entry.outcome, &entry.error) {
        (Outcome::Passed, _) => "",
        (Outcome::Failed, _) => "!",
        (Outcome::Skipped, _) => "~",
        (Outcome::NotRun, None) => "-",
        (Outcome::NotRun, Some(_)) => "/",
    }
}

/// Une itération par groupe, chaque requête avec sa marque.
fn shown(report: &Report) -> String {
    let mut text = String::new();
    let mut iteration = 0;
    for entry in &report.entries {
        assert!(entry.iteration < report.iterations, "{}", entry.name);
        while iteration < entry.iteration {
            text.push_str(" |");
            iteration += 1;
        }
        let path = entry.path.trim_end_matches(".yml");
        text.push_str(&format!(" {path}{}", mark(entry)));
    }
    text.trim_start().to_owned()
}

async fn run<F: Fn(Call<'_>) -> Act + Sync>(plan: &Plan, fake: &Fake<F>) -> Report {
    stopped(plan, fake, std::future::pending()).await
}

async fn stopped<F: Fn(Call<'_>) -> Act + Sync>(
    plan: &Plan,
    fake: &Fake<F>,
    stop: impl Future<Output = ()> + Send,
) -> Report {
    let report = tokio::time::timeout(PATIENCE, play(plan, fake, stop)).await;
    let report = report.expect("la série ne finit pas");
    assert_eq!(fake.flying.load(Ordering::SeqCst), 0, "encore en vol");
    report
}

fn to(name: &str) -> Act {
    Act {
        flow: Flow {
            next: Some(Next::Request(name.to_owned())),
            ..Flow::default()
        },
        ..Act::default()
    }
}

fn ended() -> Act {
    Act {
        flow: Flow {
            next: Some(Next::End),
            ..Flow::default()
        },
        ..Act::default()
    }
}

fn outcome(outcome: Outcome) -> Act {
    Act {
        outcome: Some(outcome),
        ..Act::default()
    }
}

fn lasting(time: Duration) -> Act {
    Act {
        time,
        ..Act::default()
    }
}

fn refused(text: &str) -> Option<Stop> {
    Some(Stop::Refused(text.to_owned()))
}

#[tokio::test]
async fn every_iteration_plays_the_plan_in_order_and_knows_its_rank() {
    let turns = Mutex::new(Vec::new());
    let fake = fake(|call| {
        let turn = (call.turn.iteration, call.turn.iterations);
        turns.lock().unwrap().push(turn);
        Act::default()
    });
    let report = run(&plan(&["b", "a"], 3), &fake).await;
    assert_eq!(shown(&report), "b a | b a | b a");
    assert_eq!(
        *turns.lock().unwrap(),
        [(0, 3), (0, 3), (1, 3), (1, 3), (2, 3), (2, 3)]
    );
    assert_eq!((report.iterations, &report.stop), (3, &None));
    assert_eq!(report.name, "essai");
    assert!(report.has_passed());
    let told = ["0 b", "0 a", "1 b", "1 a", "2 b", "2 a"];
    assert_eq!(*fake.told.lock().unwrap(), told);
}

/// Une ligne, une itération : `iterations` ne compte plus.
#[tokio::test]
async fn data_rows_make_the_iterations() {
    let row = |n: usize| -> Row { [("n".to_owned(), json!(n))].into_iter().collect() };
    let seen = Mutex::new(Vec::new());
    let fake = fake(|call| {
        seen.lock().unwrap().push(call.turn.row["n"].clone());
        Act::default()
    });
    let data = Plan {
        rows: vec![row(7), row(8)],
        ..plan(&["a"], 50)
    };
    let report = run(&data, &fake).await;
    assert_eq!((shown(&report).as_str(), report.iterations), ("a | a", 2));
    assert_eq!(*seen.lock().unwrap(), [json!(7), json!(8)]);
}

#[tokio::test]
async fn nothing_to_play_is_not_a_success() {
    for empty in [plan(&[], 2), plan(&["a"], 0)] {
        let report = run(&empty, &fake(|_| Act::default())).await;
        assert!(report.entries.is_empty() && report.stop.is_none());
        assert!(!report.has_passed());
    }
}

/// Chaque cas : le plan, qui demande quoi (une seule fois), et ce qui joue. Ce qu'un saut enjambe n'est pas « pas joué ».
#[tokio::test]
async fn the_next_request_is_a_path_then_a_name() {
    let cases: [(&[&str], &str, &str, &str); 10] = [
        (&["a", "b", "c"], "a", "c", "a c"),
        (&["a", "b", "c"], "c", "a", "a b c a b c"),
        (&["a", "b", "d/c=nom"], "a", "d/c", "a d/c"),
        (&["a", "b", "d/c=nom"], "a", "nom", "a d/c"),
        (&["a", "b", "d/c"], "a", "./d/c.yml", "a d/c"),
        // Un chemin l'emporte sur un nom, même plus loin.
        (&["a", "x=c", "b", "c=y"], "a", "c", "a c"),
        // De plusieurs, la première après celle qui joue, sinon la première.
        (&["1=n", "a", "b", "2=n", "3=n"], "a", "n", "1 a 2 3"),
        (&["1=n", "b", "2=n", "a"], "a", "n", "1 b 2 a 1 b 2 a"),
        // Un nom peut avoir une barre.
        (&["a", "b", "c=GET /x"], "a", "GET /x", "a c"),
        (&["a", "b"], "b", "b", "a b b"),
    ];
    for (items, from, next, expected) in cases {
        let is_asked = AtomicUsize::new(0);
        let fake = fake(|call| {
            let is_first = call.name == from && is_asked.fetch_add(1, Ordering::SeqCst) == 0;
            if is_first { to(next) } else { Act::default() }
        });
        let report = run(&plan(items, 1), &fake).await;
        assert_eq!(shown(&report), expected, "{from} → {next}");
        assert!(report.has_passed());
    }
}

#[tokio::test]
async fn null_ends_the_iteration_only() {
    let fake = fake(|call| match call.name {
        "a" => ended(),
        _ => Act::default(),
    });
    let report = run(&plan(&["a", "b"], 2), &fake).await;
    assert_eq!(shown(&report), "a | a");
    assert!(report.stop.is_none() && report.has_passed());
}

/// Bruno écrit une ligne au journal, puis joue la suivante.
#[tokio::test]
async fn an_absent_step_fails_the_series() {
    let fake = fake(|call| match call.name {
        "b" => to("absente"),
        _ => Act::default(),
    });
    let report = run(&plan(&["a", "b", "c"], 2), &fake).await;
    assert_eq!(shown(&report), "a b c- | a- b- c-");
    assert_eq!(report.stop, refused("series.step name=absente"));
    assert!(!report.has_passed());
}

#[tokio::test]
async fn a_skipped_or_failed_request_keeps_its_decision() {
    for (what, expected) in [(Outcome::Skipped, "a~ c"), (Outcome::Failed, "a! c")] {
        let fake = fake(|call| match call.name {
            "a" => Act {
                outcome: Some(what),
                ..to("c")
            },
            _ => Act::default(),
        });
        let report = run(&plan(&["a", "b", "c"], 1), &fake).await;
        assert_eq!(shown(&report), expected);
        assert!(report.stop.is_none());
    }
}

/// Une seule requête qui se rappelle elle-même : la limite est par itération, et se dit.
#[tokio::test]
async fn a_loop_ends_by_itself_or_at_the_limit() {
    let some = |count: usize| {
        fake(move |call| match call.before % (count + 1) < count {
            true => to("a"),
            false => Act::default(),
        })
    };
    let report = run(&plan(&["a"], 2), &some(MAX_JUMPS)).await;
    assert_eq!(report.count(Outcome::Passed), 2 * (MAX_JUMPS + 1));
    assert!(report.has_passed());
    let report = run(&plan(&["a"], 2), &fake(|_| to("a"))).await;
    assert_eq!(report.count(Outcome::Passed), MAX_JUMPS + 1);
    assert_eq!(report.stop, refused("series.jumps max=10000"));
    // La seconde itération n'a pas commencé.
    assert_eq!(report.count(Outcome::NotRun), 1);
}

#[tokio::test]
async fn the_first_failure_stops_only_if_asked() {
    let act = |call: Call<'_>| match call.name {
        "b" => outcome(Outcome::Failed),
        _ => Act::default(),
    };
    let patient = plan(&["a", "b", "c"], 2);
    let report = run(&patient, &fake(act)).await;
    assert_eq!(shown(&report), "a b! c | a b! c");
    assert!(report.stop.is_none() && !report.has_passed());
    let hasty = Plan {
        bail: true,
        ..patient
    };
    let told = fake(act);
    let report = run(&hasty, &told).await;
    assert_eq!(shown(&report), "a b! c- | a- b- c-");
    assert_eq!(report.stop, Some(Stop::Bail));
    // La seconde itération, jamais commencée, n'est que dans le bilan.
    assert_eq!(*told.told.lock().unwrap(), ["0 a", "0 b!", "0 c-"]);
    let left = report.entries.last().unwrap();
    assert_eq!((&*left.path, &*left.method), ("c.yml", "GET"));
}

/// Arrêtée après un saut : ce qu'il a enjambé n'aurait pas joué, et ce qui a déjà joué ne se répète pas.
#[tokio::test]
async fn what_a_jump_left_behind_is_not_missing() {
    let act = |call: Call<'_>| match (call.name, call.before) {
        ("a", _) => to("c"),
        ("c", _) => Act {
            outcome: Some(Outcome::Failed),
            ..to("a")
        },
        _ => Act::default(),
    };
    let forward = Plan {
        bail: true,
        ..plan(&["a", "b", "c", "d"], 1)
    };
    // Sans l'arrêt, `a` puis `c` auraient rejoué ; `b` et `d` sont devant elles, sans avoir joué.
    assert_eq!(shown(&run(&forward, &fake(act)).await), "a c! b- d-");
    let act = |call: Call<'_>| match call.name {
        "a" => to("c"),
        _ => outcome(Outcome::Failed),
    };
    assert_eq!(shown(&run(&forward, &fake(act)).await), "a c! d-");
}

#[tokio::test]
async fn stop_execution_ends_every_iteration_without_failing() {
    let fake = fake(|call| Act {
        flow: Flow {
            next: Some(Next::Request("c".to_owned())),
            stop: call.name == "b",
            ..Flow::default()
        },
        ..Act::default()
    });
    let report = run(&plan(&["b", "a", "c"], 2), &fake).await;
    assert_eq!(shown(&report), "b c- | b- a- c-");
    assert_eq!(report.stop, Some(Stop::Script));
    assert!(report.has_passed());
}

/// Une même requête peut donner plusieurs raisons : la plus grave se dit.
#[tokio::test]
async fn the_gravest_reason_is_told() {
    let all = || Act {
        outcome: Some(Outcome::Failed),
        refusal: Some("non"),
        flow: Flow {
            next: Some(Next::Request("absente".to_owned())),
            stop: true,
            is_hidden: true,
        },
        ..Act::default()
    };
    let hasty = Plan {
        bail: true,
        ..plan(&["a", "b"], 1)
    };
    let patient = plan(&["a", "b"], 1);
    let report = run(&hasty, &fake(|_| all())).await;
    assert_eq!(report.stop, refused("non"));
    let willing = |_: Call<'_>| Act {
        refusal: None,
        ..all()
    };
    assert_eq!(run(&hasty, &fake(willing)).await.stop, Some(Stop::Bail));
    assert_eq!(run(&patient, &fake(willing)).await.stop, Some(Stop::Script));
    let lost = |_: Call<'_>| Act {
        flow: Flow {
            stop: false,
            ..all().flow
        },
        refusal: None,
        ..Act::default()
    };
    let report = run(&patient, &fake(lost)).await;
    assert_eq!(report.stop, refused("series.step name=•••"));
}

/// Un script arrête la série, ou un premier échec, pendant qu'une autre file envoie encore.
#[tokio::test]
async fn what_comes_after_a_quiet_stop_is_told_too() {
    let soon = Duration::from_millis(50);
    let side_by_side = |bail| Plan {
        lanes: 2,
        bail,
        ..plan(&["a"], 2)
    };
    for (bail, first) in [
        (
            false,
            Flow {
                stop: true,
                ..Flow::default()
            },
        ),
        (true, Flow::default()),
    ] {
        let outcome = bail.then_some(Outcome::Failed);
        let long = |call: Call<'_>| match call.turn.iteration {
            0 => Act {
                outcome,
                flow: first.clone(),
                time: soon / 5,
                ..Act::default()
            },
            _ => lasting(FOREVER),
        };
        let report = stopped(&side_by_side(bail), &fake(long), tokio::time::sleep(soon)).await;
        assert_eq!(report.stop, Some(Stop::Cancelled), "{bail}");
        assert!(!report.has_passed());
    }
    let lost = |call: Call<'_>| match call.turn.iteration {
        0 => Act {
            flow: Flow {
                stop: true,
                ..Flow::default()
            },
            time: soon / 5,
            ..Act::default()
        },
        _ => Act {
            time: soon,
            ..to("absente")
        },
    };
    let report = run(&side_by_side(false), &fake(lost)).await;
    assert_eq!(report.stop, refused("series.step name=absente"));
}

/// En suite, une file garde ses cookies et ses variables ; de front, chaque itération part à neuf.
#[tokio::test]
async fn an_iteration_starts_afresh_only_beside_others() {
    for (lanes, expected, count) in [
        (0, "0 1 2 3 4 5", 1),
        (1, "0 1 2 3 4 5", 1),
        (2, "0 1 0 1 0 1", 3),
    ] {
        let before = Mutex::new(vec![0; 6]);
        let fake = fake(|call| {
            let rank = call.turn.iteration * 2 + usize::from(call.name == "b");
            before.lock().unwrap()[rank] = call.before;
            Act::default()
        });
        let several = Plan {
            lanes,
            ..plan(&["a", "b"], 3)
        };
        let report = run(&several, &fake).await;
        assert_eq!(shown(&report), "a b | a b | a b");
        let before: Vec<_> = before
            .lock()
            .unwrap()
            .iter()
            .map(usize::to_string)
            .collect();
        assert_eq!(before.join(" "), expected, "{lanes}");
        assert_eq!(fake.lanes.load(Ordering::SeqCst), count, "{lanes}");
    }
}

/// Finies dans le désordre, les itérations se lisent dans l'ordre.
#[tokio::test]
async fn iterations_side_by_side_are_told_in_order() {
    let fake = fake(|call| {
        lasting(Duration::from_millis(match call.turn.iteration {
            0 => 120,
            1 => 60,
            _ => 5,
        }))
    });
    let several = Plan {
        lanes: 3,
        ..plan(&["a", "b"], 3)
    };
    let report = run(&several, &fake).await;
    assert_eq!(shown(&report), "a b | a b | a b");
    assert_eq!(fake.most.load(Ordering::SeqCst), 3);
    let told = fake.told.lock().unwrap();
    assert_eq!((&*told[0], &**told.last().unwrap()), ("2 a", "0 b"));
}

#[tokio::test]
async fn there_are_never_more_lanes_than_allowed_or_needed() {
    for (lanes, iterations, expected) in [(8, 2, 2), (50, 40, MAX_LANES)] {
        let fake = fake(|_| lasting(Duration::from_millis(20)));
        let several = Plan {
            lanes,
            ..plan(&["a"], iterations)
        };
        let report = run(&several, &fake).await;
        assert_eq!(report.count(Outcome::Passed), iterations);
        assert_eq!(fake.most.load(Ordering::SeqCst), expected);
    }
}

/// Un échec dans une file : celles d'à côté finissent la requête en vol, rien d'autre ne commence, et aucun délai ne se finit.
#[tokio::test]
async fn a_failure_lets_the_requests_in_flight_finish() {
    let fake = fake(|call| match (call.turn.iteration, call.name) {
        (0, "a") => Act {
            outcome: Some(Outcome::Failed),
            ..lasting(Duration::from_millis(60))
        },
        (1, "a") => lasting(Duration::from_millis(150)),
        _ => Act::default(),
    });
    let several = Plan {
        lanes: 3,
        bail: true,
        delay: FOREVER,
        ..plan(&["a", "b"], 4)
    };
    let report = run(&several, &fake).await;
    assert_eq!(shown(&report), "a! b- | a b- | a b- | a- b-");
    assert_eq!(report.stop, Some(Stop::Bail));
    // La quatrième itération n'a même pas reçu de file.
    assert_eq!(fake.lanes.load(Ordering::SeqCst), 3);
    // Ce qui n'a pas joué s'annonce après tout ce qui a fini.
    let told = fake.told.lock().unwrap().join(", ");
    assert_eq!(told, "2 a, 0 a!, 1 a, 0 b-, 1 b-, 2 b-");
}

#[tokio::test]
async fn a_cancelled_request_is_abandoned_and_says_so() {
    let fake = fake(|call| match (call.turn.iteration, call.name) {
        (1, "b") => lasting(FOREVER),
        _ => Act::default(),
    });
    let soon = tokio::time::sleep(Duration::from_millis(50));
    let report = stopped(&plan(&["a", "b", "c"], 3), &fake, soon).await;
    assert_eq!(shown(&report), "a b c | a b/ c- | a- b- c-");
    assert_eq!(report.stop, Some(Stop::Cancelled));
    assert!(!report.has_passed());
    let cut = report.entries.iter().find(|one| one.error.is_some());
    assert_eq!(cut.unwrap().error.as_deref(), Some("series.cut"));
    let told = fake.told.lock().unwrap().join(", ");
    assert_eq!(told, "0 a, 0 b, 0 c, 1 a, 1 b/, 1 c-");
}

/// Arrêtées par l'utilisateur, toutes les files annoncent ce qu'elles laissent ; l'itération d'après n'a pas commencé.
#[tokio::test]
async fn a_cancelled_series_tells_what_every_lane_left() {
    let fake = fake(|_| lasting(FOREVER));
    let several = Plan {
        lanes: 2,
        ..plan(&["a", "b"], 3)
    };
    let soon = tokio::time::sleep(Duration::from_millis(50));
    let report = stopped(&several, &fake, soon).await;
    assert_eq!(shown(&report), "a/ b- | a/ b- | a- b-");
    let told = fake.told.lock().unwrap().join(", ");
    assert_eq!(told, "0 a/, 0 b-, 1 a/, 1 b-");
}

/// Une requête qui rejoue, puis s'arrête en vol : ses deux passages se lisent.
#[tokio::test]
async fn a_replayed_request_cut_in_flight_is_told_twice() {
    let fake = fake(|call| match call.before {
        0 => to("a"),
        _ => lasting(FOREVER),
    });
    let soon = tokio::time::sleep(Duration::from_millis(50));
    let report = stopped(&plan(&["a", "b"], 1), &fake, soon).await;
    assert_eq!(shown(&report), "a a/ b-");
}

fn spaced(items: &[&str], iterations: usize) -> Plan {
    Plan {
        delay: Duration::from_secs(1),
        ..plan(items, iterations)
    }
}

/// Le délai sépare deux requêtes d'une même file, d'une itération à l'autre comprise : ni avant la première, ni après la dernière.
#[tokio::test(start_paused = true)]
async fn a_delay_is_between_two_requests_even_of_two_iterations() {
    for (items, iterations, delays) in [
        (&["a"][..], 1, 0),
        (&["a"], 3, 2),
        (&["a", "b", "c"], 1, 2),
        (&["a", "b"], 2, 3),
        // Rien à jouer : rien à espacer.
        (&[], 3, 0),
    ] {
        let clock = tokio::time::Instant::now();
        let report = run(&spaced(items, iterations), &fake(|_| Act::default())).await;
        assert_eq!(report.count(Outcome::Passed), items.len() * iterations);
        let waited = clock.elapsed().as_millis();
        assert_eq!(
            waited / 1000,
            delays,
            "{items:?} {iterations} : {waited} ms"
        );
    }
}

/// De front, chaque file attend pour soi : deux itérations chacune, un seul délai en tout.
#[tokio::test(start_paused = true)]
async fn each_lane_waits_for_itself() {
    let fake = fake(|_| lasting(Duration::from_millis(10)));
    let several = Plan {
        lanes: 2,
        ..spaced(&["a"], 4)
    };
    let clock = tokio::time::Instant::now();
    let report = run(&several, &fake).await;
    assert_eq!(shown(&report), "a | a | a | a");
    let waited = clock.elapsed().as_millis();
    assert_eq!(waited / 1000, 1, "{waited} ms");
}

/// Une file qui attend déjà la dernière itération : l'autre n'attend pas pour rien.
#[tokio::test(start_paused = true)]
async fn a_lane_does_not_wait_for_an_iteration_another_one_will_play() {
    let fake = fake(|call| match call.turn.iteration {
        0 => lasting(Duration::from_millis(10)),
        1 => lasting(Duration::from_millis(500)),
        _ => Act::default(),
    });
    let several = Plan {
        lanes: 2,
        ..spaced(&["a"], 3)
    };
    let clock = tokio::time::Instant::now();
    let report = run(&several, &fake).await;
    assert_eq!(shown(&report), "a | a | a");
    let waited = clock.elapsed();
    assert!(waited < Duration::from_millis(1400), "{waited:?}");
}

/// Un arrêt n'attend pas la fin du délai. Entre deux itérations, la suivante n'a pas commencé : rien ne s'en annonce.
#[tokio::test(start_paused = true)]
async fn a_stop_cuts_a_delay_and_the_next_iteration_has_not_begun() {
    for (items, expected, announced, left) in [
        (&["a"][..], "a | a- | a-", "0 a", 2),
        (&["a", "b"], "a b- | a- b- | a- b-", "0 a, 0 b-", 5),
    ] {
        let fake = fake(|_| Act::default());
        let clock = tokio::time::Instant::now();
        let soon = tokio::time::sleep(Duration::from_millis(300));
        let report = stopped(&spaced(items, 3), &fake, soon).await;
        assert!(clock.elapsed() < Duration::from_millis(900), "{items:?}");
        assert_eq!(shown(&report), expected);
        assert_eq!(report.count(Outcome::NotRun), left);
        assert_eq!(fake.told.lock().unwrap().join(", "), announced);
    }
}

/// Même des requêtes qui n'attendent rien laissent voir un arrêt.
#[tokio::test]
async fn a_stop_is_seen_between_requests_that_wait_for_nothing() {
    let (sender, stop) = tokio::sync::oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let ready = Ready(|name: &str| {
        if name == "b" {
            let sender = sender.lock().unwrap().take();
            sender.unwrap().send(()).unwrap();
        }
    });
    let stop = async { stop.await.unwrap() };
    let report = play(&plan(&["a", "b", "c"], 2), &ready, stop).await;
    assert_eq!(shown(&report), "a b c- | a- b- c-");
}

struct Ready<F>(F);

impl<F: Fn(&str) + Sync> Player for Ready<F> {
    type Lane = ();

    fn lane(&self) {}

    async fn play(&self, _: &mut (), item: &Item, _: &Turn) -> Played {
        (self.0)(&item.name);
        Played {
            entry: Entry {
                outcome: Outcome::Passed,
                ..unplayed(item, 0, None)
            },
            flow: Flow::default(),
            refusal: None,
        }
    }

    fn tell(&self, _: &Entry) {}

    fn text(&self, error: &Error) -> String {
        error.to_string()
    }
}

/// Arrêtée avant de commencer, puis bien plus longue que ce qu'un bilan peut dire.
#[tokio::test]
async fn a_series_that_never_starts_is_told_within_bounds() {
    let fake = fake(|_| panic!("rien ne doit partir"));
    let now = std::future::ready(());
    let report = stopped(&plan(&["a", "b"], 2), &fake, now).await;
    assert_eq!(shown(&report), "a- b- | a- b-");
    assert!(fake.told.lock().unwrap().is_empty());
    let names: Vec<_> = (0..20).map(|rank| rank.to_string()).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let now = std::future::ready(());
    let report = stopped(&plan(&names, 10_000), &fake, now).await;
    assert_eq!(report.entries.len(), MAX_NOT_RUN);
    // La liste s'arrête, pas le compte.
    assert_eq!(report.count(Outcome::NotRun), 200_000);
    assert_eq!(report.count(Outcome::Passed), 0);
    assert_eq!(report.iterations, 10_000);
}

/// L'application joue la série dans une tâche.
#[tokio::test]
async fn a_series_can_run_in_a_task() {
    let work = async {
        let fake = fake(|_| lasting(Duration::from_millis(1)));
        run(&plan(&["a"], 2), &fake).await
    };
    let report = tokio::spawn(work).await.unwrap();
    assert_eq!(shown(&report), "a | a");
}
