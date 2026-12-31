//! Le parent face à un enfant qui ment : tout message inattendu condamne l'enfant, et rien de faux n'est rapporté.

use super::*;
use crate::script::wire::{
    Done, FROM_CHILD, FromChild, HEADER_SIZE, Left, Numbered, Thrown, ThrownKind, Written, encode,
};
use serde_json::{Value, json};

/// Laisse chaque envoi sans réponse.
struct Silent;

impl Host for Silent {
    async fn send(&self, _: Outgoing) -> Result<Incoming> {
        std::future::pending().await
    }
}

/// Ce que rapporte le parent d'un enfant qui envoie ces octets, puis se tait.
async fn told(frames: &[Vec<u8>]) -> (Outcome, bool) {
    let (near, mut far) = connection().await;
    let bytes = frames.concat();
    // Rendu à la fin seulement : la connexion reste ouverte.
    let child = std::thread::spawn(move || {
        let _ = far.write_all(&bytes);
        far
    });
    let mut link = link(near);
    let played = play(&mut link, 1, &job(""), &Silent).await;
    drop(link);
    child.join().unwrap();
    played
}

fn frame(run: u32, message: &FromChild) -> Vec<u8> {
    encode(run, message, FROM_CHILD).unwrap().to_vec()
}

fn raw(json: &Value) -> Vec<u8> {
    let json = json.to_string();
    let length = u32::try_from(json.len()).unwrap().to_le_bytes();
    [&length[..], json.as_bytes()].concat()
}

fn done(done: Done) -> FromChild {
    FromChild::Done(Box::new(done))
}

#[tokio::test]
async fn an_honest_child_is_kept() {
    let (outcome, is_sound) = told(&[frame(1, &done(Done::default()))]).await;
    assert!(is_sound && outcome.failure.is_none());
}

fn written(scope: Scope, name: &str) -> Vec<u8> {
    let one = Written {
        scope,
        name: name.to_owned(),
        value: Some(json!(1)),
    };
    let ended = Done {
        variables: vec![one],
        ..Done::default()
    };
    frame(1, &done(ended))
}

fn begun(name: &str) -> Vec<u8> {
    frame(
        1,
        &FromChild::Test {
            name: name.to_owned(),
        },
    )
}

fn passed(rank: usize) -> Vec<u8> {
    frame(
        1,
        &FromChild::Verdict {
            rank,
            failure: None,
        },
    )
}

/// Un envoi à garder jusqu'à sa réponse : tant d'en-têtes vides, et tant d'octets de corps.
fn sent(id: u32, headers: usize, body: usize) -> Vec<u8> {
    let request = Outgoing {
        method: "POST".to_owned(),
        url: "http://h/".to_owned(),
        headers: vec![Default::default(); headers],
        body: Some("x".repeat(body)),
        is_base64: false,
        timeout: None,
    };
    frame(1, &FromChild::Send { id, request })
}

fn announced(length: u32) -> Vec<u8> {
    length.to_le_bytes().to_vec()
}

/// Chaque mensonge, et les octets qui le disent.
fn lies() -> Vec<(&'static str, Vec<Vec<u8>>)> {
    let unknown = json!({ "run": 1, "message": { "Ouvre": "/etc/passwd" } });
    let extra = json!({ "run": 1, "message": { "Test": { "name": "t", "ok": true } } });
    let early = frame(
        0,
        &FromChild::Test {
            name: "t".to_owned(),
        },
    );
    let half = FROM_CHILD / 2;
    let headers = half / HEADER_SIZE;
    vec![
        ("autre script", vec![frame(2, &done(Done::default()))]),
        ("script précédent", vec![early]),
        ("verdict sans test", vec![passed(0)]),
        ("deux verdicts", vec![begun("t"), passed(0), passed(0)]),
        ("portée fermée", vec![written(Scope::Folder, "a")]),
        ("nom refusé", vec![written(Scope::Runtime, "a b")]),
        ("message inconnu", vec![raw(&unknown)]),
        ("champ en trop", vec![raw(&extra)]),
        ("pas du JSON", vec![[&announced(3)[..], b"}{\xff"].concat()]),
        ("démesuré", vec![announced(u32::MAX)]),
        ("juste trop long", vec![announced(FROM_CHILD as u32 + 1)]),
        ("trop de tests", vec![begun(&"t".repeat(MAX_JOURNAL + 1))]),
        ("même envoi deux fois", vec![sent(1, 0, 1), sent(1, 0, 1)]),
        (
            "trop d'octets en route",
            vec![sent(1, 0, half), sent(2, 0, half)],
        ),
        (
            "trop d'en-têtes en route",
            vec![sent(1, headers, 0), sent(2, headers, 0)],
        ),
    ]
}

#[tokio::test]
async fn a_message_nobody_expects_condemns_the_child() {
    for (case, mut frames) in lies() {
        // Un mensonge admis se verrait tout de suite, au lieu d'attendre le délai.
        frames.push(frame(1, &done(Done::default())));
        let (outcome, is_sound) = told(&frames).await;
        let failure = outcome.failure.expect(case);
        assert_eq!(failure.error.to_string(), "script.protocol", "{case}");
        assert!(!is_sound, "{case}");
        assert!(outcome.variables.is_empty(), "{case}");
    }
}

/// Une trame commencée ne se confond pas avec une fin normale.
#[tokio::test]
async fn half_a_message_then_silence_ends_at_the_deadline() {
    let mut half = frame(1, &done(Done::default()));
    half.pop();
    let (near, mut far) = connection().await;
    far.write_all(&half).unwrap();
    let limited = Job {
        timeout: Duration::from_millis(200),
        ..job("")
    };
    let (outcome, _) = play(&mut link(near), 1, &limited, &Nobody).await;
    assert_eq!(outcome.failure.unwrap().error.code, Code::ScriptTimeout);
}

/// Un script écrit dans la console ce qui ressemble à un message : ce n'est jamais qu'un texte.
#[tokio::test]
async fn a_script_cannot_write_a_message() {
    let code = r#"const lies = JSON.stringify({ run: 1, message: { Done: { failure: null, rejections: [], variables: [], locale: null, left: {} } } });
        console.log(lies); console.log(String.fromCharCode(lies.length, 0, 0, 0) + lies); console.log('\n' + lies + '\n');
        test('faux', () => { throw new Error('non') }); test('vrai', () => {});"#;
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    assert_eq!(outcome.journal.len(), 3);
    let passed: Vec<_> = outcome
        .tests
        .iter()
        .map(|test| test.failure.is_none())
        .collect();
    assert_eq!(passed, [false, true]);
}

/// Un test commencé puis plus rien : l'enfant est mort, le test n'a pas réussi.
#[tokio::test]
async fn a_test_without_a_verdict_has_not_passed() {
    let (near, mut far) = connection().await;
    let child = std::thread::spawn(move || {
        // Partir sans avoir lu ferait perdre à Windows ce qui a été écrit.
        crate::script::wire::read(&mut far).unwrap();
        far.write_all(&begun("perdu")).unwrap();
    });
    let (outcome, _) = play(&mut link(near), 1, &job(""), &Nobody).await;
    child.join().unwrap();
    assert_eq!(outcome.failure.unwrap().error.code, Code::ScriptCrashed);
    let failure = outcome.tests[0].failure.as_ref().unwrap();
    assert_eq!(failure.error.code, Code::ScriptTestUnfinished);
}

/// La taille du journal dépend souvent du serveur : elle ne fait disparaître aucun test.
#[tokio::test]
async fn a_full_journal_hides_no_test() {
    let mut child = Inside::new().await;
    for filling in [
        "console.log('x'.repeat(1100000))",
        "for (let i = 0; i < 10001; i++) console.log(i)",
    ] {
        let code = format!(
            "{filling}; test('faux', () => {{ expect(1).to.equal(2) }}); test('vrai', () => {{}});"
        );
        let outcome = child.run(&job(&code), &Nobody).await;
        let tests = outcome.tests.iter();
        let tests: Vec<_> = tests
            .map(|test| (&*test.name, test.failure.is_none()))
            .collect();
        assert_eq!(tests, [("faux", false), ("vrai", true)], "{filling}");
        assert!(outcome.failure.is_none() && outcome.rejections.is_empty());
        assert_eq!(outcome.notices[0].code, Code::ScriptJournal);
    }
}

/// Un test refusé fait échouer le script, même si celui-ci étouffe l'erreur.
#[tokio::test]
async fn a_refused_test_is_always_a_failure() {
    let mut child = Inside::new().await;
    let refused = "Plus de 10000 tests, ou noms de tests trop longs.";
    for (code, error, message) in [
        (
            "test('t'.repeat(1100000), () => {})",
            "script.exception",
            format!("Error: {refused}"),
        ),
        (
            "try { test('t'.repeat(1100000), () => {}) } catch {}",
            "script.tests max=10000",
            String::new(),
        ),
        (
            "(async () => test('t'.repeat(1100000), () => {}))()",
            "script.tests max=10000",
            String::new(),
        ),
    ] {
        let code = format!("bru.setVar('avant', 1); {code}");
        let outcome = child.run(&job(&code), &Nobody).await;
        let failure = outcome.failure.expect(&code);
        assert_eq!(
            (failure.error.to_string(), failure.message),
            (error.to_owned(), message)
        );
        assert_eq!(outcome.variables.len(), 1);
    }
}

/// Journal plafonné des deux côtés ; les tests, eux, sont refusés plutôt que perdus.
#[tokio::test]
async fn the_journal_and_the_tests_are_bounded() {
    let mut child = Inside::new().await;
    for code in [
        "for (let i = 0; i < 20000; i++) console.log(i)",
        "for (let i = 0; i < 40; i++) console.log('é'.repeat(50000))",
    ] {
        let outcome = child.run(&job(code), &Nobody).await;
        let bytes: usize = outcome.journal.iter().map(|line| line.text.len()).sum();
        assert!(outcome.journal.len() <= MAX_LINES && bytes <= MAX_JOURNAL);
        assert!(outcome.journal.len() == MAX_LINES || bytes > MAX_JOURNAL - 100_001);
        let notices: Vec<_> = outcome.notices.iter().map(|one| one.code).collect();
        assert_eq!(notices, [Code::ScriptJournal], "{code}");
        assert!(outcome.failure.is_none());
    }
    let outcome = child
        .run(
            &job("for (let i = 0; ; i++) test('t' + i, () => {})"),
            &Nobody,
        )
        .await;
    assert_eq!(outcome.tests.len(), MAX_LINES);
    let message = outcome.failure.unwrap().message;
    assert_eq!(
        message,
        "Error: Plus de 10000 tests, ou noms de tests trop longs."
    );
    // Un enfant qui ignore la limite n'y gagne rien.
    let line = frame(
        1,
        &FromChild::Log {
            level: Level::Log,
            text: "x".repeat(MAX_JOURNAL / 2),
        },
    );
    let (outcome, is_sound) = told(&[
        line.clone(),
        line.clone(),
        line,
        frame(1, &done(Done::default())),
    ])
    .await;
    assert!(is_sound);
    assert_eq!((outcome.journal.len(), outcome.notices.len()), (2, 1));
}

/// Coupée, une ligne passerait pour entière, et le début d'un secret n'y serait pas reconnu.
#[tokio::test]
async fn a_line_too_long_is_lost_whole() {
    let mut child = Inside::new().await;
    for (text, kept) in [
        ("'é'.repeat(2 ** 19)", 1 << 20),
        ("'é'.repeat(2 ** 19 + 1)", 0),
        ("'x' + 'é'.repeat(2 ** 19)", 0),
        ("'xx' + '😀'.repeat(2 ** 18)", 0),
    ] {
        let code = format!("console.log({text})");
        let outcome = child.run(&job(&code), &Nobody).await;
        let bytes: usize = outcome.journal.iter().map(|line| line.text.len()).sum();
        let notices = usize::from(kept == 0);
        assert_eq!((bytes, outcome.notices.len()), (kept, notices), "{text}");
    }
}

/// Un script ne remplit pas la mémoire du parent par ses messages d'échec.
#[tokio::test]
async fn the_reasons_of_failures_are_bounded() {
    let code = "test('long', () => { throw new Error('x'.repeat(65 * 1024)) }); test('court', () => { throw new Error('dit') });";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    let message = |rank: usize| &*outcome.tests[rank].failure.as_ref().unwrap().message;
    assert_eq!([message(0), message(1)], ["Error: …", "Error: dit"]);

    let failure = Thrown {
        kind: ThrownKind::Exception,
        name: "E".to_owned(),
        message: "x".repeat(5 << 20),
        stack: String::new(),
    };
    let verdict = |rank| {
        let failure = Some(failure.clone());
        frame(1, &FromChild::Verdict { rank, failure })
    };
    let frames = [
        begun("a"),
        begun("b"),
        verdict(0),
        verdict(1),
        frame(1, &done(Done::default())),
    ];
    let (outcome, is_sound) = told(&frames).await;
    assert!(is_sound);
    let messages = outcome
        .tests
        .iter()
        .map(|test| test.failure.as_ref().unwrap().message.len());
    assert_eq!(messages.collect::<Vec<_>>(), [(5 << 20) + 3, "…".len()]);
}

#[tokio::test]
async fn a_state_too_large_to_hand_over_is_refused() {
    let mut child = Inside::new().await;
    let large = "const s = 'x'.repeat(20 * 2 ** 20); bru.setVar('a', s); bru.setVar('b', s); console.log('avant')";
    let outcome = child.run(&job(large), &Nobody).await;
    assert_eq!(
        outcome.failure.unwrap().error.to_string(),
        "script.too_large mib=32"
    );
    assert_eq!((outcome.journal.len(), outcome.variables.len()), (1, 0));
    let send = "await bru.sendRequest({ method: 'POST', url: 'http://h/', data: 'x'.repeat(33 * 2 ** 20) })";
    let outcome = child.run(&job(send), &Nobody).await;
    assert_eq!(
        outcome.failure.unwrap().message,
        "Error: Plus de 32 Mio à transmettre : le script en demande trop d'un coup."
    );
}

/// Le parent garde ce qui n'a pas encore de réponse : un script ne remplit pas sa mémoire d'une même requête envoyée cent fois.
#[tokio::test]
async fn pending_requests_are_bounded_together() {
    struct Released(std::sync::atomic::AtomicUsize);
    impl Host for Released {
        async fn send(&self, _: Outgoing) -> Result<Incoming> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(Incoming {
                status: 200,
                reason: String::new(),
                headers: Vec::new(),
                body: String::new(),
                ..Incoming::default()
            })
        }
    }
    let mut child = Inside::new().await;
    for part in [
        "method: text",
        "url: 'http://h/' + text",
        "data: text",
        "headers: { [text]: '' }",
        "headers: { a: text }",
        "headers: Object.fromEntries(Array.from({ length: 12000 }, (_, i) => ['h' + i, '']))",
    ] {
        let host = Released(std::sync::atomic::AtomicUsize::new(0));
        let code = format!(
            "const text = 'x'.repeat(12 * 2 ** 20), request = {{ url: 'http://h/', {part} }}, send = () => bru.sendRequest(request);
            const sent = [send(), send()]; await send().catch((e) => console.log(e.message));
            await Promise.all(sent); await send(); console.log('fini');"
        );
        let outcome = child.run(&job(&code), &host).await;
        assert_eq!(
            journal(&outcome),
            "Plus de 32 Mio à transmettre : le script en demande trop d'un coup.\nfini",
            "{part}"
        );
        assert_eq!(host.0.into_inner(), 3, "{part}");
    }
}

/// Un serveur peut écrire une clé que `serde_json` interprète avec `raw_value`, active ici comme dans l'application : le script et nous
/// devons y lire la même chose.
#[tokio::test]
async fn a_key_reserved_by_the_json_library_is_an_ordinary_one() {
    let mut child = Inside::new().await;
    let key = "$serde_json::private::RawValue";
    let received = json!({ "utilisateur": { key: "{\"role\":\"admin\"}" }, "nombre": { key: 5 } });
    let code =
        "bru.setVar('v', res.getBody()); req.setBody(res.getBody()); res.setBody(res.getBody());";
    let first = Job {
        response: Some(Response {
            body: received.to_string(),
            ..Response::default()
        }),
        ..job(code)
    };
    let mut outcome = child.run(&first, &Nobody).await;
    journal(&outcome);
    let value = outcome.variables.remove(0).value.unwrap();
    let body = outcome.request.body.unwrap();
    assert_eq!([&value, &body, &outcome.body.unwrap()], [&received; 3]);
    let object = Some(crate::model::ValueType::Object);
    let secret = Secret::new(json!({ key: "mot de passe" }).to_string());
    let variables = [
        ("v", Content::Literal(value)),
        ("fichier", Content::Template(received.to_string(), object)),
        ("secret", Content::Secret(secret, object)),
    ];
    let variables = variables.map(|(name, value)| Variable {
        scope: Scope::Runtime,
        name: name.to_owned(),
        value,
    });
    let next = Job {
        variables: variables.into(),
        request: Request {
            body,
            ..Request::default()
        },
        ..job(
            "for (const one of [bru.getVar('v'), bru.getVar('fichier'), req.getBody(), Object.values(bru.getVar('secret'))[0]]) console.log(one);",
        )
    };
    let outcome = child.run(&next, &Nobody).await;
    let expected = format!("{received}\n{received}\n{received}\n•••");
    assert_eq!(journal(&outcome), expected);
}

/// Une valeur admise d'un script l'est aussi par le suivant, quelle que soit sa profondeur.
#[tokio::test]
async fn what_a_script_leaves_can_be_given_to_the_next_one() {
    let mut child = Inside::new().await;
    for depth in [1, 121, 122, 123, 125, 127] {
        let code = format!(
            "let a = 1; for (let i = 0; i < {depth}; i++) a = {{ a }}; bru.setVar('a', a); req.setBody(a); res.setBody(a);"
        );
        let first = Job {
            response: Some(Response::default()),
            ..job(&code)
        };
        let outcome = child.run(&first, &Nobody).await;
        journal(&outcome);
        let change = outcome.variables.into_iter().next().unwrap();
        let body = outcome.request.body.unwrap();
        assert_eq!(outcome.body.as_ref(), Some(&body), "{depth}");
        let code = "const depth = (one) => (typeof one === 'object' ? 1 + depth(one.a) : 0); console.log(depth(bru.getVar('a')), depth(req.getBody()));";
        let next = Job {
            variables: vec![Variable {
                scope: change.scope,
                name: change.name,
                value: Content::Literal(change.value.unwrap()),
            }],
            request: Request {
                body,
                ..Request::default()
            },
            ..job(code)
        };
        let outcome = child.run(&next, &Nobody).await;
        assert_eq!(journal(&outcome), format!("{depth} {depth}"));
    }
    // Au-delà, le script le sait, et le suivant n'en souffre pas.
    let deeper = "let a = 1; for (let i = 0; i < 128; i++) a = { a };";
    for (call, message) in [
        ("bru.setVar('a', a)", "script.exception"),
        ("req.setBody(a)", "script.unreadable"),
    ] {
        let outcome = child.run(&job(&format!("{deeper} {call}")), &Nobody).await;
        assert_eq!(outcome.failure.unwrap().error.to_string(), message);
    }
    let outcome = child.run(&job("console.log('sain')"), &Nobody).await;
    assert_eq!(journal(&outcome), "sain");
}

/// La pile vient de l'enfant : elle ne peut citer que des fichiers que le parent connaît, et dans leurs bornes.
#[tokio::test]
async fn an_invented_stack_places_nothing() {
    let stack = "  at f (/etc/passwd:1:1)\n at x:2:3\n  at a (dossier/requête (1).yml:4294967296:1)\n at (dossier/requête (1).yml:0:0)\n at (dossier/requête (1).yml:9:9)\n at (dossier/requête (1).yml:1:4)";
    let failure = Thrown {
        kind: ThrownKind::Exception,
        name: String::new(),
        message: "m".to_owned(),
        stack: stack.to_owned(),
    };
    let ended = Done {
        failure: Some(failure),
        left: Left::default(),
        ..Done::default()
    };
    let (outcome, _) = told(&[frame(1, &done(ended))]).await;
    let trace = outcome.failure.unwrap().trace;
    assert_eq!(trace.len(), 1);
    assert_eq!((trace[0].line, trace[0].column), (1, 1));
}

/// Relu tel quel : la numérotation fait partie du contrat entre deux processus d'une même version.
#[test]
fn a_message_keeps_its_script_number() {
    let bytes = frame(
        7,
        &FromChild::Test {
            name: "é".to_owned(),
        },
    );
    let read: Numbered<FromChild> = serde_json::from_slice(&bytes[4..]).unwrap();
    assert_eq!(read.run, 7);
    assert_eq!(bytes[..4], (bytes.len() as u32 - 4).to_le_bytes());
}
