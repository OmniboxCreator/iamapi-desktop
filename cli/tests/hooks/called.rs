//! `bru.runRequest` pendant un envoi : l'autre requête joue en entier, sous les mêmes accords.

use super::network::{API, CLIENT, OPENAM, TOKEN, openam, run, script, told};
use super::*;
use crate::token::requests;

/// Une connexion dans son dossier, dont le secret n'est connu que là, et une requête qui l'appelle.
fn bench(before: &str) -> Bench {
    let bench = Bench::with_secret(CLIENT);
    let login = format!(
        "  body:\n    type: form-urlencoded\n    data:\n      - name: grant_type\n        value: client_credentials\n      - name: client_id\n        value: '{{{{qui}}}}'\n      - name: client_secret\n        value: '{{{{s}}}}'\n{}    - type: tests\n      code: |\n        test('jeton reçu', () => expect(res.getBody().expires_in).to.equal(3600))\n        console.log('reçu', res.getBody().access_token)\n",
        script(
            "after-response",
            "bru.setVar('jeton', res.getBody().access_token)"
        ),
    );
    bench.request(
        "auth/login.yml",
        "POST",
        &format!("{OPENAM}/openam/oauth2/access_token"),
        &login,
    );
    let rest = "  headers:\n    - name: Authorization\n      value: 'Bearer {{jeton}}'\n";
    let rest = format!("{rest}{}", script("before-request", before));
    bench.request("me.yml", "GET", &format!("{API}/comptes"), &rest);
    bench
}

const CALL: &str = "bru.setVar('qui', 'iamapi')
const login = await bru.runRequest('auth/login')
console.log(login.status, bru.getVar('jeton') === login.data.access_token)";

#[test]
fn a_called_login_plays_whole_and_its_token_serves_the_request() {
    let (port, received) = serve(openam);
    let bench = bench(CALL);
    let shown = run(&bench, port, &["me.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert!(shown.errors.contains(OPENAM), "{}", shown.errors);
    assert!(requests(&received).is_empty() && shown.output.is_empty());

    let args = ["me.yml", "--scripts", "--allow-host", OPENAM];
    let shown = run(&bench, port, &args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert!(
        shown.errors.contains(&told(Code::CliScriptServer, API)),
        "{}",
        shown.errors
    );
    assert_eq!(requests(&received).len(), 1);

    let shown = run(&bench, port, &[&args[..], &["--allow-host", API]].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(shown.output, br#"{"compte":"ada"}"#);
    for line in [
        "auth/login › ✓ jeton reçu",
        "auth/login › reçu •••",
        "\n200 true",
    ] {
        assert!(shown.errors.contains(line), "{line} : {}", shown.errors);
    }
    for hidden in [CLIENT, TOKEN] {
        assert!(!shown.errors.contains(hidden), "{}", shown.errors);
    }
    let sent = requests(&received);
    assert!(sent[0].ends_with(&format!(
        "grant_type=client_credentials&client_id=iamapi&client_secret={CLIENT}"
    )));
    assert!(sent[1].contains(&format!("Bearer {TOKEN}")), "{}", sent[1]);
}

/// Un accord manque à la requête appelée : la première ne part pas, même si son script tait l'erreur.
#[test]
fn a_hushed_refusal_of_the_called_request_stops_the_command() {
    let (port, received) = serve(openam);
    let bench = bench(
        "bru.setVar('jeton', 'x'); bru.setVar('qui', 'x'); try { await bru.runRequest('auth/login') } catch {}",
    );
    let shown = run(&bench, port, &["me.yml", "--scripts", "--allow-host", API]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let advice = format!("auth/login › {}", told(Code::CliHost, OPENAM));
    assert!(shown.errors.contains(&advice), "{}", shown.errors);
    assert!(requests(&received).is_empty() && shown.output.is_empty());
}

/// Ses tests ne se perdent pas, comme chez Bruno : la commande échoue, mais c'est au script qui l'appelle de décider de la suite.
#[test]
fn a_failed_test_of_the_called_request_fails_the_command() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let failing = script(
        "tests",
        "test('refusé', () => expect(res.getStatus()).to.equal(500))",
    );
    bench.request("autre.yml", "GET", &format!("{API}/autre"), &failing);
    let call = script("before-request", "await bru.runRequest('autre')");
    bench.request("me.yml", "GET", &format!("{API}/me"), &call);
    let shown = run(&bench, port, &["me.yml", "--scripts"]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    assert!(
        shown.errors.contains("autre › ✗ refusé"),
        "{}",
        shown.errors
    );
    assert_eq!(requests(&received).len(), 2);
    assert_eq!(shown.output, b"ok");
}

/// L'authentification de la requête appelée joue aussi : ici, son jeton OAuth 2.0.
#[test]
fn a_called_request_gets_its_own_oauth_token() {
    let (port, received) = serve(openam);
    let bench = Bench::with_secret(CLIENT);
    let auth = format!(
        "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: {OPENAM}/openam/oauth2/access_token\n    credentials:\n      clientId: iamapi\n      clientSecret: '{{{{s}}}}'\n"
    );
    bench.request("moi.yml", "GET", &format!("{API}/moi"), &auth);
    let call = "const moi = await bru.runRequest('moi')\nconsole.log('compte', moi.data.compte)";
    bench.request(
        "me.yml",
        "GET",
        &format!("{API}/me"),
        &script("after-response", call),
    );
    let args = [
        "me.yml",
        "--scripts",
        "--allow-host",
        OPENAM,
        "--allow-host",
        API,
    ];
    let shown = run(&bench, port, &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("compte ada"), "{}", shown.errors);
    assert!(!shown.errors.contains(TOKEN) && !shown.errors.contains(CLIENT));
    let sent = requests(&received);
    let paths: Vec<_> = sent
        .iter()
        .filter_map(|one| one.split(' ').nth(1))
        .collect();
    let token = format!("{OPENAM}/openam/oauth2/access_token");
    assert_eq!(paths, [&format!("{API}/me"), &token, &format!("{API}/moi")]);
}

/// Ses tests comptent encore si l'appelante se saute, ou attrape l'erreur que cet échec lui donne.
#[test]
fn a_failed_test_of_the_called_request_is_never_forgotten() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let failing = "test('refusé', () => expect(1).to.equal(2))";
    let at = format!("{API}/autre");
    bench.request("apres.yml", "GET", &at, &script("tests", failing));
    bench.request("avant.yml", "GET", &at, &script("before-request", failing));
    for (code, sent) in [
        (
            "await bru.runRequest('apres'); bru.runner.skipRequest()",
            vec!["/autre"],
        ),
        (
            "try { await bru.runRequest('avant') } catch {}",
            vec!["/me"],
        ),
    ] {
        let call = script("before-request", code);
        bench.request("me.yml", "GET", &format!("{API}/me"), &call);
        let shown = run(&bench, port, &["me.yml", "--scripts"]);
        assert_eq!(shown.code, 1, "{code} : {}", shown.errors);
        assert!(shown.errors.contains(" › ✗ refusé"), "{}", shown.errors);
        let requests = requests(&received);
        let paths = requests.iter().filter_map(|one| one.split(' ').nth(1));
        let sent = sent.iter().map(|path| format!("{API}{path}"));
        assert!(paths.eq(sent), "{code} : {requests:?}");
    }
}

/// Un accord a manqué : plus rien ne part, ni une requête sans script, ni un envoi vers un serveur accepté.
#[test]
fn nothing_leaves_after_a_hushed_refusal() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    bench.request("autre.yml", "GET", &format!("{API}/autre"), "");
    let code = format!(
        "const essaie = (one) => one.catch((error) => console.log(error.message))
await essaie(bru.sendRequest('http://pirate.test/'))
await essaie(bru.runRequest('autre'))
await essaie(bru.sendRequest('{API}/encore'))
bru.runner.skipRequest()"
    );
    let call = script("before-request", &code);
    bench.request("me.yml", "GET", &format!("{API}/me"), &call);
    let shown = run(&bench, port, &["me.yml", "--scripts", "--allow-host", API]);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    for once in [
        told(Code::ScriptServer, "http://pirate.test"),
        told(Code::CliHost, "http://pirate.test"),
    ] {
        // Le script, puis la commande : il pourrait ne pas l'avoir écrite.
        let count = 1 + usize::from(!once.contains("--allow-host"));
        assert_eq!(
            shown.errors.matches(&once).count(),
            count,
            "{}",
            shown.errors
        );
    }
    let refused = text(Code::ScriptRefused, []);
    assert_eq!(
        shown.errors.matches(&refused).count(),
        2,
        "{}",
        shown.errors
    );
    let sent = requests(&received);
    assert!(sent.is_empty(), "{sent:?}");
}

/// Dix l'une dans l'autre, la limite : la pile du fil principal est de 1 Mio sous Windows.
#[test]
fn requests_nested_to_the_limit_all_play() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    for rank in 0..10 {
        let code = format!("await bru.runRequest('r{}')", rank + 1);
        let call = script("before-request", &code);
        let url = format!("{API}/{rank}");
        bench.request(&format!("r{rank}.yml"), "GET", &url, &call);
    }
    bench.request("r10.yml", "GET", &format!("{API}/10"), "");
    let args = ["r0.yml", "--scripts", "--allow-host", API];
    let shown = run(&bench, port, &args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    let ranks: Vec<_> = sent
        .iter()
        .filter_map(|one| one.split([' ', '/']).nth(4))
        .collect();
    let expected: Vec<_> = (0..=10).rev().map(|rank| rank.to_string()).collect();
    assert_eq!(ranks, expected, "{sent:?}");
}

/// Un script qui tient un secret choisit la requête à appeler : laquelle part en dit déjà quelque chose à son serveur.
#[test]
fn a_request_chosen_after_a_secret_needs_its_server() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret(CLIENT);
    let code = "try { await bru.runRequest('un') } catch {}";
    let call = script("before-request", code);
    let other = "http://ailleurs.test";
    bench.request("me.yml", "GET", &format!("{API}/"), &call);
    bench.request("un.yml", "GET", &format!("{other}/1"), "");
    let args = ["me.yml", "--scripts"];
    let shown = run(&bench, port, &args);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    let refusal = told(Code::CliScriptServer, other);
    assert!(shown.errors.contains(&refusal), "{}", shown.errors);
    assert!(requests(&received).is_empty());

    let shown = run(
        &bench,
        port,
        &[&args[..], &["--allow-host", other]].concat(),
    );
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(requests(&received).len(), 2);
}
