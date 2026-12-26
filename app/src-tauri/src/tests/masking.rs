//! Aucun secret n'atteint la webview (D-SEC-04) : une valeur reconnaissable dans chaque champ sensible, un serveur qui les répète sous
//! toutes les formes, et tout ce qui part vers la page, relu à la recherche de chacune.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use iamapi_core::error::Code;
use serde::Serialize;

const LOCAL: &str = "environments/local.yml";

/// Accentué : un serveur le répète en UTF-8, ou en ISO-8859-1 où l'octet seul n'est plus de l'UTF-8.
const SECRETS: [&str; 6] = [
    "sentinelle-variable-éàü",
    "sentinelle-client",
    "sentinelle-acces",
    "sentinelle-renouveler",
    "sentinelle-session",
    "sentinelle-en-clair",
];

/// Ce qu'un serveur, un proxy ou un journal en ferait.
pub(super) fn forms(secret: &str) -> Vec<String> {
    let encoded: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    let json = serde_json::to_string(secret).unwrap();
    let ascii: String = secret
        .chars()
        .map(|c| match c.is_ascii() {
            true => c.to_string(),
            false => format!("\\u{:04x}", c as u32),
        })
        .collect();
    vec![
        secret.to_owned(),
        encoded.clone(),
        encoded.to_lowercase(),
        json.trim_matches('"').to_owned(),
        ascii,
        BASE64_STANDARD.encode(secret),
        BASE64_URL_SAFE_NO_PAD.encode(secret),
        BASE64_STANDARD.encode(format!("ada:{secret}")),
    ]
}

/// Morceau assez long pour trahir un secret, même coupé ou lu dans un autre jeu de caractères.
pub(super) const PIECES: [&str; 2] = ["sentinelle", "c2VudGluZWxsZS"];

fn check(what: &str, sent: &impl Serialize) {
    let text = serde_json::to_string(sent).unwrap();
    for piece in PIECES {
        assert!(!text.contains(piece), "{what} : {text}");
    }
    for form in SECRETS.iter().flat_map(|secret| forms(secret)) {
        assert!(!text.contains(&form), "{what} : {form} dans {text}");
    }
}

/// Octets d'un texte en ISO-8859-1, tels qu'un vieux serveur les écrit.
fn latin(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u32 as u8).collect()
}

/// En-têtes qui répètent chaque secret, sous chaque forme.
fn echoes() -> Vec<u8> {
    let mut headers: Vec<u8> = Vec::new();
    for (rank, secret) in SECRETS.iter().enumerate() {
        for (form, text) in forms(secret).iter().enumerate() {
            headers.extend(format!("X-Echo-{rank}-{form}: a {text} b\r\n").into_bytes());
        }
        headers.extend(format!("X-Latin-{rank}: a ").into_bytes());
        headers.extend(latin(secret));
        headers.extend(b" b\r\n");
    }
    headers
}

/// Donne le jeton, puis répond à la requête en répétant tout ce qu'il a pu connaître.
fn chatty() -> Server {
    const TOKEN: &str = "{\"access_token\":\"sentinelle-acces\",\"refresh_token\":\"sentinelle-renouveler\",\"expires_in\":60}";
    let status: &[u8] = b"HTTP/1.1 200 vu sentinelle-session\r\n";
    let kind = b"Content-Type: text/plain; x=sentinelle-client\r\nContent-Length: 0\r\n\r\n";
    let whole = [status, &echoes(), kind].concat();
    Server::new(move |request| match request.starts_with("POST /jeton/") {
        true => json(TOKEN),
        false => Reply::Raw(whole.clone()),
    })
}

/// Un secret dans chaque champ : adresse, valeur et nom d'un en-tête, cookie écrit, secret du client, jeton placé dans l'adresse.
fn loaded(url: &str, issuer: &str) -> String {
    let more = format!(
        "  headers:
    - name: X-Cle
      value: \"a{{{{cle}}}}\"
    - name: \"X-{{{{client}}}}\"
      value: b
    - name: Cookie
      value: s=sentinelle-en-clair
  auth:
    type: oauth2
    flow: client_credentials
    accessTokenUrl: \"{issuer}/{{{{cle}}}}?k={{{{client}}}}\"
    credentials:
      clientId: ada
      clientSecret: \"{{{{client}}}}\"
      placement: basic_auth_header
    tokenConfig:
      placement:
        query: jeton
    additionalParameters:
      accessTokenRequest:
        - name: x
          value: \"{{{{cle}}}}\"
          placement: query
"
    );
    request("POST", url, &more)
}

#[test]
fn nothing_sent_to_the_page_carries_a_secret() {
    let last = chatty();
    let to = "fin;jsessionid=sentinelle-session?k=sentinelle-client";
    let to = format!("http://localhost:{}/{to}", last.port);
    let cookie = "Set-Cookie: session=sentinelle-session; Path=/\r\n";
    let first = Server::new(move |_| found(302, &to, cookie));
    let bench = Bench::new();
    let environment = "name: local\nvariables:\n  - name: cle\n    secret: true\n  - name: client\n    secret: true\n";
    let text = loaded(&first.at("/{{cle}}?q={{client}}"), &last.at("/jeton"));
    let collection = bench.open_with(&[("r.yml", &text), (LOCAL, environment)]);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, LOCAL, "cle", SECRETS[0]);
    bench.fill(&doc, LOCAL, "client", SECRETS[1]);

    let shown = bench.preview(&doc, Some(LOCAL)).unwrap();
    check("aperçu", &shown);
    let asked = last.at("/jeton/•••?k=•••&x=•••");
    assert_eq!(shown.writes[0].address, asked);
    let variables = bench.shell.variables_list(doc.id.clone()).unwrap();
    check("variables", &variables);
    let exchange = bench.send_in(&doc, LOCAL).unwrap();
    let received = [last.next(), first.next(), last.next()];
    assert!(received[1].contains("sentinelle-acces"), "{}", received[1]);
    check("réponse", &exchange);
    assert!(exchange.headers.len() > 50 && exchange.redirects.len() == 1);
    // Retirés en changeant d'hôte : un nom d'en-tête peut porter un secret, lui aussi.
    let removed = &exchange.redirects[0].removed;
    assert!(removed.iter().any(|name| name == "X-•••"), "{removed:?}");
    let shown = &exchange.address;
    assert!(shown.contains("/fin;jsessionid=•••?k=•••"), "{shown}");
    let again = bench.preview(&doc, Some(LOCAL)).unwrap();
    check("aperçu, cookie reçu", &again);
    check("jeton", &bench.token(&doc));
    let cookies = bench.shell.cookies_list(Some(collection.id.clone()));
    check("cookies", &cookies.unwrap());
    check("événements", &bench.events());
}

/// Un serveur choisit l'hôte où il renvoie, un secret peut être celui d'un proxy ou d'un serveur de jetons : l'erreur les citerait.
#[test]
fn an_error_never_cites_a_secret() {
    let closed = {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        free.local_addr().unwrap().port()
    };
    let to = format!("http://sentinelle-session.localhost:{closed}/");
    let server = Server::new(move |_| found(302, &to, "Set-Cookie: s=sentinelle-session\r\n"));
    let bench = Bench::new();
    let token = format!(
        "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: \"http://{{{{client}}}}.localhost:{closed}/\"\n    credentials:\n      clientId: a\n"
    );
    let environment = "name: local\nvariables:\n  - name: client\n    secret: true\n";
    let files = [
        ("renvoi.yml", &*request("GET", &server.at("/"), "")),
        ("jeton.yml", &request("GET", &server.at("/"), &token)),
        (
            "hote.yml",
            &request(
                "GET",
                &format!("http://{{{{client}}}}.localhost:{closed}/"),
                "",
            ),
        ),
        (LOCAL, environment),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    let docs = ["renvoi.yml", "jeton.yml", "hote.yml"].map(|name| bench.doc(&collection, name));
    // Majuscules : l'hôte joint, lui, est en minuscules.
    bench.fill(&docs[0], LOCAL, "client", "Sentinelle-Client");
    for doc in &docs {
        check("aperçu", &bench.preview(doc, Some(LOCAL)).unwrap());
        let refused = bench.send_in(doc, LOCAL).unwrap_err();
        assert_eq!(refused.code, Code::NetRefused.as_str(), "{refused:?}");
        assert!(refused.params["host"].contains("•••"), "{refused:?}");
        check("échec", &refused);
    }
    let refused = bench.fetch_token(&docs[1], Some(LOCAL), id()).unwrap_err();
    check("échec du jeton", &refused);
    check("événements", &bench.events());
}

/// Moins de quatre lettres, collées à d'autres : `Redactor` ne les cherche pas. L'en-tête se cache alors en entier.
#[test]
fn a_secret_too_short_to_be_found_hides_its_whole_header() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let more = "  headers:\n    - name: X-Cle\n      value: \"a{{cle}}b\"\n";
    let files = [
        ("r.yml", &*request("GET", &server.at("/"), more)),
        (
            LOCAL,
            "name: local\nvariables:\n  - name: cle\n    secret: true\n",
        ),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, LOCAL, "cle", "xy");
    let shown = bench.preview(&doc, Some(LOCAL)).unwrap().headers;
    let sent = bench.send_in(&doc, LOCAL).unwrap().sent;
    assert!(server.next().contains("X-Cle: axyb\r\n"));
    for headers in [shown, sent] {
        let found = headers.into_iter().find(|header| header.name == "X-Cle");
        let found = found.unwrap();
        assert_eq!((&*found.value, found.masked), ("•••", true));
    }
}
