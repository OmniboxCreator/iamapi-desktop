//! `bru.sendRequest` à travers deux processus.

use super::*;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

#[tokio::test]
async fn twenty_requests_cross_the_two_processes() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let code = "const urls = Array.from({ length: 20 }, (_, i) => `http://h/${i}`);
        const all = await Promise.all(urls.map((url) => bru.sendRequest({ url })));
        console.log(all.map((r) => r.data).join() === urls.join());";
    for _ in 0..3 {
        let outcome = runner.run(&job(code), &Echo).await.unwrap();
        assert_eq!(journal(&outcome), "true");
    }
}

/// Annonce chaque envoi, puis sa disparition.
struct Endless(UnboundedSender<&'static str>);

impl Host for Endless {
    async fn send(&self, _: Outgoing) -> Result<Incoming> {
        struct Told<'s>(&'s UnboundedSender<&'static str>);
        impl Drop for Told<'_> {
            fn drop(&mut self) {
                let _ = self.0.send("abandonné");
            }
        }
        let _told = Told(&self.0);
        let _ = self.0.send("parti");
        std::future::pending().await
    }
}

const SENDS: &str = "await bru.sendRequest({ url: 'http://h/' })";

#[tokio::test]
async fn killing_the_child_stops_its_request_and_the_next_script_is_sound() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    runner.run(&job(""), &Echo).await.unwrap();
    let id = runner.child_id().unwrap();
    let (sender, mut told) = unbounded_channel();
    let (outcome, ()) = tokio::join!(
        async { runner.run(&job(SENDS), &Endless(sender)).await.unwrap() },
        async {
            assert_eq!(told.recv().await, Some("parti"));
            kill(id);
            assert_eq!(told.recv().await, Some("abandonné"));
        }
    );
    assert_eq!(outcome.failure.unwrap().error.to_string(), "script.crashed");
    let next = runner
        .run(&job("console.log('sain')"), &Echo)
        .await
        .unwrap();
    assert_eq!(journal(&next), "sain");
    assert_ne!(runner.child_id(), Some(id));
}

#[tokio::test]
async fn the_deadline_and_the_cancellation_leave_a_sound_runner() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    let (sender, mut told) = unbounded_channel();
    let host = Endless(sender);
    let late = Job {
        timeout: Duration::from_secs(5),
        ..job(SENDS)
    };
    let outcome = runner.run(&late, &host).await.unwrap();
    assert_eq!(
        outcome.failure.unwrap().error.to_string(),
        "script.timeout seconds=5"
    );
    assert_eq!(told.recv().await, Some("parti"));
    assert_eq!(told.recv().await, Some("abandonné"));
    // Un script qui ne rend jamais la main n'arrête pas non plus l'annulation.
    for code in [SENDS, "bru.sendRequest({ url: 'http://h/' }); for (;;) {}"] {
        let endless = job(code);
        tokio::select! {
            _ = runner.run(&endless, &host) => panic!("devait attendre"),
            word = told.recv() => assert_eq!(word, Some("parti")),
        }
        assert_eq!(told.recv().await, Some("abandonné"));
        let next = runner
            .run(&job("console.log('sain')"), &Echo)
            .await
            .unwrap();
        assert_eq!(journal(&next), "sain");
    }
}

/// Tué entre deux scripts, l'enfant n'est pour rien dans le suivant.
#[tokio::test]
async fn an_idle_child_that_died_is_replaced() {
    let bench = Bench::new();
    let mut runner = Runner::with_program(bench.program());
    runner.run(&job(""), &Echo).await.unwrap();
    let id = runner.child_id().unwrap();
    kill(id);
    // `child_id` ne rend plus rien une fois sa fin connue ; d'ici là, Windows peut mettre du temps à le faire disparaître.
    limits::wait_for(|| limits::is_gone(id).then_some(())).await;
    let next = runner
        .run(&job("console.log('sain')"), &Echo)
        .await
        .unwrap();
    assert_eq!(journal(&next), "sain");
}
