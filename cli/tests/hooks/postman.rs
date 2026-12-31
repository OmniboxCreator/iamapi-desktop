//! Des scripts Postman importés, puis joués contre un vrai serveur : ce que leur auteur en attend, pas ce que donnerait Bruno.

use super::*;
use crate::token::requests;
use serde_json::json;

const COOKIES: &str = "Content-Type: application/json\r\nSet-Cookie: lb=1; Expires=Wed, 01 Jan 2031 00:00:00 GMT\r\nSet-Cookie: iPlanetDirectoryPro=AQIC5w; Path=/\r\n";

/// Joue `before` et `after` autour d'un POST. Rend la commande et ce que le serveur a reçu.
fn played(before: &str, after: &str) -> (crate::bench::Shown, Vec<String>) {
    played_with(before, after, reply(COOKIES, br#"{"ok":true}"#))
}

/// Comme `played`, contre un serveur qui répond `answer`.
fn played_with(
    before: &str,
    after: &str,
    answer: impl Fn(&[u8]) -> Vec<u8> + Send + 'static,
) -> (crate::bench::Shown, Vec<String>) {
    let (port, received) = serve(answer);
    let url = format!("http://127.0.0.1:{port}");
    let script = |listen: &str, code: &str| {
        let code = code.replace("SERVEUR", &url);
        json!({ "listen": listen, "script": { "exec": code.lines().collect::<Vec<_>>() } })
    };
    let collection = json!({
        "info": { "name": "Essai", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "item": [{
            "name": "r",
            "event": [script("prerequest", before), script("test", after)],
            "request": {
                "method": "POST",
                "url": format!("{url}/ancien"),
                "header": [{ "key": "Content-Type", "value": "application/json" }],
                "body": { "mode": "raw", "raw": "{\"a\":1}" },
            },
        }],
    });
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("essai.json");
    std::fs::write(&file, collection.to_string()).unwrap();
    let shown = Bench::from_postman(&file).with_passphrase(&["r.yml", "--scripts"]);
    (shown, requests(&received))
}

#[test]
fn a_session_cookie_is_found_as_in_postman() {
    let find = ".match(/iPlanetDirectoryPro=([^;]+)/)[1]";
    let after = format!(
        "pm.test('session', () => {{
  pm.expect(pm.response.headers.get('Set-Cookie'){find}).to.eql('AQIC5w');
  pm.expect(postman.getResponseHeader('set-cookie'){find}).to.eql('AQIC5w');
  pm.expect(responseHeaders['Set-Cookie']{find}).to.eql('AQIC5w');
  pm.response.to.have.header('Set-Cookie');
  // Le dernier, comme dans Postman : le premier est celui du répartiteur de charge.
  const [name] = ['Set-Cookie'];
  const last = 'iPlanetDirectoryPro=AQIC5w; Path=/';
  pm.expect(pm.response.headers.get(name)).to.eql(last);
  pm.expect(pm.response.headers.get('Set-Cookie').split(';')[0]).to.eql('iPlanetDirectoryPro=AQIC5w');
  pm.expect(responseHeaders['Set-Cookie']).to.eql(last);
  pm.expect(postman.getResponseHeader('Set-Cookie')).to.eql(last);
  pm.response.to.have.header('Set-Cookie', last);
}});"
    );
    let before = format!(
        "pm.sendRequest('SERVEUR/login', (error, res) => {{
  pm.request.headers.upsert({{ key: 'X-Session', value: res.headers.get('Set-Cookie'){find} }});
}});"
    );
    let (shown, sent) = played(&before, &after);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("✓ session"), "{}", shown.errors);
    assert!(sent[1].contains("X-Session: AQIC5w"), "{}", sent[1]);
}

#[test]
fn a_request_is_rewritten_by_assignment() {
    let before = "const body = JSON.parse(pm.request.body.raw)
body.b = [2,
  3]
pm.request.body.raw = JSON.stringify(body)
if (body.a) pm.request.method = 'PUT';
pm.request.url = pm.request.url.toString()
  .replace('ancien', `neuf/${body.a}`) + '?c=4' // fin";
    let (shown, sent) = played(before, "");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(sent[0].starts_with("PUT /neuf/1?c=4 "), "{}", sent[0]);
    assert!(sent[0].ends_with(r#"{"a":1,"b":[2,3]}"#), "{}", sent[0]);
}

#[test]
fn a_test_waits_for_done() {
    let late = |answer: &str| {
        format!("pm.test('tard', function (done) {{ setTimeout(() => {answer}, 5) }});")
    };
    for (after, code, line) in [
        (late("done()"), 0, "✓ tard"),
        (late("done(new Error('raté'))"), 1, "raté"),
        (late("done('en texte')"), 1, "en texte"),
        (
            "pm.test('tard', done => { throw new Error('dedans') })".to_owned(),
            1,
            "dedans",
        ),
        (
            "pm.test('tard', async (done) => { throw new Error('promesse') })".to_owned(),
            1,
            "promesse",
        ),
    ] {
        let (shown, _) = played("", &after);
        assert_eq!(shown.code, code, "{after} {}", shown.errors);
        assert!(shown.errors.contains(line), "{after} {}", shown.errors);
    }
}

/// Les noms gardent la casse du serveur, et chaque cookie est une ligne.
#[test]
fn received_headers_are_listed_as_the_server_wrote_them() {
    let after = "const keys = [];
pm.response.headers.each((one) => { keys.push(one.key); });
pm.test('liste', () => {
  pm.expect(keys).to.eql(['Content-Type', 'Set-Cookie', 'Set-Cookie', 'Content-Length']);
  pm.expect(pm.response.headers.find((one) => one.key === 'Content-Type').value).to.eql('application/json');
  const cookies = pm.response.headers.filter((one) => one.key === 'Set-Cookie').map((one) => one.value.split('=')[0]);
  pm.expect(cookies).to.eql(['lb', 'iPlanetDirectoryPro']);
  pm.expect(pm.response.headers.count()).to.eql(4);
  pm.expect(pm.response.headers.one('set-cookie').value).to.include('AQIC5w');
  pm.expect(pm.response.headers.has('X-Rien')).to.eql(false);
});";
    let (shown, _) = played("", after);
    assert_eq!(shown.code, 0, "{}", shown.errors);
}

/// Un en-tête s'ajoute par un texte, un objet dans n'importe quel ordre, ou une variable qui porte l'un des deux.
#[test]
fn a_header_is_added_however_it_is_written() {
    let before = "const test = true;
const text = 'X-Texte: a:b';
pm.request.headers.add(text);
pm.request.headers.upsert('X-Compose: ' + ['c', 'd'].join('-'));
pm.request.headers.add({ value: 'inverse', key: 'X-Inverse' });
pm.request.headers.add({ key: 'X-Trois', value: 'e', disabled: false });
pm.request.headers.add({ key: 'X-Coupe', value: 'f', disabled: true });
pm.request.headers.add('x-req-id: req-test-42');
switch (test) { case true: pm.request.url += '?z=1'; break; }";
    let (shown, sent) = played(before, "");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(sent[0].starts_with("POST /ancien?z=1 "), "{}", sent[0]);
    for line in [
        "X-Texte: a:b",
        "X-Compose: c-d",
        "X-Inverse: inverse",
        "X-Trois: e",
        "x-req-id: req-test-42",
    ] {
        assert!(sent[0].contains(&format!("\r\n{line}\r\n")), "{}", sent[0]);
    }
    assert!(!sent[0].contains("X-Coupe"), "{}", sent[0]);
}

/// Le corps se lit dans son jeu de caractères, comme à l'écran.
#[test]
fn a_latin_1_body_is_read_as_in_postman() {
    let answer = |_: &[u8]| {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=iso-8859-1\r\nContent-Length: 12\r\n\r\n";
        [head.as_bytes(), b"{\"v\":\"caf\xe9\"}"].concat()
    };
    let before =
        "pm.sendRequest('SERVEUR/', (error, res) => { pm.variables.set('lu', res.json().v); });";
    let after = "pm.test('café', () => {
  pm.expect(pm.response.text()).to.eql('{\"v\":\"café\"}');
  pm.expect(responseBody).to.include('café');
  pm.expect(pm.response.json().v).to.eql('café');
  pm.expect(pm.variables.get('lu')).to.eql('café');
});";
    let (shown, _) = played_with(before, after, answer);
    assert_eq!(shown.code, 0, "{}", shown.errors);
}

/// La réponse d'un envoi de script est rendue au caractère près, et un texte JSON reste lisible.
#[test]
fn the_answer_to_an_inner_request_is_exact() {
    const BODY: &str = r#"{ "id": 12345678901234567890, "f": 1.0 }"#;
    let answer = |request: &[u8]| {
        let body = if request.starts_with(b"GET /chaine") {
            r#""abc""#
        } else {
            BODY
        };
        reply("Content-Type: application/json\r\n", body.as_bytes())(request)
    };
    let before = "pm.sendRequest('SERVEUR/', (error, res) => console.log('[' + res.text() + ']'));
pm.sendRequest('SERVEUR/chaine', (error, res) => console.log('chaine', res.text(), res.json()));
pm.sendRequest({ url: { raw: 'SERVEUR/formulaire' }, method: 'POST', body: { mode: 'formdata', formdata: [
  { key: 'user', value: 'ada', type: 'text' }, { key: 'non', value: 'x', disabled: true }] } });";
    let (shown, sent) = played_with(before, "", answer);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    for line in [format!("[{BODY}]"), r#"chaine "abc" abc"#.to_owned()] {
        assert!(shown.errors.contains(&line), "{}", shown.errors);
    }
    let form = sent
        .iter()
        .find(|one| one.starts_with("POST /formulaire "))
        .unwrap();
    assert!(form.contains("Content-Type: multipart/form-data; boundary=iamapi-"));
    let field = "Content-Disposition: form-data; name=\"user\"\r\n\r\nada\r\n--iamapi-";
    assert!(form.contains(field) && !form.contains("non"), "{form}");
}

/// Ce que `pm.sendRequest` ne sait pas faire est nommé, et rien ne part.
#[test]
fn an_option_of_an_inner_request_is_refused_by_its_name() {
    for (request, named) in [
        ("{ url: 'SERVEUR/', auth: { type: 'basic' } }", "auth"),
        (
            "{ url: 'SERVEUR/', body: { mode: 'graphql' } }",
            "body.graphql",
        ),
        (
            "{ url: 'SERVEUR/', body: { mode: 'formdata', formdata: [{ key: 'a', type: 'file', src: 'a' }] } }",
            "body.formdata.file",
        ),
        ("{ url: { host: ['a'] } }", "url"),
    ] {
        let (shown, sent) = played(&format!("await pm.sendRequest({request})"), "");
        assert_eq!(shown.code, 1, "{}", shown.errors);
        let named = format!("pm.sendRequest: unsupported option: {named}");
        assert!(shown.errors.contains(&named), "{}", shown.errors);
        assert!(sent.is_empty(), "{sent:?}");
    }
}

/// Une fonction rendue par une autre, ou nommée : seul le nombre de ses paramètres dit si elle attend `done`.
#[test]
fn a_test_function_made_elsewhere_runs() {
    let after = "function verifier(code) { return function () { pm.expect(pm.response.code).to.eql(code); }; }
const attend = (done) => setTimeout(done, 5);
pm.test('fabrique', verifier(200));
pm.test('variable', attend);
pm.test('nomme', async function nomme(done) { setTimeout(done, 5); });
pm.test('faux', verifier(404));";
    let (shown, _) = played("", after);
    assert_eq!(shown.code, 1, "{}", shown.errors);
    for line in ["✓ fabrique", "✓ variable", "✓ nomme", "✗ faux"] {
        assert!(shown.errors.contains(line), "{line} {}", shown.errors);
    }
}

#[test]
fn a_body_that_is_not_json_has_no_json_value() {
    let after = "pm.test('vide', () => { pm.response.to.not.have.jsonBody('a'); pm.response.to.have.body(''); });";
    let (shown, _) = played_with("", after, reply("", b""));
    assert_eq!(shown.code, 0, "{}", shown.errors);
}

/// Un secret écrit dans le script part au coffre, et le script le lit : il signe comme dans Postman, sans rien à adapter.
#[test]
fn a_script_signs_with_the_secret_it_carried() {
    let before = "const sign = CryptoJS.HmacSHA256('texte', 'cle-de-signature').toString();
pm.request.headers.upsert({ key: 'X-Signature', value: sign });
pm.request.headers.upsert({ key: 'Authorization', value: 'Basic ' + btoa('moi:mot-de-passe') });";
    let (shown, sent) = played(before, "");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    // Calculés à part, par OpenSSL.
    for line in [
        "X-Signature: 4a6fe08a179dabb6aa135f29d254f0d25a290e20b89894c62af063b0d5bee9ae",
        "Authorization: Basic bW9pOm1vdC1kZS1wYXNzZQ==",
    ] {
        assert!(sent[0].contains(line), "{}", sent[0]);
    }
}
