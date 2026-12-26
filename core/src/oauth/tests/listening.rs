//! Écoute du retour : où, qui est entendu, et quand elle se ferme (D-AUTH-03).

use super::*;
use crate::oauth::browser::authorize_within;
use crate::oauth::callback::{Expected, Listener, MAX_VISITS};
use std::time::Instant;

const STATE: &str = "bon-state";

async fn listener(written: &str) -> Listener {
    Listener::open(written).await.ok().unwrap()
}

fn expected() -> Expected {
    Expected {
        state: Secret::new(STATE),
        is_fragment: false,
    }
}

async fn is_open(address: &str) -> bool {
    connect(&Url::parse(address).unwrap()).await.is_ok()
}

#[tokio::test]
async fn only_plain_http_to_this_computer_is_accepted() {
    for refused in [
        "https://127.0.0.1:8990/",
        "http://exemple.com/",
        "http://127.0.0.2/",
        "http://0.0.0.0/",
        "http://192.168.1.1/",
        "http://localhost.exemple.com/",
        "http://app.localhost/",
        "http://127.0.0.1@exemple.com/",
        "http://moi@localhost/",
        "http://localhost:0x50/",
        "http://localhost:70000/",
        "http://localhost/#ancre",
        "localhost:8990",
        "iamapi://retour",
        "://",
    ] {
        let error = Listener::open(refused).await.err().unwrap();
        assert_eq!(error.to_string(), "oauth.callback_url", "{refused}");
    }
}

/// Le port écrit est tenu, et l'adresse annoncée reste celle du fichier ; sinon, un port libre y est ajouté.
#[tokio::test]
async fn the_port_is_the_written_one_or_a_free_one() {
    let port = closed_port();
    for written in [
        "http://127.0.0.1:{}",
        "http://LOCALHOST:{}/a?b=c",
        "http://[::1]:{}/%61",
    ] {
        let written = written.replace("{}", &port.to_string());
        let listener = listener(&written).await;
        assert_eq!(listener.redirect, written);
        assert!(is_open(&written).await, "{written}");
    }
    for (written, start, end) in [
        ("", "http://127.0.0.1:", "/callback"),
        ("http://127.0.0.1/a?b=c", "http://127.0.0.1:", "/a?b=c"),
        ("http://localhost", "http://localhost:", ""),
        ("http://localhost:/a", "http://localhost:", "/a"),
        ("http://[::1]/", "http://[::1]:", "/"),
        ("http://127.0.0.1:0/", "http://127.0.0.1:", "/"),
    ] {
        let listener = listener(written).await;
        let port = listener
            .redirect
            .strip_prefix(start)
            .and_then(|rest| rest.strip_suffix(end));
        let port: u16 = port
            .unwrap_or_else(|| panic!("{}", listener.redirect))
            .parse()
            .unwrap();
        assert!(port > 0 && is_open(&listener.redirect).await, "{written}");
    }
}

/// `localhost` mène à l'une ou l'autre des boucles locales, selon le navigateur.
#[tokio::test]
async fn localhost_is_heard_on_both_loopbacks() {
    let listener = listener("http://localhost/").await;
    for host in ["127.0.0.1", "[::1]"] {
        assert!(
            is_open(&listener.redirect.replace("localhost", host)).await,
            "{host}"
        );
    }
}

#[tokio::test]
async fn a_port_already_taken_is_named() {
    let held = listener("http://127.0.0.1/").await;
    let port = Url::parse(&held.redirect).unwrap().port().unwrap();

    let error = Listener::open(&held.redirect).await.err().unwrap();

    assert_eq!(error.to_string(), format!("oauth.port port={port}"));
}

/// `localhost` mène d'abord à `[::1]` sous Windows : le retour irait chez cet autre programme.
#[tokio::test]
async fn a_port_taken_on_the_other_loopback_is_named() {
    let held = TcpListener::bind("[::1]:0").await.unwrap();
    assert_taken(held.local_addr().unwrap().port()).await;
}

/// Tenu sur toutes les adresses en accès exclusif, Windows répond « accès refusé » et non « déjà pris ».
#[cfg(windows)]
#[tokio::test]
async fn a_port_held_exclusively_everywhere_is_named() {
    use socket2::{Domain, Socket, Type};
    use std::net::{Ipv6Addr, SocketAddr};
    let held = Socket::new(Domain::IPV6, Type::STREAM, None).unwrap();
    held.set_exclusive_address(true).unwrap();
    // Réservé sans écouter : le pare-feu n'a rien à demander.
    held.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)).into())
        .unwrap();
    let address = held.local_addr().unwrap().as_socket().unwrap();
    assert_taken(address.port()).await;
}

async fn assert_taken(port: u16) {
    let opened = Listener::open(&format!("http://localhost:{port}/")).await;
    let error = opened.err().expect("autre programme ignoré");
    assert_eq!(error.to_string(), format!("oauth.port port={port}"));
}

/// Le navigateur normalise l'adresse avant de l'ouvrir : `visit` fait de même.
#[tokio::test]
async fn the_return_is_heard_where_the_browser_goes() {
    for path in [
        "",
        "/%61",
        "/a|b",
        "/a?q=é",
        "/retour/é",
        "/mon retour",
        "/a/../b",
        "/a/./b",
        "/a\\b",
        "/a\"b",
        "/{id}",
        "/a^b",
    ] {
        let listener = listener(&format!("http://127.0.0.1{path}")).await;
        let mark = if path.contains('?') { '&' } else { '?' };
        let address = format!("{}{mark}code=bon&state={STATE}", listener.redirect);
        let page = tokio::select! {
            page = visit("GET", &address, "") => page,
            _ = async { (listener.wait(expected()).await, std::future::pending::<()>().await) } => panic!(),
        };
        assert!(page.starts_with("HTTP/1.1 200 "), "{path} : {page}");
    }
}

/// Chrome demande `/a%7Cb` pour `/a|b`, que la bibliothèque `url` laisse tel quel : `visit` ne le montrerait pas.
#[tokio::test]
async fn the_return_is_heard_however_the_browser_encodes_it() {
    for (written, asked, status) in [
        ("/a|b", "/a%7Cb", 200),
        ("/a|b", "/a%7cb", 200),
        ("/a%7Cb", "/a|b", 200),
        ("/é", "/%c3%a9", 200),
        ("/a|b", "/a%7Cc", 404),
        ("/a|b", "/a%257Cb", 404),
    ] {
        for is_fragment in [false, true] {
            let listener = listener(&format!("http://127.0.0.1{written}")).await;
            let address = listener.redirect.replace(written, asked);
            let fields = format!("code=bon&state={STATE}");
            let (method, address, body) = match is_fragment {
                true => ("POST", address, &*fields),
                false => ("GET", format!("{address}?{fields}"), ""),
            };
            let expected = Expected {
                is_fragment,
                ..expected()
            };
            let page = tokio::select! {
                page = visit(method, &address, body) => page,
                _ = async { (listener.wait(expected).await, std::future::pending::<()>().await) } => panic!(),
            };
            let start = format!("HTTP/1.1 {status} ");
            assert!(
                page.starts_with(&start),
                "{method} {written} {asked} : {page}"
            );
        }
    }
}

/// Un autre programme du poste ouvre des connexions sans rien y envoyer : la plus ancienne cède la place.
#[tokio::test]
async fn mute_connections_do_not_hold_back_the_right_return() {
    let listener = listener("http://127.0.0.1/retour").await;
    let address = listener.redirect.clone();
    let visitor = tokio::spawn(async move {
        let url = Url::parse(&address).unwrap();
        let mut mutes = Vec::new();
        for _ in 0..=MAX_VISITS {
            mutes.push(connect(&url).await.unwrap());
        }
        let end = tokio::time::timeout(servers::PATIENCE, mutes[0].read(&mut [0; 1])).await;
        let end = end.expect("la plus ancienne est restée ouverte");
        assert!(matches!(end, Ok(0) | Err(_)));
        let last = mutes[MAX_VISITS].try_read(&mut [0; 1]);
        let last = last.map_err(|error| error.kind());
        assert_eq!(last, Err(std::io::ErrorKind::WouldBlock));
        visit("GET", &format!("{address}?code=bon&state={STATE}"), "").await
    });

    let waiting = tokio::time::timeout(servers::PATIENCE, listener.wait(expected())).await;

    let fields = waiting.expect("bon retour jamais entendu").ok().unwrap();
    assert_eq!(fields["code"], "bon");
    assert!(visitor.await.unwrap().starts_with("HTTP/1.1 200 "));
}

/// Le bon retour attend déjà quand une rafale arrive derrière lui : il est lu avant d'être chassé.
#[tokio::test]
async fn a_burst_does_not_drive_the_right_return_away() {
    let listener = listener("http://127.0.0.1/retour").await;
    let url = Url::parse(&listener.redirect).unwrap();
    let mut right = connect(&url).await.unwrap();
    let request = format!("GET /retour?code=bon&state={STATE} HTTP/1.1\r\nHost: x\r\n\r\n");
    right.write_all(request.as_bytes()).await.unwrap();
    let mut burst = Vec::new();
    for _ in 0..3 * MAX_VISITS {
        burst.push(connect(&url).await.unwrap());
    }

    let waiting = tokio::time::timeout(servers::PATIENCE, listener.wait(expected())).await;

    let fields = waiting.expect("bon retour chassé").ok().unwrap();
    assert_eq!(fields["code"], "bon");
}

/// Rien de ce que d'autres envoient n'interrompt l'attente, ni ne la retient.
#[tokio::test]
async fn only_the_right_state_is_heard() {
    let listener = listener("http://127.0.0.1/retour").await;
    let address = listener.redirect.clone();
    let root = address.strip_suffix("/retour").unwrap().to_owned();
    let visitor = tokio::spawn(async move {
        // Connexion ouverte d'avance par le navigateur, muette jusqu'au bout.
        let mute = connect(&Url::parse(&address).unwrap()).await.unwrap();
        for (method, target, status) in [
            ("GET", "/favicon.ico", 404),
            ("GET", "/", 404),
            ("GET", &*format!("/retour/?code=a&state={STATE}"), 404),
            ("POST", &*format!("/retour?code=a&state={STATE}"), 404),
            ("GET", "/retour", 400),
            ("GET", "/retour?code=pirate", 400),
            ("GET", "/retour?code=pirate&state=", 400),
            ("GET", "/retour?code=pirate&state=mauvais-state", 400),
            ("GET", &*format!("/retour?code=pirate&state={STATE}x"), 400),
            ("GET", "/retour?error=access_denied", 400),
            ("GET", "/retour?error=access_denied&state=autre", 400),
        ] {
            let page = visit(method, &format!("{root}{target}"), "").await;
            assert!(
                page.starts_with(&format!("HTTP/1.1 {status} ")),
                "{method} {target} : {page}"
            );
        }
        // Toujours là : les autres n'ont pas attendu qu'elle soit abandonnée.
        let end = mute.try_read(&mut [0; 1]).map_err(|error| error.kind());
        assert_eq!(end, Err(std::io::ErrorKind::WouldBlock));
        visit("GET", &format!("{address}?code=bon&state={STATE}"), "").await
    });

    // Un visiteur en échec doit faire échouer le test, pas le bloquer.
    let waiting = tokio::time::timeout(servers::PATIENCE, listener.wait(expected())).await;

    let fields = waiting.expect("bon retour jamais entendu").ok().unwrap();
    assert_eq!(fields["code"], "bon");
    let page = visitor.await.unwrap();
    assert!(page.starts_with("HTTP/1.1 200 OK"), "{page}");
}

/// Page fixe, dans les deux langues, sans rien de ce que l'adresse portait.
#[tokio::test]
async fn the_page_shows_nothing_from_outside() {
    let hostile = format!("<script>{SENTINEL}</script>");
    let hostile: String = form_urlencoded::byte_serialize(hostile.as_bytes()).collect();
    for (query, french) in [
        (
            format!("code={hostile}&state={STATE}&x={hostile}"),
            "Retour reçu.",
        ),
        (
            format!("error={hostile}&error_description={hostile}&state={STATE}"),
            "refusée",
        ),
        (format!("code=a&state={hostile}"), "Aucune demande"),
    ] {
        let listener = listener("").await;
        let address = format!("{}?{query}", listener.redirect);
        let page = tokio::select! {
            page = visit("GET", &address, "") => page,
            // La page d'un retour entendu est remise avant la fin de l'attente.
            _ = async { (listener.wait(expected()).await, std::future::pending::<()>().await) } => panic!(),
        };
        assert!(
            !page.contains(SENTINEL) && !page.contains("<script"),
            "{page}"
        );
        assert!(
            page.contains(french) && page.contains("lang=\"en\""),
            "{page}"
        );
        let head = page.to_lowercase();
        for line in [
            "content-security-policy: default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n",
            "content-type: text/html; charset=utf-8\r\n",
            "cache-control: no-store\r\n",
            "referrer-policy: no-referrer\r\n",
            "x-content-type-options: nosniff\r\n",
        ] {
            assert!(head.contains(line), "{line} absent : {page}");
        }
    }
}

fn code_flow(callback: &str) -> Grant {
    grant(json!({
        "flow": "authorization_code", "authorizationUrl": "http://sso.test/autoriser",
        "accessTokenUrl": "http://sso.test/jeton", "callbackUrl": callback,
    }))
}

/// En parcours implicite aussi, où un refus peut arriver dans l'adresse et non dans l'ancre.
#[tokio::test]
async fn a_refusal_of_the_user_is_a_clear_error() {
    let implicit =
        || grant(json!({"flow": "implicit", "authorizationUrl": "http://sso.test/autoriser"}));
    for (config, error, reason) in [
        (code_flow(""), "access_denied", "access_denied"),
        (code_flow(""), SENTINEL, "?"),
        (implicit(), "access_denied", "access_denied"),
    ] {
        let open = |url: &Url| {
            let (back, state) = (
                parameter(url, "redirect_uri").unwrap(),
                parameter(url, "state").unwrap(),
            );
            let address =
                format!("{back}?error={error}&error_description={SENTINEL}&state={state}");
            tokio::spawn(async move { visit("GET", &address, "").await });
            Ok(())
        };
        let client = Bench::new().client;
        let asking = fetch(&client, &config, &open, &silent);
        let result = tokio::time::timeout(servers::PATIENCE, asking).await;
        assert_eq!(
            result
                .expect("refus jamais entendu")
                .err()
                .unwrap()
                .to_string(),
            format!("oauth.refused reason={reason}")
        );
    }
}

/// Fin par le délai, par un navigateur qui ne s'ouvre pas, par l'annulation : plus personne n'écoute.
#[tokio::test]
async fn the_door_closes_whatever_the_end() {
    let address = format!("http://localhost:{}/", closed_port());
    let config = code_flow(&address);
    let closed = || async {
        assert!(!is_open(&address).await);
        assert!(!is_open(&address.replace("localhost", "[::1]")).await);
    };

    let phases = Mutex::new(Vec::new());
    let note = |event| phases.lock().unwrap().push(event);
    let limit = Duration::from_millis(300);
    let late = authorize_within(limit, &config, &|_| Ok(()), &note).await;
    assert_eq!(late.err().unwrap().to_string(), "oauth.timeout seconds=0.3");
    assert_eq!(
        phases.into_inner().unwrap(),
        [Event::Phase(Phase::Authorize)]
    );
    closed().await;

    let failing = |_: &Url| Err(Error::new(Code::OauthUrlScheme, []));
    let failed = fetch(&Bench::new().client, &config, &failing, &silent).await;
    assert_eq!(failed.err().unwrap().code, Code::OauthUrlScheme);
    closed().await;

    let client = Bench::new().client;
    let (sender, opened) = tokio::sync::oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let open = |_: &Url| {
        sender.lock().unwrap().take().unwrap().send(()).unwrap();
        Ok(())
    };
    let mut visitor = tokio::select! {
        _ = fetch(&client, &config, &open, &silent) => panic!("terminé seul"),
        visitor = async {
            opened.await.unwrap();
            let visitor = connect(&Url::parse(&address).unwrap()).await.unwrap();
            // Le temps que l'écoute l'accepte. Trop court, le test serait seulement indulgent.
            tokio::time::sleep(Duration::from_millis(50)).await;
            visitor
        } => visitor,
    };
    let end = tokio::time::timeout(servers::PATIENCE, visitor.read(&mut [0; 1])).await;
    assert!(matches!(
        end.expect("connexion restée ouverte"),
        Ok(0) | Err(_)
    ));
    closed().await;
}

/// Après le bon retour, l'écoute est fermée avant même que le code soit échangé.
#[tokio::test]
async fn a_second_return_finds_no_one() {
    let address = Mutex::new(String::new());
    let (port, mut asked) =
        servers::replying(json_answer("200 OK", &json!({"access_token": "a"}))).await;
    let mut config = code_flow("");
    config.config.access_token_url = Some(format!("http://sso.test:{port}/").into());
    let open = |url: &Url| {
        let (back, state) = (
            parameter(url, "redirect_uri").unwrap(),
            parameter(url, "state").unwrap(),
        );
        address.lock().unwrap().clone_from(&back);
        tokio::spawn(
            async move { visit("GET", &format!("{back}?code=1&state={state}"), "").await },
        );
        Ok(())
    };
    let started = Instant::now();

    let token = fetch(&Bench::new().client, &config, &open, &silent).await;

    assert!(token.is_ok());
    assert!(started.elapsed() < servers::PATIENCE);
    assert_eq!(seen(&mut asked).await.form()[1], ("code", "1"));
    let address = address.into_inner().unwrap();
    assert!(!is_open(&address).await);
}
