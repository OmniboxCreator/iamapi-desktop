//! Jetons OAuth 2.0, avec un faux serveur et un navigateur que l'essai joue lui-même (D-AUTH-01).

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::SystemTime;
use tauri::async_runtime::block_on;
use url::Url;

const DEV: &str = "environments/dev.yml";
const PROD: &str = "environments/prod.yml";
/// Les mêmes valeurs que dans [`DEV`].
const TWIN: &str = "environments/jumeau.yml";

/// Donne à chaque demande un jeton qui dit son client, et de quel numéro il est.
fn issuer(lifetime: u32) -> Server {
    let count = AtomicUsize::new(1);
    Server::new(move |request| {
        let (_, form) = request.split_once("\r\n\r\n").unwrap();
        if !request.starts_with("POST /jeton ") {
            return ok("", "");
        }
        let client = form
            .split('&')
            .find_map(|field| field.strip_prefix("client_id="));
        let number = count.fetch_add(1, Ordering::SeqCst);
        json(&format!(
            "{{\"access_token\":\"sentinelle-{}-{number}\",\"token_type\":\"Bearer\",\"expires_in\":{lifetime}}}",
            client.unwrap()
        ))
    })
}

fn credentials(server: &Server) -> String {
    format!(
        "auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: {}\n    credentials:\n      clientId: \"{{{{client}}}}\"\n      clientSecret: \"{{{{cle}}}}\"\n",
        server.at("/jeton")
    )
}

fn environment(name: &str, client: &str) -> String {
    format!(
        "name: {name}\nvariables:\n  - name: client\n    value: {client}\n  - name: cle\n    secret: true\n"
    )
}

fn bearer(request: &str) -> &str {
    let line = request
        .lines()
        .find(|line| line.starts_with("Authorization: "));
    line.map_or("", |line| line.trim_start_matches("Authorization: Bearer "))
}

/// Deux environnements, chacun son client : aucun n'envoie jamais le jeton de l'autre, même au retour.
#[test]
fn changing_environment_never_sends_the_former_token() {
    let server = issuer(3600);
    let bench = Bench::new();
    let files = [
        (
            "r.yml",
            &*request(
                "GET",
                &server.at("/api"),
                &format!("  {}", credentials(&server)),
            ),
        ),
        (DEV, &environment("dev", "essais")),
        (PROD, &environment("prod", "production")),
        (TWIN, &environment("jumeau", "essais")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    for name in [DEV, PROD, TWIN] {
        bench.choose(&collection, name);
        bench.fill(&doc, name, "cle", "sentinelle-du-client");
    }
    let send = |environment: &str| {
        bench.choose(&collection, environment);
        bench.send_in(&doc, environment).unwrap();
        let mut received = server.next();
        let is_asked = received.starts_with("POST /jeton ");
        if is_asked {
            received = server.next();
        }
        (is_asked, bearer(&received).to_owned())
    };
    assert_eq!(send(DEV), (true, "sentinelle-essais-1".to_owned()));
    bench.choose(&collection, PROD);
    assert_eq!(bench.token(&doc).state, TokenState::None);
    assert_eq!(send(PROD), (true, "sentinelle-production-2".to_owned()));
    assert_eq!(send(DEV), (false, "sentinelle-essais-1".to_owned()));
    // Même configuration, autre environnement : ce n'est pas le même jeton.
    assert_eq!(send(TWIN), (true, "sentinelle-essais-3".to_owned()));
    bench.choose(&collection, DEV);
    let token = bench.token(&doc);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    let left = token.expires_at.unwrap() - now.as_millis() as i64;
    assert!(token.state == TokenState::Valid && (3_000_000..=3_600_000).contains(&left));

    // Oublié ici, l'autre environnement garde le sien.
    bench.shell.token_forget(doc.id.clone()).unwrap();
    assert_eq!(bench.token(&doc).state, TokenState::None);
    assert_eq!(send(PROD), (false, "sentinelle-production-2".to_owned()));
    assert_eq!(send(DEV), (true, "sentinelle-essais-4".to_owned()));
    // Un nouveau secret du client donne une autre configuration.
    bench.fill(&doc, DEV, "cle", "sentinelle-neuve");
    assert_eq!(bench.token(&doc).state, TokenState::None);
}

/// Sur un dossier, c'est le jeton des requêtes qui en héritent. Ni une adresse vide, ni un fichier joint absent n'empêchent de le
/// demander.
#[test]
fn the_token_of_a_folder_is_the_one_its_requests_send() {
    let server = issuer(3600);
    let bench = Bench::new();
    let folder = format!(
        "info:\n  name: F\n  type: folder\nrequest:\n  {}",
        credentials(&server)
    );
    let missing = "  auth: inherit\n  body:\n    type: file\n    data:\n      - filePath: absent.bin\n        selected: true\n";
    let files = [
        ("F/folder.yml", &*folder),
        (
            "F/r.yml",
            &*request("GET", &server.at("/api"), "  auth: inherit\n"),
        ),
        ("F/abime.yml", &*request("POST", "", missing)),
        (DEV, &environment("dev", "essais")),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, DEV);
    let docs = ["F", "F/r.yml", "F/abime.yml"].map(|name| bench.doc(&collection, name));
    bench.fill(&docs[1], DEV, "cle", "sentinelle-du-client");
    let [folder, request, broken] = &docs;
    let token = bench.fetch_token(folder, Some(DEV), id()).unwrap();
    assert_eq!(token.state, TokenState::Valid);
    server.next();
    for doc in &docs {
        assert_eq!(bench.token(doc), token);
    }
    bench.send_in(request, DEV).unwrap();
    assert_eq!(bearer(&server.next()), "sentinelle-essais-1");
    // « Obtenir un jeton » en demande toujours un neuf.
    bench.fetch_token(broken, Some(DEV), id()).unwrap();
    server.next();
    bench.send_in(request, DEV).unwrap();
    assert_eq!(bearer(&server.next()), "sentinelle-essais-2");
    let refused = bench.fetch_token(folder, None, id()).unwrap_err();
    assert_eq!(refused.code, "ui.environment_changed");
}

/// Une collection dont l'environnement est protégé, sa requête qui lit et celle qui écrit, toutes deux derrière un jeton. Le premier
/// jeton donné expire aussitôt, les autres durent.
struct Guarded {
    bench: Bench,
    server: Server,
    collection: Collection,
    reading: Doc,
    writing: Doc,
}

impl Guarded {
    fn new() -> Self {
        let count = AtomicUsize::new(0);
        let server = Server::new(
            move |request| match request.starts_with("POST /jeton?tous=1 ") {
                true => {
                    let lifetime = 3600 * count.fetch_add(1, Ordering::SeqCst);
                    json(&format!(
                        "{{\"access_token\":\"a\",\"expires_in\":{lifetime}}}"
                    ))
                }
                false => ok("", ""),
            },
        );
        let bench = Bench::new();
        let auth = credentials(&server).replace("/jeton", "/jeton?tous=1");
        let requests =
            ["GET", "PUT"].map(|method| request(method, &server.at("/api"), &format!("  {auth}")));
        let files = [
            ("lire.yml", &*requests[0]),
            ("ecrire.yml", &requests[1]),
            (PROD, &environment("prod", "production")),
        ];
        let collection = bench.open_with(&files);
        bench.choose(&collection, PROD);
        let [reading, writing] =
            ["lire.yml", "ecrire.yml"].map(|name| bench.doc(&collection, name));
        bench.fill(&reading, PROD, "cle", "sentinelle-du-client");
        let guarded = Self {
            bench,
            server,
            collection,
            reading,
            writing,
        };
        guarded.protect(true);
        guarded
    }

    fn protect(&self, protected: bool) {
        let (shell, id) = (&self.bench.shell, self.collection.id.clone());
        shell
            .environment_protect(id, path(PROD), protected)
            .unwrap();
    }

    fn write(&self, method: &str, address: &str) -> Write {
        Write {
            method: method.to_owned(),
            address: self.server.at(address),
        }
    }

    fn writes(&self, doc: &Doc) -> Vec<Write> {
        self.bench.preview(doc, Some(PROD)).unwrap().writes
    }

    fn send(&self, doc: &Doc, confirmed: &[Write]) -> Result<(), String> {
        let shot = Shot {
            environment: Some(path(PROD)),
            confirmed: confirmed.to_vec(),
            ..Shot::default()
        };
        let sent = self.bench.shoot(doc, shot).map(drop);
        sent.map_err(|failure| failure.code)
    }

    fn fetch(&self, confirmed: &[Write]) -> Result<(), String> {
        let (doc, confirmed) = (&self.reading, confirmed.to_vec());
        let asked = self
            .bench
            .fetch_token_confirmed(doc, Some(PROD), id(), confirmed);
        asked.map(drop).map_err(|failure| failure.code)
    }
}

/// Demander un jeton est écrire, à une adresse que la collection choisit : dans un environnement protégé, cela se confirme, pour un
/// `GET` aussi.
#[test]
fn a_protected_environment_confirms_the_request_for_a_token() {
    let guarded = Guarded::new();
    let Guarded {
        reading, writing, ..
    } = &guarded;
    let refused = |code: &str| Err(code.to_owned());
    let asking = [guarded.write("POST", "/jeton?tous=1")];
    let request = [guarded.write("PUT", "/api")];
    assert_eq!(guarded.writes(reading), asking);
    assert_eq!(
        guarded.writes(writing),
        [&asking[..], &request[..]].concat()
    );
    assert_eq!(guarded.bench.token(reading).writes, asking);
    assert_eq!(
        guarded.send(reading, &[]),
        refused("ui.environment_protected")
    );
    assert_eq!(guarded.fetch(&[]), refused("ui.environment_protected"));
    let elsewhere = [guarded.write("POST", "/jeton")];
    assert_eq!(guarded.send(reading, &elsewhere), refused("ui.doc_stale"));
    assert_eq!(guarded.fetch(&elsewhere), refused("ui.doc_stale"));
    // La question ne citait que la requête : le jeton a expiré depuis.
    assert_eq!(guarded.send(writing, &request), refused("ui.doc_stale"));
    assert!(guarded.server.got_nothing());
}

/// La demande se confirme chaque fois qu'elle partirait, et seulement alors.
#[test]
fn a_token_still_valid_has_nothing_to_confirm() {
    let guarded = Guarded::new();
    let (reading, server) = (&guarded.reading, &guarded.server);
    let asking = [guarded.write("POST", "/jeton?tous=1")];
    // Expiré à peine reçu : la suivante le redemande.
    for _ in 0..2 {
        assert_eq!(guarded.writes(reading), asking);
        assert!(guarded.send(reading, &[]).is_err());
        assert_eq!(guarded.send(reading, &asking), Ok(()));
        assert!(server.next().starts_with("POST /jeton?tous=1 "));
        assert!(server.next().starts_with("GET /api "));
    }
    assert_eq!(guarded.writes(reading), []);
    assert_eq!(guarded.send(reading, &[]), Ok(()));
    let request = guarded.writes(&guarded.writing);
    assert_eq!(request, [guarded.write("PUT", "/api")]);
    assert_eq!(guarded.send(&guarded.writing, &request), Ok(()));
    for wanted in ["GET /api ", "PUT /api "] {
        assert!(server.next().starts_with(wanted));
    }
    // Un geste en demande toujours un neuf.
    assert!(guarded.fetch(&[]).is_err() && server.got_nothing());
    assert_eq!(guarded.fetch(&asking), Ok(()));
    guarded.protect(false);
    assert_eq!(guarded.fetch(&[]), Ok(()));
}

#[test]
fn an_expired_token_is_asked_again() {
    let server = issuer(0);
    let bench = Bench::new();
    let files = [
        (
            "r.yml",
            &*request(
                "GET",
                &server.at("/api"),
                &format!("  {}", credentials(&server)),
            ),
        ),
        (DEV, &environment("dev", "essais")),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, DEV);
    let doc = bench.doc(&collection, "r.yml");
    bench.fill(&doc, DEV, "cle", "sentinelle-du-client");
    for number in 1..3 {
        bench.send_in(&doc, DEV).unwrap();
        assert!(server.next().starts_with("POST /jeton "));
        assert_eq!(
            bearer(&server.next()),
            format!("sentinelle-essais-{number}")
        );
        assert_eq!(bench.token(&doc).state, TokenState::Expired);
    }
}

/// Le secret du client irait à un serveur que l'écran ne montrait pas : un environnement changé sans que personne ne l'annonce, ou une
/// version du document qui n'est plus la bonne.
#[test]
fn a_token_is_not_asked_for_what_the_screen_did_not_show() {
    let [shown, other] = [(); 2].map(|()| issuer(3600));
    let bench = Bench::new();
    let dev = |server: &Server| {
        let host = server.at("");
        format!("name: dev\nvariables:\n  - name: hote\n    value: {host}\n")
    };
    let auth = "  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: \"{{hote}}/jeton\"\n    credentials:\n      clientId: essai\n";
    let files = [
        ("r.yml", &*request("GET", "{{hote}}/api", auth)),
        (DEV, &dev(&shown)),
    ];
    let collection = bench.open_with(&files);
    bench.choose(&collection, DEV);
    bench.unwatch(&collection);
    let doc = bench.doc(&collection, "r.yml");
    bench.preview(&doc, Some(DEV)).unwrap();
    bench.write("essai", &[(DEV, &dev(&other))]);
    let ask = |revision| {
        let shell = Arc::clone(&bench.shell);
        block_on(shell.token_fetch(doc.id.clone(), revision, Some(path(DEV)), id(), Vec::new()))
    };
    for revision in [doc.revision, doc.revision + 1] {
        assert_eq!(ask(revision).unwrap_err().code, "ui.doc_stale");
        assert!(shown.got_nothing() && other.got_nothing());
    }
    // Relu depuis : l'écran montre le nouveau serveur.
    assert_eq!(ask(doc.revision).unwrap().state, TokenState::Valid);
    assert!(shown.got_nothing() && other.next().starts_with("POST /jeton "));
}

/// Ce que ferait le navigateur, une fois l'accord donné : revenir à l'adresse annoncée, avec le `state` de la demande. En parcours
/// implicite, la page servie renvoie l'ancre, où est le jeton.
fn accept(address: &str) {
    use std::io::{Read, Write};
    let address = Url::parse(address).unwrap();
    let field = |name: &str| {
        let mut fields = address.query_pairs();
        fields.find(|(own, _)| own == name).unwrap().1.into_owned()
    };
    let back = Url::parse(&field("redirect_uri")).unwrap();
    let (place, state) = (("127.0.0.1", back.port().unwrap()), field("state"));
    let mut browser = std::net::TcpStream::connect(place).unwrap();
    let (line, body) = match &*field("response_type") {
        "token" => {
            let body = format!("access_token=sentinelle-implicite&token_type=bearer&state={state}");
            (format!("POST {}", back.path()), body)
        }
        _ => {
            assert_eq!(field("code_challenge_method"), "S256");
            let line = format!("GET {}?code=c0de&state={state}", back.path());
            (line, String::new())
        }
    };
    let head = format!(
        "Host: {}:{}\r\nContent-Length: {}\r\nConnection: close",
        place.0,
        place.1,
        body.len()
    );
    write!(browser, "{line} HTTP/1.1\r\n{head}\r\n\r\n{body}").unwrap();
    let _ = browser.read_to_string(&mut String::new());
}

/// Le navigateur s'ouvre sur le serveur d'accord, l'utilisateur accepte, et la requête part. Un seul événement `authorize`, quoi que
/// fasse la demande de jeton ; les étapes qui suivent sont celles de la requête.
#[test]
fn the_browser_gives_its_agreement_and_the_request_leaves() {
    let server = issuer(3600);
    let bench = Bench::new();
    let auth = format!(
        "  auth:\n    type: oauth2\n    flow: authorization_code\n    authorizationUrl: {0}/accord\n    accessTokenUrl: {0}/jeton\n    credentials:\n      clientId: essai\n",
        server.at("")
    );
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/api"), &auth))]);
    let doc = bench.doc(&collection, "r.yml");
    bench.forget_events();
    let shot = Shot::default();
    let send = shot.send.clone();
    let opened = || bench.desk.opened.lock().unwrap().clone();
    let exchange = thread::scope(|scope| {
        let sent = scope.spawn(|| bench.shoot(&doc, shot));
        bench.until(|| !opened().is_empty());
        assert!(opened()[0].starts_with(&server.at("/accord?")));
        accept(&opened()[0]);
        sent.join().unwrap().unwrap()
    });
    let asked = server.next();
    assert!(asked.starts_with("POST /jeton ") && asked.contains("code=c0de"));
    assert_eq!(bearer(&server.next()), "sentinelle-essai-1");
    let mut sent = exchange.sent.iter();
    let hidden = sent.find(|header| header.name == "Authorization");
    assert_eq!(hidden.unwrap().value, "Bearer •••");
    use Phase::{Authorize, Connect, Download, Send, Token, Wait};
    assert_eq!(
        phases(&bench, &send),
        [Authorize, Token, Connect, Send, Wait, Download]
    );
    // Gardé : le navigateur ne se rouvre pas.
    bench.send(&doc).unwrap();
    assert_eq!(opened().len(), 1);
}

/// L'accord donné, l'adresse ne se copie plus : ni pendant que le code s'échange contre un jeton, ni, sans cet échange, pendant que la
/// requête attend sa réponse.
#[test]
fn the_address_is_only_copied_while_the_browser_is_awaited() {
    for (flow, awaited) in [
        ("authorization_code", "POST /jeton "),
        ("implicit", "GET /api "),
    ] {
        let server = Server::new(|_| Reply::Stalled(String::new()));
        let bench = Bench::new();
        let auth = format!(
            "  auth:\n    type: oauth2\n    flow: {flow}\n    authorizationUrl: {0}/accord\n    accessTokenUrl: {0}/jeton\n    credentials:\n      clientId: essai\n",
            server.at("")
        );
        let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/api"), &auth))]);
        let doc = bench.doc(&collection, "r.yml");
        let shot = Shot::default();
        let send = shot.send.clone();
        let copy = || bench.shell.authorization_copy(send.clone());
        thread::scope(|scope| {
            let sent = scope.spawn(|| bench.shoot(&doc, shot));
            bench.until(|| !bench.desk.opened.lock().unwrap().is_empty());
            copy().unwrap();
            accept(&bench.desk.opened.lock().unwrap()[0]);
            assert!(server.next().starts_with(awaited), "{flow}");
            let refused = copy().map_err(|failure| failure.code);
            // Avant de juger : un essai qui échoue ne doit pas attendre un serveur qui ne répond pas.
            bench.shell.send_cancel(send.clone()).unwrap();
            assert!(sent.join().unwrap().is_err());
            assert_eq!(refused, Err("ui.cancelled".to_owned()), "{flow}");
        });
    }
}

fn phases(bench: &Bench, wanted: &SendId) -> Vec<Phase> {
    let events = bench.events().into_iter();
    let phases = events.filter_map(|event| match event {
        AppEvent::SendProgress { send, phase, .. } if send == *wanted => Some(phase),
        _ => None,
    });
    phases.collect()
}

/// Le refus se lit à son champ, sous l'authentification de ce document-là.
#[test]
fn a_faulty_configuration_is_told_at_its_field() {
    let bench = Bench::new();
    let auth = |more: &str| {
        let auth = format!("  auth:\n    type: oauth2\n    flow: client_credentials\n{more}");
        request("GET", "http://127.0.0.1:9/", &auth)
    };
    let bearer = "  auth:\n    type: bearer\n    token: a\n";
    let files = [
        ("sans.yml", auth("")),
        (
            "schema.yml",
            auth("    accessTokenUrl: ftp://h/x\n    credentials:\n      clientId: a\n"),
        ),
        (
            "client.yml",
            auth("    accessTokenUrl: http://127.0.0.1:9/x\n"),
        ),
        ("autre.yml", request("GET", "http://127.0.0.1:9/", bearer)),
    ];
    let files = files.each_ref().map(|(name, text)| (*name, &**text));
    let collection = bench.open_with(&files);
    for (name, code, field) in [
        ("sans.yml", "oauth.missing", "accessTokenUrl"),
        ("schema.yml", "oauth.url_scheme", "accessTokenUrl"),
        ("client.yml", "oauth.missing", "credentials/clientId"),
    ] {
        let doc = bench.doc(&collection, name);
        let expected = Some(format!("/http/auth/{field}"));
        let (sent, fetched) = (bench.send(&doc), bench.fetch_token(&doc, None, id()));
        for refused in [sent.unwrap_err(), fetched.unwrap_err()] {
            assert_eq!(
                (&*refused.code, &refused.field),
                (code, &expected),
                "{name}"
            );
        }
    }
    let other = bench.doc(&collection, "autre.yml");
    assert_eq!(bench.token(&other).state, TokenState::None);
    assert!(bench.fetch_token(&other, None, id()).is_err());
}

/// Ce que le formulaire écrit : l'`id_token` part, et l'expiration se règle par un renouvellement, à sa propre adresse, avec les
/// paramètres ajoutés de chaque demande.
#[test]
fn the_settings_of_the_form_are_followed() {
    let count = AtomicUsize::new(0);
    let server = Server::new(move |request| match request.split(' ').nth(1).unwrap() {
        "/api" => ok("", ""),
        _ => {
            let number = count.fetch_add(1, Ordering::SeqCst);
            json(&format!(
                "{{\"access_token\":\"acces-{number}\",\"id_token\":\"identite-{number}\",\"refresh_token\":\"suite-{number}\",\"expires_in\":0}}"
            ))
        }
    });
    let bench = Bench::new();
    let collection = bench.open_with(&[("r.yml", &request("GET", &server.at("/api"), ""))]);
    let doc = bench.doc(&collection, "r.yml");
    bench.edit(&doc, |value| {
        value["http"]["auth"] = serde_json::json!({
            "type": "oauth2",
            "flow": "client_credentials",
            "accessTokenUrl": server.at("/jeton"),
            "refreshTokenUrl": server.at("/suite"),
            "credentials": { "clientId": "essais", "placement": "body" },
            "tokenConfig": { "source": "id_token" },
            "settings": { "autoFetchToken": true, "autoRefreshToken": true },
            "additionalParameters": {
                "accessTokenRequest": [{ "name": "audience", "value": "api", "placement": "body" }],
                "refreshTokenRequest": [{ "name": "X-Suite", "value": "oui", "placement": "header" }],
            },
        });
    });
    bench.send(&doc).unwrap();
    let asked = server.next();
    assert!(asked.starts_with("POST /jeton "), "{asked}");
    assert!(asked.contains("audience=api"), "{asked}");
    assert_eq!(bearer(&server.next()), "identite-0");
    bench.send(&doc).unwrap();
    let renewed = server.next();
    assert!(renewed.starts_with("POST /suite "), "{renewed}");
    assert!(renewed.to_lowercase().contains("x-suite: oui"), "{renewed}");
    assert!(renewed.contains("refresh_token=suite-0"), "{renewed}");
    assert!(!renewed.contains("audience"), "{renewed}");
    assert_eq!(bearer(&server.next()), "identite-1");
}
