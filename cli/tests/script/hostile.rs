//! Scripts hostiles, à travers la vraie paire parent et enfant (D-SAFE-02, D-SCR-03). Après chacun, le script suivant est sain.

use super::*;
use std::time::Instant;

/// De quoi lancer un enfant neuf sur une machine chargée, puis finir les cas qui finissent.
const TIMEOUT: Duration = Duration::from_secs(3);
/// Remplir la mémoire du moteur prend du temps : sans lui, le cas s'arrêterait au délai et ne prouverait rien.
const FILLING: Duration = Duration::from_secs(20);

const SOUND: &str =
    "test('sain', () => expect([1, 2].map((n) => n * 2)).to.eql([2, 4])); console.log('sain')";

struct Case {
    name: &'static str,
    issues: Vec<&'static str>,
    code: &'static str,
}

fn cases() -> Vec<Case> {
    let blocks = include_str!("hostiles.txt").split("\n### ").skip(1);
    let cases = blocks.map(|block| {
        let (title, code) = block.split_once('\n').unwrap();
        let (name, issues) = title.split_once(" : ").unwrap_or((title, ""));
        let issues = issues.split(", ").collect();
        Case { name, issues, code }
    });
    cases.collect()
}

fn issue(outcome: &Outcome) -> &'static str {
    let Some(failure) = &outcome.failure else {
        return "ok";
    };
    failure.error.code.as_str().trim_start_matches("script.")
}

/// Joue ces cas l'un après l'autre et rend ceux dont l'issue n'est pas admise.
async fn play(cases: Vec<Case>) -> Vec<String> {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let mut wrong = Vec::new();
    for Case { name, issues, code } in cases {
        let is_filling = name.starts_with("memoire") || name.starts_with("crash");
        let timeout = if is_filling { FILLING } else { TIMEOUT };
        let hostile = Job {
            timeout,
            ..job(code)
        };
        let started = Instant::now();
        let outcome = runner.run(&hostile, &Echo).await.unwrap();
        let elapsed = started.elapsed();
        let next = runner.run(&job(SOUND), &Echo).await.unwrap();
        let is_sound = journal(&next) == "sain" && next.tests[0].failure.is_none();
        let found = issue(&outcome);
        println!("{name:28} {found:12} {:5} ms", elapsed.as_millis());
        if !issues.contains(&found) || elapsed > timeout * 10 || !is_sound {
            wrong.push(format!(
                "{name} : {found} en {elapsed:?}, suivant sain : {is_sound}"
            ));
        }
    }
    wrong
}

/// Un cas de chaque famille : l'essai complet dure trois minutes.
#[tokio::test]
async fn one_of_each_kind_is_stopped() {
    let kinds = [
        "temps-boucle",
        "temps-journal",
        "pile-JSON.parse",
        "memoire-tableau",
        "memoire-envois",
        "regex-attrapee",
        "natif-join-creux",
        "natif-Atomics.wait",
        "crash-bind-large",
        "memoire-variables",
    ];
    let mut cases = cases();
    cases.retain(|case| kinds.contains(&case.name));
    assert_eq!(cases.len(), kinds.len());
    assert_eq!(play(cases).await, Vec::<String>::new());
}

#[tokio::test]
#[ignore = "trois minutes"]
async fn all_hostile_scripts_are_stopped() {
    let cases = cases();
    // Les 79 du prototype, où `lodash` a laissé la place à chai, et cinq propres à ce moteur.
    assert_eq!(cases.len(), 84);
    assert_eq!(play(cases).await, Vec::<String>::new());
}

/// La main rendue ne suffit pas : l'enfant resté dans une fonction sans fin est bien arrêté.
#[tokio::test]
async fn a_stuck_child_is_really_gone() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    for code in ["new Array(2 ** 32 - 1).join('')", "for (;;) {}"] {
        runner.run(&job(""), &Echo).await.unwrap();
        let id = runner.child_id().unwrap();
        let stuck = Job {
            timeout: TIMEOUT,
            ..job(code)
        };
        let outcome = runner.run(&stuck, &Echo).await.unwrap();
        assert_eq!(issue(&outcome), "timeout", "{code}");
        assert_eq!(runner.child_id(), None, "{code}");
        // Un processus tué peut mettre plusieurs secondes à disparaître sous Windows : personne ne l'attend, sauf cet essai.
        limits::wait_for(|| limits::is_gone(id).then_some(())).await;
    }
}
