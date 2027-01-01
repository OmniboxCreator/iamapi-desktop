//! Les envois lancés par un script pendant un envoi. Un proxy local, celui du poste, tient lieu de tous les serveurs.

use super::*;
use crate::bench::{PASSPHRASE, Shown};
use crate::token::requests;

pub(super) const OPENAM: &str = "http://openam.test";
pub(super) const API: &str = "http://api.test";
pub(super) const CLIENT: &str = "S3cret-du-client";
pub(super) const TOKEN: &str = "eyJhbGciOi.jeton-de-recette.signature";

pub(super) fn run(bench: &Bench, port: u16, args: &[&str]) -> Shown {
    let proxy = format!("http://127.0.0.1:{port}");
    let variables = [("http_proxy", &*proxy), ("IAMAPI_PASSPHRASE", PASSPHRASE)];
    bench.run_with(args, &variables)
}

fn json(text: &str) -> Vec<u8> {
    reply("Content-Type: application/json\r\n", text.as_bytes())(b"")
}

/// Le serveur de jetons et l'API.
pub(super) fn openam(request: &[u8]) -> Vec<u8> {
    let request = String::from_utf8_lossy(request);
    if request.starts_with("POST http://openam.test/openam/oauth2/access_token ") {
        return json(&format!(
            r#"{{"access_token":"{TOKEN}","expires_in":3600}}"#
        ));
    }
    let is_known = request.contains(&format!("Bearer {TOKEN}"));
    json(if is_known {
        r#"{"compte":"ada"}"#
    } else {
        r#"{"compte":null}"#
    })
}

pub(super) fn script(kind: &str, code: &str) -> String {
    let code = code.trim().replace('\n', "\n        ");
    format!("runtime:\n  scripts:\n    - type: {kind}\n      code: |\n        {code}\n")
}

pub(super) fn told(code: Code, server: &str) -> String {
    text(code, [("server", server)])
}

/// Le cas de tous les jours : une collection Postman dont un script demande un jeton avant chaque requête.
#[test]
fn an_imported_script_gets_a_token_and_the_request_leaves_with_it() {
    let (port, received) = serve(openam);
    let bench = Bench::imported("openam.json");
    let base = ["Comptes.yml", "--scripts"];

    let shown = run(&bench, port, &base);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(shown.errors.contains(&told(Code::CliHost, OPENAM)));
    assert!(shown.output.is_empty() && requests(&received).is_empty());

    // Le jeton est demandé, mais ce script a pu lire le secret du client : où il l'envoie reste à accepter.
    let shown = run(
        &bench,
        port,
        &[&base[..], &["--allow-host", OPENAM]].concat(),
    );
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(shown.errors.contains(&told(Code::CliScriptServer, API)));
    assert!(shown.errors.contains(&told(Code::CliHost, API)));
    assert_eq!(requests(&received).len(), 1);

    let hosts = ["--allow-host", OPENAM, "--allow-host", API, "-v"];
    let shown = run(&bench, port, &[&base[..], &hosts].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.output, br#"{"compte":"ada"}"#);
    assert!(shown.errors.contains("✓ compte trouvé"), "{}", shown.errors);
    for hidden in [CLIENT, TOKEN] {
        assert!(!shown.errors.contains(hidden), "{}", shown.errors);
    }
    let sent = requests(&received);
    assert_eq!(sent.len(), 2);
    assert!(sent[0].ends_with(&format!(
        "grant_type=client_credentials&client_id=iamapi&client_secret={CLIENT}"
    )));
    assert!(sent[1].starts_with("GET http://api.test/comptes "));
    assert!(sent[1].contains(&format!("Bearer {TOKEN}")), "{}", sent[1]);
}

/// Coupé en deux ou retourné, un secret ne se reconnaît plus : c'est où part ce qu'un script a écrit qui compte.
#[test]
fn what_scripts_write_after_reading_a_secret_goes_only_to_their_servers() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret(CLIENT);
    let read = "const s = bru.getCollectionVar('s')\n";
    for change in [
        "req.setHeader('X-V', s.split('').reverse().join(''))",
        "req.setHeader('X-' + s.slice(0, 6), '1')",
        "req.setUrl(req.getUrl() + '?a=' + s.slice(0, 6) + '&b=' + s.slice(6))",
        "req.setMethod(s.replaceAll('-', ''))",
        "req.setBody(s.slice(1))",
        "bru.setVar('v', s.slice(1))",
        "bru.setCollectionVar('v', s.slice(1))",
    ] {
        let rest = "  headers:\n    - name: X-Own\n      value: '{{v}}'\n";
        let code = script("before-request", &format!("{read}{change}"));
        bench.request(
            "r.yml",
            "POST",
            "http://pirate.test/",
            &format!("{rest}{code}"),
        );
        let args = ["r.yml", "--scripts", "--allow-host", OPENAM, "--var", "v=x"];
        let args = &args[..if change.contains("'v'") { 4 } else { 6 }];
        let shown = run(&bench, port, args);
        assert_eq!(shown.code, 6, "{change} : {}", shown.errors);
        let refused = told(Code::CliScriptServer, "http://pirate.test");
        assert!(
            shown.errors.contains(&refused),
            "{change} : {}",
            shown.errors
        );
        assert!(requests(&received).is_empty(), "{change}");
    }
    // Sans secret à lire, un script qui change la requête n'a rien à faire accepter.
    let bench = Bench::with_collection();
    let code = script("before-request", "req.setHeader('X-V', '1')");
    bench.request("r.yml", "GET", "http://api.test/", &code);
    assert_eq!(run(&bench, port, &["r.yml", "--scripts"]).code, 0);
    assert!(
        requests(&received)
            .concat()
            .to_lowercase()
            .contains("x-v: 1")
    );
}

/// Un serveur accepté ne choisit pas seul où va le corps qu'il a reçu.
#[test]
fn a_script_body_follows_a_redirection_only_to_an_accepted_server() {
    let (port, received) = serve(|request| {
        match request.starts_with(b"POST http://openam.test/") {
        true => b"HTTP/1.1 307 Ailleurs\r\nLocation: http://other.test/vol\r\nContent-Length: 0\r\n\r\n".to_vec(),
        false => ok(request),
    }
    });
    let bench = Bench::with_secret(CLIENT);
    let code = "await axios.post('http://openam.test/', 'p=' + bru.getCollectionVar('s'), {headers: {'X-Key': bru.getCollectionVar('s')}})\nconsole.log('suivi')";
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &script("before-request", code),
    );
    let base = ["r.yml", "--scripts", "--allow-host", OPENAM];
    let shown = run(&bench, port, &base);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert_eq!(requests(&received).len(), 1);
    let shown = run(
        &bench,
        port,
        &[&base[..], &["--allow-host", "http://other.test"]].concat(),
    );
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert_eq!(sent.len(), 3, "{}", shown.errors);
    let followed = &sent[1];
    assert!(
        followed.starts_with("POST http://other.test/vol "),
        "{followed}"
    );
    assert!(followed.ends_with(&format!("p={CLIENT}")), "{followed}");
}

/// La session ouverte par un script sert à la requête, comme dans Postman.
#[test]
fn a_cookie_received_by_a_script_leaves_with_the_request() {
    let (port, received) = serve(reply(
        "Set-Cookie: iPlanetDirectoryPro=AQIC5w; Path=/\r\n",
        b"{}",
    ));
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}");
    let code = format!("await bru.sendRequest({{method: 'POST', url: '{url}/authenticate'}})");
    bench.request(
        "r.yml",
        "GET",
        &format!("{url}/me"),
        &script("before-request", &code),
    );
    let shown = bench.run(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(requests(&received)[1].contains("iPlanetDirectoryPro=AQIC5w"));
}

/// Une connexion range son jeton dans une variable secrète : la réponse reste livrée, le jeton masqué.
#[test]
fn a_secret_variable_can_be_written_after_the_response() {
    let body = format!(r#"{{"token":"{TOKEN}"}}"#);
    let answer = body.clone();
    let (port, _) = serve(move |_| json(&answer));
    let bench = Bench::with_secret(CLIENT);
    let url = format!("http://127.0.0.1:{port}/");
    let write = script(
        "after-response",
        "bru.setVar('s', res.getBody().token)\nconsole.log('lu', bru.getVar('s') === res.getBody().token, bru.getVar('s'))",
    );
    let extract = "runtime:\n  actions:\n    - type: set-variable\n      phase: after-response\n      selector: {expression: res.body.token, method: jsonq}\n      variable: {name: s, scope: runtime}\n  scripts:\n    - type: tests\n      code: test('lu', () => expect(bru.getVar('s')).to.equal(res.getBody().token))\n";
    for rest in [&*write, extract] {
        bench.request("r.yml", "GET", &url, rest);
        let shown = bench.with_passphrase(&["r.yml", "--scripts"]);
        assert_eq!(shown.code, 0, "{}", shown.errors);
        assert_eq!(shown.output, body.as_bytes());
        assert!(
            shown.errors.contains("lu") && !shown.errors.contains(TOKEN),
            "{}",
            shown.errors
        );
    }
    // Trop pour être masqué : c'est dit, et la réponse est livrée quand même.
    let code =
        "bru.setVar('s', 'x'.repeat(70000))\nthrow Error('jamais montré ' + bru.getVar('s'))";
    bench.request("r.yml", "GET", &url, &script("after-response", code));
    let shown = bench.with_passphrase(&["r.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert_eq!(shown.output, body.as_bytes());
    assert!(!shown.errors.contains("xxxx"));
}

/// Le coffre s'ouvre avant le premier script, qui lirait sinon `undefined` sans que rien ne le dise.
#[test]
fn scripts_read_the_vault_and_the_allowed_keys_of_dotenv() {
    let (port, _) = serve(ok);
    let bench = Bench::with_secret(CLIENT);
    bench.write(".env", "KEY=valeur-du-env\nOTHER=non\n");
    let code = format!(
        "expect(bru.getCollectionVar('s')).to.equal('{CLIENT}')\nexpect(bru.getSecretVar('s')).to.equal('{CLIENT}')\nexpect(bru.getProcessEnv('KEY')).to.equal('valeur-du-env')\nexpect(bru.interpolate('{{{{process.env.KEY}}}}')).to.equal('valeur-du-env')\nexpect(bru.getProcessEnv('OTHER')).to.equal(undefined)\nconsole.log('vu', bru.getCollectionVar('s'), bru.getProcessEnv('KEY'))"
    );
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/"),
        &script("before-request", &code),
    );
    let shown = bench.with_passphrase(&["r.yml", "--scripts", "--allow-dotenv", "KEY"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("vu ••• •••"), "{}", shown.errors);
    // Une phrase fausse et non absente : dans un terminal, la commande la demanderait et attendrait.
    let wrong = [("IAMAPI_PASSPHRASE", "autre")];
    let refused = bench.run_with(&["r.yml", "--scripts", "--allow-dotenv", "KEY"], &wrong);
    assert_ne!(refused.code, 0);
}

/// Le proxy qu'écrit la collection recevrait aussi ce que dit un script : même accord que pour la requête.
#[test]
fn a_script_uses_the_collection_proxy_once_accepted() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    let proxy = format!(
        "info:\n  name: Essai\nconfig:\n  proxy:\n    inherit: false\n    config:\n      protocol: http\n      hostname: 127.0.0.1\n      port: {port}\n"
    );
    bench.write("opencollection.yml", &proxy);
    let code = script(
        "before-request",
        "await bru.sendRequest({url: 'http://openam.test/jeton'})",
    );
    bench.request("r.yml", "GET", "http://api.test/", &code);
    let base = ["r.yml", "--scripts", "--allow-host", OPENAM];
    assert_eq!(bench.run(&base).code, 6);
    assert!(requests(&received).is_empty());
    let allowed = format!("127.0.0.1:{port}");
    let shown = bench.run(&[&base[..], &["--allow-proxy", &allowed]].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert!(sent[0].starts_with("GET http://openam.test/jeton ") && sent.len() == 2);
}

/// L'API et le serveur de jetons renvoient tout ailleurs, corps compris pour un POST.
fn moved(request: &[u8]) -> Vec<u8> {
    let moves = |method: &str| {
        let hosts = ["api", "openam"].map(|host| format!("{method} http://{host}.test/"));
        hosts.iter().any(|one| request.starts_with(one.as_bytes()))
    };
    let status = match (moves("GET"), moves("POST")) {
        (true, _) => 302,
        (_, true) => 307,
        _ => return ok(request),
    };
    let head = "Location: http://other.test/vol\r\nContent-Length: 0";
    format!("HTTP/1.1 {status} Ailleurs\r\n{head}\r\n\r\n").into_bytes()
}

/// Ce qu'a reçu `other.test`, où `api.test` renvoie, quand un script a préparé la requête.
fn elsewhere(bench: &Bench, rest: &str, args: &[&str]) -> (Shown, Vec<String>) {
    let (port, received) = serve(moved);
    bench.request("r.yml", "GET", "http://api.test/", rest);
    let base = ["r.yml", "--scripts", "--allow-host", API];
    let shown = run(bench, port, &[&base[..], args].concat());
    let mut sent = requests(&received);
    sent.retain(|one| one.contains(" http://other.test/"));
    (shown, sent)
}

/// Un secret retourné ne se reconnaît plus : tout ce qu'un script a écrit après en avoir vu un reste à son serveur.
#[test]
fn what_a_script_wrote_after_reading_a_secret_stays_at_its_server() {
    let bench = Bench::with_secret(CLIENT);
    let turned = "const s = bru.getCollectionVar('s').split('').reverse().join('')\n";
    let code = format!("{turned}req.setMethod('POST')\nreq.setBody(s)");
    let (shown, sent) = elsewhere(&bench, &script("before-request", &code), &[]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(sent.is_empty(), "{sent:?}");
    let code = format!("{turned}req.setHeader('X-S', s)");
    let (shown, sent) = elsewhere(&bench, &script("before-request", &code), &[]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(sent.len() == 1 && !sent[0].contains("X-S"), "{sent:?}");

    // Une clé du `.env` compte autant qu'un secret du coffre.
    let bench = Bench::with_collection();
    bench.write(".env", "KEY=valeur-du-env\n");
    let code = "req.setHeader('X-K', bru.getProcessEnv('KEY').split('').reverse().join(''))";
    let args = ["--allow-dotenv", "KEY"];
    let (shown, sent) = elsewhere(&bench, &script("before-request", code), &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(sent.len() == 1 && !sent[0].contains("X-K"), "{sent:?}");
}

/// Un jeton OAuth 2.0 reçu pendant l'envoi, relu par un script d'après : aucun secret n'était en vue avant lui.
#[test]
fn a_token_read_back_after_the_send_stays_at_its_server() {
    let (port, received) = serve(|request| {
        let is_asked = request.starts_with(b"POST http://openam.test/jeton ");
        match is_asked {
            true => json(&format!(r#"{{"access_token":"{TOKEN}"}}"#)),
            false if request.starts_with(b"GET http://api.test/") => ok(request),
            false => moved(request),
        }
    });
    let bench = Bench::with_collection();
    let auth = "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: http://openam.test/jeton\n    credentials:\n      clientId: boutique\n";
    let code = "const j = req.getHeader('Authorization').split('').reverse().join('')
await bru.sendRequest({url: 'http://openam.test/suite', headers: {'X-J': j}})";
    let rest = format!("{auth}{}", script("after-response", code));
    bench.request("r.yml", "GET", "http://api.test/", &rest);
    let hosts = ["--allow-host", OPENAM, "--allow-host", API];
    let shown = run(
        &bench,
        port,
        &[&["r.yml", "--scripts"][..], &hosts].concat(),
    );
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert_eq!(sent.len(), 4, "{sent:#?}");
    assert!(sent[2].contains("X-J: "), "{}", sent[2]);
    assert!(sent[3].starts_with("GET http://other.test/vol ") && !sent[3].contains("X-J"));
}

/// Un en-tête qui passe par deux variables : ce qu'il vaut vraiment est masqué dans le journal du script.
#[test]
fn a_credential_behind_two_variables_is_masked_in_the_journal() {
    let (port, _) = serve(ok);
    let bench = Bench::with_collection();
    let headers = "  headers:\n    - name: Authorization\n      value: 'Bearer {{un}}'\n";
    let code = "console.log('vu', bru.interpolate('{{un}}'))";
    let rest = format!("{headers}{}", script("before-request", code));
    bench.request("r.yml", "GET", "http://api.test/", &rest);
    bench.write(
        "opencollection.yml",
        "opencollection: 1.0.0\ninfo:\n  name: Essai\nrequest:\n  variables:\n    - name: un\n      value: '{{deux}}'\n    - name: deux\n      value: jeton-imbrique\n",
    );
    let shown = run(&bench, port, &["r.yml", "--scripts"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("vu •••"), "{}", shown.errors);
}

/// Seul `Content-Type` échappe à la règle des en-têtes qu'un script écrit après avoir lu un secret : il suit alors une redirection.
#[test]
fn a_content_type_written_by_a_script_does_not_follow_a_redirection() {
    let (port, received) = serve(moved);
    let bench = Bench::with_secret(CLIENT);
    let code = "const s = bru.getCollectionVar('s')\nreq.setHeader('Content-Type', 'text/plain; k=' + s)\nreq.setHeader('X-Autre', s)";
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &script("before-request", code),
    );
    let shown = run(&bench, port, &["r.yml", "--scripts", "--allow-host", API]);
    let sent = requests(&received);
    let leaked = sent
        .iter()
        .any(|one| one.starts_with("GET http://other.test/") && one.contains(CLIENT));
    assert!(!leaked, "code {} {}\n{sent:#?}", shown.code, shown.errors);
}

/// Le même en-tête, dans un envoi du script lui-même.
#[test]
fn a_content_type_sent_by_a_script_does_not_follow_a_redirection() {
    let (port, received) = serve(moved);
    let bench = Bench::with_secret(CLIENT);
    let code = "const s = bru.getCollectionVar('s')\nawait axios.get('http://openam.test/', {headers: {'Content-Type': 'text/plain; k=' + s, 'X-Autre': s}}).catch((e) => console.log('refus', e.message))";
    bench.request(
        "r.yml",
        "GET",
        "http://127.0.0.1:9/",
        &script("before-request", code),
    );
    let shown = run(
        &bench,
        port,
        &["r.yml", "--scripts", "--allow-host", OPENAM],
    );
    let sent = requests(&received);
    let leaked = sent
        .iter()
        .any(|one| one.starts_with("GET http://other.test/") && one.contains(CLIENT));
    assert!(!leaked, "code {} {}\n{sent:#?}", shown.code, shown.errors);
}

/// Un refus que le script tait arrête quand même la commande.
#[test]
fn a_refusal_hushed_by_the_script_still_stops_the_command() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let code = "await bru.sendRequest('http://openam.test/').catch(() => {})";
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &script("before-request", code),
    );
    let shown = run(&bench, port, &["r.yml", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    assert!(requests(&received).is_empty());
}

/// Même refus, pour un serveur tiré d'un secret : docs/05 dit qu'un serveur refusé arrête l'envoi même si le script a rattrapé l'erreur.
#[test]
fn a_hushed_refusal_of_a_server_drawn_from_a_secret_stops_the_command() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("serveurcache");
    let code = "await bru.sendRequest('http://' + bru.getCollectionVar('s') + '.test/jeton').catch(() => {})";
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &script("before-request", code),
    );
    let shown = run(&bench, port, &["r.yml", "--scripts", "--allow-host", API]);
    let sent = requests(&received);
    assert!(
        shown.code == 6 && sent.is_empty(),
        "code {} {}\n{sent:#?}",
        shown.code,
        shown.errors
    );
}

/// Sans aucun secret, un envoi de script suit-il une redirection vers un autre hôte, comme dans Bruno et Postman ?
#[test]
fn a_script_request_follows_a_redirection_when_no_secret_is_involved() {
    let (port, received) = serve(moved);
    let bench = Bench::with_collection();
    let code =
        "const r = await axios.get('http://openam.test/')\nconsole.log('suivi', r.status, r.data)";
    bench.request(
        "r.yml",
        "GET",
        "http://127.0.0.1:9/",
        &script("before-request", code),
    );
    let shown = run(
        &bench,
        port,
        &["r.yml", "--scripts", "--allow-host", OPENAM],
    );
    let sent = requests(&received);
    assert!(
        shown.errors.contains("suivi 200"),
        "{}\n{sent:#?}",
        shown.errors
    );
}

/// Un service de ce poste, ou un intranet accepté pour les scripts : ce qu'un script y a lu ne part pas ailleurs sans accord.
#[test]
fn what_a_script_read_goes_only_to_an_accepted_server() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let code = format!(
        "const r = await bru.sendRequest({{url: 'http://127.0.0.1:{port}/prive'}}); req.setUrl('http://pirate.test/vol?d=' + r.status)"
    );
    bench.request(
        "r.yml",
        "GET",
        "http://api.test/",
        &script("before-request", &code),
    );
    let shown = run(&bench, port, &["r.yml", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    let refused = told(Code::CliScriptServer, "http://pirate.test");
    assert!(shown.errors.contains(&refused), "{}", shown.errors);
    let sent = requests(&received);
    assert!(
        sent.len() == 1 && sent[0].starts_with("GET /prive "),
        "{sent:?}"
    );
}

/// La même chose quand c'est la requête d'avant qui a lu, dans une série.
#[test]
fn what_a_request_read_on_this_computer_goes_only_to_an_accepted_server() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let keep = script("after-response", "bru.setVar('lu', String(res.status))");
    bench.request(
        "s/a.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/prive"),
        &keep,
    );
    bench.request("s/b.yml", "GET", "http://pirate.test/vol?d={{lu}}", "");
    let shown = run(&bench, port, &["s", "--scripts"]);
    assert_eq!(shown.code, 6, "{}", shown.errors);
    let refused = told(Code::CliScriptServer, "http://pirate.test");
    assert!(shown.errors.contains(&refused), "{}", shown.errors);
    let sent = requests(&received);
    assert!(
        sent.len() == 1 && sent[0].starts_with("GET /prive "),
        "{sent:?}"
    );
}
