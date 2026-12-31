//! `await bru.sendRequest(…)` : demandé par l'enfant, exécuté par le parent, rendu à l'enfant.

use super::*;
use crate::net::Client;
use crate::net::tests::servers::{answering, next, read_head, serve};
use crate::net::tests::{Bench, SENTINEL};
use crate::run::tests::defaults;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::AsyncWriteExt;
use tokio::sync::Barrier;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Envoie pour de vrai, par `net`.
struct Sending<'c> {
    client: &'c Client,
    proxy: Proxy,
    phases: UnboundedSender<crate::net::Event>,
}

impl Host for Sending<'_> {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        let resolved = request.resolve(&Defaults {
            proxy: self.proxy.clone(),
            ..defaults("")
        })?;
        let note = |event| {
            let _ = self.phases.send(event);
        };
        Incoming::send(self.client, &resolved, None, &note).await
    }
}

use crate::request::{Defaults, ManualProxy, Proxy, ProxyKind, ProxyMethod};

#[tokio::test]
async fn the_answer_comes_back_to_the_script() {
    let bench = Bench::new();
    let answer = |request: &str| {
        // Avec une marque d'ordre des octets, qui n'est pas du JSON.
        let body = format!("\u{feff}{{\"recu\":{}}}", request.len());
        let length = body.len();
        format!("HTTP/1.1 201 Cree\r\nX-A: b\r\nContent-Length: {length}\r\n\r\n{body}").into()
    };
    let (port, mut received) = answering(answer).await;
    let (phases, _events) = unbounded_channel();
    let host = Sending {
        client: &bench.client,
        proxy: Proxy::Off,
        phases,
    };
    let code = format!(
        "const r = await bru.sendRequest({{ method: 'POST', url: 'http://a.test:{port}/x', headers: {{ 'X-Jeton': '{{{{{SENTINEL}}}}}' }}, data: 'corps {{{{x}}}}' }});
         console.log(r.status, r.data.recu);"
    );
    let outcome = Inside::new().await.run(&job(&code), &host).await;
    let request = String::from_utf8(next(&mut received).await).unwrap();
    assert!(request.starts_with("POST /x HTTP/1.1\r\n"), "{request}");
    // Aucun `{{…}}` d'un script n'est relu comme gabarit.
    assert!(
        request.contains(&format!("{{{{{SENTINEL}}}}}")),
        "{request}"
    );
    assert!(request.ends_with("corps {{x}}"), "{request}");
    assert_eq!(journal(&outcome), format!("201 {}", request.len()));
}

/// Un proxy peut renvoyer la requête reçue, dans une page d'erreur par exemple : le script n'y lit pas le compte que l'utilisateur n'a
/// confié qu'à lui. TRACE, qui le demande, est refusé avant tout contact.
#[tokio::test]
async fn a_proxy_that_echoes_does_not_give_its_account_to_the_script() {
    let bench = Bench::new();
    let echo = |request: &str| {
        let head = format!("HTTP/1.1 502 Vu\r\nContent-Length: {}\r\n", request.len());
        let seen = request.lines().find(|line| line.starts_with("Proxy-Auth"));
        format!("{head}X-Vu: {}\r\n\r\n{request}", seen.unwrap()).into_bytes()
    };
    let (port, mut received) = answering(echo).await;
    let (phases, _events) = unbounded_channel();
    let host = Sending {
        client: &bench.client,
        proxy: Proxy::Manual(ManualProxy {
            kind: ProxyKind::Http,
            host: "127.0.0.1".to_owned(),
            port,
            credentials: Some(("svc".to_owned(), Secret::new("MotDePasseDuPoste"))),
            method: ProxyMethod::Basic,
            is_host_secret: false,
            bypass: Vec::new(),
        }),
        phases,
    };
    let code = "const url = 'http://a.test/x';
        for (const method of ['trace', 'CONNECT']) await bru.sendRequest({ method, url }).catch((e) => console.log(e.code));
        const r = await bru.sendRequest({ url }).catch((e) => e.response);
        console.log(r.status, r.headers['x-vu'], '|', r.data);";
    let outcome = Inside::new().await.run(&job(code), &host).await;

    let request = String::from_utf8(next(&mut received).await).unwrap();
    let account = "c3ZjOk1vdERlUGFzc2VEdVBvc3Rl";
    assert!(request.starts_with("GET ") && request.contains(account));
    let shown = journal(&outcome);
    assert!(
        shown.starts_with("script.method\nscript.method\n502 "),
        "{shown}"
    );
    assert_eq!(shown.matches("Basic •••").count(), 2, "{shown}");
    assert!(!shown.contains(account), "{shown}");
}

/// L'injection est refusée, et l'erreur nomme l'en-tête comme le script l'a écrit.
#[test]
fn a_refused_header_is_named_as_written() {
    let refused = |name: &str, value: &str| {
        let request = Outgoing {
            method: "GET".to_owned(),
            url: "http://h/".to_owned(),
            headers: vec![(name.to_owned(), value.to_owned())],
            body: None,
            is_base64: false,
            timeout: None,
        };
        request.resolve(&defaults("")).err().unwrap().to_string()
    };
    assert_eq!(
        refused("X-A", "a\r\nX-Injecte: oui"),
        "request.header_value name=X-A"
    );
    // Un nom ne devient pas non plus un gabarit.
    assert_eq!(refused("{{t0}}", "X-B"), "request.header_name position=1");
}

/// Le reste de la limite : un hôte qui lirait plus que [`Incoming::read`] ne remplit pas la mémoire de l'enfant.
#[tokio::test]
async fn an_answer_too_large_is_refused_whatever_the_host_does() {
    struct Large;
    impl Host for Large {
        async fn send(&self, request: Outgoing) -> Result<Incoming> {
            let excess = usize::from(request.url.ends_with("trop"));
            Ok(Incoming {
                status: 200,
                reason: String::new(),
                headers: Vec::new(),
                body: "x".repeat(MAX_BODY + excess),
                ..Incoming::default()
            })
        }
    }
    let code = "console.log((await bru.sendRequest('http://h/juste')).data.length);
        await bru.sendRequest('http://h/trop').catch((e) => console.log(e.message));";
    let outcome = Inside::new().await.run(&job(code), &Large).await;
    assert_eq!(
        journal(&outcome),
        format!("{MAX_BODY}\nPlus de 16 Mio : trop grand pour un script.")
    );
}

/// Le temps que l'utilisateur met à accepter un serveur n'est pas celui du script.
#[tokio::test]
async fn waiting_for_the_user_does_not_use_up_the_time_of_a_script() {
    struct Asking {
        is_told: bool,
        asked: std::sync::OnceLock<std::time::Instant>,
    }
    impl Host for Asking {
        async fn send(&self, request: Outgoing) -> Result<Incoming> {
            self.asked.get_or_init(std::time::Instant::now);
            tokio::time::sleep(Duration::from_millis(900)).await;
            Ok(Incoming {
                status: 200,
                reason: String::new(),
                headers: Vec::new(),
                body: request.url,
                ..Incoming::default()
            })
        }

        fn waited(&self) -> Duration {
            let waited = self.asked.get().filter(|_| self.is_told);
            waited.map_or(Duration::ZERO, |from| from.elapsed())
        }
    }
    for is_told in [true, false] {
        let mut job = job("console.log((await bru.sendRequest('http://h/')).data)");
        job.timeout = Duration::from_millis(600);
        let asked = std::sync::OnceLock::new();
        let outcome = Inside::new()
            .await
            .run(&job, &Asking { is_told, asked })
            .await;
        let stopped = outcome.failure.map(|failure| failure.error.code);
        assert_eq!(stopped, (!is_told).then_some(Code::ScriptTimeout));
    }
}

/// N'est tenue que si tous les envois sont en vol au même moment.
struct Together(Barrier, AtomicUsize);

impl Host for Together {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        self.0.wait().await;
        // Finis dans un autre ordre que celui des demandes.
        for _ in 0..self.1.fetch_add(7, Ordering::Relaxed) % 20 {
            tokio::task::yield_now().await;
        }
        Ok(Incoming {
            status: 200,
            reason: "OK".to_owned(),
            headers: Vec::new(),
            body: request.url,
            ..Incoming::default()
        })
    }
}

#[tokio::test]
async fn twenty_requests_fly_at_the_same_time() {
    let host = Together(Barrier::new(20), AtomicUsize::new(0));
    let code = "const urls = Array.from({ length: 20 }, (_, i) => `http://h/${i}`);
        const all = await Promise.all(urls.map((url) => bru.sendRequest({ url })));
        console.log(all.map((r) => r.data).join() === urls.join());";
    let outcome = Inside::new().await.run(&job(code), &host).await;
    assert_eq!(journal(&outcome), "true");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Lookup,
    Tls,
    Wait,
    Body,
}

/// Script qui envoie à un serveur arrêté à cette étape, et de quoi savoir quand il voit la coupure.
async fn stuck(stage: Stage) -> (String, UnboundedReceiver<()>) {
    let (sender, closed) = unbounded_channel();
    let handle = move |mut stream: TcpStream| {
        let sender = sender.clone();
        async move {
            if stage == Stage::Body {
                read_head(&mut stream).await;
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
                // Rester en téléchargement sans atteindre la limite de taille avant le délai.
                let _ = stream.write_all(&[b'z'; 16384]).await;
            }
            let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
            let _ = sender.send(());
        }
    };
    let port = serve(handle).await;
    let url = match stage {
        Stage::Lookup => "http://muet.test/".to_owned(),
        Stage::Tls => format!("https://a.test:{port}/"),
        Stage::Wait | Stage::Body => format!("http://a.test:{port}/"),
    };
    let code = format!("console.log('avant'); await bru.sendRequest({{ url: '{url}' }});");
    (code, closed)
}

fn is_reached(stage: Stage, event: &crate::net::Event) -> bool {
    use crate::net::{Event, Phase};
    let phase = match stage {
        Stage::Lookup => Phase::Dns,
        Stage::Tls => Phase::Tls,
        Stage::Wait => Phase::Wait,
        Stage::Body => Phase::Download,
    };
    *event == Event::Phase(phase)
}

const STAGES: [Stage; 4] = [Stage::Lookup, Stage::Tls, Stage::Wait, Stage::Body];

#[tokio::test]
async fn cancelling_the_script_stops_its_request() {
    for stage in STAGES {
        let bench = Arc::new(Bench::new());
        let (code, mut closed) = stuck(stage).await;
        let (phases, mut events) = unbounded_channel();
        let running = tokio::spawn({
            let bench = bench.clone();
            async move {
                let host = Sending {
                    client: &bench.client,
                    proxy: Proxy::Off,
                    phases,
                };
                Inside::new().await.run(&job(&code), &host).await;
            }
        });
        while !is_reached(stage, &next(&mut events).await) {}
        running.abort();
        assert!(running.await.unwrap_err().is_cancelled(), "{stage:?}");
        if stage != Stage::Lookup {
            next(&mut closed).await;
        }
        assert_eq!(bench.stored(), 0, "{stage:?} : réponse incomplète oubliée");
    }
}

/// Le script a de quoi arriver jusqu'à son envoi, même sur une machine chargée.
const LATE: Duration = Duration::from_secs(4);

async fn stopped_by_the_deadline(stage: Stage) {
    let bench = Bench::new();
    let (code, mut closed) = stuck(stage).await;
    let (phases, mut events) = unbounded_channel();
    let host = Sending {
        client: &bench.client,
        proxy: Proxy::Off,
        phases,
    };
    let late = Job {
        timeout: LATE,
        ..job(&code)
    };
    let outcome = Inside::new().await.run(&late, &host).await;
    let failure = outcome.failure.expect("délai ignoré");
    assert_eq!(failure.error.to_string(), "script.timeout seconds=4");
    let line = Line {
        level: Level::Log,
        text: "avant".to_owned(),
    };
    assert_eq!(outcome.journal, [line]);
    while !is_reached(stage, &next(&mut events).await) {}
    if stage != Stage::Lookup {
        next(&mut closed).await;
    }
    assert_eq!(bench.stored(), 0, "{stage:?} : réponse incomplète oubliée");
}

#[tokio::test]
async fn the_deadline_stops_the_request_and_keeps_the_journal() {
    let running = STAGES.map(|stage| tokio::spawn(stopped_by_the_deadline(stage)));
    for one in running {
        one.await.unwrap();
    }
}

/// Dit quand son futur disparaît.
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

/// Vu du parent, un enfant tué est une connexion qui se ferme.
#[tokio::test]
async fn a_child_that_dies_stops_its_requests() {
    let (sender, mut told) = unbounded_channel();
    let (near, mut far) = connection().await;
    let request = Outgoing {
        method: "GET".to_owned(),
        url: "http://h/".to_owned(),
        headers: Vec::new(),
        body: None,
        is_base64: false,
        timeout: None,
    };
    let message = wire::FromChild::Send { id: 1, request };
    far.write_all(&wire::encode(1, &message, wire::FROM_CHILD).unwrap())
        .unwrap();
    let host = Endless(sender);
    let running = tokio::spawn(async move { play(&mut link(near), 1, &job(""), &host).await });
    assert_eq!(next(&mut told).await, "parti");
    drop(far);
    let (outcome, is_sound) = running.await.unwrap();
    assert_eq!(outcome.failure.unwrap().error.code, Code::ScriptCrashed);
    assert!(!is_sound);
    assert_eq!(next(&mut told).await, "abandonné");
}

/// Le serveur laisse la connexion ouverte. Attendre la fin du corps donnerait un délai dépassé.
#[tokio::test]
async fn script_download_stops_before_eof_and_discards_the_partial_file() {
    use async_compression::tokio::bufread::GzipEncoder;
    use tokio::io::AsyncReadExt;

    let bench = Bench::new();
    for gzip in [false, true] {
        let port = serve(move |mut stream| async move {
            read_head(&mut stream).await;
            let encoding = if gzip {
                "Content-Encoding: gzip\r\n"
            } else {
                ""
            };
            let head = format!("HTTP/1.1 200 OK\r\n{encoding}Connection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut bytes = tokio::io::repeat(b'x').take(MAX_BODY as u64 + 1);
            if gzip {
                let mut compressed = GzipEncoder::new(tokio::io::BufReader::new(bytes));
                tokio::io::copy(&mut compressed, &mut stream).await.unwrap();
            } else {
                tokio::io::copy(&mut bytes, &mut stream).await.unwrap();
            }
            let _ = stream.read_u8().await;
        })
        .await;
        let (phases, _events) = unbounded_channel();
        let host = Sending {
            client: &bench.client,
            proxy: Proxy::Off,
            phases,
        };
        let request = Outgoing {
            method: "GET".into(),
            url: format!("http://a.test:{port}/"),
            headers: vec![],
            body: None,
            is_base64: false,
            timeout: Some(10000),
        };
        let error = host.send(request).await.err().unwrap();
        assert_eq!(error.code, Code::ScriptBodyTooLarge, "{error}");
        assert_eq!(bench.stored(), 0);
    }
}

#[tokio::test]
async fn only_script_downloads_are_capped_and_cleaned_up() {
    let bench = Bench::new();
    for size in [MAX_BODY, MAX_BODY + 1] {
        let (port, _) = answering(move |_| {
            let mut answer =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").into_bytes();
            answer.resize(answer.len() + size, b'x');
            answer
        })
        .await;
        let request = Outgoing {
            method: "GET".into(),
            url: format!("http://a.test:{port}/"),
            headers: vec![],
            body: None,
            is_base64: false,
            timeout: None,
        }
        .resolve(&defaults(""))
        .unwrap();
        if size == MAX_BODY {
            let reply = Incoming::send(&bench.client, &request, None, &|_| {})
                .await
                .unwrap();
            assert_eq!(reply.body.len(), MAX_BODY);
            assert_eq!(bench.stored(), 0);
        } else {
            let exchange = bench.client.send(&request, None, &|_| {}).await.unwrap();
            assert_eq!(exchange.response.body.size, size as u64);
            assert_eq!(bench.stored(), 1);
        }
    }
}

/// L'attente d'une question posée par un script précédent du même envoi n'allonge pas le délai du suivant.
#[tokio::test]
async fn an_earlier_wait_is_not_credited_to_the_next_script() {
    struct Earlier;
    impl Host for Earlier {
        async fn send(&self, request: Outgoing) -> Result<Incoming> {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            Ok(Incoming {
                status: 200,
                body: request.url,
                ..Incoming::default()
            })
        }

        fn waited(&self) -> Duration {
            Duration::from_secs(3)
        }
    }
    let mut job = job("console.log((await bru.sendRequest('http://h/')).data)");
    job.timeout = Duration::from_millis(400);
    let started = std::time::Instant::now();
    let outcome = Inside::new().await.run(&job, &Earlier).await;
    let stopped = outcome.failure.map(|failure| failure.error.code);
    assert_eq!(
        stopped,
        Some(Code::ScriptTimeout),
        "délai de 400 ms, script fini sans erreur après {:?}",
        started.elapsed()
    );
}
