//! `iamapi script`, telle qu'on la lance.

use super::*;
use crate::bench::{Shown, serve};
use crate::text;
use iamapi_core::error::Code;

fn shown(bench: &Bench, args: &[&str]) -> Shown {
    let mut command = Command::new(bench.program());
    command.arg("script").args(args).current_dir(bench.root());
    Shown::of(command.output().unwrap())
}

const SETTING: &str = r#"{
  "variables": { "Environment": { "base": "http://{{hote}}", "hote": "h" } },
  "secrets": { "Environment": { "jeton": "s3cr3t-long", "absent": null } },
  "request": { "method": "PUT", "headers": [["X-A", "b"]] },
  "response": { "status": 418, "body": "{\"id\":7}" }
}"#;

#[test]
fn a_script_plays_with_a_dummy_request_and_response() {
    let bench = Bench::with_collection();
    bench.write("r.json", SETTING);
    bench.write("lib.js", "module.exports = 'module'");
    bench.write(
        "a.js",
        "console.log(bru.getEnvVar('base'), req.getMethod(), res.status, res.body.id, require('./lib'), typeof bru.getEnvVar('absent'));
         console.log('é\\u001b[2J\\nligne', bru.getEnvVar('jeton')); test('bon', () => {});",
    );
    let done = shown(&bench, &["a.js", "--with", "r.json"]);
    let output = String::from_utf8(done.output).unwrap();
    assert_eq!(
        output,
        "http://h PUT 418 7 module undefined\né\\u{1b}[2J\nligne •••\n"
    );
    assert_eq!((done.code, &*done.errors), (0, "✓ bon\n"));
}

#[test]
fn a_failure_is_explained_with_its_place() {
    let bench = Bench::new();
    bench.write(
        "a.js",
        "test('faux', () => {\n  expect(1).to.equal(2);\n});\nrien;\n",
    );
    let done = shown(&bench, &["a.js"]);
    let exception = text(Code::ScriptException, []);
    let expected = format!(
        "✗ faux\n{exception}\nAssertionError: expected 1 to equal 2\n    a.js:2:16\n    a.js:1:1
     1 | test('faux', () => {{\n     2 |   expect(1).to.equal(2);\n     3 | }});
{exception}\nReferenceError: rien is not defined\n    a.js:4:1
     1 | test('faux', () => {{\n     2 |   expect(1).to.equal(2);\n     3 | }});\n     4 | rien;\n     5 | \n"
    );
    assert_eq!((done.code, &*done.errors), (1, &*expected));
}

/// Le serveur choisit la taille du journal, pas l'issue des tests.
#[test]
fn a_large_answer_in_the_log_does_not_hide_a_failed_test() {
    let bench = Bench::new();
    bench.write(
        "a.js",
        "console.log(res.getBody()); test('le statut est 200', () => { expect(res.getStatus()).to.equal(200) });",
    );
    let setting = |length| {
        let body = "x".repeat(length);
        format!("{{\"response\":{{\"status\":500,\"body\":\"{body}\"}}}}")
    };
    for length in [1000, 1_100_000] {
        bench.write("r.json", &setting(length));
        let done = shown(&bench, &["a.js", "--with", "r.json"]);
        assert_eq!(done.code, 1, "{length}");
        assert!(done.errors.contains("✗ le statut est 200\n"), "{length}");
    }
}

#[test]
fn the_command_really_sends_and_stops_at_its_deadline() {
    let (port, received) = serve(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec());
    let bench = Bench::new();
    bench.write(
        "a.js",
        &format!("console.log((await bru.sendRequest('http://127.0.0.1:{port}/x')).data)"),
    );
    let done = shown(&bench, &["a.js"]);
    assert_eq!(
        (done.code, &*done.output),
        (0, &b"ok\n"[..]),
        "{}",
        done.errors
    );
    assert!(received.recv().unwrap().starts_with(b"GET /x HTTP/1.1\r\n"));

    bench.write("b.js", "console.log('avant'); for (;;) {}");
    let done = shown(&bench, &["b.js", "--timeout", "5"]);
    let expected = text(Code::ScriptTimeout, [("seconds", "5")]) + "\n";
    assert_eq!(
        (done.code, &*done.output, &*done.errors),
        (1, &b"avant\n"[..], &*expected)
    );
}

#[test]
fn an_unusable_file_is_named() {
    let bench = Bench::new();
    bench.write("a.js", "");
    bench.write("mal.json", "{\"reponse\":{}}");
    let absent = text(Code::StoreRead, [("path", "absent.js")]);
    let unusable = text(Code::CliOptionValue, [("name", "--with")]);
    let with = ["a.js", "--with", "mal.json"];
    for (args, expected) in [(&["absent.js"][..], absent), (&with, unusable)] {
        let done = shown(&bench, args);
        assert_eq!((done.code, done.errors), (2, expected + "\n"));
    }
}
