//! Une vraie réponse, du serveur à l'écran : ce qu'elle montre, ce qu'elle cache, et ce qu'il en reste quand plus personne ne
//! l'attend.

use super::bench::*;
use super::masking::{PIECES, forms};
use super::responses::{pretty, raw, save_to, stored, texts};
use super::servers::*;
use super::shots::*;
use crate::api::*;
use crate::shell::hold;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

const LOCAL: &str = "environments/local.yml";

// ---- Chaque genre de réponse

/// En-tête Content-Type et ceux qui le suivent, corps, genre reconnu, et lignes de la vue mise en forme.
type Case = (
    &'static str,
    &'static [u8],
    BodyKind,
    &'static [&'static str],
);

/// `{"a":[1,"é"]}`
const GZIP: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\x03\xab\x56\x4a\x54\xb2\x8a\x36\xd4\x51\x3a\xbc\x52\x29\xb6\x16\x00\x5e\x08\xbf\xca\x0e\x00\x00\x00";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0";
const LINES: [&str; 6] = ["{", "  \"a\": [", "    1,", "    \"é\"", "  ]", "}"];
const CASES: [Case; 8] = [
    (
        "application/json",
        b"{\"a\":[1,\"\xc3\xa9\"]}",
        BodyKind::Json,
        &LINES,
    ),
    (
        "application/json\r\nContent-Encoding: gzip",
        GZIP,
        BodyKind::Json,
        &LINES,
    ),
    (
        "text/xml; charset=iso-8859-1",
        b"<a><b>\xe9</b></a>",
        BodyKind::Xml,
        &["<a>", "  <b>é</b>", "</a>"],
    ),
    (
        "text/html",
        b"<p>un\r\ndeux",
        BodyKind::Html,
        &["<p>un", "deux"],
    ),
    (
        "text/plain; charset=windows-1252",
        b"5 \x80",
        BodyKind::Text,
        &["5 €"],
    ),
    ("image/png", PNG, BodyKind::Image, &[]),
    (
        "application/octet-stream",
        b"\0\x01\xff",
        BodyKind::Binary,
        &[],
    ),
    ("text/plain", b"", BodyKind::Empty, &[]),
];

/// Son cookie, tel que ces en-têtes le montrent.
fn cookie(headers: &[Header]) -> (&str, bool) {
    let found = headers.iter().find(|header| header.name == "set-cookie");
    let found = found.unwrap();
    (&found.value, found.masked)
}

/// Du premier octet reçu à ce que l'écran en montre.
#[test]
fn every_kind_of_response_is_read_whole() {
    let served = CASES.map(|(kind, body, ..)| {
        let head = format!(
            "HTTP/1.1 201 Fait\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nSet-Cookie: s=sentinelle\r\n\r\n",
            body.len()
        );
        [head.as_bytes(), body].concat()
    });
    let server = Server::new(move |request| {
        let rank = request.split(['/', ' ']).nth(2).unwrap();
        Reply::Raw(served[rank.parse::<usize>().unwrap()].clone())
    });
    let bench = Bench::new();
    let shell = &bench.shell;
    let doc = shell.doc_new(None).unwrap();
    for (rank, (kind, body, expected, lines)) in CASES.into_iter().enumerate() {
        let now = shell.doc_read(doc.id.clone()).unwrap();
        bench.edit(&now, |value| {
            value["http"]["url"] = server.at(&format!("/{rank}")).into()
        });
        let exchange = bench.send(&doc).unwrap();
        assert_eq!((exchange.status, &*exchange.reason), (201, "Fait"));
        assert_eq!(exchange.body, expected, "{kind}");
        let whole = if body == GZIP { 14 } else { body.len() };
        let sizes = (exchange.wire_size, exchange.size);
        assert_eq!(sizes, (body.len() as u64, whole as u64), "{kind}");
        assert_eq!(exchange.content_type.as_deref(), kind.split('\r').next());
        assert_eq!(cookie(&exchange.headers), ("•••", true));
        let response = exchange.response;
        if !lines.is_empty() {
            let view = pretty(shell, &response).unwrap();
            assert_eq!(texts(shell, &view), lines, "{kind}");
        }
        let image = shell.served("main", &format!("/image/{}", response.0));
        let is_image = expected == BodyKind::Image;
        assert_eq!(image, is_image.then(|| ("image/png", PNG.to_vec())));
        let revealed = shell.response_reveal_headers(response).unwrap();
        assert_eq!(cookie(&revealed), ("s=sentinelle", false));
    }
}

/// Coupée en route : une erreur, jamais un début pris pour la réponse, et celle d'avant se lit encore.
#[test]
fn a_response_cut_short_is_an_error() {
    let is_cut = AtomicBool::new(false);
    let server = Server::new(move |_| match is_cut.swap(true, Ordering::SeqCst) {
        true => Reply::Whole("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nmoitié".to_owned()),
        false => ok("Content-Type: text/plain\r\n", "entière"),
    });
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), ""))]);
    let doc = bench.doc(&collection, "r.yml");
    let former = bench.send(&doc).unwrap().response;
    assert_eq!(bench.send(&doc).unwrap_err().code, "net.closed");
    assert_eq!(stored(&bench).len(), 1);
    let view = pretty(&bench.shell, &former).unwrap();
    assert_eq!(texts(&bench.shell, &view), ["entière"]);
}

// ---- Tout ce qu'un serveur peut répéter

/// Secrets du coffre, du serveur de jetons, et d'un cookie. Accentué : le premier change d'octets d'un jeu de caractères à l'autre.
const SECRETS: [&str; 6] = [
    "sentinelle-coffre-éà",
    "sentinelle-client",
    "sentinelle-acces",
    "sentinelle-renouveler",
    "sentinelle-identite",
    "sentinelle-cookie",
];

/// Texte entre `mark` et l'un de ces signes.
fn after<'t>(text: &'t str, mark: &str) -> Option<&'t str> {
    text.split_once(mark)?.1.split(['"', ',', '\r', '&']).next()
}

/// Signature de cette requête, telle que son serveur la lit.
fn signature(request: &str) -> Option<String> {
    let marks = [
        "Signature=",
        "oauth_signature=\"",
        "PasswordDigest=\"",
        ";signature=",
    ];
    let found = marks.iter().find_map(|mark| after(request, mark))?;
    let decoded = percent_encoding::percent_decode_str(found).decode_utf8();
    Some(decoded.unwrap().into_owned())
}

/// Page qui répète la requête reçue, sa signature, et chaque secret sous chaque forme ; un en-tête et un cookie aussi.
fn indiscreet(request: &str) -> Reply {
    const TOKENS: &str = "{\"access_token\":\"sentinelle-acces\",\"refresh_token\":\"sentinelle-renouveler\",\"id_token\":\"sentinelle-identite\",\"expires_in\":3600}";
    if request.starts_with("POST /jeton ") {
        return json(TOKENS);
    }
    // Ses jetons : seul l'envoi qui les emploie les connaît.
    let has_token = request.contains("sentinelle-acces");
    let told = SECRETS
        .iter()
        .filter(|secret| has_token || !TOKENS.contains(**secret));
    let told: Vec<_> = told.flat_map(|secret| forms(secret)).collect();
    let signature = signature(request).unwrap_or_default();
    let body = format!(
        "<p>{request}</p>\n<p>{signature}</p>\n<p>{}</p>",
        told.join("</p>\n<p>")
    );
    let authorization = after(request, "uthorization: ").unwrap_or_default();
    let headers = format!(
        "Content-Type: text/html; charset=utf-8\r\nX-Rappel: {authorization} {signature} {}\r\nSet-Cookie: s=sentinelle-cookie\r\n",
        SECRETS[1]
    );
    ok(&headers, &body)
}

/// Une authentification de chaque sorte, dont les clés viennent du coffre. `EMETTEUR` : adresse du serveur de jetons.
const AUTHENTICATIONS: [(&str, &str); 6] = [
    ("basic", "username: ada\n    password: \"{{cle}}\""),
    (
        "oauth2",
        "flow: client_credentials\n    accessTokenUrl: EMETTEUR/jeton\n    credentials:\n      clientId: ada\n      clientSecret: \"{{client}}\"",
    ),
    (
        "awsv4",
        "accessKeyId: IDENTIFIANT\n    secretAccessKey: \"{{client}}\"\n    sessionToken: \"{{cle}}\"\n    service: iam\n    region: eu-west-3",
    ),
    (
        "oauth1",
        "consumerKey: ada\n    consumerSecret: \"{{client}}\"\n    accessToken: \"{{cle}}\"\n    accessTokenSecret: \"{{client}}\"\n    signatureMethod: HMAC-SHA256\n    placement: header",
    ),
    ("wsse", "username: ada\n    password: \"{{client}}\""),
    (
        "akamai-edgegrid",
        "accessToken: \"{{cle}}\"\n    clientToken: ada\n    clientSecret: \"{{client}}\"",
    ),
];

/// Une requête par authentification, avec une valeur du coffre dans son adresse et dans un en-tête. Leurs documents.
fn loaded(bench: &Bench, server: &Server) -> Vec<Doc> {
    let texts = AUTHENTICATIONS.map(|(kind, fields)| {
        let fields = fields.replace("EMETTEUR", &server.at(""));
        let more = format!(
            "  headers:\n    - name: X-Cle\n      value: \"{{{{cle}}}}\"\n  auth:\n    type: {kind}\n    {fields}\n"
        );
        let text = request("GET", &server.at("/{{client}}"), &more);
        (format!("{kind}.yml"), text)
    });
    let environment = "name: local\nvariables:\n  - name: cle\n    secret: true\n  - name: client\n    secret: true\n";
    let files = texts.iter().map(|(name, text)| (&**name, &**text));
    let files: Vec<_> = files.chain([(LOCAL, environment)]).collect();
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    let docs = texts.iter().map(|(name, _)| bench.doc(&collection, name));
    let docs: Vec<_> = docs.collect();
    bench.fill(&docs[0], LOCAL, "cle", SECRETS[0]);
    bench.fill(&docs[0], LOCAL, "client", SECRETS[1]);
    docs
}

/// Ce que l'écran, le presse-papiers et l'aperçu reçoivent, et le nom proposé pour enregistrer.
fn shown(
    bench: &Bench,
    exchange: &Exchange,
    signature: Option<&str>,
) -> Vec<(&'static str, String)> {
    let shell = &bench.shell;
    let response = &exchange.response;
    let view = raw(shell, response).unwrap();
    assert!(view.masked);
    shell.response_copy(view.id.clone(), None).unwrap();
    for hidden in PIECES.into_iter().chain(signature) {
        let found = shell.response_search(view.id.clone(), hidden.to_owned(), 0);
        assert_eq!(found.unwrap(), None);
    }
    shell.response_open_html(response.clone()).unwrap();
    let path = format!("/html/{}", response.0);
    let (_, page) = shell.served("preview", &path).unwrap();
    let copied = bench.desk.copied.lock().unwrap().pop().unwrap().0;
    let saved = bench.path("reçue.html");
    assert!(save_to(bench, response, &saved).unwrap());
    let body = fs::read(shell.kept(response).unwrap().body()).unwrap();
    // Le fichier, lui, est celui du serveur, à l'octet près (D-RESP-02).
    assert_eq!(fs::read(&saved).unwrap(), body);
    fs::remove_file(saved).unwrap();
    let name = bench.desk.names.lock().unwrap().pop().unwrap();
    vec![
        ("réponse", serde_json::to_string(exchange).unwrap()),
        ("vue", texts(shell, &view).concat()),
        ("copie", copied),
        ("aperçu", String::from_utf8(page).unwrap()),
        ("nom du fichier", name),
    ]
}

/// D-SEC-04. Un serveur bavard répète la requête : coffre, mot de passe Basic, jetons OAuth 2.0, signatures et cookies restent
/// cachés partout où la réponse se montre. Seul le geste explicite les découvre.
#[test]
fn whatever_the_server_repeats_stays_hidden() {
    let server = Server::new(indiscreet);
    let bench = Bench::new();
    for (doc, (kind, _)) in loaded(&bench, &server).iter().zip(AUTHENTICATIONS) {
        let exchange = bench.send_in(doc, LOCAL).unwrap();
        let mut received = server.next();
        if kind == "oauth2" {
            received = server.next();
        }
        let signature = signature(&received);
        let is_signed = !["basic", "oauth2"].contains(&kind);
        assert_eq!(signature.is_some(), is_signed, "{kind} : {received}");
        let known = SECRETS.iter().flat_map(|secret| forms(secret));
        let hidden = known.chain(PIECES.map(str::to_owned));
        let hidden: Vec<_> = hidden.chain(signature.clone()).collect();
        for (place, text) in shown(&bench, &exchange, signature.as_deref()) {
            let found = hidden.iter().find(|hidden| text.contains(*hidden));
            assert_eq!(found, None, "{kind}, {place} : {text}");
        }
        let revealed = bench.shell.response_reveal_headers(exchange.response);
        let revealed = revealed.unwrap().into_iter();
        let echo = revealed.rev().find(|header| header.name == "x-rappel");
        assert!(echo.unwrap().value.contains(SECRETS[1]));
    }
}

// ---- Personne ne la montrera

/// Fait `act` pendant que la réponse d'un nouvel envoi, reçue en entier, se range.
fn lose(bench: &Bench, doc: &Doc, act: impl FnOnce(&SendId)) {
    let shot = Shot::default();
    let send = shot.send.clone();
    let lost = thread::scope(|scope| {
        let settling = hold(&bench.shell.held.list);
        let sent = scope.spawn(|| bench.shoot(doc, shot));
        bench.wait_phase(&send, Phase::Download);
        // Le temps qu'elle finisse d'arriver. Trop court, l'envoi serait annulé plus tôt, avec le même résultat.
        thread::sleep(Duration::from_millis(300));
        act(&send);
        drop(settling);
        sent.join().unwrap()
    });
    assert_eq!(lost.unwrap_err().code, "ui.cancelled");
}

fn close(bench: &Bench, doc: &Doc) {
    let (shell, id) = (Arc::clone(&bench.shell), doc.id.clone());
    thread::spawn(move || shell.doc_close(id));
    bench.until(|| bench.shell.place(&doc.id).is_err());
}

#[test]
fn a_response_cancelled_once_received_leaves_nothing_and_takes_nothing_away() {
    let server = Server::new(|_| ok("", "corps"));
    let bench = Bench::new();
    let text = request("GET", &server.at("/"), "");
    let collection = bench.open_with(&[("r.yml", &text), ("s.yml", &text)]);
    let [doc, other] = ["r.yml", "s.yml"].map(|name| bench.doc(&collection, name));
    let former = bench.send(&doc).unwrap().response;
    // Seul son onglet la retient encore : faire de la place à celle qui arrive l'effacerait.
    for _ in 0..20 {
        bench.send(&other).unwrap();
    }
    lose(&bench, &doc, |send| {
        bench.shell.send_cancel(send.clone()).unwrap()
    });
    let view = pretty(&bench.shell, &former).unwrap();
    assert_eq!(texts(&bench.shell, &view), ["corps"]);
    // Vingt et un corps, et cette vue.
    assert_eq!(stored(&bench).len(), 22);
}

/// « Derniers envois » rouvre les réponses déjà montrées d'une requête qui a un fichier, pas celle que personne n'a vue.
#[test]
fn closing_a_document_during_its_send_only_loses_that_response() {
    let server = Server::new(|_| ok("", "corps"));
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/"), ""))]);
    let saved = bench.doc(&collection, "r.yml");
    let former = bench.send(&saved).unwrap().response;
    lose(&bench, &saved, |_| close(&bench, &saved));
    assert!(bench.shell.kept(&former).is_ok());
    assert_eq!(stored(&bench).len(), 1);
    bench.shell.response_clear(former).unwrap();

    let unsaved = bench.shell.doc_new(None).unwrap();
    bench.edit(&unsaved, |value| {
        value["http"]["url"] = server.at("/").into()
    });
    bench.send(&unsaved).unwrap();
    lose(&bench, &unsaved, |_| close(&bench, &unsaved));
    bench.until(|| stored(&bench).is_empty());
}
