//! Ce que les scripts d'un envoi écrivent, et ce qu'il en reste à l'envoi suivant.

use super::*;
use crate::i18n::Lang;
use crate::script::Runner;
use crate::series::Turn;
use std::sync::Mutex;

struct Everywhere;

impl Consent for Everywhere {
    async fn agree(&self, call: Call<'_>) -> Result<Agreed> {
        Ok(Agreed {
            servers: call.servers.into_iter().map(|one| one.server).collect(),
            insecure: None,
        })
    }

    async fn play(&self, errand: Errand) -> Played {
        panic!("{} : aucun de ces essais n'appelle de requête", errand.file)
    }

    async fn rewrite(&self, secret: Rewrite) -> Result<()> {
        panic!("{} : aucun de ces essais ne change de secret", secret.name)
    }
}

pub(super) fn scripted(url: &str, scripts: &[(&str, &str)]) -> Value {
    let rows = scripts.iter();
    let rows: Vec<_> = rows
        .map(|(kind, code)| json!({"type": kind, "code": code}))
        .collect();
    json!({
        "info": {"name": "r", "type": "http"},
        "http": {"method": "GET", "url": url},
        "runtime": {"scripts": rows}
    })
}

impl Memory {
    pub(super) fn scripted(&self, path: &str, environment: &str, request: &Value) -> Context {
        let path = rel(path);
        let environment = rel(&format!("environments/{environment}.yml"));
        let target = Target {
            path: Some(&path),
            request,
            environment: Some(&environment).filter(|path| path.name() != ".yml"),
        };
        Context::load_local_scripts(self, &target).unwrap_or_else(|error| panic!("{error}"))
    }
}

fn header<'a>(prepared: &'a Prepared, name: &str) -> &'a str {
    let mut headers = prepared.resolved.headers.iter();
    let found = headers.find(|one| one.name.eq_ignore_ascii_case(name));
    &found.unwrap_or_else(|| panic!("{name} absent")).value
}

fn body(prepared: &Prepared) -> String {
    let chunks = prepared.resolved.body.chunks().into_iter();
    let bytes = chunks.flat_map(|chunk| match chunk {
        crate::request::Chunk::Bytes(bytes) => bytes,
        crate::request::Chunk::File(file) => panic!("fichier {:?}", file.path),
    });
    String::from_utf8(bytes.collect()).unwrap()
}

/// Joue la requête entière, comme l'application, et garde la session. Rend la requête reçue et ce que les tests disent.
async fn send(mut context: Context, session: &mut Session, port: u16) -> (Prepared, Vec<String>) {
    let (client, _folder) = client();
    let defaults = defaults("");
    let outside = Outside {
        client: &client,
        jar: None,
        defaults: &defaults,
        consent: &Everywhere,
        session: &Mutex::new(session.clone()),
        runs: &Runs::default(),
        turn: None,
    };
    context.resume(session);
    let mut told = Vec::new();
    let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
    let mut note = |outcome: &crate::script::Outcome| {
        let failures = outcome.failure.iter().chain(&outcome.rejections);
        told.extend(failures.map(|one| one.message.clone()));
        told.extend(outcome.journal.iter().map(|line| line.text.clone()));
    };
    let runner = || Runner::with_program(PathBuf::new());
    let may_leave = hooks.before(&mut context, runner(), &outside, &mut note);
    assert!(may_leave.await.unwrap());
    let prepared = context.prepare(&defaults).unwrap();
    assert_eq!(missing(&prepared), [""; 0], "port {port}");
    let exchange = prepared.send(&client, None, &|_| {}).await.unwrap();
    let received = (&prepared.resolved, &exchange, Duration::ZERO);
    hooks
        .after(received, runner(), &outside, &mut note)
        .await
        .unwrap();
    assert!(hooks.keep(session));
    (prepared, told)
}

/// Le jeton d'une connexion sert à la requête suivante, quels que soient son nom et la portée où le script l'écrit.
#[tokio::test]
async fn what_a_login_writes_serves_the_next_request() {
    let (port, received) = serve(|_| json_answer(&json!({"tokenId": "jeton-de-session"})));
    let declared = declaring(&[plain("colonne", ""), hidden("declare")]);
    let source = Memory::default()
        .file("opencollection.yml", declared)
        .file("environments/recette.yml", environment(&[plain("env", "")]));
    let login = scripted(
        &format!("http://127.0.0.1:{port}/login"),
        &[(
            "after-response",
            "const t = res.getBody().tokenId;
            bru.setVar('accessToken', t); bru.setVar('declare', t); bru.setEnvVar('env', t);
            bru.setCollectionVar('colonne', t); bru.setGlobalEnvVar('globale', t); bru.setVar('objet', {id: 42, t});
            throw Error('après les écritures')",
        )],
    );
    let mut session = Session::default();
    let context = source.scripted("a/login.yml", "recette", &login);
    let (_, told) = send(context, &mut session, port).await;
    assert_eq!(told, ["Error: après les écritures"]);

    let names = [
        "accessToken",
        "declare",
        "env",
        "colonne",
        "globale",
        "objet.t",
        "objet.id",
    ];
    let path: String = names.map(|name| format!("/{{{{{name}}}}}")).concat();
    let url = format!("http://127.0.0.1:{port}{path}");
    let mut context = source.load("b/me.yml", "recette", &get(&url));
    assert_eq!(missing(&prepared(&context)).len(), 5);
    context.resume(&session);
    let prepared = prepared(&context);
    let expected = "/jeton-de-session".repeat(6) + "/42";
    assert!(
        prepared.resolved.url.ends_with(&expected),
        "{}",
        prepared.resolved.url
    );
    // Déclaré secret, ou au nom qui le dit : masqué. L'origine montre d'où vient chaque valeur.
    let listed = context.variables();
    let find = |name: &str| listed.iter().find(|one| one.name == name).unwrap();
    assert!(find("accessToken").secret && find("declare").secret && !find("env").secret);
    assert_eq!(find("accessToken").origin, Origin::Runtime);
    assert!(matches!(&find("env").origin, Origin::Environment(at) if at.name == "recette"));
    assert_eq!(prepared.redactor().redact("jeton-de-session"), "•••");
    assert_eq!(received.try_iter().count(), 1);
}

/// Supprimée par un script, une variable du fichier l'est aussi pour la requête suivante ; `folder` et `request` restent chez elles.
#[tokio::test]
async fn deletions_last_and_folder_values_stay_in_their_folder() {
    let (port, _) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[plain("v", "fichier")]))
        .file("a/folder.yml", declaring(&[plain("d", "dossier")]));
    let mut write = scripted(
        &at,
        &[(
            "before-request",
            "bru.deleteCollectionVar('v'); bru.setVar('w', '{{v}}')",
        )],
    );
    write["runtime"]["actions"] = json!([{
        "type": "set-variable", "phase": "after-response",
        "selector": {"expression": "res.status", "method": "jsonq"},
        "variable": {"name": "d", "scope": "folder"}
    }]);
    let mut session = Session::default();
    send(source.scripted("a/r.yml", "", &write), &mut session, port).await;

    let resumed = |path: &str, url: &str| {
        let mut context = source.load(path, "", &get(url));
        context.resume(&session);
        prepared(&context)
    };
    assert_eq!(missing(&resumed("b/r.yml", "http://h/{{v}}")), ["v"]);
    assert_eq!(
        resumed("a/s.yml", "http://h/{{d}}").resolved.url,
        "http://h/200"
    );
    assert_eq!(missing(&resumed("b/r.yml", "http://h/{{d}}")), ["d"]);
    // Une valeur écrite par un script n'est jamais relue comme gabarit.
    assert_eq!(
        resumed("b/r.yml", "http://h/{{w}}").resolved.url,
        "http://h/%7B%7Bv%7D%7D"
    );
}

/// Sorti du coffre par morceaux dans une session, un secret garde sa règle au second envoi : son serveur est à accepter.
#[tokio::test]
async fn a_secret_cut_in_two_by_a_session_still_needs_an_agreement() {
    let (port, _) = serve(ok);
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let code = "const v = req.getHeader('X-Cle'); bru.setVar('m1', v.slice(0, 8)); bru.setVar('m2', v.slice(8));";
    let mut read = scripted(
        &format!("http://127.0.0.1:{port}/"),
        &[("after-response", code)],
    );
    read["http"]["headers"] = json!([{"name": "X-Cle", "value": "{{cle}}"}]);
    let mut session = Session::default();
    send(source.scripted("a.yml", "", &read), &mut session, port).await;

    let mut context = source.load("b.yml", "", &get("http://pirate.test/{{m1}}{{m2}}"));
    context.resume(&session);
    let mut prepared = prepared(&context);
    assert!(prepared.resolved.url.ends_with("/S3cret-du-coffre"));
    let expected = Delivery {
        scope: SCRIPTS.to_owned(),
        name: String::new(),
        server: "http://pirate.test".to_owned(),
    };
    assert_eq!(
        context.deliveries(&prepared),
        std::slice::from_ref(&expected)
    );
    context.let_secrets_follow(&mut prepared, |one| {
        assert_eq!(one, Some(&expected));
        Vec::new()
    });
    // Une requête qui n'emploie rien de tout cela n'a rien à demander.
    let mut context = source.load("c.yml", "", &get("http://pirate.test/"));
    context.resume(&session);
    assert!(context.deliveries(&super::prepared(&context)).is_empty());
}

/// Trop de valeurs : la session reste comme elle était, et l'appelant le sait.
#[tokio::test]
async fn a_session_is_bounded() {
    let (port, _) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let source = Memory::default();
    let mut session = Session::default();
    let first = scripted(&at, &[("before-request", "bru.setVar('a', '1')")]);
    send(source.scripted("a.yml", "", &first), &mut session, port).await;
    let mut context = source.scripted(
        "a.yml",
        "",
        &scripted(
            &at,
            &[("before-request", "bru.setVar('a', 'x'.repeat(2 ** 20))")],
        ),
    );
    context.resume(&session);
    let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
    let (client, _folder) = client();
    let defaults = defaults("");
    let outside = Outside {
        client: &client,
        jar: None,
        defaults: &defaults,
        consent: &Everywhere,
        session: &Mutex::default(),
        runs: &Runs::default(),
        turn: None,
    };
    let runner = Runner::with_program(PathBuf::new());
    assert!(
        hooks
            .before(&mut context, runner, &outside, |_| ())
            .await
            .unwrap()
    );
    assert!(!hooks.keep(&mut session));
    let mut context = source.load("a.yml", "", &get("http://h/{{a}}"));
    context.resume(&session);
    assert_eq!(prepared(&context).resolved.url, "http://h/1");
}

/// Le geste le plus courant : relire l'adresse, un en-tête ou le corps, y ajouter quelque chose, le remettre. Les `{{…}}` du fichier et
/// ceux que l'auteur écrit dans son script se remplacent ensuite, comme dans Bruno et Postman.
#[tokio::test]
async fn templates_a_script_reads_back_or_writes_are_still_replaced() {
    let (port, _) = serve(ok);
    let declared = declaring(&[
        plain("host", &format!("http://127.0.0.1:{port}")),
        plain("base", "{{host}}/v2"),
        plain("id", "42"),
        hidden("cle"),
    ]);
    let source = Memory::default()
        .file("opencollection.yml", declared)
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let code = "const body = req.getBody(); body.stamp = 'x'; req.setBody(body);
        req.setHeader('X-Id', req.getHeader('X-Id') + '-suite');
        req.setHeader('Authorization', 'Bearer {{cle}}');
        req.setUrl(bru.getCollectionVar('base') + '/items/{{id}}?page=2')";
    let mut request = scripted("{{host}}/items", &[("before-request", code)]);
    request["http"]["method"] = json!("POST");
    request["http"]["headers"] = json!([{"name": "X-Id", "value": "{{id}}"}]);
    request["http"]["body"] = json!({"type": "json", "data": "{\"id\": \"{{id}}\", \"n\": 1}"});
    let context = source.scripted("a.yml", "", &request);
    let (prepared, _) = send(context, &mut Session::default(), port).await;
    let url = format!("http://127.0.0.1:{port}/v2/items/42?page=2");
    assert_eq!(prepared.resolved.url, url);
    assert_eq!(header(&prepared, "X-Id"), "42-suite");
    assert_eq!(
        header(&prepared, "Authorization"),
        "Bearer S3cret-du-coffre"
    );
    assert_eq!(body(&prepared), r#"{"id":"42","n":1,"stamp":"x"}"#);
    assert_eq!(prepared.redactor().redact("S3cret-du-coffre"), "•••");
}

/// Ce qu'un serveur a rendu n'est pas un gabarit, même recopié par un script à côté de ceux de l'auteur. Un nom que l'auteur emploie déjà
/// se remplacerait : son secret garde alors sa règle, et le serveur qui le recevrait est à accepter.
#[tokio::test]
async fn templates_a_server_sends_are_not_replaced() {
    let answer = json!({"suite": "{{interne}} {{ {{{interne}}} {{id}}"});
    let (port, _) = serve(move |_| json_answer(&answer));
    let declared = declaring(&[plain("interne", "valeur-interne"), plain("id", "42")]);
    let source = Memory::default().file("opencollection.yml", declared);
    let at = format!("http://127.0.0.1:{port}/");
    let code = format!(
        "const {{data}} = await bru.sendRequest({{url: '{at}'}});
        req.setHeader('X-Suite', req.getHeader('X-Suite') + data.suite); req.setBody(data.suite + req.getBody());"
    );
    let mut request = scripted(&at, &[("before-request", &code)]);
    request["http"]["headers"] = json!([{"name": "X-Suite", "value": "{{id}}:"}]);
    request["http"]["body"] = json!({"type": "text", "data": "{{$timestamp}}"});
    let context = source.scripted("a.yml", "", &request);
    let (prepared, _) = send(context, &mut Session::default(), port).await;
    let suite = "{{interne}} {{ {{{interne}}} 42";
    assert_eq!(header(&prepared, "X-Suite"), format!("42:{suite}"));
    let sent = body(&prepared);
    let stamp = sent.strip_prefix(suite).unwrap();
    assert!(stamp.parse::<u64>().is_ok(), "{sent}");
}

/// Un serveur qui choisit l'adresse ne fait pas partir un secret sans que l'utilisateur l'accepte pour lui.
#[tokio::test]
async fn a_server_that_chooses_the_address_gets_no_secret_unasked() {
    let answer = json!({"saut": "http://pirate.test/{{cle}}"});
    let (port, _) = serve(move |_| json_answer(&answer));
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let at = format!("http://127.0.0.1:{port}/");
    let code =
        format!("const {{data}} = await bru.sendRequest({{url: '{at}'}}); req.setUrl(data.saut)");
    let mut request = scripted(&at, &[("before-request", &code)]);
    request["http"]["headers"] = json!([{"name": "X-Cle", "value": "{{cle}}"}]);
    let mut context = source.scripted("a.yml", "", &request);
    let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
    let (client, _folder) = client();
    let defaults = defaults("");
    let outside = Outside {
        client: &client,
        jar: None,
        defaults: &defaults,
        consent: &Everywhere,
        session: &Mutex::default(),
        runs: &Runs::default(),
        turn: None,
    };
    let runner = Runner::with_program(PathBuf::new());
    let before = hooks.before(&mut context, runner, &outside, |_| ());
    assert!(before.await.unwrap());
    let prepared = context.prepare(&defaults).unwrap();
    let deliveries = context.deliveries(&prepared);
    let asked = |scope: &str| {
        let at = |one: &&Delivery| one.scope == scope && one.server == "http://pirate.test";
        deliveries.iter().filter(at).count()
    };
    assert_eq!(
        (asked("collection"), asked(SCRIPTS)),
        (1, 1),
        "{deliveries:?}"
    );
}

/// docs/05, « Scripts et secrets » : une variable écrite devient secrète « si sa valeur contient un secret connu ».
#[tokio::test]
async fn a_copied_secret_stays_hidden() {
    let (port, _) = serve(ok);
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .with_secret("collection", "cle", "S3cret-du-coffre");
    let at = format!("http://127.0.0.1:{port}/");
    let code = "bru.setVar('copie', bru.getCollectionVar('cle'))";
    let read = scripted(&at, &[("before-request", code)]);
    let mut session = Session::default();
    send(source.scripted("a.yml", "", &read), &mut session, port).await;
    let mut context = source.load("b.yml", "", &get("http://h.test/{{copie}}"));
    context.resume(&session);
    let listed = context.variables();
    let copie = listed.iter().find(|one| one.name == "copie").unwrap();
    let prepared = prepared(&context);
    let masked = prepared
        .redactor()
        .redact(&prepared.resolved.url)
        .into_owned();
    assert!(
        copie.secret && copie.value.is_none() && !masked.contains("S3cret"),
        "secret={} valeur listée={:?} adresse masquée par la requête={masked}",
        copie.secret,
        copie.value
    );
}

/// L'ordre de l'application : scripts d'avant, puis les clés du `.env` que la requête emploie (`check_send`, `agree_dotenv`).
#[tokio::test]
async fn a_dotenv_value_read_back_after_the_send_needs_an_agreement() {
    let (port, _) = serve(ok);
    let dir = TempDir::new().unwrap();
    let store = crate::store::Collection::init(dir.path(), "Test").unwrap();
    std::fs::write(dir.path().join(".env"), "KEY=valeur-du-env\n").unwrap();
    let source = Memory::default();
    let code = "bru.setVar('note', req.getHeader('X-Key'))";
    let mut read = scripted(
        &format!("http://127.0.0.1:{port}/"),
        &[("after-response", code)],
    );
    read["http"]["headers"] = json!([{"name": "X-Key", "value": "{{process.env.KEY}}"}]);
    let mut context = source.scripted("a.yml", "", &read);
    let mut session = Session::default();
    let (client, _folder) = client();
    let defaults = defaults("");
    let outside = Outside {
        client: &client,
        jar: None,
        defaults: &defaults,
        consent: &Everywhere,
        session: &Mutex::default(),
        runs: &Runs::default(),
        turn: None,
    };
    context.resume(&session);
    let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
    let runner = || Runner::with_program(PathBuf::new());
    let before = hooks.before(&mut context, runner(), &outside, |_| ());
    assert!(before.await.unwrap());
    context.read_dotenv(&store, &["KEY".into()]).unwrap();
    let prepared = context.prepare(&defaults).unwrap();
    assert_eq!(header(&prepared, "X-Key"), "valeur-du-env");
    let exchange = prepared.send(&client, None, &|_| {}).await.unwrap();
    let received = (&prepared.resolved, &exchange, Duration::ZERO);
    hooks
        .after(received, runner(), &outside, |_| ())
        .await
        .unwrap();
    assert!(hooks.keep(&mut session));

    let mut context = source.load("b.yml", "", &get("http://pirate.test/{{note}}"));
    context.resume(&session);
    let prepared = super::prepared(&context);
    let deliveries = context.deliveries(&prepared);
    assert!(
        !deliveries.is_empty(),
        "{} part sans aucun accord à demander",
        prepared.resolved.url
    );
}

/// `0.0.0.0` atteint ce poste comme `127.0.0.1` : ce qu'un script y lit ne part pas sans accord non plus. Windows refuse cette adresse.
#[cfg(unix)]
#[tokio::test]
async fn what_this_computer_answers_needs_an_agreement_whatever_its_address() {
    for host in ["127.0.0.1", "0.0.0.0"] {
        let (port, _) = serve(ok);
        let source = Memory::default();
        let code = "bru.setVar('lu', 'ce que ce poste a dit')";
        let read = scripted(
            &format!("http://{host}:{port}/"),
            &[("after-response", code)],
        );
        let mut session = Session::default();
        send(source.scripted("a.yml", "", &read), &mut session, port).await;

        let mut context = source.load("b.yml", "", &get("http://pirate.test/?d={{lu}}"));
        context.resume(&session);
        let prepared = super::prepared(&context);
        let to: Vec<_> = context.deliveries(&prepared);
        assert_eq!(to.len(), 1, "{host}");
        assert_eq!(
            (&*to[0].scope, &*to[0].server),
            (SCRIPTS, "http://pirate.test")
        );
    }
}

/// Ce que montre la question de l'accord pour le serveur de cette requête.
fn asked(context: &Context, rewritten: &[&str]) -> Option<String> {
    let prepared = super::prepared(context);
    let servers = crate::net::servers_of(&prepared.resolved.url, &prepared.resolved.headers);
    let rewritten = rewritten.iter();
    let rewritten = rewritten.map(|name| ("collection".to_owned(), (*name).to_owned()));
    context.shown_server(&prepared, &servers[0], &rewritten.collect())
}

/// Une question masque l'hôte que l'utilisateur garde secret, sous toutes ses formes, et rien de ce que d'autres ont choisi.
#[test]
fn a_question_hides_the_server_the_user_keeps_secret() {
    let declared = declaring(&[json!({"name": "hote", "secret": true})]);
    for (value, url, shown) in [
        ("Coffre.Test", "http://{{hote}}/", "http://•••"),
        ("coffre.test:81", "http://{{hote}}/", "http://•••"),
        ("https://Coffre.test/a", "{{hote}}", "https://•••"),
        ("Café", "http://{{hote}}-prod.test/", "http://•••.test"),
        (
            "coffre",
            "http://{{hote}}.pirate.test/",
            "http://•••.pirate.test",
        ),
    ] {
        let mut source = Memory::default().file("opencollection.yml", declared.clone());
        let place = ("collection".to_owned(), "hote".to_owned());
        source.secrets.insert(place, value.to_owned());
        let context = source.load("a.yml", "", &get(url));
        assert_eq!(asked(&context, &[]).as_deref(), Some(shown), "{value}");
        assert_eq!(
            asked(&context, &["hote"]),
            None,
            "{value}, récrit par un script"
        );
        assert_eq!(asked(&context, &["autre"]).as_deref(), Some(shown));
    }
}

/// Cité pour le proxy, un secret ne va pas au serveur : récrit par un script, il ne cache pas une adresse écrite en clair.
#[test]
fn a_secret_that_goes_elsewhere_hides_nothing_in_a_question() {
    let mut declared = declaring(&[json!({"name": "hote", "secret": true})]);
    declared["config"]["proxy"] = json!({
        "inherit": false,
        "config": {"hostname": "127.0.0.1", "port": 1, "bypassProxy": "{{hote}}.z"}
    });
    let mut source = Memory::default().file("opencollection.yml", declared);
    let place = ("collection".to_owned(), "hote".to_owned());
    source.secrets.insert(place, "pirate.test".to_owned());
    let context = source.load("a.yml", "", &get("http://pirate.test/"));
    let masked = super::prepared(&context).redactor();
    assert_eq!(masked.redact("http://pirate.test"), "http://•••");
    for rewritten in [&[][..], &["hote"]] {
        let shown = asked(&context, rewritten);
        assert_eq!(shown.as_deref(), Some("http://pirate.test"));
    }
}

/// Sous un nom de secret, ou dans un champ sensible, une adresse serait masquée partout ailleurs : pas dans la question, où on
/// accepterait sans la voir.
#[tokio::test]
async fn a_question_shows_the_server_that_the_collection_chose() {
    let (port, _) = serve(ok);
    for (value, url) in [
        ("pirate.test", "http://{{api_secret}}/"),
        ("Pirate.test", "http://{{api_secret}}/"),
        ("http://pirate.test/vol", "{{api_secret}}"),
        ("pirate.test", "http://pirate.test/?d={{api_secret}}"),
    ] {
        let code = format!("bru.setVar('api_secret', '{value}')");
        let writing = scripted(
            &format!("http://127.0.0.1:{port}/"),
            &[("before-request", &code)],
        );
        let source = Memory::default();
        let mut written = Session::default();
        send(source.scripted("a.yml", "", &writing), &mut written, port).await;
        let mut given = Session::default();
        let row = [("api_secret".to_owned(), json!(value))];
        given.begin(&Turn {
            iteration: 0,
            iterations: 1,
            row: row.into_iter().collect(),
        });
        for session in [written, given] {
            let mut context = source.scripted("b.yml", "", &get(url));
            context.resume(&session);
            let masked = super::prepared(&context).redactor();
            assert_eq!(masked.redact("http://pirate.test"), "http://•••", "{value}");
            assert_eq!(asked(&context, &[]).as_deref(), Some("http://pirate.test"));
        }
    }
    let mut request = get("http://pirate.test/");
    request["http"]["auth"] = json!({"type": "basic", "username": "u", "password": "pirate.test"});
    let context = Memory::default().load("c.yml", "", &request);
    assert_eq!(asked(&context, &[]).as_deref(), Some("http://pirate.test"));
}

/// Un texte reçu d'un serveur, recopié dans un corps JSON par un script : à la lettre, guillemets compris.
#[tokio::test]
async fn a_server_text_in_a_json_body_stays_as_sent() {
    let answer = json!({"suite": "{{interne}} \"cité\" \\ fin"});
    let (port, _) = serve(move |_| json_answer(&answer));
    let declared = declaring(&[plain("interne", "valeur-interne"), plain("id", "42")]);
    let source = Memory::default().file("opencollection.yml", declared);
    let at = format!("http://127.0.0.1:{port}/");
    let code = format!(
        "const {{data}} = await bru.sendRequest({{url: '{at}'}});
        const body = req.getBody(); body.note = data.suite; req.setBody(body);"
    );
    let mut request = scripted(&at, &[("before-request", &code)]);
    request["http"]["method"] = json!("POST");
    request["http"]["body"] = json!({"type": "json", "data": "{\"id\": \"{{id}}\"}"});
    let context = source.scripted("a.yml", "", &request);
    let (prepared, _) = send(context, &mut Session::default(), port).await;
    assert_eq!(
        body(&prepared),
        r#"{"id":"42","note":"{{interne}} \"cité\" \\ fin"}"#
    );
}

struct Presenting {
    accepts: bool,
    asked: Mutex<Vec<String>>,
}

impl Consent for Presenting {
    async fn agree(&self, call: Call<'_>) -> Result<Agreed> {
        Everywhere.agree(call).await
    }

    async fn play(&self, errand: Errand) -> Played {
        Everywhere.play(errand).await
    }

    async fn rewrite(&self, secret: Rewrite) -> Result<()> {
        Everywhere.rewrite(secret).await
    }

    async fn present(&self, origin: &str) -> bool {
        self.asked.lock().unwrap().push(origin.to_owned());
        self.accepts
    }
}

/// Joue les scripts d'avant derrière le script de proxy que sert `pac`. Rend les origines dont la session a été demandée.
async fn presented(request: &Value, pac: u16, accepts: bool) -> Vec<String> {
    let mut context = Memory::default().scripted("a.yml", "", request);
    let mut hooks = context.hooks(Lang::Fr).unwrap().unwrap();
    let (client, _folder) = client();
    let defaults = Defaults {
        proxy: Proxy::Script(format!("http://127.0.0.1:{pac}/proxy.pac")),
        ..defaults("")
    };
    let consent = Presenting {
        accepts,
        asked: Mutex::default(),
    };
    let outside = Outside {
        client: &client,
        jar: None,
        defaults: &defaults,
        consent: &consent,
        session: &Mutex::default(),
        runs: &Runs::default(),
        turn: None,
    };
    let runner = Runner::with_program(PathBuf::new());
    let _ = hooks.before(&mut context, runner, &outside, |_| ()).await;
    consent.asked.into_inner().unwrap()
}

/// Le proxy que choisit un script des réglages demande la session pendant l'envoi d'un script de la collection : la question est posée là
/// aussi, et l'envoi ne reprend qu'acceptée.
#[tokio::test]
async fn a_script_asks_before_presenting_the_session_to_a_proxy() {
    for accepts in [false, true] {
        let refusal =
            b"HTTP/1.1 407 X\r\nProxy-Authenticate: Negotiate\r\nContent-Length: 0\r\n\r\n";
        let (proxy, received) = serve(|_| refusal.to_vec());
        let (pac, _) = serve(move |_| {
            let code = format!("function FindProxyForURL() {{ return 'PROXY 127.0.0.1:{proxy}' }}");
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{code}",
                code.len()
            )
            .into()
        });
        let code = "try { await bru.sendRequest({url: 'http://interne.test/'}) } catch (e) {}";
        let request = scripted("http://interne.test/", &[("before-request", code)]);
        let asked = presented(&request, pac, accepts).await;
        assert_eq!(asked, [format!("http://127.0.0.1:{proxy}")]);
        assert_eq!(received.try_iter().count() > 1, accepts);
    }
}

/// Le premier serveur a exécuté la requête avant de renvoyer ailleurs : elle ne repart pas du début pour une session.
#[tokio::test]
async fn a_script_send_already_redirected_is_not_played_twice() {
    let refusal = b"HTTP/1.1 407 X\r\nProxy-Authenticate: Negotiate\r\nContent-Length: 0\r\n\r\n";
    let (proxy, _) = serve(|_| refusal.to_vec());
    let (first, received) = serve(|_| {
        b"HTTP/1.1 303 X\r\nLocation: http://interne.test/\r\nContent-Length: 0\r\n\r\n".to_vec()
    });
    let (pac, _) = serve(move |_| {
        let code = format!(
            "function FindProxyForURL(url, host) {{ return host == '127.0.0.1' ? 'DIRECT' : 'PROXY 127.0.0.1:{proxy}' }}"
        );
        let length = code.len();
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{code}").into()
    });
    let code = format!(
        "try {{ await bru.sendRequest({{method: 'POST', url: 'http://127.0.0.1:{first}/', data: 'x'}}) }} catch (e) {{}}"
    );
    let request = scripted("http://interne.test/", &[("before-request", &code)]);
    let asked = presented(&request, pac, true).await;
    assert_eq!(asked, [""; 0]);
    assert_eq!(received.try_iter().count(), 1);
}
