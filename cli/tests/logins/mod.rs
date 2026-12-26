//! Authentifications par défi : l'accord que demande la session ouverte sur ce poste, et ce qui s'en montre.

use crate::bench::{Bench, echo, ok, serve};
use crate::token::requests;
use crate::{SENTINEL, text};
use iamapi_core::error::Code;

/// Une requête reçue ne livre pas la session du poste à l'adresse qu'elle choisit : il faut un accord pour chaque serveur, et ce
/// poste n'est pas une exception.
#[test]
fn the_open_session_needs_consent_for_each_server() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let host = format!("http://127.0.0.1:{port}");
    let codes = [Code::LoginSessionUnconfirmed, Code::CliSession];
    let params = [("scheme", "http"), ("host", &host["http://".len()..])];
    let expected = codes.map(|code| text(code, params)).join("\n");
    for auth in ["type: ntlm", "type: ntlm\n    domain: \"negotiate:\""] {
        let url = format!("{host}/");
        bench.request("r.yml", "GET", &url, &format!("  auth:\n    {auth}\n"));
        for accepted in [&[][..], &["--allow-session", "http://127.0.0.1:9"]] {
            let shown = bench.run(&[&["r.yml"], accepted].concat());
            assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
        }
    }
    assert!(requests(&received).is_empty());

    // Accordée, elle attend encore qu'on la demande : ce serveur ne demande rien.
    bench.request(
        "r.yml",
        "GET",
        &format!("{host}/"),
        "  auth:\n    type: ntlm\n",
    );
    let shown = bench.run(&["r.yml", "--allow-session", &host]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert!(
        sent.len() == 1 && !sent[0].contains("Authorization"),
        "{sent:?}"
    );
}

/// Le serveur répète tout ce qu'il a reçu.
#[test]
fn a_login_shows_its_method_and_neither_the_password_nor_the_answer() {
    let (port, received) = serve(|request: &[u8]| {
        let text = String::from_utf8_lossy(request).into_owned();
        match text.contains("\r\nAuthorization: Digest ") {
            true => echo(request),
            // Ce serveur ferme chaque connexion.
            false => "HTTP/1.1 401 x\r\nWWW-Authenticate: Digest realm=r, nonce=n, qop=auth\r\nConnection: close\r\n\
                      Content-Length: 0\r\n\r\n"
                .into(),
        }
    });
    let bench = Bench::with_secret(SENTINEL);
    let auth = "  auth:\n    type: digest\n    username: ada\n    password: \"{{s}}\"\n";
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{port}/"), auth);

    let shown = bench.with_passphrase(&["r.yml", "-v"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    let (_, proof) = sent.last().unwrap().split_once("response=\"").unwrap();
    shown.hides(proof.split('"').next().unwrap());
    shown.hides(SENTINEL);
    let used = text(Code::CliLogin, [("protocol", "Digest")]);
    assert_eq!(shown.errors.matches(&used).count(), 1, "{}", shown.errors);
    // Une seule requête s'annonce : le premier refus n'en est pas une réponse.
    assert_eq!(
        shown.errors.matches("> GET ").count(),
        1,
        "{}",
        shown.errors
    );
}
