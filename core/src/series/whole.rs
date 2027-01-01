//! Une série entière, de la collection au bilan : vrais fichiers, vrais scripts, vrai serveur. Seul le [`Player`] est propre à l'essai,
//! et montre ce qu'un appelant doit faire.

use super::corpus::shared;
use super::shop::Shop;
use super::*;
use crate::cookies::Jar;
use crate::error::Error;
use crate::i18n::Lang;
use crate::net::Client;
use crate::request::Defaults;
use crate::run::tests::{client, defaults, serve};
use crate::run::{
    Agreed, Call, Consent, Context, Errand, Outside, Rewrite, Runs, Session, Source, Target,
};
use crate::script::Runner;
use serde_json::json;
use std::sync::Mutex;

struct Sender {
    environment: Option<RelPath>,
    /// Un statut de 400 ou plus fait échouer.
    fail: bool,
    shop: Shop,
    client: Client,
    defaults: Defaults,
}

impl Consent for Sender {
    async fn agree(&self, call: Call<'_>) -> crate::error::Result<Agreed> {
        panic!("{} : aucun script n'envoie rien", call.address)
    }

    async fn play(&self, errand: Errand) -> crate::run::Played {
        let request = self.shop.document(&errand.file).unwrap().unwrap();
        let mut context = self.context(&errand.file, &request).unwrap();
        context.resume(&errand.session);
        let session = Mutex::new(errand.session);
        let outside = Outside {
            client: &self.client,
            jar: None,
            defaults: &self.defaults,
            consent: self,
            session: &session,
            runs: &errand.runs,
            turn: None,
        };
        let runner = || Runner::with_program(Default::default());
        let mut note = |_: &crate::script::Outcome| {};
        let mut hooks = context.hooks(Lang::Fr).unwrap();
        if let Some(hooks) = &mut hooks {
            let before = hooks.before(&mut context, runner(), &outside, &mut note);
            assert!(Box::pin(before).await.unwrap());
        }
        let prepared = context.prepare(&self.defaults).unwrap();
        let exchange = prepared.send(&self.client, None, &|_| {}).await.unwrap();
        if let Some(hooks) = &mut hooks {
            let received = (&prepared.resolved, &exchange, Duration::ZERO);
            let after = hooks.after(received, runner(), &outside, &mut note);
            Box::pin(after).await.unwrap();
        }
        let session = session.lock().unwrap().clone();
        let sent = (&prepared.resolved, &exchange);
        crate::run::Played::received(sent, hooks.as_ref(), session, Lang::Fr)
    }

    async fn rewrite(&self, secret: Rewrite) -> crate::error::Result<()> {
        panic!("{} : aucun script ne change de secret", secret.name)
    }
}

impl Player for Sender {
    type Lane = (Session, Jar);

    fn lane(&self) -> Self::Lane {
        Self::Lane::default()
    }

    async fn play(&self, (session, jar): &mut Self::Lane, item: &Item, turn: &Turn) -> Played {
        session.begin(turn);
        let shared = Mutex::new(std::mem::take(session));
        let runs = Runs::default();
        let outside = Outside {
            client: &self.client,
            jar: Some(jar),
            defaults: &self.defaults,
            consent: self,
            session: &shared,
            runs: &runs,
            turn: Some(turn),
        };
        let entry = self.sent(item, &outside).await;
        *session = shared.into_inner().unwrap();
        Played {
            entry,
            flow: runs.flow(),
            refusal: None,
        }
    }

    fn tell(&self, _: &Entry) {}

    fn text(&self, error: &Error) -> String {
        error.to_string()
    }
}

impl Sender {
    fn context(&self, path: &RelPath, request: &Value) -> crate::error::Result<Context> {
        let target = Target {
            path: Some(path),
            request,
            environment: self.environment.as_ref(),
        };
        Context::load_local_scripts(&self.shop, &target)
    }

    async fn sent(&self, item: &Item, outside: &Outside<'_, Self>) -> Entry {
        let mut entry = Entry {
            path: item.path.to_string(),
            name: item.name.clone(),
            iteration: 0,
            outcome: Outcome::Passed,
            method: item.method.clone(),
            address: String::new(),
            status: None,
            duration: Duration::ZERO,
            size: 0,
            checks: Vec::new(),
            error: None,
            details: None,
        };
        match self.exchange(item, outside, &mut entry).await {
            Ok(true) => {}
            Ok(false) => entry.outcome = Outcome::Failed,
            Err(error) if error.code == crate::error::Code::ScriptSkipped => {
                entry.outcome = Outcome::Skipped;
            }
            Err(error) => {
                entry.outcome = Outcome::Failed;
                entry.error = Some(error.to_string());
            }
        }
        entry
    }

    async fn exchange(
        &self,
        item: &Item,
        outside: &Outside<'_, Self>,
        entry: &mut Entry,
    ) -> crate::error::Result<bool> {
        let request = self.shop.document(&item.path)?.unwrap();
        let mut context = self.context(&item.path, &request)?;
        context.resume(&outside.session.lock().unwrap());
        let runner = || Runner::with_program(Default::default());
        let mut checks = Vec::new();
        let mut note = |outcome: &crate::script::Outcome| {
            checks.extend(outcome.tests.iter().map(|test| Check {
                name: test.name.clone(),
                failure: test.failure.as_ref().map(|one| one.message.clone()),
            }));
        };
        let mut hooks = context.hooks(Lang::Fr)?;
        if let Some(hooks) = &mut hooks {
            let before = hooks.before(&mut context, runner(), outside, &mut note);
            if !before.await? {
                return Ok(false);
            }
        }
        let prepared = context.prepare(&self.defaults)?;
        let exchange = prepared.send(&self.client, outside.jar, &|_| {}).await?;
        entry.status = Some(exchange.response.head.status);
        let mut passed = true;
        if let Some(hooks) = &mut hooks {
            let received = (&prepared.resolved, &exchange, Duration::ZERO);
            passed = hooks.after(received, runner(), outside, &mut note).await?;
        }
        entry.checks = checks;
        Ok(passed && !(self.fail && exchange.response.head.status >= 400))
    }
}

/// `/login/alice` ouvre une session ; `/moi/<jeton>` rend celle du cookie ; le reste dit ce qu'il a reçu.
fn answer(request: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(request).to_lowercase();
    let path = text.split(' ').nth(1).unwrap_or_default().to_owned();
    let cookies = text.lines().find_map(|line| line.strip_prefix("cookie: "));
    let who = path.rsplit('/').next().unwrap_or_default();
    let set = match path.starts_with("/login/") {
        true => format!("Set-Cookie: session={who}; Path=/\r\n"),
        false => String::new(),
    };
    let body = json!({"path": path, "jeton": format!("jeton-{who}"), "cookies": cookies});
    let body = body.to_string();
    let length = body.len();
    format!("HTTP/1.1 200 OK\r\n{set}Content-Length: {length}\r\n\r\n{body}").into()
}

fn request(seq: u32, url: &str, scripts: &[(&str, &str)]) -> String {
    let scripts = scripts.iter();
    let scripts: Vec<_> = scripts
        .map(|(kind, code)| json!({"type": kind, "code": code}))
        .collect();
    let file = json!({
        "info": {"name": format!("Requête {seq}"), "type": "http", "seq": seq},
        "http": {"method": "GET", "url": url},
        "runtime": {"scripts": scripts}
    });
    // Du JSON est du YAML.
    file.to_string()
}

/// Le dossier `api`, une connexion avant lui, et une requête à qui il manque une variable après.
fn collection(port: u16) -> Shop {
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let connect = "bru.setVar('jeton', res.getBody().jeton); bru.setVar('page', 1);";
    let own = "test('la mienne', () => {
            expect(res.getBody().path).to.equal('/moi/jeton-' + bru.runner.iterationData.get('qui'));
            expect(res.getBody().cookies).to.equal('session=' + bru.getVar('qui'));
        });
        if (bru.runner.iterationData.get('court')) bru.runner.setNextRequest(null);";
    let more = "const page = bru.getVar('page');
        if (page < bru.runner.iterationData.get('pages')) {
            bru.setVar('page', page + 1); bru.runner.setNextRequest('Requête 3');
        }";
    let skip = "bru.runner.skipRequest()";
    Shop::new(&[
        (
            "api/moi.yml",
            request(1, &at("/moi/{{jeton}}"), &[("tests", own)]),
        ),
        (
            "api/page.yml",
            request(3, &at("/page/{{page}}"), &[("after-response", more)]),
        ),
        ("api/saute.yml", request(4, "", &[("before-request", skip)])),
        (
            "login.yml",
            request(1, &at("/login/{{qui}}"), &[("after-response", connect)]),
        ),
        ("vide.yml", request(2, "{{absente}}", &[])),
    ])
}

fn plan(shop: &Shop) -> Plan {
    let roots = ["login.yml", "api", "vide.yml"].map(|one| RelPath::new(one).unwrap());
    let tree = shop.collection.tree().unwrap();
    let row = |row: Value| row.as_object().unwrap().clone();
    Plan {
        items: items(shop, &tree, &roots, true, &Filter::default())
            .unwrap()
            .0,
        name: tree.name,
        rows: vec![
            row(json!({"qui": "alice", "pages": 3})),
            row(json!({"qui": "bob", "pages": 0, "court": true})),
            row(json!({"qui": "carole", "pages": 1})),
        ],
        iterations: 0,
        delay: Duration::ZERO,
        bail: false,
        lanes: 1,
    }
}

/// Chaque ligne se connecte, et son jeton comme son cookie servent aux requêtes qui suivent ; une page se redemande jusqu'à la dernière ;
/// une requête se saute ; une itération s'écourte. En suite ou de front, le bilan est le même.
#[tokio::test]
async fn a_series_plays_a_collection_from_its_files_to_its_report() {
    let (port, _received) = serve(answer);
    let shop = collection(port);
    let mut plan = plan(&shop);
    let (client, _folder) = client();
    let sender = Sender {
        environment: None,
        fail: false,
        shop,
        client,
        defaults: defaults(""),
    };
    let expected = [
        "0 login, 0 api/moi ✓, 0 api/page, 0 api/page, 0 api/page, 0 api/saute Skipped, 0 vide Failed",
        "1 login, 1 api/moi ✓",
        "2 login, 2 api/moi ✓, 2 api/page, 2 api/saute Skipped, 2 vide Failed",
    ];
    for lanes in [1, 3] {
        plan.lanes = lanes;
        let report = play(&plan, &sender, std::future::pending()).await;
        let shown: Vec<_> = report.entries.iter().map(shown).collect();
        assert_eq!(shown.join(", "), expected.join(", "), "{lanes} files");
        let lost = report.entries.iter().find_map(|one| one.error.as_deref());
        assert_eq!(lost, Some("request.missing_variables names=absente"));
        assert!(report.stop.is_none() && !report.has_passed());
    }
}

fn shown(entry: &Entry) -> String {
    let mut text = format!(
        "{} {}",
        entry.iteration,
        entry.path.trim_end_matches(".yml")
    );
    for check in &entry.checks {
        text += &format!(" {}", check.failure.as_deref().unwrap_or("✓"));
    }
    match entry.outcome {
        Outcome::Passed => text,
        other => format!("{text} {other:?}"),
    }
}

fn corpus_plan(shop: &Shop, options: &Value) -> Plan {
    let texts = |key: &str| -> Vec<String> {
        let listed = options[key].as_array().into_iter().flatten();
        listed.map(|one| one.as_str().unwrap().into()).collect()
    };
    let number = |key: &str| options[key].as_u64().unwrap_or(1) as usize;
    let roots = texts("roots");
    let roots: Vec<_> = roots.iter().map(|one| RelPath::new(one).unwrap()).collect();
    let filter = Filter {
        tags: texts("tags"),
        without: texts("without"),
        tested_only: options["testedOnly"] == true,
    };
    let tree = shop.collection.tree().unwrap();
    let data = options["data"].as_str();
    let rows = data.map(|name| read_data(&shared::folder().join(name)).unwrap());
    Plan {
        items: items(shop, &tree, &roots, options["deep"] != false, &filter)
            .unwrap()
            .0,
        name: tree.name,
        rows: rows.unwrap_or_default(),
        iterations: number("iterations"),
        delay: Duration::ZERO,
        bail: options["bail"] == true,
        lanes: number("lanes"),
    }
}

/// Le corpus que la commande et l'application jouent aussi : ici, le moteur seul.
#[tokio::test]
async fn the_shared_corpus_plays_as_expected() {
    let address = shared::serve();
    for scenario in shared::read("scenarios.json").as_array().unwrap() {
        let dir = tempfile::tempdir().unwrap();
        shared::install(dir.path(), &address);
        let collection = crate::store::Collection::open(dir.path()).unwrap();
        let shop = Shop {
            dir,
            collection,
            drafts: Default::default(),
        };
        let options = &scenario["options"];
        let plan = corpus_plan(&shop, options);
        let (client, _folder) = client();
        let sender = Sender {
            environment: Some(RelPath::new("environments/Essai.yml").unwrap()),
            fail: options["failOnStatus"] == true,
            shop,
            client,
            defaults: defaults(""),
        };
        let report = play(&plan, &sender, std::future::pending()).await;
        let written = report::json(&report).unwrap();
        let reduced = shared::reduced(&serde_json::from_str(&written).unwrap());
        assert_eq!(reduced, scenario["expected"], "{}", scenario["name"]);
    }
}
