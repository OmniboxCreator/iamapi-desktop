//! D'un chemin à l'autre : ce qui passe au suivant, ce qui n'y passe jamais, et ce qu'en dit l'erreur.

use super::*;
use crate::net::tests::logins::post;
use crate::request::LoginMethod;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

/// Un proxy de `http://` qui revient sur ce port, devant ce serveur.
async fn reopened(port: u16, server: u16) {
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let mut server = TcpStream::connect(("127.0.0.1", server)).await.unwrap();
            let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
        }
    });
}

/// Répond une fois. Son port est déjà fermé quand la réponse part : personne ne s'y reconnecte.
async fn answering_once(answer: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        drop(listener);
        servers::read_request(&mut client).await.unwrap();
        client.write_all(answer.as_bytes()).await.unwrap();
    });
    port
}

/// La réponse la plus courante, `PROXY …; DIRECT`, et un serveur que seul le proxy atteint : l'erreur nomme le proxy. Revenu, il sert dès
/// l'envoi suivant, et reprend sa place.
#[tokio::test]
async fn a_proxy_that_returns_serves_again() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let port = closed_port();
    let (address, _seen) = serving(&always(&format!("PROXY proxy.test:{port}; DIRECT"))).await;
    let inside = by(&address, "http://absent.test/");
    let outside = by(&address, format!("http://dehors.test:{server}/"));

    // Le proxy d'abord, puis après la connexion directe, qu'il suit désormais.
    for _ in 0..2 {
        let error = bench.failure(&inside).await;
        let expected = format!("net.proxy_script_down host=absent.test proxy=proxy.test:{port}");
        assert_eq!(error.to_string(), expected);
    }
    let exchange = bench.send(&outside).await.unwrap();
    assert_eq!(exchange.hops[0].proxy, None, "il est évité");

    reopened(port, server).await;
    let name = Some(format!("proxy.test:{port}"));
    for request in [&inside, &outside] {
        let exchange = bench.send(request).await.unwrap();
        assert_eq!(exchange.hops[0].proxy, name);
    }
}

/// Ce qui suit `DIRECT` sert aussi, si le serveur ne se laisse pas joindre. Un serveur qui a accepté la connexion garde la requête.
#[tokio::test]
async fn a_direct_connection_also_gives_way() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let (port, mut asked) = http_proxy(server, None).await;
    let (address, _seen) = serving(&always(&format!("DIRECT; PROXY proxy.test:{port}"))).await;
    let closed = format!("http://interne.test:{}/", closed_port());
    for url in ["http://absent.test/", "http://muet.test/", &closed] {
        let exchange = bench.send(&by(&address, url)).await.unwrap();
        assert!(exchange.hops[0].proxy.is_some(), "{url}");
        assert!(next(&mut asked).await.starts_with(&format!("GET {url} ")));
    }

    let hasty = answering(|_| Vec::new()).await.0;
    let url = format!("http://interne.test:{hasty}/");
    let error = bench.failure(&by(&address, url)).await;
    assert_eq!(error.code, Code::NetClosed);
    assert!(asked.try_recv().is_err());
}

/// Un proxy qui a répondu puis ferme son port garde l'étape : le second ne reçoit ni la requête, ni la preuve destinée au serveur.
#[tokio::test]
async fn a_proxy_that_answered_then_closed_is_never_replaced() {
    let bench = Bench::new();
    let (second, mut asked) = http_proxy(replying(OK).await.0, None).await;
    let digest = |url: &str| post(url.to_owned(), LoginMethod::Digest, SENTINEL, 3);
    for (request, answer) in [
        // Le serveur, à travers lui, demande de s'authentifier.
        (
            digest("http://interne.test/"),
            "HTTP/1.1 401 X\r\nWWW-Authenticate: Digest realm=r, nonce=n, qop=auth\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        ),
        // Lui-même, avant d'ouvrir un tunnel.
        (
            get("https://interne.test/"),
            "HTTP/1.1 407 X\r\nProxy-Authenticate: Negotiate\r\nProxy-Authenticate: NTLM\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        ),
    ] {
        let first = answering_once(answer).await;
        let list = format!("PROXY proxy.test:{first}; PROXY proxy.test:{second}; DIRECT");
        let (address, _seen) = serving(&always(&list)).await;
        let mut request = Resolved {
            proxy: Proxy::Script(address),
            ..request
        };
        let accepted = format!("http://proxy.test:{first}");
        request.settings.allowed_sessions.push(accepted);
        let error = bench.failure(&request).await;
        let expected = format!("net.proxy_unreachable host=proxy.test port={first}");
        assert_eq!(error.to_string(), expected);
        assert!(asked.try_recv().is_err());
    }
}

/// Le proxy du système ne voit pas passer l'adresse du script, qui peut porter un jeton. Un autre processus reçoit ses variables
/// d'environnement, comme dans `system_proxy_comes_from_the_environment`.
#[tokio::test]
async fn the_script_itself_is_downloaded_directly() {
    const ADDRESS: &str = "IAMAPI_TEST_PAC";
    if let Ok(address) = std::env::var(ADDRESS) {
        let bench = Bench::new();
        let choice = chosen(&bench.client, &address, "http://a.exemple.org/").await;
        assert_eq!(ways(choice), "Http choisi.test:1");
        return;
    }
    let (address, mut asked) = serving(&always("PROXY choisi.test:1")).await;
    let (system, mut at_system) = http_proxy(1, None).await;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "net::tests::pac::relays::the_script_itself_is_downloaded_directly",
        ])
        .env(ADDRESS, address)
        .env("http_proxy", format!("http://proxy.test:{system}"))
        .env_remove("no_proxy")
        .env_remove("NO_PROXY");
    let child = tokio::task::spawn_blocking(move || child.output());
    let child = child.await.unwrap().unwrap();

    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{said}");
    next(&mut asked).await;
    assert!(at_system.try_recv().is_err(), "passé par le proxy");
}
