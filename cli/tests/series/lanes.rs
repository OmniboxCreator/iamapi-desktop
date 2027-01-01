//! Plusieurs itérations de front, et ce que les requêtes d'une série partagent ou non.

use super::*;
use crate::token::{oauth2, protected};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Barrier};

/// `/login/<qui>` ouvre une session, et attend que les deux files y soient ; le reste rend les cookies reçus.
fn twofold() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let both = Arc::new(Barrier::new(2));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, both) = (stream.unwrap(), Arc::clone(&both));
            std::thread::spawn(move || {
                let reader = BufReader::new(stream.try_clone().unwrap());
                let lines = reader.lines().map_while(std::result::Result::ok);
                let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let path = head[0].split(' ').nth(1).unwrap();
                let (mut set, mut body) = (String::new(), String::new());
                if let Some(who) = path.strip_prefix("/login/") {
                    both.wait();
                    set = format!("Set-Cookie: session={who}; Path=/\r\n");
                } else {
                    let cookies = head
                        .iter()
                        .filter(|line| line.to_lowercase().starts_with("cookie:"));
                    body = cookies.cloned().collect();
                }
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 200 OK\r\n{set}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
                let _ = stream.write_all(answer.as_bytes());
            });
        }
    });
    address
}

/// Chaque file a sa session et ses variables ; une requête appelée par un script aussi. Chaque ligne dit son itération.
#[test]
fn two_lanes_never_share_a_session() {
    let url = twofold();
    let bench = Bench::with_collection();
    let keep = script("after-response", "bru.setVar('moi', bru.getVar('qui'))");
    bench.request("1.yml", "GET", &format!("{url}/login/{{{{qui}}}}"), &keep);
    let called = script(
        "tests",
        "test('appelée', () => expect(bru.runner.iterationData.get('qui')).to.equal(bru.getVar('moi')))",
    );
    bench.request("appel/autre.yml", "GET", &format!("{url}/autre"), &called);
    let own = "const autre = await bru.runRequest('appel/autre');
        test('la sienne', () => {
            const session = 'session=' + bru.runner.iterationData.get('qui');
            expect(res.getBody()).to.contain(session);
            expect(autre.data).to.contain(session);
            expect(bru.getVar('moi')).to.equal(bru.runner.iterationData.get('qui'));
        });
        console.log('fini');";
    bench.request("2.yml", "GET", &format!("{url}/moi"), &script("tests", own));
    bench.write("qui.csv", "qui\nalice\nbob\n");
    let args = [
        "1.yml",
        "2.yml",
        "--scripts",
        "--data",
        "qui.csv",
        "--parallel",
        "2",
    ];
    let (shown, report) = play(&bench, &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    for iteration in 0..2 {
        let checks = &report["entries"][iteration * 2 + 1]["checks"];
        let names = [&checks[0]["name"], &checks[1]["name"]];
        assert_eq!(names, ["appel/autre › appelée", "la sienne"], "{report:#}");
        let rank = iteration + 1;
        for line in [
            format!("[{rank}/2] 2 › fini"),
            format!("[{rank}/2] ✓ GET 2 · 200 · "),
        ] {
            let mut lines = shown.errors.lines();
            assert!(
                lines.any(|one| one.starts_with(&line)),
                "{line} : {}",
                shown.errors
            );
        }
    }
}

/// Un test en échec dans une requête appelée fait échouer celle qui l'appelle, même si son script l'ignore.
#[test]
fn a_failed_test_of_a_called_request_fails_its_caller() {
    let (port, _) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/");
    let wrong = script("tests", "test('faux', () => expect(1).to.equal(2))");
    bench.request("appel/autre.yml", "GET", &url, &wrong);
    let call = script("before-request", "await bru.runRequest('appel/autre')");
    bench.request("r.yml", "GET", &url, &call);
    let (shown, report) = play(&bench, &["r.yml", "--scripts", "--iteration-count", "1"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(outcomes(&report), ["0 r.yml failed"]);
    let check = &report["entries"][0]["checks"][0];
    assert_eq!(check["name"], "appel/autre › faux");
    assert!(
        shown.errors.contains("    ✗ appel/autre › faux\n"),
        "{}",
        shown.errors
    );
}

/// Un jeton OAuth 2.0 obtenu sert à toute la série, toutes files comprises.
#[test]
fn a_token_is_asked_for_once_per_series() {
    let (port, received) = serve(protected);
    let bench = Bench::with_secret(SENTINEL);
    let auth = oauth2("client_credentials", port, "");
    for name in ["a.yml", "b.yml"] {
        let url = format!("http://127.0.0.1:{port}/{name}");
        bench.request(name, "GET", &url, &auth);
    }
    let args = [".", "--iteration-count", "3", "--parallel", "3"];
    let shown = bench.with_passphrase(&args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    let asked = sent.iter().filter(|one| one.starts_with("POST /jeton"));
    assert_eq!((asked.count(), sent.len()), (1, 7));
    shown.hides(SENTINEL);
}
