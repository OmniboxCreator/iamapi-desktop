//! Longues séries (D-SCR-03) et mesures. Lancés à part :
//! `cargo nextest run -p iamapi-cli script:: --run-ignored only --no-capture`.

use super::*;
use std::time::Instant;

/// Script après réponse et tests, tels qu'on les écrit dans Bruno.
const USUAL: &str = "const body = res.getBody();
bru.setVar('userId', body.id);
req.setHeader('Authorization', `Bearer ${bru.interpolate('{{userId}}')}`);
console.log('utilisateur', body.nom);
test('statut', () => expect(res.getStatus()).to.equal(200));
test('corps', () => {
  expect(body).to.have.property('id').that.is.a('number');
  expect(body.roles).to.include('admin').and.have.lengthOf(2);
});";

fn usual() -> Job {
    let body = r#"{"id":7,"nom":"Ada","roles":["admin","dev"]}"#;
    let response = Response {
        status: 200,
        body: body.to_owned(),
        ..Response::default()
    };
    Job {
        response: Some(response),
        ..job(USUAL)
    }
}

/// Mémoire résidente d'un processus, en Kio.
fn memory(id: u32) -> u64 {
    if cfg!(windows) {
        let filter = format!("PID eq {id}");
        let list = Command::new("tasklist")
            .args(["/FO", "CSV", "/NH", "/FI", &filter])
            .output();
        let list = String::from_utf8_lossy(&list.unwrap().stdout).into_owned();
        let last = list.trim().rsplit("\",\"").next().unwrap().to_owned();
        let digits: String = last.chars().filter(char::is_ascii_digit).collect();
        return digits.parse().unwrap();
    }
    let status = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    line.unwrap()
        .trim()
        .trim_end_matches(" kB")
        .parse()
        .unwrap()
}

fn is_good(outcome: &Outcome) -> bool {
    journal(outcome) == "utilisateur Ada" && outcome.tests.iter().all(|test| test.failure.is_none())
}

#[tokio::test]
#[ignore = "une demi-minute"]
async fn five_thousand_scripts_leave_memory_stable() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let job = usual();
    let mut samples = Vec::new();
    let mut child = None;
    let started = Instant::now();
    for rank in 1..=5_000 {
        assert!(
            is_good(&runner.run(&job, &Echo).await.unwrap()),
            "script {rank}"
        );
        if rank % 500 == 0 {
            child = child.or(runner.child_id());
            samples.push((memory(std::process::id()), memory(child.unwrap())));
        }
    }
    println!(
        "5 000 scripts en {:?} ; parent et enfant, en Kio, tous les 500 : {samples:?}",
        started.elapsed()
    );
    // Le même enfant du début à la fin.
    assert_eq!(runner.child_id(), child);
    let (early, late) = (samples[4], samples[9]);
    const DRIFT: u64 = 4 << 10;
    assert!(late.0 <= early.0 + DRIFT && late.1 <= early.1 + DRIFT);
}

/// Ce que coûte un enfant neuf par requête, à côté d'un enfant gardé.
#[tokio::test]
#[ignore = "mesure"]
async fn measure_a_new_child_and_a_kept_one() {
    let bench = Bench::new();
    let job = usual();
    let mut runner = Runner::with_program(bench.program());
    let (mut empty, mut first, mut kept) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..50 {
        let mut one = Runner::with_program(bench.program());
        let started = Instant::now();
        one.run(&super::job(""), &Echo).await.unwrap();
        empty.push(started.elapsed());
        let mut one = Runner::with_program(bench.program());
        let started = Instant::now();
        assert!(is_good(&one.run(&job, &Echo).await.unwrap()));
        first.push(started.elapsed());
        let started = Instant::now();
        assert!(is_good(&runner.run(&job, &Echo).await.unwrap()));
        kept.push(started.elapsed());
    }
    for (what, durations) in [
        ("enfant neuf, script vide", &mut empty),
        ("enfant neuf, script type", &mut first),
        ("enfant gardé, script type", &mut kept),
    ] {
        durations.sort_unstable();
        println!(
            "{what:26} : médiane {:?}, pire {:?}",
            durations[25], durations[49]
        );
    }
}
