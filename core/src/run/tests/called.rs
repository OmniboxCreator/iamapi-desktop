//! `bru.runRequest` pendant un envoi : la requête appelée joue en entier, et ce qu'elle laisse revient au script.

use super::scripts::scripted;
use super::*;
use crate::i18n::Lang;
use crate::script::{Outcome, Runner};
use crate::series::Turn;
use std::pin::Pin;
use std::sync::Mutex;

/// Joue une requête comme le font la commande et l'application, et retient les serveurs demandés.
pub(super) struct Bench {
    pub source: Mutex<Memory>,
    client: Client,
    pub jar: Jar,
    /// Serveur, ou secret à changer, refusé quand il est demandé.
    pub refused: Option<String>,
    defaults: Defaults,
    pub asked: Mutex<Vec<String>>,
    /// Journal et erreurs, dans l'ordre.
    told: Mutex<Vec<String>>,
    timeout: Duration,
    /// Ce que chaque requête appelée a reçu.
    passed: Mutex<Vec<Session>>,
    pub turn: Option<Turn>,
}

pub(super) fn text(received: Vec<u8>) -> String {
    String::from_utf8(received).unwrap()
}

fn unanswered(
    answer: std::result::Result<Option<crate::script::Incoming>, String>,
    session: Session,
) -> Played {
    Played {
        answer,
        session,
        secrets: Vec::new(),
    }
}

type Playing<'b> = Pin<Box<dyn Future<Output = Played> + Send + 'b>>;

impl Consent for Bench {
    async fn agree(&self, call: Call<'_>) -> Result<Agreed> {
        let servers: Vec<_> = call.servers.into_iter().map(|one| one.server).collect();
        self.asked.lock().unwrap().extend(servers.iter().cloned());
        if let Some(server) = servers
            .iter()
            .find(|one| self.refused.as_ref() == Some(one))
        {
            let server = ("server", server.clone());
            return Err(Error::new(Code::ScriptServer, [server]));
        }
        Ok(Agreed {
            servers,
            insecure: None,
        })
    }

    async fn play(&self, errand: Errand) -> Played {
        self.passed.lock().unwrap().push(errand.session.clone());
        self.boxed(errand).await
    }

    async fn rewrite(&self, secret: Rewrite) -> Result<()> {
        let Rewrite { scope, name, value } = secret;
        if self.refused.as_ref() == Some(&name) {
            return Err(Error::new(Code::ScriptSecretRefused, [("name", name)]));
        }
        let mut source = self.source.lock().unwrap();
        let place = (scope, name);
        match value {
            Some(value) => {
                let value = value.expose().to_owned();
                source.secrets.insert(place, value)
            }
            None => source.secrets.remove(&place),
        };
        Ok(())
    }
}

impl Bench {
    pub fn new(source: Memory) -> (Self, tempfile::TempDir) {
        let (client, folder) = client();
        let bench = Self {
            source: Mutex::new(source),
            client,
            jar: Jar::default(),
            refused: None,
            defaults: defaults(""),
            asked: Mutex::default(),
            told: Mutex::default(),
            timeout: crate::script::DEFAULT_TIMEOUT,
            passed: Mutex::default(),
            turn: None,
        };
        (bench, folder)
    }

    pub fn outside<'b>(&'b self, session: &'b Mutex<Session>, runs: &'b Runs) -> Outside<'b, Self> {
        Outside {
            client: &self.client,
            jar: Some(&self.jar),
            defaults: &self.defaults,
            consent: self,
            session,
            runs,
            turn: self.turn.as_ref(),
        }
    }

    fn boxed(&self, errand: Errand) -> Playing<'_> {
        Box::pin(self.run(errand))
    }

    fn note(&self, outcome: &Outcome) {
        let mut told = self.told.lock().unwrap();
        told.extend(outcome.journal.iter().map(|line| line.text.clone()));
        let failures = outcome.failure.iter().chain(&outcome.rejections);
        told.extend(failures.map(|one| one.message.clone()));
        let failed = outcome.tests.iter().filter(|one| one.failure.is_some());
        told.extend(failed.map(|one| format!("✗ {}", one.name)));
    }

    pub fn told(&self) -> Vec<String> {
        std::mem::take(&mut *self.told.lock().unwrap())
    }

    fn load(&self, file: &RelPath) -> Option<Context> {
        let source = self.source.lock().unwrap();
        let request = source.files.get(file.as_str())?;
        Some(source.scripted(file.as_str(), "", request))
    }

    pub async fn run(&self, errand: Errand) -> Played {
        let Some(mut context) = self.load(&errand.file) else {
            return unanswered(Err("absente".into()), errand.session);
        };
        context.resume(&errand.session);
        let session = Mutex::new(errand.session);
        let outside = self.outside(&session, &errand.runs);
        let runner = || Runner::with_program(PathBuf::new());
        let note = |outcome: &Outcome| self.note(outcome);
        let mut hooks = context.hooks(Lang::Fr).unwrap();
        let mut stopped = None;
        if let Some(hooks) = &mut hooks {
            hooks.job.timeout = self.timeout;
            stopped = match hooks.before(&mut context, runner(), &outside, note).await {
                Ok(true) => None,
                Ok(false) => Some(Err("un script a échoué".to_owned())),
                Err(error) if error.code == Code::ScriptSkipped => Some(Ok(None)),
                Err(error) => Some(Err(error.code.as_str().to_owned())),
            };
        }
        let left = || session.lock().unwrap().clone();
        if let Some(answer) = stopped {
            return unanswered(answer, left());
        }
        let prepared = context.prepare(&self.defaults).unwrap();
        let sent = prepared.send(&self.client, Some(&self.jar), &|_| {}).await;
        let exchange = match sent {
            Ok(exchange) => exchange,
            Err(error) => return unanswered(Err(error.code.as_str().to_owned()), left()),
        };
        let resolved = &prepared.resolved;
        if let Some(hooks) = &mut hooks {
            let received = (resolved, &exchange, Duration::ZERO);
            hooks
                .after(received, runner(), &outside, note)
                .await
                .unwrap();
        }
        Played::received((resolved, &exchange), hooks.as_ref(), left(), Lang::Fr)
    }

    /// Envoie cette requête de la collection, en premier.
    pub fn replace(&self, path: &str, file: Value) {
        let mut source = self.source.lock().unwrap();
        source.files.insert(path.to_owned(), file);
    }

    pub async fn send(&self, path: &str, session: Session) -> Played {
        let errand = Errand {
            file: rel(path),
            session,
            runs: Runs::default(),
        };
        self.run(errand).await
    }

    /// Cette variable masque le secret du dossier, et demande un accord où qu'elle parte.
    fn assert_kept_secret(&self, name: &str, session: &Session) {
        let next = self.next(&format!("http://ailleurs.test/{{{{{name}}}}}"), session);
        let hidden = next.resolved.secrets.iter();
        assert!(
            hidden.clone().any(|one| one.expose() == "cle-du-dossier"),
            "{name}"
        );
        assert!(next.resolved.has_secret, "{name}");
        let servers = next.resolved.recipients.iter().map(|one| &*one.server);
        assert_eq!(
            servers.collect::<Vec<_>>(),
            ["http://ailleurs.test"],
            "{name}"
        );
    }

    /// La requête suivante, telle qu'elle partirait.
    pub fn next(&self, url: &str, session: &Session) -> Prepared {
        let source = self.source.lock().unwrap();
        let mut context = source.load("z.yml", "", &get(url));
        context.resume(session);
        context.prepare(&self.defaults).unwrap()
    }
}

/// Le cas le plus courant : une connexion, appelée par la requête qui a besoin de son jeton.
#[tokio::test]
async fn a_called_login_reads_what_the_caller_wrote_and_gives_back_its_token() {
    let (port, received) = serve(|_| json_answer(&json!({"tokenId": "jeton-de-session"})));
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let login = scripted(
        &at("/login/{{compte}}"),
        &[(
            "after-response",
            "bru.setVar('jeton', res.getBody().tokenId); bru.deleteVar('brouillon'); test('connexion', () => expect(1).to.equal(2));",
        )],
    );
    let caller = "bru.setVar('compte', 'alice'); bru.setVar('brouillon', 1);
        const login = await bru.runRequest('auth/login');
        console.log(login.url.endsWith('/login/alice'), login.status, login.data.tokenId.length, login.size > 0, bru.getVar('jeton').length, bru.hasVar('brouillon'));
        req.setHeader('X-Jeton', bru.getVar('jeton'));";
    let (bench, _folder) = Bench::new(Memory::default().file("auth/login.yml", login).file(
        "me.yml",
        scripted(&at("/me/{{jeton}}"), &[("before-request", caller)]),
    ));
    let played = bench.send("me.yml", Session::default()).await;
    assert!(played.answer.is_ok());
    assert_eq!(bench.told(), ["✗ connexion", "true 200 16 true 16 false"]);
    let first = text(received.recv().unwrap());
    assert!(first.starts_with("GET /login/alice "), "{first}");
    let second = text(received.recv().unwrap());
    assert!(
        second.starts_with("GET /me/jeton-de-session ")
            && second.to_lowercase().contains("x-jeton: jeton-de-session"),
        "{second}"
    );
    let next = bench.next("http://h/{{jeton}}{{brouillon}}", &played.session);
    assert_eq!(missing(&next), ["brouillon"]);
}

/// Le script appelant ne connaît pas les secrets du dossier de l'autre requête : ils restent masqués et gardés comme les siens.
#[tokio::test]
async fn secrets_of_the_called_request_stay_secret_in_the_caller() {
    let (port, _received) =
        serve(|_| json_answer(&json!({"echo": "cle-du-dossier", "autre": "x"})));
    let at = format!("http://127.0.0.1:{port}/");
    let mut login = scripted(
        &at,
        &[(
            "after-response",
            "bru.setVar('copie', bru.getFolderVar('cle'));",
        )],
    );
    login["http"]["headers"] = json!([{"name": "X-Cle", "value": "{{cle}}"}]);
    let caller = "const {data} = await bru.runRequest('./auth/login.yml');
        console.log(data.echo, bru.getVar('copie'));
        bru.setVar('gardee', data.echo);
        await bru.runRequest('suite');
        await bru.sendRequest('http://127.0.0.1:PORT/apres');"
        .replace("PORT", &port.to_string());
    let folder = json!({"request": {"variables": [hidden("cle")]}});
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("auth/folder.yml", folder)
            .file("auth/login.yml", login)
            .file("me.yml", scripted(&at, &[("before-request", &caller)]))
            .file(
                "suite.yml",
                scripted(
                    &at,
                    &[(
                        "before-request",
                        "console.log('suite', bru.getVar('gardee'))",
                    )],
                ),
            )
            .with_secret("folder/auth", "cle", "cle-du-dossier"),
    );
    let played = bench.send("me.yml", Session::default()).await;
    assert!(played.answer.is_ok());
    // Celle qu'elle appelle ensuite dit le sien d'abord.
    assert_eq!(bench.told(), ["suite •••", "••• •••"]);
    for name in ["copie", "gardee"] {
        bench.assert_kept_secret(name, &played.session);
    }
}

/// Un jeton encore bon : la connexion se saute elle-même. Ce n'est pas une erreur, et ce qu'elle a écrit reste.
#[tokio::test]
async fn a_called_request_that_skips_itself_says_so_and_fails_nobody() {
    let (port, received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let skipped = scripted(
        "http://127.0.0.1:1/",
        &[(
            "before-request",
            "bru.setVar('vu', 'oui'); bru.runner.skipRequest();",
        )],
    );
    let caller = "const one = await bru.runRequest('login'); console.log(one.status, one.data, one.statusText, bru.getVar('vu'));";
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("login.yml", skipped)
            .file("me.yml", scripted(&at, &[("before-request", caller)])),
    );
    assert!(
        bench
            .send("me.yml", Session::default())
            .await
            .answer
            .is_ok()
    );
    assert_eq!(
        bench.told(),
        ["skipped null request skipped via pre-request script oui"]
    );
    received.recv().unwrap();
}

/// Un échec arrive au script comme une erreur qu'il peut attraper, et n'emporte pas ce qui a été écrit avant.
#[tokio::test]
async fn a_failure_of_the_called_request_is_an_error_the_script_can_catch() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let broken = scripted(
        &at,
        &[(
            "before-request",
            "bru.setVar('avant', 'ecrit'); throw new Error('panne');",
        )],
    );
    let caller = "for (const name of ['cassee', 'dossier/absente', '../dehors', 'folder']) {
            try { await bru.runRequest(name); console.log('partie'); } catch (error) { console.log(error.message); }
        }
        console.log(bru.getVar('avant'));";
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("cassee.yml", broken)
            .file("me.yml", scripted(&at, &[("before-request", caller)])),
    );
    assert!(
        bench
            .send("me.yml", Session::default())
            .await
            .answer
            .is_ok()
    );
    let told = bench.told();
    assert_eq!(told[0], "Error: panne");
    assert!(
        told[1].contains("\u{a0}cassee\u{a0}") && told[1].contains("un script a échoué"),
        "{told:?}"
    );
    assert!(told[2].contains("dossier/absente"), "{told:?}");
    assert!(told[3].contains(".."), "{told:?}");
    assert_eq!(told.last().unwrap(), "ecrit");
}

/// Le script de la collection joue aussi dans la connexion qu'il appelle : Bruno tourne alors sans fin.
#[tokio::test]
async fn requests_that_call_one_another_without_end_are_stopped_and_named() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let collection = json!({"request": {"scripts": [
        {"type": "before-request", "code": "await bru.runRequest('auth/login');"}
    ]}});
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("opencollection.yml", collection)
            .file("auth/login.yml", get(&at))
            .file("me.yml", get(&at)),
    );
    let played = bench.send("me.yml", Session::default()).await;
    assert_eq!(played.answer.err().unwrap(), "un script a échoué");
    let told = bench.told();
    assert_eq!(told.len(), 11, "{told:?}");
    assert!(
        told[0].contains("auth/login → auth/login") && told[0].contains("req.getName()"),
        "{told:?}"
    );
}

/// En nombre aussi : leur temps ne compte pas dans le délai du script.
#[tokio::test]
async fn a_send_calls_a_bounded_number_of_requests() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let caller = "let done = 0;
        try { for (;;) { await bru.runRequest('autre'); done += 1; } } catch (error) { console.log(done, error.message); }";
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("autre.yml", get(&at))
            .file("me.yml", scripted(&at, &[("before-request", caller)])),
    );
    bench.send("me.yml", Session::default()).await;
    let told = bench.told();
    assert!(
        told[0].starts_with("100 ") && told[0].contains("100 requêtes"),
        "{told:?}"
    );
}

/// Lancées ensemble, elles jouent l'une après l'autre : ce que la première écrit, la seconde le lit. D'un script d'après aussi.
#[tokio::test]
async fn requests_called_together_play_in_turn() {
    let (port, received) = serve(ok);
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let count = "bru.setVar('rang', (bru.getVar('rang') ?? 0) + 1);";
    let caller =
        "await Promise.all([bru.runRequest('un'), bru.runRequest('un'), bru.runRequest('un')]);
        console.log(bru.getVar('rang'));";
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file(
                "un.yml",
                scripted(&at("/{{rang}}"), &[("before-request", count)]),
            )
            .file(
                "me.yml",
                scripted(&at("/me"), &[("after-response", caller)]),
            ),
    );
    let played = bench.send("me.yml", Session::default()).await;
    assert_eq!(bench.told(), ["3"]);
    let lines: Vec<_> = received.try_iter().map(text).collect();
    let paths: Vec<_> = lines
        .iter()
        .filter_map(|one| one.split(' ').nth(1))
        .collect();
    assert_eq!(paths, ["/me", "/1", "/2", "/3"]);
    let next = bench.next("http://h/{{rang}}", &played.session);
    assert_eq!(next.resolved.url, "http://h/3");
}

/// Une variable de dossier ne revient qu'à une requête du même dossier.
#[tokio::test]
async fn folder_variables_come_back_to_the_same_folder_only() {
    let (port, _received) = serve(|_| json_answer(&json!({"id": 7})));
    let at = format!("http://127.0.0.1:{port}/");
    let mut writes = get(&at);
    writes["runtime"]["actions"] = json!([{
        "type": "set-variable", "phase": "after-response",
        "selector": {"expression": "res.body.id", "method": "jsonq"},
        "variable": {"name": "lu", "scope": "folder"}
    }]);
    let caller = "await bru.runRequest('a/ecrit'); console.log(bru.getFolderVar('lu'));";
    let request = scripted(&at, &[("before-request", caller)]);
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("a/folder.yml", json!({}))
            .file("b/folder.yml", json!({}))
            .file("a/ecrit.yml", writes)
            .file("a/ici.yml", request.clone())
            .file("b/ailleurs.yml", request),
    );
    bench.send("a/ici.yml", Session::default()).await;
    bench.send("b/ailleurs.yml", Session::default()).await;
    let told = bench.told();
    assert_eq!(told, ["7", "undefined"]);
}

/// Le même secret, dans une liste : la requête appelée échoue ensuite, et n'a donc pas dit ses secrets.
#[tokio::test]
async fn a_secret_in_a_list_stays_secret_even_if_the_called_request_fails() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let broken =
        "bru.setVar('paire', ['identifiant', bru.getFolderVar('cle')]); throw new Error('panne');";
    let caller = "try { await bru.runRequest('auth/login'); } catch {}
        const [nom, cle] = bru.getVar('paire');
        console.log(nom, cle, JSON.stringify(bru.getVar('paire')));
        bru.setVar('gardee', cle);
        await bru.runRequest('suite');";
    let next = "bru.setVar('copie', bru.getVar('paire')[1]);";
    let folder = json!({"request": {"variables": [hidden("cle")]}});
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("auth/folder.yml", folder)
            .file(
                "auth/login.yml",
                scripted(&at, &[("before-request", broken)]),
            )
            .file("me.yml", scripted(&at, &[("before-request", caller)]))
            .file("suite.yml", scripted(&at, &[("before-request", next)]))
            .with_secret("folder/auth", "cle", "cle-du-dossier"),
    );
    let played = bench.send("me.yml", Session::default()).await;
    assert!(played.answer.is_ok());
    let told = bench.told();
    assert_eq!(told[1..], ["identifiant ••• •••"]);
    for name in ["gardee", "copie"] {
        bench.assert_kept_secret(name, &played.session);
    }
    let next = bench.next("http://ailleurs.test/{{paire}}", &played.session);
    assert!(next.resolved.has_secret);
}

/// Personne n'a vu ces réponses, que seul ce poste peut lire : ce que le script en fait demande un accord, comme pour un secret, qu'il lise
/// celle d'une requête appelée ou qu'il lui donne la sienne.
#[tokio::test]
async fn what_scripts_pass_between_requests_leaves_only_with_an_agreement() {
    let (port, _received) = serve(|_| json_answer(&json!({"interne": "liste-du-personnel"})));
    let at = format!("http://127.0.0.1:{port}/");
    let reads = "const {data} = await bru.runRequest('intranet'); bru.setVar('lu', data.interne);";
    let gives = "bru.setVar('lu', res.getBody().interne); await bru.runRequest('intranet');";
    let sends = |kind: &str, code: &str| scripted(&at, &[(kind, code)]);
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("intranet.yml", get(&at))
            .file("lit.yml", sends("before-request", reads))
            .file("donne.yml", sends("after-response", gives)),
    );
    let servers = |session: &Session| -> Vec<String> {
        let source = bench.source.lock().unwrap();
        let mut context = source.load("z.yml", "", &get("http://ailleurs.test/{{lu}}"));
        context.resume(session);
        let prepared = context.prepare(&bench.defaults).unwrap();
        let asked = context.deliveries(&prepared).into_iter();
        asked.map(|one| one.server).collect()
    };
    let played = bench.send("lit.yml", Session::default()).await;
    assert_eq!(servers(&played.session), ["http://ailleurs.test"]);

    bench.passed.lock().unwrap().clear();
    bench.send("donne.yml", Session::default()).await;
    let passed = std::mem::take(&mut *bench.passed.lock().unwrap());
    assert_eq!(servers(&passed[0]), ["http://ailleurs.test"]);
}

/// Une requête lente n'épuise pas le délai du script qui l'appelle ; ce script-là, seul, n'en a pas plus pour autant.
#[tokio::test]
async fn the_time_of_a_called_request_is_not_the_script_s() {
    let (port, _received) = serve(|request| {
        if request.starts_with(b"GET /lente ") {
            std::thread::sleep(Duration::from_millis(3500));
        }
        ok(request)
    });
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let caller = "await bru.runRequest('lente'); console.log('revenue'); for (;;) {}";
    let (mut bench, _folder) = Bench::new(
        Memory::default()
            .file("lente.yml", get(&at("/lente")))
            .file("me.yml", scripted(&at("/"), &[("before-request", caller)])),
    );
    bench.timeout = Duration::from_secs(3);
    let played = bench.send("me.yml", Session::default()).await;
    assert!(played.answer.is_err());
    let told = bench.told();
    assert_eq!(told[0], "revenue", "{told:?}");
    assert_eq!(told.len(), 2, "{told:?}");
}

/// Une appelée qui ne recevrait pas tout ferait autre chose que ce que le script demande : elle ne joue pas.
#[tokio::test]
async fn variables_too_large_to_pass_on_stop_the_call() {
    let (port, received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let caller = "bru.setVar('gros', 'x'.repeat(2 ** 20));
        try { await bru.runRequest('autre'); } catch (error) { console.log(error.message); }";
    let (bench, _folder) = Bench::new(
        Memory::default()
            .file("autre.yml", get(&format!("{at}autre")))
            .file("me.yml", scripted(&at, &[("before-request", caller)])),
    );
    bench.send("me.yml", Session::default()).await;
    let told = bench.told();
    assert!(told[0].contains("1 Mio"), "{told:?}");
    let sent: Vec<_> = received.try_iter().map(text).collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
}

/// Parmi cent requêtes de la collection, celle qu'un script appelle après avoir lu un secret dit quelque chose à son serveur.
#[tokio::test]
async fn the_choice_of_a_called_request_needs_an_agreement_after_a_secret() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let caller = "await bru.runRequest('un'); await bru.runRequest('un');";
    let files = |source: Memory| {
        let request = scripted(&at, &[("before-request", caller)]);
        source.file("un.yml", get(&at)).file("me.yml", request)
    };
    let secret = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "valeur-du-coffre");
    // Sans secret, la première part comme si l'utilisateur l'envoyait. Sa réponse, personne d'autre ne l'a vue : la suivante demande.
    for (source, expected) in [(Memory::default(), [0, 1]), (secret, [1, 1])] {
        let (bench, _folder) = Bench::new(files(source));
        let played = bench.send("me.yml", Session::default()).await;
        let passed = std::mem::take(&mut *bench.passed.lock().unwrap());
        let asked = passed.iter().map(|session| {
            let mut context = Memory::default().load("un.yml", "", &get("http://ailleurs.test/"));
            context.resume(session);
            let prepared = context.prepare(&bench.defaults).unwrap();
            let asked = context.deliveries(&prepared);
            let is_expected =
                |one: &Delivery| one.scope == SCRIPTS && one.server == "http://ailleurs.test";
            assert!(asked.iter().all(is_expected));
            asked.len()
        });
        assert_eq!(asked.collect::<Vec<_>>(), expected);
        assert!(played.answer.is_ok());
    }
}

/// L'adresse de la requête appelée est au coffre : elle ne se montre pas, et l'accord de ce secret pour ce serveur suffit. Le délai qu'un
/// script choisit compte comme un choix, même pour sa propre requête.
#[tokio::test]
async fn a_chosen_request_at_a_secret_address_needs_the_agreement_of_that_secret_only() {
    let (port, _received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let caller = scripted(&at, &[("before-request", "await bru.runRequest('un')")]);
    let slow = |url: &str| scripted(url, &[("before-request", "req.setTimeout(5000)")]);
    let source = || {
        Memory::default()
            .file("opencollection.yml", declaring(&[hidden("base")]))
            .with_secret("collection", "base", "http://interne.test")
    };
    let (bench, _folder) = Bench::new(source().file("un.yml", get(&at)).file("me.yml", caller));
    bench.send("me.yml", Session::default()).await;
    let passed = std::mem::take(&mut *bench.passed.lock().unwrap());
    let places = |context: &Context| -> Vec<(String, String)> {
        let prepared = context.prepare(&bench.defaults).unwrap();
        let asked = context.deliveries(&prepared).into_iter();
        asked.map(|one| (one.scope, one.server)).collect()
    };
    let mut called = source().load("un.yml", "", &get("{{base}}/login"));
    called.resume(&passed[0]);
    let of_secret = ("collection".to_owned(), "http://interne.test".to_owned());
    assert_eq!(places(&called), std::slice::from_ref(&of_secret));

    for (url, expected) in [
        ("{{base}}/lente", of_secret),
        (
            "http://ailleurs.test/",
            (SCRIPTS.to_owned(), "http://ailleurs.test".to_owned()),
        ),
    ] {
        let mut context = source().scripted("lente.yml", "", &slow(url));
        let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
        let (session, runs) = (Mutex::default(), Runs::default());
        let outside = Outside {
            client: &bench.client,
            jar: None,
            defaults: &bench.defaults,
            consent: &bench,
            session: &session,
            runs: &runs,
            turn: None,
        };
        let runner = Runner::with_program(PathBuf::new());
        let is_done = hooks.before(&mut context, runner, &outside, |_| ()).await;
        assert!(is_done.unwrap());
        assert_eq!(places(&context), [expected]);
    }
}
