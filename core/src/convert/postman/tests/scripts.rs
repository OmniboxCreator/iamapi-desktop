//! Scripts Postman : traduits appel par appel, puis joués pour de bon par le moteur.
//!
//! Sources : les extraits que Postman propose, ses anciennes écritures, et ce que Bruno 4.4.0 traduit mal sans le dire
//! (`const res = pm.response.json()`, `have.status("OK")`, `url.query.get`).

use super::*;
use crate::script::{self, Host, Incoming, Job, Outcome, Outgoing, Runner};
use crate::vault::Secret;

pub(super) const PRE: &str = "prerequest";
pub(super) const POST: &str = "test";

fn imported(listen: &str, code: &str) -> Plan {
    let event = json!([{ "listen": listen, "script": { "type": "text/javascript", "exec": code.split('\n').collect::<Vec<_>>() } }]);
    planned(&with_items(
        json!([{ "name": "a", "id": "id-1", "request": "https://a.test/", "event": event }]),
    ))
}

/// Code repris, et ce que le rapport en dit.
pub(super) fn translated(listen: &str, code: &str) -> (String, Vec<String>) {
    let plan = imported(listen, code);
    let row = &file(&plan, "a.yml")["runtime"]["scripts"][0];
    let kind = if listen == PRE {
        "before-request"
    } else {
        "after-response"
    };
    assert_eq!(row["type"], kind, "{code}");
    (row["code"].as_str().unwrap().to_owned(), line(&plan, "a").1)
}

/// Fonctions que la traduction ajoute en tête, dans leur ordre.
const HELPERS: [&str; 6] = [
    include_str!("../scripts/headers.js"),
    "const pmHeader = (name) => pmHeaders(name)?.value;\n",
    include_str!("../scripts/text.js"),
    "const pmJson = (...options) => JSON.parse(pmText(), ...options);\n",
    include_str!("../scripts/send.js"),
    include_str!("../scripts/done.js"),
];

/// Le script traduit, sans elles.
fn own(code: &str) -> &str {
    HELPERS
        .iter()
        .fold(code, |code, one| code.strip_prefix(one).unwrap_or(code))
}

const AFTER: &[(&str, &str)] = &[
    // Extraits proposés par Postman.
    (
        "pm.test(\"Status code is 200\", function () {\n    pm.response.to.have.status(200);\n});",
        "test(\"Status code is 200\", function () {\n    expect(res.getStatus()).to.equal(200);\n});",
    ),
    (
        "pm.test(\"Body matches string\", function () {\n    pm.expect(pm.response.text()).to.include(\"abc\");\n});",
        "test(\"Body matches string\", function () {\n    expect(pmText()).to.include(\"abc\");\n});",
    ),
    (
        "pm.test(\"Response time is less than 200ms\", function () {\n    pm.expect(pm.response.responseTime).to.be.below(200);\n});",
        "test(\"Response time is less than 200ms\", function () {\n    expect(res.getResponseTime()).to.be.below(200);\n});",
    ),
    (
        "pm.expect(pm.response.code).to.be.oneOf([201, 202]);",
        "expect(res.getStatus()).to.be.oneOf([201, 202]);",
    ),
    (
        "// garde\nif (pm.response.code === 200) { console.log(pm.response.headers.get('ETag')) }",
        "// garde\nif (res.getStatus() === 200) { console.log(res.getHeader('ETag')) }",
    ),
    // Assertions de réponse, d'après `chai-postman`.
    (
        "pm.response.to.have.status('OK')",
        "expect(res.getStatusText()).to.equal('OK')",
    ),
    (
        "pm.response.to.have.status(wanted)",
        "expect([res.getStatus(), res.getStatusText()]).to.include(wanted)",
    ),
    (
        "pm.response.to.not.have.status(500)",
        "expect(res.getStatus()).to.not.equal(500)",
    ),
    (
        "pm.response.to.be.ok; pm.response.to.not.be.error;",
        "expect(res.getStatus()).to.equal(200); expect(res.getStatus()).to.not.be.within(400, 599);",
    ),
    (
        "pm.expect(pm.response).to.have.status(200)",
        "expect(res.getStatus()).to.equal(200)",
    ),
    (
        "pm.response.to.have.header('X')",
        "expect(res.getHeader('X')).to.exist",
    ),
    (
        "pm.response.to.have.header('X', a(1, 2))",
        "expect(res.getHeader('X')).to.equal(a(1, 2))",
    ),
    (
        "pm.response.to.have.body(); pm.response.to.have.body('x'); pm.response.to.have.body(/x/i)",
        "expect(pmText()).to.not.equal(''); expect(pmText()).to.equal('x'); expect(pmText()).to.match(/x/i)",
    ),
    (
        "pm.expect(pm.response.to.have.responseTime.below(9))",
        "expect(expect(res.getResponseTime()).to.below(9))",
    ),
    // Rien d'autre ne bouge : chaînes, commentaires, propriétés, expressions régulières.
    (
        "x('pm.test', `pm.test ${pm.response.code} pm`, /pm\\.test/, a.pm, { pm: 1 }) // pm.test",
        "x('pm.test', `pm.test ${res.getStatus()} pm`, /pm\\.test/, a.pm, { pm: 1 }) // pm.test",
    ),
    (
        "const n = (a + b) / pm.response.code / 2",
        "const n = (a + b) / res.getStatus() / 2",
    ),
    ("pm[\"response\"]?.code", "res.getStatus()"),
    // Postman donne le dernier cookie, `res.getHeader` leur liste.
    (
        "x(pm.response.headers.get('set-cookie'), responseHeaders['Set-Cookie'], postman.getResponseHeader('ETag'))",
        "x(pmHeader('set-cookie'), pmHeader(\"Set-Cookie\"), res.getHeader('ETag'))",
    ),
    (
        "responseHeaders['ETag'].includes('a') && responseHeaders.ETag",
        "res.getHeader(\"ETag\").includes('a') && res.getHeader(\"ETag\")",
    ),
    (
        "pm.response.to.have.header('Set-Cookie', a)",
        "expect(pmHeader('Set-Cookie')).to.equal(a)",
    ),
    // Notre `res` caché par celui du script.
    (
        "const res = pm.response.code",
        "const res = globalThis.res.getStatus()",
    ),
    // Anciennes écritures, sauf si le script a ses propres variables de ce nom.
    (
        "var ok = responseBody.has('x') && responseCode.code === 200 && responseTime < 9",
        "var ok = pmText().includes('x') && res.getStatus() === 200 && res.getResponseTime() < 9",
    ),
    (
        "postman.setEnvironmentVariable('a', data.b); postman.setNextRequest(null)",
        "bru.setEnvVar('a', bru.runner.iterationData.get(\"b\")); bru.runner.setNextRequest(null)",
    ),
    (
        "const data = 1; f(data.b, environment.c)",
        "const data = 1; f(data.b, bru.getEnvVar(\"c\"))",
    ),
    (
        "function f(request, { data }) { return request.url + data.b }",
        "function f(request, { data }) { return request.url + data.b }",
    ),
];

const BEFORE: &[(&str, &str)] = &[
    (
        "pm.environment.set('a', 1)\npm.globals.unset('b')",
        "bru.setEnvVar('a', 1)\nbru.deleteGlobalEnvVar('b')",
    ),
    (
        "if (!pm.environment.has('a')) pm.collectionVariables.clear();",
        "if (!(bru.getEnvVar('a') !== undefined)) bru.deleteAllCollectionVars();",
    ),
    (
        "pm.request.headers.add({ key: 'X', value: f(pm.environment.get('a'), 1), });",
        "req.headerList.add({ key: 'X', value: f(bru.getEnvVar('a'), 1), });",
    ),
    (
        "pm.request.headers.upsert('X: a:b')",
        "req.headerList.upsert('X: a:b')",
    ),
    ("pm.request.headers.add(one)", "req.headerList.add(one)"),
    (
        "x(pm.request.url.getHost(), `${pm.request.url}`)",
        "x(req.getHost().replace(/:\\d+$/, ''), `${req.getUrl()}`)",
    ),
    (
        "x(pm.info.requestId, pm.info.eventName, pm.info.iteration)",
        "x(\"id-1\", 'prerequest', (bru.runner.iterationIndex ?? 0))",
    ),
    (
        "const h = CryptoJS.MD5('a')",
        "const CryptoJS = require('crypto-js');\nconst h = CryptoJS.MD5('a')",
    ),
    (
        "const CryptoJS = require('crypto-js')",
        "const CryptoJS = require('crypto-js')",
    ),
    (
        "const _ = pm.require('npm:lodash@4.17.21')",
        "const _ = require('lodash')",
    ),
    ("pm.execution.skipRequest()", "bru.runner.skipRequest()"),
    // La valeur finit au `;`, au bloc, ou à la ligne si la suivante commence une instruction.
    (
        "if (a) { pm.request.url = `${b}/${c}` } else pm.request.method = 'PUT'",
        "if (a) { req.setUrl(`${b}/${c}`) } else req.setMethod('PUT')",
    ),
    (
        "pm.request.url = a\n  + pm.environment.get('b')\nf()",
        "req.setUrl(a\n  + bru.getEnvVar('b'))\nf()",
    ),
    (
        "pm.request.url = b &&\n  !a\n++n",
        "req.setUrl(b &&\n  !a)\n++n",
    ),
    (
        "pm.request.body.raw = f({\n a: [1, 2]\n}); g()",
        "req.setBody(f({\n a: [1, 2]\n})); g()",
    ),
    (
        "pm.request.url = a\n~[1].indexOf(1) || f()",
        "req.setUrl(a)\n~[1].indexOf(1) || f()",
    ),
    ("pm.request.url = a\n'b'", "req.setUrl(a)\n'b'"),
    (
        "pm.request.url += a ? '?b' : ''",
        "req.setUrl(req.getUrl() + (a ? '?b' : ''))",
    ),
    (
        "switch (a) { case f({ b: 1 }): pm.request.method = 'PUT'; break; default: pm.request.url += 1 }",
        "switch (a) { case f({ b: 1 }): req.setMethod('PUT'); break; default: req.setUrl(req.getUrl() + (1)) }",
    ),
    // Le texte de l'utilisateur reste le sien, même quand il a pris l'un de nos noms.
    (
        "const test = 1, req = 2; pm.request.headers.add('X-test: req-1'); f(environment['test'])",
        "const test = 1, req = 2; globalThis.req.headerList.add('X-test: req-1'); f(bru.getEnvVar(\"test\"))",
    ),
];

#[test]
fn only_the_calls_change() {
    for (listen, rows) in [(POST, AFTER), (PRE, BEFORE)] {
        for (source, expected) in rows {
            let (code, reasons) = translated(listen, source);
            assert_eq!((own(&code), &reasons[..]), (*expected, &[][..]), "{source}");
        }
    }
    let (code, _) = translated(POST, "var body = pm.response.json();\nf(body)");
    let helpers = HELPERS[2..4].concat();
    assert_eq!(code, format!("{helpers}var body = pmJson();\nf(body)"));
}

/// L'envoi n'est attendu que là où `await` est permis.
#[test]
fn an_inner_request_is_awaited_at_the_top_only() {
    let call = |code: &str| {
        let (code, reasons) = translated(PRE, code);
        assert!(reasons.is_empty(), "{code}");
        code.rsplit_once("};\n").unwrap().1.to_owned()
    };
    assert_eq!(
        call("pm.sendRequest('u', f)"),
        "await pmSendRequest('u', f)"
    );
    assert_eq!(
        call("if (a) { pm.sendRequest('u', f) }"),
        "if (a) { await pmSendRequest('u', f) }"
    );
    assert_eq!(
        call("const g = () => { pm.sendRequest('u', f) }"),
        "const g = () => { pmSendRequest('u', f) }"
    );
    assert_eq!(
        call("const r = await pm.sendRequest('u')"),
        "const r = await pmSendRequest('u')"
    );
}

/// Ce qui n'a pas d'équivalent exact : le code reste, en commentaire, et le rapport nomme l'appel.
const UNKNOWN: &[(&str, &str, &str)] = &[
    (
        POST,
        "pm.cookies.populate([]); pm.cookies.populate([])",
        "pm.cookies.populate",
    ),
    (PRE, "f(pm.cookies)", "pm.cookies"),
    (POST, "responseCookies.each(f)", "responseCookies.each"),
    (PRE, "f(responseCookies)", "responseCookies"),
    (
        PRE,
        "pm.request.url.query.eachParent(f)",
        "pm.request.url.query",
    ),
    (PRE, "pm.request.url.query = []", "pm.request.url.query"),
    (PRE, "pm.request.url.path.push('a')", "pm.request.url.path"),
    // La valeur sert aussi ailleurs.
    (PRE, "const u = pm.request.url = 'x'", "pm.request.url"),
    (PRE, "a ? b : pm.request.url = 'x'", "pm.request.url"),
    (PRE, "pm.request.url ??= 'x'", "pm.request.url"),
    (POST, "pm.request.method = 'POST'", "pm.request.method"),
    (PRE, "const p = pm; p.test()", "pm"),
    (PRE, "const { environment } = pm", "pm"),
    (PRE, "function f(pm) { pm.test() }", "pm"),
    (PRE, "[1].map(pm.environment.get)", "pm.environment.get"),
    (PRE, "x(pm.response.code)", "pm.response.code"),
    (
        POST,
        "pm.execution.skipRequest()",
        "pm.execution.skipRequest",
    ),
    (POST, "pm.test.skip('a', () => {})", "pm.test.skip"),
    (
        POST,
        "responseHeaders.hasOwnProperty('ETag')",
        "responseHeaders.hasOwnProperty",
    ),
    (
        POST,
        "pm.expect(pm.response).to.have.property('code', 200)",
        "pm.expect",
    ),
    (
        POST,
        "pm.expect(pm.response.to.be.unknown)",
        "pm.response.to.be",
    ),
    (
        POST,
        "x(environment[name], xml2Json(responseBody))",
        "environment, xml2Json",
    ),
    (POST, "require('postman-collection')", "require"),
    (POST, "pm['environment']['SENT-1']()", "pm"),
];

#[test]
fn a_call_with_no_equivalent_is_named_and_nothing_runs() {
    for (listen, code, calls) in UNKNOWN {
        let (kept, reasons) = translated(listen, code);
        let tab = if *listen == PRE {
            "Pre-request"
        } else {
            "Tests"
        };
        assert_eq!(
            reasons,
            [format!("import.script_calls calls={calls} name={tab}")],
            "{code}"
        );
        assert!(kept.starts_with(&format!("// IamApi: {calls}\n")), "{kept}");
        assert!(kept.lines().all(|line| line.starts_with("// ")), "{kept}");
    }
    // Un saut de ligne rare ne sort pas du commentaire.
    let (kept, _) = translated(PRE, "pm.datasets('a')\u{2028}evil()\u{2029}evil()");
    assert!(
        !kept.contains("\u{2028}evil") && !kept.contains("\u{2029}evil"),
        "{kept}"
    );
}

#[test]
fn an_unreadable_script_is_kept_as_a_comment() {
    for code in [
        "pm.test('a",
        "if (a { }",
        "x = `a${",
        "\\u0070m.test()",
        "/* a",
    ] {
        let (kept, reasons) = translated(PRE, code);
        assert_eq!(reasons, ["import.script_syntax name=Pre-request"], "{code}");
        assert_eq!(kept, format!("// {code}"));
    }
}

#[test]
fn a_disabled_script_does_not_run() {
    let events = json!([{ "listen": "test", "disabled": true, "script": { "exec": ["pm.response.code", "a"] } }]);
    let plan = planned(&with_items(
        json!([{ "name": "a", "request": "https://a.test/", "event": events }]),
    ));
    let row = &file(&plan, "a.yml")["runtime"]["scripts"][0];
    assert_eq!(row["code"], "// res.getStatus()\n// a");
}

/// Un script, son secret, et ce que l'import en fait.
const SECRETS: &[(&str, &str, &str)] = &[
    (
        "pm.environment.set('token', 'SENT-7')",
        "SENT-7",
        "bru.setEnvVar('token', bru.interpolate('{{token}}'))",
    ),
    (
        "const password = \"SENT-7\"",
        "SENT-7",
        "const password = bru.interpolate(\"{{password}}\")",
    ),
    (
        "const password = a || 'SENT-7'",
        "SENT-7",
        "const password = a || bru.interpolate('{{password}}')",
    ),
    (
        "x.headers['X-Api-Key'] = 'SENT-7'",
        "SENT-7",
        "x.headers['X-Api-Key'] = bru.interpolate('{{x_api_key}}')",
    ),
    (
        "f({ 'X-Api-Key': 'SENT-7' })",
        "SENT-7",
        "f({ 'X-Api-Key': bru.interpolate('{{x_api_key}}') })",
    ),
    (
        "pm.request.headers.add({ key: 'Authorization', value: 'Bearer SENT-7' })",
        "SENT-7",
        "req.headerList.add({ key: 'Authorization', value: bru.interpolate('Bearer {{authorization}}') })",
    ),
    (
        "pm.request.headers.add({ value: 'SENT-7', key: 'X-Api-Key' })",
        "SENT-7",
        "req.headerList.add({ value: bru.interpolate('{{x_api_key}}'), key: 'X-Api-Key' })",
    ),
    (
        "f(`Basic SENT-7890`, `${a}`)",
        "SENT-7890",
        "f(`Basic ${bru.interpolate('{{token}}')}`, `${a}`)",
    ),
    (
        "f('eyJhbGciOiJIUzI1NiJ9.eyJhIjoxfQ.c2lnbmF0dXJl')",
        "eyJhbGciOiJIUzI1NiJ9.eyJhIjoxfQ.c2lnbmF0dXJl",
        "f(bru.interpolate('{{token}}'))",
    ),
    (
        "const h = btoa('moi:SENT-7')",
        "moi:SENT-7",
        "const h = btoa(bru.interpolate('{{account}}'))",
    ),
    (
        "f.HmacSHA256('texte', 'SENT-7')",
        "SENT-7",
        "f.HmacSHA256('texte', bru.interpolate('{{secret_key}}'))",
    ),
    (
        "sign(f(a, b), 'SENT-7')",
        "SENT-7",
        "sign(f(a, b), bru.interpolate('{{secret_key}}'))",
    ),
    (
        "f('https://moi:SENT-7@a.test/')",
        "SENT-7",
        "f(bru.interpolate('https://moi:{{password}}@a.test/'))",
    ),
    (
        "if (body.token === 'SENT-7890') f()",
        "SENT-7890",
        "if (body.token === bru.interpolate('{{token}}')) f()",
    ),
    (
        "f() // const token = 'SENT-7'",
        "SENT-7",
        "f() // const token = '{{token}}'",
    ),
    (
        "f() /* token=SENT-7890 */",
        "SENT-7890",
        "f() /* token={{token}} */",
    ),
];

/// D-SEC-01 : une valeur secrète quitte le script pour le coffre, où le script la lit. Il marche comme avant.
#[test]
fn a_secret_written_in_a_script_goes_to_the_vault() {
    for (code, secret, expected) in SECRETS {
        let plan = imported(PRE, code);
        assert_eq!(stored(&plan, secret), *expected, "{code}");
        let reason = "import.script_vault name=Pre-request";
        assert_eq!(line(&plan, "a").1, [reason], "{code}");
    }
}

/// Le script repris, dont `secret` est parti au coffre.
fn stored(plan: &Plan, secret: &str) -> String {
    let files = plan.files.iter().map(|file| file.value.to_string());
    let written = files.collect::<String>();
    assert!(!written.contains(secret), "{written}");
    let is_kept = plan.secrets.iter().any(|one| one.1.expose() == secret);
    assert!(is_kept, "{written}");
    let code = &file(plan, "a.yml")["runtime"]["scripts"][0]["code"];
    code.as_str().unwrap().to_owned()
}

/// Là où le lire au coffre changerait le script : il reste en commentaire, et le rapport le dit.
#[test]
fn a_script_that_cannot_read_its_secret_does_not_run() {
    for (code, secret, reason) in [
        (
            "f({ 'Bearer SENT-7890': 1 })",
            "SENT-7890",
            "import.script_secret",
        ),
        (
            "const password = 'SENT\\'7'",
            "SENT\\'7",
            "import.script_secret",
        ),
        (
            "f('Bearer SENT-7890', 'https://{{hote}}:SENT-7890@a.test/')",
            "SENT-7890",
            "import.script_secret",
        ),
        (
            "un 'texte illisible, https://moi:SENT-7@a.test/",
            "SENT-7",
            "import.script_syntax",
        ),
    ] {
        let plan = imported(PRE, code);
        let kept = stored(&plan, secret);
        assert!(kept.starts_with("// "), "{kept}");
        let reason = format!("{reason} name=Pre-request");
        assert_eq!(line(&plan, "a").1, [reason], "{code}");
    }
}

/// Du code ordinaire où des noms parlent : rien n'est caché, rien n'est arrêté.
#[test]
fn ordinary_code_about_tokens_is_not_a_secret() {
    for code in [
        "const token = pm.response.json().access_token; // token = pm.response.json().token",
        "pm.environment.set('token', pm.response.json().token)",
        "pm.environment.set('token', '')",
        "pm.expect(body.token).to.be.a('string')",
        "if (typeof token === 'undefined' || body.token !== \"undefined\") f()",
        "f({ key: 'Authorization', value: 'Bearer ' + token })",
        "f({ key: 'Authorization', value: `Bearer ${token}` })",
        "f({ key: 'Authorization', value: 'Bearer {{token}}' })",
        "pm.test('Basic auth works', () => {})",
        "f({ key: 'grant_type', value: 'password' })",
        "const token = pm.environment.get('mon_jeton')",
        "/* Le token: voir l'aide */ f()",
    ] {
        let plan = imported(POST, code);
        assert!(plan.secrets.is_empty(), "{code}");
        assert_eq!(line(&plan, "a").1, [] as [String; 0], "{code}");
    }
}

/// Un secret trouvé ailleurs dans la requête est reconnu dans son script, même sous un nom banal.
#[test]
fn a_secret_of_the_request_is_found_in_its_script() {
    let plan = planned(&with_items(json!([{
        "name": "a",
        "request": { "url": "https://a.test/", "header": [{ "key": "X-Api-Key", "value": "SENT-7890-abcd" }] },
        "event": [{ "listen": "test", "script": { "exec": "f('SENT-7890-abcd')" } }]
    }])));
    let written = file(&plan, "a.yml").to_string();
    assert!(!written.contains("SENT-7890"), "{written}");
    assert_eq!(plan.secrets.len(), 1);
}

#[test]
fn scripts_stay_at_their_own_level() {
    let shop = plan("boutique.json");
    let collection = file(&shop, "opencollection.yml");
    assert_eq!(
        collection["request"]["scripts"][0]["code"],
        r#"bru.setVar("t", Date.now());"#
    );
    let list = file(&shop, "Articles/Lister.yml");
    assert_eq!(
        list["runtime"]["scripts"][0]["code"],
        r#"test("répond", () => expect(res.getStatus()).to.equal(200));"#
    );

    let event = json!([{ "listen": "test", "script": { "exec": "pm.datasets('a')" } }]);
    let mut source = with_items(json!([{ "name": "A", "item": [], "event": event }]));
    source["event"] = event;
    let plan = planned(&source);
    for (path, place) in [("opencollection.yml", "Tests"), ("A/folder.yml", "A")] {
        assert!(
            file(&plan, path)["request"]["scripts"][0]["code"]
                .as_str()
                .unwrap()
                .starts_with("// IamApi")
        );
        assert_eq!(
            line(&plan, place),
            (
                Degraded,
                vec!["import.script_calls calls=pm.datasets name=Tests".into()]
            )
        );
    }
}

/// Fait pour nuire : très long, très imbriqué. Une passe suffit, sans récursion.
#[test]
fn a_hostile_script_costs_no_more_than_its_length() {
    let many = |text: &str| text.repeat((1 << 20) / text.len());
    for code in [
        many("("),
        many("pm.sendRequest("),
        many("{key:'value',"),
        many("`${"),
        many("pm.expect(pm.response)."),
        many("a='b'+"),
        many("token,'b',"),
        "(".repeat(300_000) + &")".repeat(300_000),
        many("let a,b;pm.x;"),
        many("// token='x' "),
    ] {
        let _ = imported(POST, &code);
    }
}

/// Serveur de l'essai : un écho pour `sendRequest`, sans réseau.
pub(super) struct Echo;

impl Host for Echo {
    async fn send(&self, request: Outgoing) -> crate::error::Result<Incoming> {
        let body =
            json!({ "method": request.method, "body": request.body, "headers": request.headers });
        Ok(Incoming {
            status: if request.url.ends_with("/absent") {
                404
            } else {
                200
            },
            reason: "OK".into(),
            headers: vec![("X-A".into(), "ok".into())],
            body: body.to_string(),
            ..Incoming::default()
        })
    }

    async fn run_request(&self, path: String, written: Vec<script::Change>) -> script::Ran {
        let written = written.into_iter();
        let written: Vec<_> = written.map(|one| (one.name, one.value)).collect();
        let answer = (path != "sautee").then(|| Incoming {
            status: 200,
            reason: "OK".into(),
            headers: vec![("X-A".into(), "ok".into())],
            body: format!(
                "{{ \"path\": \"{path}\", \"written\": {} }}",
                json!(written)
            ),
            ..Incoming::default()
        });
        script::Ran {
            answer: Ok(answer.map_or(script::Answered::Skipped, script::Answered::Response)),
            changes: Vec::new(),
            secrets: Vec::new(),
        }
    }
}

/// Postman n'exporte pas l'identifiant des requêtes : il reste un chemin à écrire, et rien d'autre.
#[tokio::test]
async fn a_called_request_only_needs_its_path() {
    let code = "const one = await pm.execution.runRequest('12-ab', { variables: { qui: 'ada', neuve: 1 } });
bru.setVar('vu', [one.code, one.status, one.json().path, one.json().written.length, one.headers.get('x-a'), one.text().slice(0, 9)]);
bru.setVar('nul', await pm.execution.runRequest('34-cd'));";
    let code = format!("bru.setVar('qui', 'avant');\n{code}");
    let (kept, reasons) = translated(PRE, &code);
    let calls = "import.script_calls calls=pm.execution.runRequest name=Pre-request";
    assert_eq!(reasons, [calls, "import.script_request name=Pre-request"]);
    let lines = kept.lines().skip(1);
    let lines: Vec<_> = lines
        .map(|line| line.strip_prefix("// ").unwrap())
        .collect();
    let code = lines
        .join("\n")
        .replace("12-ab", "a/b")
        .replace("34-cd", "sautee");
    let mut runner = Runner::with_program(Default::default());
    let outcome = runner.run(&job(&code, false), &Echo).await.unwrap();
    assert!(outcome.failure.is_none(), "{code}");
    assert_eq!(
        written(&outcome, "vu"),
        Some(json!([200, "OK", "a/b", 2, "ok", "{ \"path\":"]))
    );
    assert_eq!(written(&outcome, "nul"), Some(Value::Null));
    assert_eq!(written(&outcome, "qui"), Some(json!("avant")));
    assert_eq!(written(&outcome, "neuve"), None);
}

pub(super) fn job(code: &str, is_after: bool) -> Job {
    let request = script::Request {
        name: "a".into(),
        method: "GET".into(),
        url: "https://a.test:81/v1?q=abc".into(),
        headers: vec![("X-Old".into(), "1".into())],
        ..script::Request::default()
    };
    let body = r#"{"id":7,"access_token":"abc","items":[{"id":1,"name":"un"}]}"#;
    let response = script::Response {
        status: 200,
        reason: "OK".into(),
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            ("ETag".into(), "1".into()),
        ],
        body: body.into(),
        body_size: body.len() as u64,
        ..script::Response::default()
    };
    Job {
        script: script::Script {
            origin: script::Origin::Request,
            file: RelPath::new("a.yml").unwrap(),
            code: code.into(),
        },
        root: None,
        collection: "Essai".into(),
        environment: Some("Recette".into()),
        variables: [
            ("portee", script::Scope::Collection),
            ("portee", script::Scope::Environment),
        ]
        .into_iter()
        .map(|(name, scope)| script::Variable {
            scope,
            name: name.into(),
            value: script::Content::Literal(json!(if scope == script::Scope::Collection {
                "loin"
            } else {
                "près"
            })),
        })
        .collect(),
        secrets: Vec::<Secret>::new(),
        timeout: script::DEFAULT_TIMEOUT,
        lang: crate::i18n::Lang::Fr,
        request,
        response: is_after.then_some(response),
    }
}

async fn played(runner: &mut Runner, listen: &str, code: &str) -> Outcome {
    let (code, reasons) = translated(listen, code);
    assert!(reasons.is_empty(), "{reasons:?}\n{code}");
    played_as(runner, &job(&code, listen == POST)).await
}

pub(super) async fn played_as(runner: &mut Runner, job: &Job) -> Outcome {
    let outcome = runner.run(job, &Echo).await.unwrap();
    if let Some(failure) = &outcome.failure {
        panic!("{}\n{}", failure.message, job.script.code);
    }
    outcome
}

pub(super) fn written(outcome: &Outcome, name: &str) -> Option<Value> {
    outcome
        .variables
        .iter()
        .find(|one| one.name == name)?
        .value
        .clone()
}

/// Chaque ligne est un test Postman, et s'il doit réussir.
const VERDICTS: &[(&str, bool)] = &[
    ("pm.response.to.have.status(200)", true),
    ("pm.response.to.have.status(201)", false),
    ("pm.response.to.have.status('OK')", true),
    ("const code = 200; pm.response.to.have.status(code)", true),
    ("const code = 404; pm.response.to.have.status(code)", false),
    ("pm.response.to.not.be.error", true),
    ("pm.response.to.be.success", true),
    ("pm.response.to.be.notFound", false),
    ("pm.response.to.be.json", true),
    ("pm.response.to.not.be.json", false),
    ("pm.response.to.have.jsonBody('items[0].name', 'un')", true),
    (
        "pm.response.to.have.jsonBody('items[0].name', 'deux')",
        false,
    ),
    ("pm.response.to.have.jsonBody('absent')", false),
    (
        "pm.response.to.have.jsonSchema({ type: 'object', required: ['id'] })",
        true,
    ),
    (
        "pm.response.to.have.jsonSchema({ type: 'object', required: ['absent'] })",
        false,
    ),
    ("pm.response.to.have.header('content-TYPE')", true),
    ("pm.response.to.have.header('X-Absent')", false),
    ("pm.response.to.not.have.header('X-Absent')", true),
    ("pm.response.to.have.header('ETag', '2')", false),
    (
        "pm.response.to.have.body(); pm.response.to.be.withBody",
        true,
    ),
    ("pm.response.to.have.body(/\"id\":7/)", true),
    (
        "pm.expect(pm.response.json().items).to.be.an('array').that.is.not.empty",
        true,
    ),
    (
        "pm.expect(pm.variables.get('portee')).to.equal('près')",
        true,
    ),
    ("pm.expect(pm.variables.has('absente')).to.be.false", true),
    (
        "pm.expect(pm.variables.toObject().portee).to.equal('près')",
        true,
    ),
    (
        "pm.expect(pm.variables.replaceIn('{{portee}}!')).to.equal('près!')",
        true,
    ),
    (
        "pm.expect(pm.variables.replaceIn('{{$guid}}')).to.have.lengthOf(36)",
        true,
    ),
    ("pm.expect(pm.environment.name).to.equal('Recette')", true),
    (
        "pm.expect(pm.request.url.getHost() + pm.request.url.getPath()).to.equal('a.test/v1')",
        true,
    ),
    (
        "const res = pm.response.json(); pm.expect(res.id + pm.response.code).to.equal(207)",
        true,
    ),
    (
        "pm.expect(_.size(pm.response.json().items)).to.equal(1)",
        true,
    ),
    (
        "pm.expect(CryptoJS.MD5('a').toString()).to.equal('0cc175b9c0f1b6a831c399e269772661'.slice(0, 32))",
        true,
    ),
];

#[tokio::test]
async fn translated_tests_give_the_verdict_of_postman() {
    let mut runner = Runner::new().unwrap();
    for (check, passes) in VERDICTS {
        let outcome = played(
            &mut runner,
            POST,
            &format!("pm.test('t', () => {{ {check} }})"),
        )
        .await;
        let failure = outcome.tests[0]
            .failure
            .as_ref()
            .map(|one| one.message.clone());
        assert_eq!(failure.is_none(), *passes, "{check} : {failure:?}");
    }
}

#[tokio::test]
async fn invalid_json_fails_the_test_that_reads_it() {
    let (code, _) = translated(POST, "pm.test('json', () => { pm.response.json() })");
    let mut job = job(&code, true);
    job.response.as_mut().unwrap().body = "xyz".into();
    let outcome = Runner::new().unwrap().run(&job, &Echo).await.unwrap();
    assert!(outcome.failure.is_none());
    assert!(outcome.tests[0].failure.is_some());
}

#[tokio::test]
async fn legacy_tests_are_all_played() {
    let code = "var data = JSON.parse(responseBody);\ntests[\"Status 200\"] = responseCode.code === 200;\ntests['faux'] = data.id === 8\npostman.setEnvironmentVariable(\"id\", data.id)";
    let outcome = played(&mut Runner::new().unwrap(), POST, code).await;
    let verdicts: Vec<_> = outcome
        .tests
        .iter()
        .map(|one| (one.name.as_str(), one.failure.is_none()))
        .collect();
    assert_eq!(verdicts, [("Status 200", true), ("faux", false)]);
    assert_eq!(written(&outcome, "id"), Some(json!(7)));
}

#[tokio::test]
async fn a_token_is_fetched_as_in_postman() {
    let code = r#"
const url = 'https://a.test/jeton';
pm.sendRequest({ url, method: 'POST',
  header: ['X-B: c:d', { key: 'X-C', value: 'e' }],
  body: { mode: 'urlencoded', urlencoded: [{ key: 'grant type', value: 'a&b' }, { key: 'non', value: 'x', disabled: true }] }
}, (err, res) => {
  if (err) { console.log(err); return; }
  pm.environment.set('recu', { ...res.json(), code: res.code, a: res.headers.get('x-a') });
});
pm.sendRequest('https://a.test/absent', function (err, response) {
  pm.environment.set('absent', [err, response.code, response.text().length > 0]);
});
const seul = await pm.sendRequest({ url, method: 'PUT', body: { mode: 'raw', raw: '{"a":1}', options: { raw: { language: 'json' } } } });
pm.environment.set('seul', seul.json());
"#;
    let outcome = played(&mut Runner::new().unwrap(), PRE, code).await;
    let received = written(&outcome, "recu").unwrap();
    assert_eq!(
        (&received["method"], &received["body"]),
        (&json!("POST"), &json!("grant%20type=a%26b"))
    );
    assert_eq!(
        (&received["code"], &received["a"]),
        (&json!(200), &json!("ok"))
    );
    let headers = received["headers"].to_string();
    for one in [
        r#"["X-B","c:d"]"#,
        r#"["X-C","e"]"#,
        r#"["Content-Type","application/x-www-form-urlencoded"]"#,
    ] {
        assert!(headers.contains(one), "{headers}");
    }
    assert_eq!(written(&outcome, "absent"), Some(json!([null, 404, true])));
    let alone = written(&outcome, "seul").unwrap();
    assert_eq!(alone["body"], r#"{"a":1}"#);
    assert!(alone["headers"].to_string().contains("application/json"));
}

#[tokio::test]
async fn the_request_is_changed_before_it_leaves() {
    let code = "pm.request.headers.add({ key: 'X-Region', value: 'eu' });\npm.request.headers.upsert('X-Old: 2');\npm.request.headers.add({ key: 'X-No', value: 'a' });\npm.request.headers.remove('X-No');\npm.execution.skipRequest();";
    let outcome = played(&mut Runner::new().unwrap(), PRE, code).await;
    let mut headers = outcome.request.headers.clone();
    headers.sort();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        headers,
        [
            ("X-No".into(), None),
            ("X-Old".into(), some("2")),
            ("X-Region".into(), some("eu"))
        ]
    );
    assert!(outcome.request.skip_request);
}

/// Le modèle et ses données partent tels quels : c'est la page qui les rend, comme dans Postman.
#[tokio::test]
async fn a_visualizer_becomes_a_page() {
    let code = "const rows = pm.response.json();
pm.visualizer.set(`<li>{{#each rows}}{{this}}{{/each}}</li>`, { rows });
const { visualizer } = { visualizer: pm.visualizer };
visualizer.clear();
pm.visualizer.set('<b>{{n}}</b>', { n: rows.length ?? 0 }, { noEscape: true });";
    let (code, reasons) = translated(POST, code);
    assert!(reasons.is_empty(), "{reasons:?}\n{code}");
    let mut runner = Runner::with_program(Default::default());
    let outcome = runner.run(&job(&code, true), &Echo).await.unwrap();
    if let Some(failure) = &outcome.failure {
        panic!("{}\n{code}", failure.message);
    }
    let page = outcome.page.unwrap();
    assert_eq!(page.template, "<b>{{n}}</b>");
    assert_eq!(
        (page.data, page.options),
        (json!({"n": 0}), json!({"noEscape": true}))
    );
}
