//! Les cookies du bocal, lus et écrits par un script dans un vrai processus enfant. Le même proxy local tient lieu des serveurs.

use super::network::{API, OPENAM, run, script, told};
use super::*;
use crate::token::requests;

const SESSION: &str = "AQIC5wM2.session-de-recette";

/// Le portail ouvre la session, l'API la demande.
fn portal(request: &[u8]) -> Vec<u8> {
    let request = String::from_utf8_lossy(request);
    if request.starts_with("GET http://openam.test/login ") {
        let cookie = format!("Set-Cookie: iPlanetDirectoryPro={SESSION}; Path=/; HttpOnly\r\n");
        return reply(&cookie, b"ok")(b"");
    }
    let is_open = request.contains(&format!("\r\nCookie: iPlanetDirectoryPro={SESSION}\r\n"));
    reply("", if is_open { b"ouverte" } else { b"fermee" })(b"")
}

/// Une session ouverte sur un serveur sert sur un autre, comme derrière un portail : le second est à accepter lui aussi.
#[test]
fn a_session_cookie_moves_to_another_server_only_with_an_agreement() {
    let (port, received) = serve(portal);
    let bench = Bench::with_collection();
    let code = "await bru.sendRequest('http://openam.test/login');
const jar = bru.cookies.jar();
const { value } = await jar.getCookie('http://openam.test/', 'iPlanetDirectoryPro');
console.log('lue', value);
await jar.setCookie('http://api.test/', 'iPlanetDirectoryPro', value);";
    let code = script("before-request", code);
    bench.request("r.yml", "GET", "http://api.test/compte", &code);
    let base = ["r.yml", "--scripts", "--allow-host", OPENAM];

    let shown = run(&bench, port, &base);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert!(shown.errors.contains(&told(Code::ScriptServer, API)));
    assert!(shown.errors.contains(&told(Code::CliHost, API)));
    assert_eq!(requests(&received).len(), 1);
    assert!(!shown.errors.contains(SESSION), "{}", shown.errors);

    let shown = run(&bench, port, &[&base[..], &["--allow-host", API]].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.output, b"ouverte");
    assert!(shown.errors.contains("lue •••"), "{}", shown.errors);
    assert_eq!(requests(&received).len(), 2);
}
