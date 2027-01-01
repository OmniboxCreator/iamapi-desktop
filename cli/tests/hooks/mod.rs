use super::*;

mod assertions;
mod bytes;
mod called;
mod cookies;
mod network;
mod postman;
mod vault;

fn parents(bench: &Bench, sequential: bool) {
    let flow = if sequential { "sequential" } else { "sandwich" };
    bench.write(
        "opencollection.yml",
        &format!(
            r#"info:
  name: Demo
extensions:
  bruno:
    scripts:
      flow: {flow}
request:
  scripts:
    - type: before-request
      code: bru.setVar('trace', bru.getVar('prefix'))
    - type: after-response
      code: bru.setVar('trace', bru.getVar('trace') + 'c')
    - type: tests
      code: console.log('suite-C')
"#
        ),
    );
    bench.write(
        "a/folder.yml",
        r#"request:
  scripts:
    - type: before-request
      code: bru.setVar('trace', bru.getVar('trace') + 'F')
    - type: after-response
      code: bru.setVar('trace', bru.getVar('trace') + 'f')
    - type: tests
      code: console.log('suite-F')
"#,
    );
}

fn request(bench: &Bench, port: u16, sequential: bool) {
    let expected = if sequential { "CFRcfr" } else { "CFRrfc" };
    bench.request(
        "a/r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{trace}}}}"),
        &format!(
            r#"runtime:
  scripts:
    - type: before-request
      code: |
        bru.setVar('trace', bru.getVar('trace') + 'R')
        req.setHeader('X-Trace', bru.getVar('trace'))
        req.setMethod('POST')
        req.setBody('payload')
    - type: after-response
      code: |
        bru.setVar('trace', bru.getVar('trace') + 'r')
        res.setBody({{value: res.getBody()}})
    - type: tests
      code: |
        test('ordre', () => expect(bru.getVar('trace')).to.equal('{expected}'))
        test('réponse', () => expect(res.body.value).to.equal('ok'))
        console.log('journal')
"#
        ),
    );
}

#[test]
fn inherited_hooks_share_state_and_keep_stdout_clean() {
    for sequential in [false, true] {
        let (port, received) = serve(ok);
        let bench = Bench::new();
        parents(&bench, sequential);
        request(&bench, port, sequential);
        let shown = bench.run(&["a/r.yml", "--scripts", "--var", "prefix=C"]);
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert_eq!(shown.output, b"ok");
        assert!(
            shown.errors.contains("✓ ordre") && shown.errors.contains("journal"),
            "{}",
            shown.errors
        );
        let order = shown
            .errors
            .lines()
            .filter(|l| l.starts_with("suite-") || *l == "journal")
            .collect::<Vec<_>>();
        assert_eq!(
            order,
            if sequential {
                ["suite-C", "suite-F", "journal"]
            } else {
                ["journal", "suite-F", "suite-C"]
            }
        );
        let sent = String::from_utf8(received.try_recv().unwrap()).unwrap();
        assert!(
            sent.starts_with("POST /CFR ")
                && sent.to_lowercase().contains("x-trace: cfr")
                && sent.ends_with("payload"),
            "{sent}"
        );
    }
}

#[test]
fn before_failure_prevents_contact_and_requires_opt_in() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        "runtime:\n  scripts:\n    - type: before-request\n      code: throw Error('refus-test')\n",
    );
    let shown = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert!(shown.errors.contains("refus-test"));
    assert!(shown.errors.contains("r.yml:1:"), "{}", shown.errors);
    assert!(received.try_recv().is_err());
    let shown = bench.run(&["r.yml"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(!shown.errors.contains("refus-test"));
    assert!(received.try_recv().is_ok());
}

#[test]
fn credentials_stay_masked_even_if_removed_before_sending() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"  headers:
    - name: Authorization
      value: "Bearer {{token}}"
    - name: Cookie
      value: "s=raw-secret"
runtime:
  scripts:
    - type: before-request
      code: |
        console.log(bru.getVar('token'))
        bru.setVar('copy', req.getHeader('Cookie'))
        req.setHeader('Authorization', 'Bearer written-secret')
        console.log(req.getHeader('Authorization'))
        req.deleteHeader('Cookie')
    - type: after-response
      code: console.log(bru.getVar('copy'))
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts", "--var", "token=runtime-secret"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(!shown.errors.contains("-secret"), "{}", shown.errors);
    assert!(
        String::from_utf8(received.try_recv().unwrap())
            .unwrap()
            .contains("written-secret")
    );
}

#[test]
fn form_fields_keep_their_encoding_and_only_written_templates_are_replaced() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "POST",
        &format!("http://127.0.0.1:{port}/:id"),
        r#"  params:
    - {name: id, type: path, value: '1', disabled: true}
    - {name: id, type: path, value: '2'}
  body:
    type: form-urlencoded
    data:
      - {name: x, value: 'a b'}
runtime:
  scripts:
    - type: before-request
      code: |
        expect(req.getPath()).to.equal('/:id')
        expect(req.getHeader('Content-Type')).to.equal('application/x-www-form-urlencoded')
        let body = req.getBody()
        body.push({name:'y',value:'{{token}}'}, {name:'z',value:['{{','secret}}'].join('')})
        req.setBody(body)
"#,
    );
    let vars = [
        "r.yml",
        "--scripts",
        "--var",
        "token=t 1",
        "--var",
        "secret=non",
    ];
    let shown = bench.run(&vars);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = String::from_utf8(received.try_recv().unwrap()).unwrap();
    assert!(sent.ends_with("x=a+b&y=t+1&z=%7B%7Bsecret%7D%7D"), "{sent}");
}

#[test]
fn the_assertion_fixture_runs_all_operators() {
    let source = include_str!(
        "../../../fixtures/collections/boutique/Scripts et vérifications/Assertions.yml"
    );
    let body=br#"{"neq":200,"gt":2,"gte":1,"lt":1,"lte":500,"in":201,"notIn":201,"contains":"le livre","notContains":"ok","length":[1,2,3],"matches":"Livre","notMatches":"Livre","startsWith":"L'article","endsWith":"le d\u00e9sert","between":299,"isEmpty":[],"isNotEmpty":[1],"isNull":null,"isDefined":false,"isTruthy":true,"isFalsy":false,"isJson":{"x":1},"isNumber":1,"isString":"a","isBoolean":true,"isArray":[]}"#;
    let (port, _) = serve(reply("Content-Type: application/json\r\n", body));
    let bench = Bench::new();
    bench.write("r.yml", source);
    let shown = bench.run(&[
        "r.yml",
        "--scripts",
        "--var",
        &format!("host=http://127.0.0.1:{port}"),
    ]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✓').count(), 28, "{}", shown.errors);
    assert_eq!(shown.output, body);
}

#[test]
fn hostile_scripts_stay_literal_in_templates_and_assertions() {
    let cases: Vec<_> = include_str!("../script/hostiles.txt")
        .split("\n### ")
        .skip(1)
        .map(|case| case.split_once('\n').unwrap().1.trim())
        .collect();
    assert_eq!(cases.len(), 84);
    let body = serde_json::to_string(&cases).unwrap();
    let (port, _) = serve(reply("Content-Type: application/json\r\n", body.as_bytes()));
    let bench = Bench::new();
    let mut runtime = String::from("runtime:\n  assertions:\n");
    for (index, code) in cases.iter().enumerate() {
        let expression = serde_json::to_string(code).unwrap();
        runtime.push_str(&format!(
            "    - {{expression: 'res.body[{index}]', operator: eq, value: '{{{{case{index}}}}}'}}\n    - {{expression: {expression}, operator: isUndefined, description: unsafe{index}}}\n"
        ));
    }
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        &runtime,
    );
    let mut args = vec!["r.yml".to_owned(), "--scripts".to_owned()];
    for (index, code) in cases.iter().enumerate() {
        args.extend(["--var".into(), format!("case{index}={code}")]);
    }
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let shown = bench.run(&args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(
        shown.errors.matches("Expected a path such as").count(),
        cases.len(),
        "{}",
        shown.errors
    );
    assert_eq!(shown.errors.matches('✓').count(), cases.len());
    assert_eq!(shown.output, body.as_bytes());
}

#[test]
fn failed_assertions_keep_the_response_and_never_execute_input() {
    let (port, _) = serve(reply("", br#"{"rows":[{"name":"ab"}]}"#));
    let bench = Bench::new();
    bench.request("r.yml","GET",&format!("http://127.0.0.1:{port}/"),r#"runtime:
  assertions:
    - {expression: res.status, operator: eq, value: '403'}
    - {expression: 'res.body.rows[0].name', operator: eq, value: '{{expected}}'}
    - {expression: 'res.body.constructor.constructor("console.log(12345)")()', operator: isUndefined}
    - {expression: res.body, operator: 'unknown', value: '");console.log(12345);//'}
    - {expression: res.status, operator: eq, value: '404', disabled: true}
  scripts:
    - type: tests
      code: |
        const { summary, results } = await bru.getAssertionResults()
        test('last', () => {
          expect(res.status).to.equal(200)
          expect(summary.failed).to.equal(3)
          expect(results[0].lhsExpr).to.equal('res.status')
        })
"#);
    let shown = bench.run(&["r.yml", "--scripts", "--var", "expected=ab"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✗').count(), 3, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✓').count(), 2, "{}", shown.errors);
    assert!(!shown.errors.lines().any(|line| line == "12345"));
    assert_eq!(shown.output, br#"{"rows":[{"name":"ab"}]}"#);
}

#[test]
fn response_paths_and_extractions_share_data_but_never_evaluate_it() {
    let body = br#"{"rows":[{"id":"{{token}}","n":1},{"n":2}]}"#;
    let (port, _) = serve(reply("", body));
    let bench = Bench::new();
    bench.write(
        "opencollection.yml",
        r#"info:
  name: Demo
request:
  actions:
    - type: set-variable
      phase: after-response
      selector: {expression: res.status, method: jsonq}
      variable: {name: status, scope: collection}
"#,
    );
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"runtime:
  actions:
    - type: set-variable
      phase: after-response
      selector: {expression: 'res.body.rows[0].id', method: jsonq}
      variable: {name: id, scope: runtime}
    - type: set-variable
      phase: after-response
      selector: {expression: res.status, method: jsonq}
      variable: {name: ignored, scope: runtime}
      disabled: true
  assertions:
    - {expression: "res('..n')", operator: eq, value: '[1,2]'}
    - {expression: 'res.body.rows[0].id', operator: eq, value: '{{id}}'}
  scripts:
    - type: tests
      code: |
        test('extracted', () => {
          expect(bru.getVar('id')).to.equal('{{token}}')
          expect(bru.getCollectionVar('status')).to.equal(200)
          expect(bru.hasVar('ignored')).to.equal(false)
        })
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts", "--var", "token=wrong"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✓').count(), 3, "{}", shown.errors);
    assert_eq!(shown.output, body);
}

/// Un secret peut recevoir une extraction, et reste masqué dans tout ce que disent les scripts d'après. Un nom qu'aucun script ne
/// pourrait écrire est refusé avant l'envoi.
#[test]
fn secret_paths_receive_extractions_and_later_scripts_never_log_them() {
    let (port, received) = serve(reply("X-Jeton: jeton-extrait\r\n", b"ok"));
    let bench = Bench::new();
    let url = format!("http://127.0.0.1:{port}/");
    for (name, code) in [("cred", 0), ("cred.token", 0), ("two words", 1)] {
        let runtime = format!(
            r#"runtime:
  variables:
    - name: cred
      secret: true
  actions:
    - type: set-variable
      phase: after-response
      selector: {{expression: 'res.headers["X-Jeton"]', method: jsonq}}
      variable: {{name: '{name}', scope: runtime}}
  scripts:
    - type: tests
      code: console.log('lu', bru.getVar('{name}') === res.getHeader('X-Jeton'), bru.getVar('{name}'))
"#
        );
        bench.request("r.yml", "GET", &url, &runtime);
        let shown = bench.run(&["r.yml", "--scripts"]);
        assert_eq!(shown.code, code, "{name} : {}", shown.errors);
        assert_eq!(received.try_recv().is_ok(), code == 0, "{name}");
        assert!(!shown.errors.contains("jeton-extrait"), "{}", shown.errors);
        assert_eq!(
            shown.errors.contains("lu true •••"),
            code == 0,
            "{}",
            shown.errors
        );
    }
}

#[test]
fn a_missing_comparison_value_is_not_an_empty_string() {
    let (port, _) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"runtime:
  assertions:
    - {expression: res.body, operator: contains}
    - {expression: res.body, operator: contains, value: ''}
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✓').count(), 1, "{}", shown.errors);
    assert_eq!(shown.errors.matches('✗').count(), 1, "{}", shown.errors);
    assert!(!shown.errors.contains("request.yml:"));
}

#[test]
fn refused_axios_requests_never_expose_credentials_in_errors_or_logs() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"runtime:
  scripts:
    - type: before-request
      code: |
        const headers = {Authorization: 'Bearer credential-marker'}
        console.log(headers)
        await axios.get('http://refuse.test/', {headers})
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(
        !shown.errors.contains("credential-marker"),
        "{}",
        shown.errors
    );
    assert!(received.try_recv().is_err());
}

#[test]
fn credential_templates_mask_initial_values_and_changes_in_the_same_script() {
    let (port, _) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"  headers:
    - {name: Authorization, value: 'Bearer {{x}}'}
runtime:
  scripts:
    - type: before-request
      code: |
        bru.setVar('x', 'changed-marker')
        console.log(bru.interpolate(req.getHeader('Authorization')))
        req.setHeader('Proxy-Authorization', 'Bearer {{arg}}')
        console.log(bru.interpolate(req.getHeader('Proxy-Authorization')))
        bru.setVar('object', {token:'nested-marker'})
        req.setHeader('Cookie', 's={{object.token}}')
        console.log(bru.interpolate(req.getHeader('Cookie')))
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts", "--var", "arg=initial-marker"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(!shown.errors.contains("-marker"), "{}", shown.errors);
}

#[test]
fn scripts_see_request_tags_and_inherited_auth_before_and_after_sending() {
    for (folder, mode) in [("auth: inherit", "bearer"), ("headers: []", "none")] {
        let (port, _) = serve(ok);
        let bench = Bench::new();
        bench.write(
            "opencollection.yml",
            "info:\n  name: Demo\nrequest:\n  auth:\n    type: bearer\n    token: private-key\n",
        );
        bench.write("a/folder.yml", &format!("request:\n  {folder}\n"));
        bench.write(
            "a/r.yml",
            &format!(
                r#"info:
  name: Demo
  type: http
  tags: [smoke, été]
http:
  method: GET
  url: http://127.0.0.1:{port}/
  auth: inherit
runtime:
  scripts:
    - type: before-request
      code: |
        expect(req.getExecutionMode()).to.equal('cli')
        expect(req.getAuthMode()).to.equal('{mode}')
        req.tags.pop()
        req.getTags().pop()
        expect(req.getTags().join(',')).to.equal('smoke,été')
    - type: tests
      code: |
        expect(req.getAuthMode()).to.equal('{mode}')
        expect(req.tags.join(',')).to.equal('smoke,été')
        console.log('metadata-ok')
"#
            ),
        );
        let shown = bench.run(&["a/r.yml", "--scripts"]);
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert!(shown.errors.contains("metadata-ok"), "{}", shown.errors);
    }
}

#[test]
fn modules_require_a_separate_permission() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.write("opencollection.yml", "info:\n  name: Demo\n");
    bench.write("node_modules/demo/index.js", "module.exports = 'module'");
    bench.write("helper.js", "module.exports = require('demo')");
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"runtime:
  scripts:
    - type: before-request
      code: req.setHeader('X-Result', require('./helper'))
    - type: tests
      code: expect(require('demo')).to.equal('module')
"#,
    );
    let skipped = bench.run(&["r.yml", "--script-modules"]);
    assert_eq!(skipped.code, 0, "{}", skipped.errors);
    let request = String::from_utf8(received.try_recv().unwrap()).unwrap();
    assert!(!request.to_lowercase().contains("x-result:"));
    let refused = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(refused.code, 1, "{}", refused.errors);
    assert!(received.try_recv().is_err());
    let sent = bench.run(&["r.yml", "--scripts", "--script-modules"]);
    assert_eq!(sent.code, 0, "{}", sent.errors);
    let request = String::from_utf8(received.try_recv().unwrap()).unwrap();
    assert!(request.to_lowercase().contains("x-result: module"));
}

#[test]
fn response_json_can_stay_text_until_replaced() {
    let (port, _) = serve(reply("", br#"{ "id": 42 }"#));
    let bench = Bench::new();
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        r#"runtime:
  scripts:
    - type: before-request
      code: req.disableParsingResponseJson()
    - type: after-response
      code: |
        expect(res.body).to.equal('{ "id": 42 }')
        res.setBody({id: 43})
    - type: tests
      code: expect(res.body.id).to.equal(43)
"#,
    );
    let shown = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.output, br#"{ "id": 42 }"#);
}

#[test]
fn the_runner_can_skip_or_finish_the_current_request() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    let url = format!("http://127.0.0.1:{port}/");
    bench.request(
        "skip.yml",
        "GET",
        &url,
        r#"runtime:
  scripts:
    - type: before-request
      code: bru.runner.skipRequest()
    - type: before-request
      code: throw Error('unreachable')
"#,
    );
    let skipped = bench.run(&["skip.yml", "--scripts"]);
    assert_eq!(skipped.code, 0, "{}", skipped.errors);
    assert!(skipped.output.is_empty());
    assert!(received.try_recv().is_err());

    bench.request(
        "send.yml",
        "GET",
        &url,
        r#"runtime:
  scripts:
    - type: before-request
      code: |
        bru.runner.iterationData.set('n', 42)
        bru.runner.setNextRequest('skip.yml')
        bru.runner.stopExecution()
    - type: after-response
      code: |
        expect(bru.runner.iterationData.get('n')).to.equal(42)
        bru.runner.iterationData.unset('n')
        bru.runner.skipRequest()
    - type: tests
      code: test('iteration', () => expect(bru.runner.iterationData.has('n')).to.equal(false))
"#,
    );
    let sent = bench.run(&["send.yml", "--scripts"]);
    assert_eq!(sent.code, 0, "{}", sent.errors);
    assert_eq!(sent.output, b"ok");
    assert!(sent.errors.contains("✓ iteration"), "{}", sent.errors);
    assert!(received.try_recv().is_ok());
    assert!(received.try_recv().is_err());
}

#[test]
fn scripts_read_typed_globals_without_overriding_local_values() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    bench.request(
        "global.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{v}}}}/{{{{row.n}}}}"),
        r#"runtime:
  variables:
    - name: v
      value: local
  scripts:
    - type: before-request
      code: |
        expect(bru.getGlobalEnvVar('v')).to.equal('shared')
        expect(bru.getGlobalEnvVar('row').n).to.equal(42)
"#,
    );
    let json = r#"{"v":"shared","row":{"n":42}}"#;
    let sent = bench.run(&["global.yml", "--scripts", "--globals", json]);
    assert_eq!(sent.code, 0, "{}", sent.errors);
    assert!(received.try_recv().unwrap().starts_with(b"GET /local/42 "));
}
