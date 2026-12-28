//! `bru`, `req`, `res`, `test` et `console`, comparés à Bruno 4.4.0 quand un cas le dit. Ses scripts d'exemple sont rejoués dans
//! `cli/tests/script/examples`.

use super::*;
use crate::model::ValueType;
use serde_json::json;

fn variable(scope: Scope, name: &str, value: Content) -> Variable {
    let name = name.to_owned();
    Variable { scope, name, value }
}

fn template(text: &str) -> Content {
    Content::Template(text.to_owned(), None)
}

fn typed(kind: ValueType, text: &str) -> Content {
    Content::Template(text.to_owned(), Some(kind))
}

/// Une variable de chaque sorte, dans plusieurs portées.
fn variables() -> Vec<Variable> {
    let secret = |text| Content::Secret(Secret::new(text), None);
    vec![
        variable(Scope::Collection, "hôte", template("col")),
        variable(Scope::Collection, "nom", template("collection")),
        variable(
            Scope::Environment,
            "base",
            template("http://{{hôte}}/{{nom}}"),
        ),
        variable(Scope::Environment, "nombre", typed(ValueType::Number, "7")),
        variable(Scope::Environment, "oui", typed(ValueType::Boolean, "true")),
        variable(
            Scope::Environment,
            "objet",
            typed(ValueType::Object, r#"{"a":1,"b":"{{nom}}"}"#),
        ),
        variable(Scope::Environment, "jeton", secret("s3cr3t{{nom}}")),
        variable(Scope::Environment, "vide", Content::Missing),
        variable(Scope::Folder, "nom", template("dossier")),
        variable(Scope::Folder, "nom", template("sous-dossier")),
        variable(Scope::Request, "seul", template("requête")),
        variable(Scope::Runtime, "reçu", Content::Literal(json!("{{nom}}"))),
    ]
}

#[tokio::test]
async fn a_variable_is_read_in_its_scope_with_its_type() {
    let code = "const show = (...values) => console.log(JSON.stringify(values));
        show(bru.getEnvVar('base'), bru.getEnvVar('nombre'), bru.getEnvVar('oui'), bru.getEnvVar('objet'));
        show(bru.getFolderVar('nom'), bru.getCollectionVar('nom'), bru.getRequestVar('seul'), bru.getEnvVar('nom'));
        show(bru.getVar('reçu'), bru.interpolate('{{reçu}} {{nom}} {{objet.a}} {{rien}}'));
        show(typeof bru.getEnvVar('vide'), bru.hasEnvVar('vide'), bru.hasEnvVar('rien'), bru.getEnvVar('jeton').length);
        show(bru.interpolate({ a: '{{nom}}', n: 1 }), bru.interpolate(5), Object.keys(bru.getAllEnvVars()));";
    let job = Job {
        variables: variables(),
        ..job(code)
    };
    assert_eq!(
        shown(&job).await,
        [
            r#"["http://col/sous-dossier",7,true,{"a":1,"b":"sous-dossier"}]"#,
            r#"["sous-dossier","collection","requête",null]"#,
            r#"["{{nom}}","{{nom}} sous-dossier 1 {{rien}}"]"#,
            r#"["undefined",true,false,13]"#,
            r#"[{"a":"sous-dossier","n":1},5,["base","nombre","oui","objet","jeton"]]"#,
        ]
        .join("\n")
    );
}

/// D-SAFE-03. Bruno, lui, relit ce que le script a écrit.
#[tokio::test]
async fn what_a_script_writes_is_literal_and_only_changes_come_back() {
    let code = "bru.setVar('lit', '{{nom}}'); bru.setVar('o', { a: [1, null] }); bru.setVar('u');
        bru.setEnvVar('nombre', 7); bru.setEnvVar('base', 'http://{{hôte}}/{{nom}}');
        bru.setEnvVar('jeton', 'neuf'); bru.deleteEnvVar('oui'); bru.deleteEnvVar('rien');
        bru.setCollectionVar('nom', 'x'); bru.setGlobalEnvVar('g', false); bru.deleteAllCollectionVars();
        console.log(bru.getVar('lit'), bru.interpolate('{{lit}} {{base}}'), bru.hasVar('u'), JSON.stringify(bru.getAllVars()));
        console.log(bru.getEnvVar('jeton'));";
    let job = Job {
        variables: variables(),
        ..job(code)
    };
    let outcome = Inside::new().await.run(&job, &Nobody).await;
    // Une variable supprimée ne vaut plus rien ; un secret écrit par le script est masqué comme celui qu'il remplace.
    assert_eq!(
        journal(&outcome),
        "{{nom}} {{nom}} http://{{hôte}}/sous-dossier true {\"reçu\":\"{{nom}}\",\"lit\":\"{{nom}}\",\"o\":{\"a\":[1,null]},\"u\":null}\n•••"
    );
    let changes = outcome.variables.iter();
    let changes = changes.map(|one| (one.scope, &*one.name, one.value.clone(), one.secret));
    let expected = [
        (Scope::Runtime, "lit", Some(json!("{{nom}}")), false),
        (Scope::Runtime, "o", Some(json!({ "a": [1, null] })), false),
        (Scope::Runtime, "u", Some(json!(null)), false),
        (Scope::Environment, "jeton", Some(json!("neuf")), true),
        (Scope::Environment, "oui", None, false),
        (Scope::Collection, "hôte", None, false),
        (Scope::Collection, "nom", None, false),
        (Scope::Global, "g", Some(json!(false)), false),
    ];
    assert_eq!(changes.collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn a_name_bruno_refuses_is_refused() {
    let code = "for (const name of ['a b', '', undefined, 'é', 'a-_.9']) {
          try { bru.setVar(name, 1); console.log('oui'); } catch (e) { console.log(e.message.slice(0, 6)); }
        }";
    assert_eq!(
        shown(&job(code)).await,
        "« a b \n«  » :\n«  » :\n« é » \noui"
    );
}

/// Comme dans une requête, le texte n'est du JSON qu'une fois substitué ; déjà lisible, chacun de ses textes l'est à part.
#[tokio::test]
async fn an_object_keeps_its_shape_whatever_its_variables_contain() {
    let job = Job {
        variables: vec![
            variable(Scope::Global, "nom", template("a\"b")),
            variable(Scope::Global, "id", typed(ValueType::Number, "5")),
            variable(Scope::Environment, "lu", typed(ValueType::Object, r#"{"l":["{{nom}}"],"n":1.5}"#)),
            variable(Scope::Environment, "nu", typed(ValueType::Object, r#"{"id": {{id}}}"#)),
            variable(Scope::Environment, "mal", typed(ValueType::Object, "{{nom}}")),
            variable(Scope::Environment, "boucle", template("{{boucle}}")),
        ],
        ..job("console.log(JSON.stringify(['lu', 'nu', 'mal'].map((name) => bru.getEnvVar(name))));
            try { bru.getEnvVar('boucle') } catch (e) { console.log(e.message.includes('boucle')) }")
    };
    let expected = r#"[{"l":["a\"b"],"n":1.5},{"id":5},"a\"b"]"#;
    assert_eq!(shown(&job).await, format!("{expected}\ntrue"));
}

fn request() -> Request {
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    Request {
        name: "Créer".to_owned(),
        method: "POST".to_owned(),
        url: "https://moi:mdp@{{hôte}}/a/:id/b?x=1&y={{z}}#f".to_owned(),
        headers: vec![
            pair("Content-Type", "application/json"),
            pair("X-Un", "{{un}}"),
        ],
        path_params: vec![pair("id", "5")],
        body: json!("{\"a\": 1}"),
        timeout: Some(4000),
        ..Request::default()
    }
}

#[tokio::test]
async fn auth_mode_follows_explicit_headers_without_confusing_missing_keys() {
    let code = "req.setHeader('undefined', 'Bearer abc')
        console.log(req.getAuthMode(), req.getHeader('absent'), req.getTags().length)
        req.setHeader('authorization', 'Basic abc')
        console.log(req.getAuthMode())
        req.deleteHeader('Authorization')
        req.setHeader('X-WSSE', 'present')
        console.log(req.getAuthMode())";
    assert_eq!(shown(&job(code)).await, "none undefined 0\nbasic\nwsse");
}

#[tokio::test]
async fn the_request_is_read_as_written() {
    let code = "const show = (...values) => console.log(JSON.stringify(values));
        show(req.getName(), req.getMethod(), req.getUrl(), req.getTimeout());
        show(req.getHost(), req.getPath(), req.getQueryString(), req.getPathParams());
        show(req.getHeaders(), req.getHeader('x-un'), req.getHeader('rien'));
        show(req.getBody(), req.getBody({ raw: true }), req.body.a, req.url === req.getUrl(), typeof res);";
    let job = Job {
        request: request(),
        ..job(code)
    };
    assert_eq!(
        shown(&job).await,
        [
            r#"["Créer","POST","https://moi:mdp@{{hôte}}/a/:id/b?x=1&y={{z}}#f",4000]"#,
            r#"["{{hôte}}","/a/5/b","x=1&y={{z}}",[{"name":"id","value":"5","type":"path"}]]"#,
            r#"[{"Content-Type":"application/json","X-Un":"{{un}}"},"{{un}}",null]"#,
            r#"[{"a":1},"{\"a\": 1}",1,true,"undefined"]"#,
        ]
        .join("\n")
    );
}

#[tokio::test]
async fn only_what_the_script_changed_in_the_request_comes_back() {
    let untouched = "req.setHeader('X-Un', req.getHeader('X-Un')); req.setUrl(req.getUrl());";
    let request = request();
    let untouched = Job {
        request: request.clone(),
        ..job(untouched)
    };
    let mut child = Inside::new().await;
    let same = child.run(&untouched, &Nobody).await.request;
    assert_eq!(
        serde_json::to_value(&same).unwrap(),
        json!({ "headers": [], "method": null, "url": null, "timeout": null, "maxRedirects": null })
    );

    let code = "req.setMethod('PUT'); req.setUrl('http://{{autre}}/'); req.setTimeout(10); req.setMaxRedirects(0);
        req.setHeader('x-un', 2); req.setHeader('X-Neuf', 'é'); req.setHeader('X-Nul', null);
        req.deleteHeaders(['content-type', 'User-Agent']); req.setBody({ b: [1] });
        console.log(JSON.stringify([req.getHeaders(), req.body, req.getTimeout()]));";
    let changed = Job {
        request,
        ..job(code)
    };
    let outcome = child.run(&changed, &Nobody).await;
    assert_eq!(
        journal(&outcome),
        r#"[{"X-Un":2,"X-Neuf":"é","X-Nul":null},{"b":[1]},10]"#
    );
    let expected = json!({
        "method": "PUT", "url": "http://{{autre}}/", "timeout": 10, "maxRedirects": 0,
        "headers": [["X-Un", "2"], ["X-Neuf", "é"], ["X-Nul", null], ["Content-Type", null], ["User-Agent", null]],
        // Sans type JSON, le corps reste ce que le script a donné ; il voyage comme un texte JSON.
        "body": "{\"b\":[1]}",
    });
    assert_eq!(serde_json::to_value(&outcome.request).unwrap(), expected);
}

/// Sans `setHeader`, ce qu'un script fait de ce qu'il a lu ne change pas ce qui part, comme chez Bruno.
#[tokio::test]
async fn the_headers_given_to_a_script_are_a_copy() {
    let code = "const all = req.getHeaders(); delete all['Content-Type']; all['X-Debug'] = '1';
        req.headers['X-Prop'] = 'p'; delete req.headers['X-Un'];
        console.log(JSON.stringify([all, req.getHeaders(), req.headers]));";
    let job = Job {
        request: request(),
        ..job(code)
    };
    let outcome = Inside::new().await.run(&job, &Nobody).await;
    let whole = r#"{"Content-Type":"application/json","X-Un":"{{un}}"}"#;
    assert_eq!(
        journal(&outcome),
        format!(r#"[{{"X-Un":"{{{{un}}}}","X-Debug":"1"}},{whole},{whole}]"#)
    );
    assert!(outcome.request.headers.is_empty());
}

#[tokio::test]
async fn a_json_body_is_written_as_text_and_no_body_is_null() {
    let mut child = Inside::new().await;
    for (code, body) in [
        ("req.setBody({ b: 'é' })", json!("{\"b\":\"é\"}")),
        ("req.setBody({ b: 1 }, { raw: true })", json!({ "b": 1 })),
        ("req.setBody('texte')", json!("texte")),
        ("req.setBody(null)", json!(null)),
        ("req.setBody()", json!(null)),
        // Un demi-caractère n'existe pas en UTF-8.
        ("req.setBody('a\\ud800b')", json!("a\u{fffd}b")),
    ] {
        let job = Job {
            request: request(),
            ..job(code)
        };
        let outcome = child.run(&job, &Nobody).await;
        journal(&outcome);
        assert_eq!(outcome.request.body, Some(body), "{code}");
    }
}

fn response(body: &str) -> Response {
    let header = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    Response {
        status: 201,
        reason: "Créé".to_owned(),
        url: "http://h/fin".to_owned(),
        headers: vec![
            header("Content-Type", "application/json"),
            header("set-cookie", "a=1"),
            header("x-d", "1"),
            header("x-d", "2"),
            header("set-cookie", "b=2"),
        ],
        body: body.to_owned(),
        body_size: 9,
        head_size: 100,
        duration: 12,
    }
}

#[tokio::test]
async fn the_response_is_read_and_its_body_can_be_replaced() {
    let code = "const show = (...values) => console.log(JSON.stringify(values));
        show(res.status, res.getStatus(), res.statusText, res.getStatusText(), res.url, res.getUrl(), res.responseTime, res.getResponseTime());
        show(res.headers, res.getHeader('X-D'), res.getHeader('rien'), res.getSize());
        show(res.body, res.getBody().id); res.setBody({ neuf: true }); show(res.body, res.getBody());";
    let with = |code, body| Job {
        response: Some(response(body)),
        ..job(code)
    };
    let mut child = Inside::new().await;
    let outcome = child.run(&with(code, "{\"id\":7}"), &Nobody).await;
    assert_eq!(
        journal(&outcome),
        [
            r#"[201,201,"Créé","Créé","http://h/fin","http://h/fin",12,12]"#,
            r#"[{"content-type":"application/json","set-cookie":["a=1","b=2"],"x-d":"1, 2"},"1, 2",null,{"header":100,"body":9,"total":109}]"#,
            r#"[{"id":7},7]"#,
            r#"[{"neuf":true},{"neuf":true}]"#,
        ]
        .join("\n")
    );
    assert_eq!(outcome.body, Some(json!({ "neuf": true })));
    let outcome = child
        .run(&with("console.log(res.body)", "pas du {json}"), &Nobody)
        .await;
    assert_eq!(journal(&outcome), "pas du {json}");
    assert_eq!(outcome.body, None);
    // « UTF-8 avec BOM » : ce caractère n'est pas du JSON.
    let outcome = child
        .run(
            &with("console.log(res.body.id)", "\u{feff}{\"id\":7}"),
            &Nobody,
        )
        .await;
    assert_eq!(journal(&outcome), "7");
}

/// Relevé avec Bruno 4.4.0. La charge d'un jeton JWT s'écrit avec `-` et `_`, sans `=`.
#[tokio::test]
async fn base64_is_decoded_like_bruno_does() {
    let written = [
        (
            "eyJzdWIiOiJ-dXNlciIsImV4cCI6MTc5OTk5OTk5OX0",
            r#"{"sub":"~user","exp":1799999999}"#,
        ),
        ("YQ==", "a"),
        ("Y Q = =", "a"),
        ("YR", "a"),
        ("YQ==Yg==", "a"),
        ("YWI=x", "ab"),
        ("Zm9v\nYmFy", "foobar"),
        ("_-_-", "ÿïþ"),
        ("a", ""),
        ("!!!", ""),
        ("", ""),
    ];
    let texts = written.map(|(text, _)| text);
    let code = format!(
        "console.log(JSON.stringify({}.map(atob)), require('atob') === atob, btoa('é'));
         for (const absent of [undefined, null, 5]) try {{ console.log(atob(absent)) }} catch (e) {{ console.log(e.name) }}",
        json!(texts)
    );
    let expected = json!(written.map(|(_, decoded)| decoded));
    assert_eq!(
        shown(&job(&code)).await,
        format!("{expected} true 6Q==\nTypeError\nTypeError\nTypeError")
    );
}

/// Le reste de la réponse sert encore.
#[tokio::test]
async fn a_body_too_large_is_refused_only_when_read() {
    let code = "console.log(res.status); try { res.body } catch (e) { console.log(e.message) }";
    // Donné quand même, ou seulement annoncé.
    let announced = Response {
        body_size: MAX_BODY as u64 + 1,
        ..response("")
    };
    for large in [response(&"x".repeat(MAX_BODY + 1)), announced] {
        let job = Job {
            response: Some(large),
            ..job(code)
        };
        assert_eq!(
            shown(&job).await,
            "201\nPlus de 16 Mio : trop grand pour un script."
        );
    }
}

#[tokio::test]
async fn tests_are_reported_in_order_with_their_failure() {
    let code = "test('bon', () => expect({ a: 1 }).to.eql({ a: 1 }).and.to.be.json);
        test('lent', async () => { await bru.sleep(5); expect(2).to.equal(3); });
        test('faux', () => assert.equal(1, 2, 'voilà'));
        test('jette', () => { throw 'texte'; });
        test('sans fonction');
        test('sans fin', () => new Promise(() => {}));
        test(undefined, () => {});";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    assert!(outcome.failure.is_none());
    let tests = outcome.tests.iter().map(|test| {
        let failure = test.failure.as_ref();
        let failure = failure.map(|failure| format!("{} {}", failure.error, failure.message));
        (&*test.name, failure)
    });
    let failed = |message: &str| Some(format!("script.exception {message}"));
    let expected = [
        ("bon", None),
        ("lent", failed("AssertionError: expected 2 to equal 3")),
        (
            "faux",
            failed("AssertionError: voilà: expected 1 to equal 2"),
        ),
        ("jette", failed("texte")),
        ("sans fonction", failed("TypeError: not a function")),
        ("sans fin", Some("script.test_unfinished ".to_owned())),
        ("undefined", None),
    ];
    assert_eq!(tests.collect::<Vec<_>>(), expected);
    // Une erreur de chai se situe comme une autre.
    let failure = outcome.tests[2].failure.as_ref().unwrap();
    assert_eq!(failure.trace[0].line, 3);
}

#[tokio::test]
async fn the_runner_keeps_data_local_and_only_skips_before_sending() {
    let code = r#"
        const { iterationData: row, iterationIndex, totalIterations } = bru.runner;
        expect(iterationIndex).to.equal(undefined);
        expect(totalIterations).to.equal(undefined);
        expect(row.stringify()).to.equal('{}');
        expect(row.has('__proto__')).to.equal(false);
        row.set('__proto__', {id: 42});
        row.get('__proto__').id = 0;
        expect(row.get().__proto__.id).to.equal(42);
        row.unset('__proto__');
        expect(row.has('__proto__')).to.equal(false);
        bru.runner.skipRequest();
        bru.runner.setNextRequest('a');
        bru.setNextRequest('b');
        bru.runner.stopExecution();
    "#;
    let mut child = Inside::new().await;
    for response in [None, Some(response("{}"))] {
        let job = Job {
            response,
            ..job(code)
        };
        let outcome = child.run(&job, &Nobody).await;
        journal(&outcome);
        assert_eq!(outcome.request.skip_request, job.response.is_none());
        assert_eq!(outcome.request.next_request.as_deref(), Some("b"));
        assert!(outcome.request.stop_execution);
    }
}

#[tokio::test]
async fn what_bruno_has_and_we_do_not_says_so() {
    let code = "const calls = [() => bru.cookies.jar(), () => req.onFail(),
          () => require('missing-library'),
          () => bru.interpolate('{{$randomCity}}'), () => bru.interpolate('{{process.env.X}}')];
        for (const call of calls) { try { call(); console.log('RIEN'); } catch (e) { console.log(e.message); } }
        await bru.sendRequest({ url: 'http://h/', httpsAgent: {} }).catch((e) => console.log(e.message));
        try { (await bru.sendRequest('http://h/')).config.url } catch (e) { console.log(e.message) }
        console.log(typeof Buffer, typeof bru.cookies, typeof rien, bru.isSafeMode());
        bru.nimporte();";
    let job = Job {
        response: Some(response("{}")),
        ..job(code)
    };
    let outcome = Inside::new().await.run(&job, &Record::default()).await;
    let names: Vec<_> = outcome.journal.iter().map(|line| &*line.text).collect();
    let absent = |name: &str| format!("{name} existe dans Bruno, mais pas encore dans IamApi.");
    let mut expected: Vec<_> = ["bru.cookies.jar", "req.onFail"].map(absent).into();
    expected.push("Bibliothèque « missing-library » inconnue ici. Pour l'instant : chai, ajv, ajv-formats, axios, buffer, cheerio, crypto-js, jsonwebtoken, lodash, moment, node-fetch, tv4, url, xml2js, uuid (v4), nanoid, atob, btoa, et les fichiers de la collection (./…).".to_owned());
    expected.extend(
        [
            "{{$randomCity}}",
            "{{process.env.X}}",
            "bru.sendRequest({ httpsAgent })",
            "bru.sendRequest(…).config",
        ]
        .map(absent),
    );
    expected.push("function object undefined true".to_owned());
    assert_eq!(names, expected);
    // Une faute de frappe, elle, n'est pas une fonction de Bruno.
    assert_eq!(
        outcome.failure.unwrap().message,
        "TypeError: not a function"
    );
}

/// Note chaque envoi, sans son `Accept`, et répond toujours la même chose.
#[derive(Default)]
struct Record(std::sync::Mutex<Vec<String>>);

impl Host for Record {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        let headers = request.headers.iter().filter(|(name, _)| name != "Accept");
        let headers: Vec<_> = headers
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let Outgoing {
            method,
            url,
            body,
            timeout,
            ..
        } = &request;
        let line = format!("{method} {url} {headers:?} {body:?} {timeout:?}");
        self.0.lock().unwrap().push(line);
        Ok(Incoming {
            status: if url.ends_with("404") { 404 } else { 200 },
            reason: "Voilà".to_owned(),
            headers: vec![("X-A".to_owned(), "b".to_owned())],
            body: "{\"n\":1}".to_owned(),
        })
    }
}

const LISTS: &str =
    "a%5B%5D=1&a%5B%5D=2&ids%5B%5D=3&b%5B0%5D=1&b%5B1%5D%5B0%5D=2&c%5B0%5D%5Bx%5D=1&v=";

/// Relevé avec `bru run` : mêmes corps, mêmes en-têtes ajoutés, même adresse.
#[tokio::test]
async fn a_request_is_built_like_axios_does() {
    let host = Record::default();
    let code = "await bru.sendRequest('http://h/a');
        await bru.sendRequest({ method: 'post', url: 'http://h/', data: { a: 1 }, headers: { 'X-S': '{{x}}', vide: null, n: 5 } });
        await bru.sendRequest({ method: 'POST', url: 'http://h/', data: 'a=b', timeout: 1500 });
        await bru.sendRequest({ method: 'DELETE', url: 'http://h/', data: 'a=b' });
        const headers = { 'content-type': 'application/x-www-form-urlencoded' };
        await bru.sendRequest({ method: 'POST', url: 'http://h/', data: { a: 1, b: { c: [1, 2] }, d: 'é &' }, headers });
        await bru.sendRequest({ url: 'http://h/?z=1#f', params: { a: 1, b: [1, 2], c: 'é &', n: null } });
        const lists = { a: [1, 2], 'ids[]': [3], b: [1, [2]], c: [{ x: 1 }], n: null, v: '', o: {} };
        await bru.sendRequest({ method: 'POST', url: 'http://h/', data: lists, headers });
        await bru.sendRequest({ url: 'http://h/', params: lists });";
    journal(&Inside::new().await.run(&job(code), &host).await);
    let expected = [
        r#"GET http://h/a [] None None"#,
        r#"POST http://h/ ["X-S={{x}}", "n=5", "Content-Type=application/json"] Some("{\"a\":1}") None"#,
        r#"POST http://h/ ["Content-Type=application/x-www-form-urlencoded"] Some("a=b") Some(1500)"#,
        r#"DELETE http://h/ [] Some("a=b") None"#,
        r#"POST http://h/ ["content-type=application/x-www-form-urlencoded"] Some("a=1&b%5Bc%5D%5B0%5D=1&b%5Bc%5D%5B1%5D=2&d=%C3%A9+%26") None"#,
        r#"GET http://h/?z=1&a=1&b%5B%5D=1&b%5B%5D=2&c=%C3%A9+%26 [] None None"#,
        &format!(
            "POST http://h/ [\"content-type=application/x-www-form-urlencoded\"] Some(\"{LISTS}\") None"
        ),
        &format!("GET http://h/?{LISTS} [] None None"),
    ];
    assert_eq!(*host.0.lock().unwrap(), expected);
}

#[tokio::test]
async fn an_answer_goes_to_the_promise_or_to_the_callback() {
    let code = "const { responseTime, duration, ...answer } = await bru.sendRequest('http://h/a');
        console.log(JSON.stringify(answer), responseTime >= 0, duration === responseTime);
        const e = await bru.sendRequest({ url: 'http://h/404' }).catch((e) => e);
        console.log(e instanceof Error, e.name, e.message, e.code, e.status, e.response.data.n, /dossier/.test(e.stack));
        const back = await bru.sendRequest('http://h/404', (error, response) => console.log(error.status, response));
        console.log(back, (await bru.sendRequest('http://h/b', (error, response) => console.log(error, response.data.n))).status);
        await bru.sendRequest('http://h/b', () => { throw new Error('à moi') }).catch((e) => console.log(e.message));";
    let outcome = Inside::new()
        .await
        .run(&job(code), &Record::default())
        .await;
    let expected = [
        r#"{"status":200,"statusText":"Voilà","headers":{"x-a":"b"},"data":{"n":1}} true true"#,
        "true AxiosError Request failed with status code 404 ERR_BAD_REQUEST 404 1 true",
        "404 null",
        "null 1",
        "undefined 200",
        "à moi",
    ];
    assert_eq!(journal(&outcome), expected.join("\n"));
}

/// Relevé avec Bruno : un script de reprise compare ces codes, qui sont ceux de Node.
#[tokio::test]
async fn a_network_failure_has_the_code_bruno_gives() {
    struct Failing;
    impl Host for Failing {
        async fn send(&self, request: Outgoing) -> Result<Incoming> {
            let host = ("host", "h".to_owned());
            Err(match &*request.method {
                "GET" => Error::new(Code::NetRefused, [host, ("port", "1".to_owned())]),
                "PUT" => Error::new(Code::NetDns, [host]),
                "POST" => Error::new(Code::NetTimeoutWait, [("seconds", "1".to_owned())]),
                _ => Error::new(Code::NetClosed, []),
            })
        }
    }
    let code = "for (const method of ['GET', 'PUT', 'POST', 'DELETE'])
          await bru.sendRequest({ url: 'http://h/', method }).catch((e) => console.log(e.code));";
    let outcome = Inside::new().await.run(&job(code), &Failing).await;
    assert_eq!(
        journal(&outcome),
        "ECONNREFUSED\nENOTFOUND\nECONNABORTED\nnet.closed"
    );
}

/// Dix-huit types de valeurs, sans jamais lever d'erreur.
#[tokio::test]
async fn the_console_shows_every_kind_of_value() {
    let code = "console.log('é', 5, true, null, undefined, [1, 'a'], { a: { b: 1 } }, 10n, Symbol('s'));
        console.warn(new TypeError('oups'), new Map([[1, { a: 2 }]]), new Set([1]), new Date(0));
        const loop = {}; loop.loop = loop; console.error(loop, () => 1, Object.create(null, { x: { get() { throw 1 }, enumerable: true } }));
        console.info(); console.debug('a\\ud800');";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    journal(&outcome);
    let lines: Vec<_> = outcome
        .journal
        .iter()
        .map(|line| (line.level, &*line.text))
        .collect();
    let expected = [
        (
            Level::Log,
            r#"é 5 true null undefined [1,"a"] {"a":{"b":1}} 10 Symbol(s)"#,
        ),
        (
            Level::Warn,
            r#"TypeError: oups Map [[1,{"a":2}]] Set [1] "1970-01-01T00:00:00.000Z""#,
        ),
        (Level::Error, "[object Object] () => 1 [object Object]"),
        (Level::Info, ""),
        (Level::Debug, "a\u{fffd}"),
    ];
    assert_eq!(lines, expected);
}

#[tokio::test]
async fn visualizations_are_bounded_masked_text() {
    let code = r#"
        const props = { columnDefinitions: [{field:'id'}, {field:'data'}], rowData: [{ id: 1, data: '<b>ok</b>' }] };
        const table = { name:'A', provider:'ag-grid', props };
        bru.visualize('table', table);
        bru.clearVisualizations();
        bru.visualize('table', table);
        bru.visualize('table', { name:'B', provider:'react-table', props: {
            columnDefinitions: [{id:'value',header:'Nom',cell:()=>{throw Error()}}],
            rowData:[{value:'hidden-value'}]
        }});
        expect(() => bru.visualize('html', table)).to.throw(TypeError);
        props.rowData = Array(1001).fill({});
        expect(() => bru.visualize('table', table)).to.throw(RangeError);
    "#;
    let mut task = job(code);
    task.secrets.push(Secret::new("hidden-value"));
    let outcome = Inside::new().await.run(&task, &Nobody).await;
    assert_eq!(
        journal(&outcome),
        "A\nid | data\n1 | <b>ok</b>\nB\nNom\n•••"
    );
    assert!(
        outcome
            .journal
            .iter()
            .all(|line| line.level == Level::Table)
    );
}

/// Aucune durée comparée : l'horloge de Windows avance par pas de 15 ms. Seul l'ordre des deux minuteries éloignées est sûr.
#[tokio::test]
async fn timers_run_in_order_and_the_script_waits_for_what_it_started() {
    let code = "const order = []; const note = (name) => { order.push(name); bru.setVar('ordre', order.join()); };
        setTimeout(() => note('t20'), 20); setTimeout(note, 0, 't0');
        clearTimeout(setTimeout(() => note('annulé'), 1));
        let left = 3; const id = setInterval(() => { note('i'); if (--left === 0) clearInterval(id); }, 1);
        Promise.resolve().then(() => note('micro')); note('sync');";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    journal(&outcome);
    let shown = outcome.variables[0].value.as_ref().unwrap();
    let mut order: Vec<_> = shown.as_str().unwrap().split(',').collect();
    assert_eq!(order[..2], ["sync", "micro"]);
    let at = |name| order.iter().position(|one| *one == name).unwrap();
    assert!(at("t0") < at("t20"), "{shown}");
    order.sort_unstable();
    assert_eq!(order, ["i", "i", "i", "micro", "sync", "t0", "t20"]);
}

/// Un garde-fou posé puis levé : rien ne retient plus le script.
#[tokio::test]
async fn a_cancelled_timer_is_not_waited_for() {
    let code = "const guard = setTimeout(() => { throw new Error('trop long') }, 86400000), turns = setInterval(() => {}, 86400000);
        await bru.sleep(1); clearTimeout(guard); clearInterval(turns); clearTimeout(guard); clearTimeout(); clearTimeout('x');
        for (let i = 0; i < 1000; i++) clearTimeout(setTimeout(() => {}, 86400000));
        console.log('fini');";
    let limited = Job {
        timeout: Duration::from_secs(20),
        ..job(code)
    };
    assert_eq!(shown(&limited).await, "fini");
}

/// D-SCR-03 : rien ne reste d'un script, même s'il a tout saboté.
#[tokio::test]
async fn the_next_script_finds_everything_new() {
    let mut child = Inside::new().await;
    let sabotage = "Object.prototype.pollue = 1; Array.prototype.map = () => 'sabote'; Promise.prototype.then = () => 'sabote';
        JSON.stringify = () => '{}'; String.prototype.split = () => []; globalThis.fuite = 1; require('chai').expect = null;
        bru.setVar('x', 1); Object.defineProperty(globalThis, 'bru', { value: null });";
    child.run(&job(sabotage), &Nobody).await;
    let code = "test('neuf', async () => { expect({}.pollue).to.equal(undefined); expect([1].map((n) => n + 1)).to.eql([2]);
          expect('a,b'.split(',')).to.have.lengthOf(2); expect(await Promise.resolve(1).then((n) => n + 1)).to.equal(2);
          expect(bru.hasVar('x')).to.equal(false); expect(typeof fuite).to.equal('undefined'); });";
    let outcome = child.run(&job(code), &Nobody).await;
    assert_eq!(outcome.tests.len(), 1);
    let failure = outcome.tests[0].failure.as_ref();
    assert!(failure.is_none(), "{}", failure.unwrap().message);
}

/// QuickJS n'a pas `Intl` : « 1 234,5 » s'écrit « 1,234.5 », sans erreur.
#[tokio::test]
async fn a_language_without_effect_is_reported() {
    let mut child = Inside::new().await;
    let asked = child.run(&job("console.log((1234.5).toLocaleString('fr-FR'), new Date(0).toLocaleDateString('fr-FR'))"), &Nobody).await;
    let notices: Vec<_> = asked.notices.iter().map(Error::to_string).collect();
    assert_eq!(notices, ["script.locale name=toLocaleString"]);
    let plain = child
        .run(
            &job("(1234.5).toLocaleString(); 'a'.localeCompare('b')"),
            &Nobody,
        )
        .await;
    assert!(plain.notices.is_empty());
}

#[tokio::test]
async fn response_paths_query_only_data_and_refuse_executable_filters() {
    let code = r#"
        const rows = res('rows[?(@.price >= 2)].price');
        console.log(JSON.stringify([res('rows[0].price'),res('..price'),rows,res('rows[*].price')]));
        console.log(res('constructor') === undefined);
        expect(res('..price[?]', n => n + 10)).to.deep.equal([11,12]);
        expect(res('rows[?].price', {price:2})).to.deep.equal([2]);
        try { res('rows[?(@.price > console.log(123))]'); } catch { console.log('refused'); }
    "#;
    let job = Job {
        response: Some(response(r#"{"rows":[{"price":1},{"price":2}]}"#)),
        ..job(code)
    };
    assert_eq!(shown(&job).await, "[1,[1,2],[2],[1,2]]\ntrue\nrefused");
}

#[tokio::test]
async fn safe_libraries_handle_dates_and_response_schemas() {
    let code = r#"
        expect(require('moment')).to.equal(moment);
        expect(moment.utc('2024-01-31').add(1, 'month').format('YYYY-MM-DD')).to.equal('2024-02-29');
        expect(moment.parseZone('2025-01-01T01:00:00+02:00').utc().hour()).to.equal(23);
        expect(moment('2025-02-29', 'YYYY-MM-DD', true).isValid()).to.equal(false);
        expect(require('tv4')).to.equal(tv4);
        const schema = {type:'object', required:['id'], properties:{id:{type:'integer'}}};
        expect(tv4.validate(res.getBody(), schema)).to.equal(true);
        expect(tv4.validate({id:'42'}, schema)).to.equal(false);
        expect(tv4.error.dataPath).to.equal('/id');
        expect(tv4.validateMultiple({}, schema).errors).to.have.lengthOf(1);
        tv4.addSchema('urn:example', schema);
        moment.now = () => 1;
    "#;
    let mut child = Inside::new().await;
    let request = Job {
        response: Some(response(r#"{"id":42}"#)),
        ..job(code)
    };
    journal(&child.run(&request, &Nobody).await);
    let next = "expect(tv4.getSchema('urn:example')).to.equal(undefined); expect(moment.now()).not.to.equal(1);";
    journal(&child.run(&job(next), &Nobody).await);
}

#[tokio::test]
async fn safe_libraries_generate_bounded_identifiers() {
    let code = r#"
        const { v4 } = require('uuid');
        const { nanoid: id } = require('nanoid');
        const first = v4();
        expect(first).to.match(/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/);
        expect(uuid.v4()).not.to.equal(first);
        expect(id()).to.match(/^[A-Za-z0-9_-]{21}$/);
        expect(nanoid(64)).to.have.lengthOf(64);
        expect(id(0)).to.equal('');
        for (const n of [-1, 1.5, Infinity, NaN, 1e9]) expect(() => id(n)).to.throw();
    "#;
    shown(&job(code)).await;
}

#[tokio::test]
async fn safe_libraries_use_the_same_host_for_axios() {
    let host = Record::default();
    let code = r#"
        const http = require('axios');
        expect(http).to.equal(axios);
        const api = http.create({baseURL: 'http://h/api/', headers: {'X-Test': 'a'}});
        const found = await api.get('/value', {params: {q:'a b'}});
        expect(found.data.n).to.equal(1);
        await api.post('send', {n: 2}, {headers:{'x-test':'b'}});
        await axios('http://h/404').then(() => { throw Error('success'); }, e => {
          expect(http.isAxiosError(e)).to.equal(true);
          expect(e.response.status).to.equal(404);
        });
        expect((await api.get('404',{validateStatus: status=>status===404})).status).to.equal(404);
        await axios.get('http://h/', {adapter:'unsafe'}).then(()=>{throw Error('accepted')},()=>{});
    "#;
    journal(&Inside::new().await.run(&job(code), &host).await);
    let lines = host.0.lock().unwrap();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[0],
        r#"GET http://h/api/value?q=a+b ["X-Test=a"] None None"#
    );
    assert!(lines[1].contains("x-test=b") && !lines[1].contains("X-Test=a"));
    assert!(lines[1].starts_with("POST http://h/api/send "));
}

#[tokio::test]
async fn crypto_js_uses_system_randomness() {
    let code = r#"
        const C = require('crypto-js');
        expect(C).to.equal(require('crypto-js'));
        expect(C.SHA256('abc').toString()).to.equal('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
        expect(C.HmacSHA256('The quick brown fox jumps over the lazy dog', 'key').toString())
            .to.equal('f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8');
        const seal = () => C.AES.encrypt('message é', 'phrase').toString();
        const sealed = seal();
        expect(seal()).not.to.equal(sealed);
        expect(C.AES.decrypt(sealed, 'phrase').toString(C.enc.Utf8)).to.equal('message é');
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn jwt_checks_signatures_and_claims() {
    let code = r#"
        expect(jwt).to.equal(require('jsonwebtoken'));
        const token = jwt.sign({name:'Élodie'}, 'secret', {issuer:'iamapi',expiresIn:'1h'});
        expect(jwt.verify(token, 'secret', {issuer:'iamapi'}).name).to.equal('Élodie');
        expect(jwt.decode(token, {complete:true}).header).to.eql({alg:'HS256',typ:'JWT'});
        expect(() => jwt.verify(token, 'other')).to.throw('invalid signature');
        expect(() => jwt.verify(token, 'secret', {issuer:'other'})).to.throw('issuer');
        expect(() => jwt.verify(token, 'secret', {algorithms:['RS256']})).to.throw('invalid algorithm');
        expect(() => jwt.verify(jwt.sign({}, 'secret', {expiresIn:-10}), 'secret')).to.throw('jwt expired');
        expect(() => jwt.sign({}, '-----BEGIN PUBLIC KEY-----')).to.throw();
        expect(() => jwt.sign({}, '', {algorithm:'none'})).to.throw();
        expect(jwt.decode(jwt.sign({}, 'secret', {keyid:'clé'}), {complete:true}).header.kid).to.equal('clé');
        expect(jwt.decode('malformed')).to.equal(null);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn ajv_compiles_response_schemas_with_formats() {
    let code = r##"
        expect(require('ajv')).to.equal(Ajv);
        expect(require('ajv-formats')).to.equal(addFormats);
        const ajv = addFormats(new Ajv({allErrors:true}));
        const validate = ajv.compile({
            type:'object', required:['mail','date'],
            $defs:{mail:{type:'string',format:'email'}},
            properties:{mail:{$ref:'#/$defs/mail'}, date:{type:'string',format:'date',formatMinimum:'2024-01-01'}}
        });
        expect(validate(res.getBody())).to.equal(true);
        expect(validate({mail:'bad', date:'2023-12-31'})).to.equal(false);
        expect(validate.errors.map(e => e.keyword).sort()).to.eql(['format','formatMinimum']);
        expect(() => ajv.compile({$ref:'https://example.invalid/missing'})).to.throw();
        Ajv.changed = true;
    "##;
    let mut child = Inside::new().await;
    let request = Job {
        response: Some(response(r#"{"mail":"a@b.fr","date":"2024-02-29"}"#)),
        ..job(code)
    };
    journal(&child.run(&request, &Nobody).await);
    journal(
        &child
            .run(&job("expect(Ajv.changed).to.equal(undefined)"), &Nobody)
            .await,
    );
}

#[tokio::test]
async fn lodash_handles_nested_data() {
    let code = r#"
        const _ = require('lodash');
        expect(_).to.equal(require('lodash'));
        const data = {items:[{id:2},{id:1}]};
        const copy = _.cloneDeep(data);
        copy.items.reverse();
        expect(_.get(data, 'items[0].id')).to.equal(2);
        expect(_.chain(data.items).sortBy('id').map('id').value()).to.eql([1,2]);
        expect(_.template('Bonjour <%= nom %>')({nom:'Zoé'})).to.equal('Bonjour Zoé');
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn cheerio_selects_html_and_xml() {
    let code = r#"
        const cheerio = require('cheerio');
        expect(cheerio).to.equal(require('cheerio'));
        expect(cheerio.fromURL).to.equal(undefined);
        const link = baseURI => cheerio.load('<a href="../page">x</a>', {baseURI})('a');
        expect(link('https://example.org/a/b').prop('href')).to.equal('https://example.org/page');
        expect(link().prop('href')).to.equal('../page');
        expect(() => link('invalid').prop('href')).to.throw(TypeError);
        const $ = cheerio.load('<ul><li>Un<li>Deux &amp; é</ul>');
        expect($('ul > li').last().text()).to.equal('Deux & é');
        $('li').first().addClass('item');
        expect($.html('li.item')).to.equal('<li class="item">Un</li>');
        const xml = cheerio.load('<r><Item id="42"/></r>', {xml:true});
        expect(xml('Item').attr('id')).to.equal('42');
        expect(xml('item').length).to.equal(0);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn xml2js_reads_writes_and_reports_errors() {
    let code = r#"
        const xml = require('xml2js');
        expect(xml).to.equal(require('xml2js'));
        const data = await xml.parseStringPromise('<r a="1"><i>é</i><i>&amp;</i></r>');
        expect(data).to.eql({r:{$:{a:'1'},i:['é','&']}});
        const text = new xml.Builder({headless:true}).buildObject(data);
        const copy = await new Promise((resolve, reject) => {
            xml.parseString(text, {async:true, chunkSize:5}, (e, value) => e ? reject(e) : resolve(value));
        });
        expect(copy).to.eql(data);
        const error = await xml.parseStringPromise('<r>').catch(e => e);
        expect(error.message).to.match(/Unclosed root tag/);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn buffer_is_shared_with_modules() {
    let code = r#"
        expect(require('node:buffer').Buffer).to.equal(Buffer);
        expect(Buffer.from('é').toString('base64')).to.equal('w6k=');
        expect(Buffer.isEncoding('BASE64URL')).to.equal(true);
        expect(Buffer.from('-_8', 'base64url').toString('hex')).to.equal('fbff');
        expect(Buffer.byteLength('-_8', 'base64url')).to.equal(2);
        expect(Buffer.byteLength('Y Q==', 'base64url')).to.equal(2);
        const dst = Buffer.alloc(4);
        expect(dst.write('-_8', 0, undefined, 'base64url')).to.equal(2);
        expect(dst.write('-_8', 1, 2, 'base64url')).to.equal(2);
        expect(dst.toString('base64url', 1, 3)).to.equal('-_8');
        expect(Buffer.concat([Buffer.from('ff','hex'),Buffer.alloc(1)]).toString('hex')).to.equal('ff00');
        expect(require('lodash').isBuffer(Buffer.from('a'))).to.equal(true);
        expect(() => jwt.sign({n:1}, Buffer.from([255]))).to.throw();
        const key = Buffer.from('secret');
        expect(jwt.verify(jwt.sign({n:1},key),key).n).to.equal(1);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn url_and_params_stay_in_sync() {
    let code = r#"
        const query = new URLSearchParams({a:'b c'});
        expect(query.toString()).to.equal('a=b+c');
        const url = new URL('../b?x=1&x=2#f','https://é.example:8443/a/c');
        expect(url.href).to.equal('https://xn--9ca.example:8443/b?x=1&x=2#f');
        expect(url.searchParams.getAll('x')).to.eql(['1','2']);
        url.searchParams.append('q','é &');
        expect(url.search).to.equal('?x=1&x=2&q=%C3%A9+%26');
        expect(require('node:url').URL).to.equal(URL);
        expect(require('url').URLSearchParams).to.equal(URLSearchParams);
        expect(() => new URL('non')).to.throw(TypeError);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn fetch_preserves_text_and_resolves_http_errors() {
    let host = Record::default();
    let code = r#"
        const fetch = require('node-fetch');
        expect(fetch.default).to.equal(fetch);
        const cookies = new fetch.Response('', {headers:[['Set-Cookie','a=1'],['Set-Cookie','b=2']]});
        expect(cookies.clone().headers.raw()['set-cookie']).to.eql(['a=1','b=2']);
        const headers = new fetch.Headers([['X-A','a']]);
        headers.append('x-A','b');
        const res = await fetch(new URL('http://h/404#local'), {
            method:'post', headers, body:new URLSearchParams({a:'é b'})
        });
        expect(res.ok).to.equal(false);
        expect(res.status).to.equal(404);
        expect(res.headers.get('X-A')).to.equal('b');
        expect(await res.clone().json()).to.eql({n:1});
        expect(await res.text()).to.equal('{"n":1}');
        expect(res.bodyUsed).to.equal(true);
        expect(await res.json().catch(e=>e)).to.be.instanceOf(TypeError);
        expect(() => res.clone()).to.throw(TypeError);
        for (const opts of [{body:'x'}, {agent:{}}, {redirect:'manual'}])
            await fetch('http://h/',opts).then(()=>{throw Error('accepted')},()=>{});
        await fetch('file:///etc/hosts').then(()=>{throw Error('accepted')},()=>{});
    "#;
    journal(&Inside::new().await.run(&job(code), &host).await);
    let lines = host.0.lock().unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("POST http://h/404 "));
    assert!(lines[0].contains("x-a=a, b") && lines[0].contains("a=%C3%A9+b"));
}

#[tokio::test]
async fn header_lists_and_test_results_follow_the_current_script() {
    let code = r#"
        const h = req.headerList;
        h.upsert({key:'X-Test', value:'ok'});
        h.add('Name: a:b');
        expect(h.get('name')).to.equal('a:b');
        expect(req.getHeader('x-test')).to.equal('ok');
        h.remove('x-test');
        expect(h.has('X-Test')).to.equal(false);
        expect(res.headerList.get('SET-cookie')).to.eql(['a=1','b=2']);
        expect(() => res.headerList.clear()).to.throw('read-only');
        expect(res.getDataBuffer().toString()).to.equal('{"x":1}');
        await test('first', () => expect(1).to.equal(1));
        expect((await bru.getTestResults()).summary.passed).to.equal(1);
        expect((await bru.getAssertionResults()).summary.total).to.equal(0);
    "#;
    let job = Job {
        response: Some(response(r#"{"x":1}"#)),
        ..job(code)
    };
    journal(&Inside::new().await.run(&job, &Nobody).await);
}

#[tokio::test]
async fn cookies_and_secrets_stay_with_the_request() {
    let mut job = job(r#"
        expect(bru.cwd()).to.equal('.');
        expect(bru.getSecretVar('jeton')).to.equal('s3cr3t{{nom}}');
        expect(bru.getSecretVar('base')).to.equal(undefined);
        const cookies = bru.cookies;
        expect(cookies.get('SID')).to.equal(undefined);
        expect(cookies.get('sid')).to.equal('abc==');
        console.log(cookies.get('sid'));
        cookies.remove('other');
        await cookies.add({key:'lang', value:'transient'});
        console.log(cookies.get('lang'));
        expect(cookies.toString()).to.equal('sid=abc==; lang=transient');
        expect(() => cookies.add({key:'a',value:';b=c'})).to.throw();
        expect(() => cookies.add({key:'a',value:'x',secure:true})).to.throw();
        cookies.clear();
        expect(cookies.count()).to.equal(0);
        cookies.upsert({key:'sid', value:'newsecret'});
        console.log(cookies.get('sid'));
    "#);
    job.variables = variables();
    job.variables.push(variable(
        Scope::Global,
        "jeton",
        Content::Secret(Secret::new("other"), None),
    ));
    job.request
        .headers
        .push(("Cookie".into(), "sid=abc==; other=ok".into()));
    let outcome = Inside::new().await.run(&job, &Nobody).await;
    let logs = journal(&outcome);
    assert!(!logs.contains("abc==") && !logs.contains("newsecret") && !logs.contains("transient"));
    assert_eq!(
        outcome.request.headers,
        [("Cookie".into(), Some("sid=newsecret".into()))]
    );
}

#[tokio::test]
async fn chai_checks_json_bodies_and_schemas() {
    let code = r#"
        const body = {people:[{'e.mail':'test@example.org'}]};
        expect(body).to.have.jsonBody();
        expect(body).to.have.jsonBody(JSON.parse(JSON.stringify(body)));
        expect(body).to.have.jsonBody('people[0]["e.mail"]', 'test@example.org');
        expect(body).not.to.have.jsonBody('people[0].constructor');
        expect(body).not.to.have.jsonBody('people[0]', null);
        expect(() => expect(body).to.have.jsonBody('people[1]')).to.throw();
        const schema = {type:'string', format:'email'};
        expect('test@example.org').to.have.jsonSchema(schema);
        expect('invalid').not.to.have.jsonSchema(schema);
        expect(() => expect('invalid').to.have.jsonSchema(schema)).to.throw(/email/);
        expect(() => expect({}).to.have.jsonSchema({type:'wrong'})).to.throw();
        expect(() => expect({}).to.have.jsonSchema({$async:true})).to.throw();
    "#;
    shown(&job(code)).await;
}
