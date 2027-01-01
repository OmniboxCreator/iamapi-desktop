//! Proxy choisi par un script : chemin que prend la requête, et relais entre les sources. Un vrai enfant, l'annulation et les scripts
//! sans fin sont dans `cli/tests/proxied`.

mod corpus;
mod kept;
mod relays;

use super::*;
use crate::net::pac::Choice;
use crate::net::proxy::Sources;
use crate::request::{ManualProxy, ProxyKind};
use servers::{OK, answering, closed_port, http_proxy, next, replying, secure, serve, socks_proxy};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `PROXY un:8080; DIRECT`.
fn listed(proxies: impl IntoIterator<Item = Option<ManualProxy>>) -> String {
    let shown = |proxy: Option<ManualProxy>| match proxy {
        None => "DIRECT".to_owned(),
        Some(proxy) => format!("{:?} {}:{}", proxy.kind, proxy.host, proxy.port),
    };
    proxies
        .into_iter()
        .map(shown)
        .collect::<Vec<_>>()
        .join("; ")
}

fn ways(choice: Choice) -> String {
    match choice.skipped {
        Some(error) => error.code.as_str().to_owned(),
        None => listed(
            [choice.first]
                .into_iter()
                .chain(choice.others)
                .map(|way| way.proxy),
        ),
    }
}

async fn chosen(client: &Client, script: &str, url: &str) -> Choice {
    let sources = Sources {
        script: Some(script.to_owned()),
        ..Sources::default()
    };
    let quiet = |_| {};
    client
        .choose(sources, url, &Trace::new(&quiet))
        .await
        .unwrap()
}

/// Une requête dont ce script choisit le proxy.
fn by(script: &str, url: impl Into<String>) -> Resolved {
    Resolved {
        proxy: Proxy::Script(script.to_owned()),
        ..get(url)
    }
}

/// Un serveur qui rend toujours ce script, et ce qu'on lui a demandé.
async fn serving(script: &str) -> (String, tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>) {
    let length = script.len();
    let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{script}");
    let (port, asked) = replying(answer).await;
    (
        format!("http://pac.test:{port}/proxy.pac?cle={SENTINEL}"),
        asked,
    )
}

fn always(answer: &str) -> String {
    format!("function FindProxyForURL() {{ return '{answer}' }}")
}

fn skipped(exchange: &Exchange) -> Option<&str> {
    let error = exchange.hops[0].script_skipped.as_ref();
    error.map(|error| error.code.as_str())
}

/// En clair et par CONNECT, le proxy est celui du script, et l'étape le dit. Le serveur du script ne reçoit qu'une demande nue.
#[tokio::test]
async fn the_request_goes_through_the_proxy_of_the_script() {
    let bench = Bench::new();
    let (plain, _received) = replying(OK).await;
    let (tls, _seen) = secure(bench.authority.identity(&["interne.test"])).await;
    for (server, url, expected) in [
        (
            plain,
            "http://interne.test/x?a=1",
            "GET http://interne.test/x?a=1 HTTP/1.1\r\n",
        ),
        (
            tls,
            "https://interne.test/x",
            "CONNECT interne.test:443 HTTP/1.1\r\n",
        ),
    ] {
        let (port, mut at_proxy) = http_proxy(server, None).await;
        let (address, mut asked) = serving(&always(&format!("PROXY proxy.test:{port}"))).await;
        let mut request = by(&address, url);
        request.headers = vec![sensitive("Authorization", SENTINEL)];
        request.settings.timeout = Some(servers::PATIENCE);

        assert!(matches!(proxy_for(&request).unwrap(), Planned::ByScript));
        assert!(asked.try_recv().is_err(), "l'aperçu a contacté quelqu'un");
        let (result, events) = bench.observe(&request).await;

        let hop = &result.unwrap().hops[0];
        assert!(next(&mut at_proxy).await.starts_with(expected));
        let name = Some(format!("proxy.test:{port}"));
        assert_eq!(
            (&hop.proxy, hop.proxy_source),
            (&name, Some(ProxySource::Script))
        );
        assert!(hop.timings.proxy.is_some() && hop.script_skipped.is_none());
        let told = Event::Connected {
            address: hop.remote,
            proxy: name,
            source: Some(ProxySource::Script),
        };
        assert!(events.contains(&told), "{events:?}");
        let head = String::from_utf8(next(&mut asked).await).unwrap();
        assert!(head.starts_with("GET /proxy.pac?cle="), "{head}");
        for absent in ["authorization", "cookie", "proxy-"] {
            assert!(!head.to_ascii_lowercase().contains(absent), "{head}");
        }
    }
}

/// Une adresse porte souvent un jeton, et `dnsResolve` laisse sortir ce que reçoit le script.
#[tokio::test]
async fn the_script_sees_only_part_of_the_address() {
    let folder = tempfile::tempdir().unwrap();
    // Le proxy porte ce que le script a reçu, un caractère par nom.
    let code = "function FindProxyForURL(url, host) { return 'PROXY ' + Array.from(url + ' ' + host, (c) => c.charCodeAt(0)).join('-') + ':1' }";
    let file = written(&folder, "a.pac", code);
    let bench = Bench::new();
    for (url, expected) in [
        (
            "https://API.exemple.org/a/b?jeton=x#y",
            "https://api.exemple.org/ api.exemple.org",
        ),
        (
            "https://api.exemple.org:8443/a",
            "https://api.exemple.org:8443/ api.exemple.org",
        ),
        (
            "https://api.exemple.org?jeton=x",
            "https://api.exemple.org/ api.exemple.org",
        ),
        (
            "http://api.exemple.org:80/a/b?jeton=x#y",
            "http://api.exemple.org/a/b api.exemple.org",
        ),
        (
            "http://api.exemple.org:81",
            "http://api.exemple.org:81/ api.exemple.org",
        ),
        (
            "http://bücher.exemple/é",
            "http://xn--bcher-kva.exemple/é xn--bcher-kva.exemple",
        ),
        (
            "http://[2001:db8::1]/a",
            "http://[2001:db8::1]/a 2001:db8::1",
        ),
    ] {
        let choice = chosen(&bench.client, &file, url).await;
        let host = choice.first.proxy.unwrap().host;
        let seen = host
            .split('-')
            .map(|code| char::from_u32(code.parse().unwrap()).unwrap());
        assert_eq!(seen.collect::<String>(), expected, "{url}");
    }
}

/// Le premier proxy refuse, le deuxième ne répond pas, le troisième sert. L'envoi suivant va droit au but.
#[tokio::test]
async fn a_dead_proxy_gives_way_to_the_next_then_is_avoided() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let (alive, mut asked) = http_proxy(server, None).await;
    let dead = closed_port();
    let list = format!(
        "PROXY proxy.test:{dead}; HTTPS muet.test:1; PROXY absent.test:1; PROXY proxy.test:{alive}; DIRECT"
    );
    let (address, _seen) = serving(&always(&list)).await;
    let request = by(&address, "http://interne.test/");

    let (result, events) = bench.observe(&request).await;

    assert_eq!(
        result.unwrap().hops[0].proxy,
        Some(format!("proxy.test:{alive}"))
    );
    next(&mut asked).await;
    let requests = events
        .iter()
        .filter(|event| matches!(event, Event::Request { .. }));
    assert_eq!(requests.count(), 1);

    // Revenu, le premier n'est pas repris tout de suite.
    let returned = Arc::new(std::sync::atomic::AtomicBool::default());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", dead))
        .await
        .unwrap();
    let seen = Arc::clone(&returned);
    tokio::spawn(async move {
        let _ = listener.accept().await;
        seen.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let exchange = bench.send(&request).await.unwrap();
    assert_eq!(exchange.hops[0].proxy, Some(format!("proxy.test:{alive}")));
    assert!(!returned.load(std::sync::atomic::Ordering::Relaxed));
}

/// Tous tombés, ils sont tous essayés de nouveau : l'erreur nomme le dernier.
#[tokio::test]
async fn proxies_that_are_all_dead_are_tried_again() {
    let bench = Bench::new();
    let [one, other] = [closed_port(), closed_port()];
    let list = format!("PROXY proxy.test:{one}; PROXY proxy.test:{other}");
    let (address, _seen) = serving(&always(&list)).await;
    let request = by(&address, "http://interne.test/");
    let error = bench.failure(&request).await;
    let expected = format!("net.proxy_unreachable host=proxy.test port={other}");
    assert_eq!(error.to_string(), expected);

    let (server, _received) = replying(OK).await;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", one))
        .await
        .unwrap();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let mut server = tokio::net::TcpStream::connect(("127.0.0.1", server))
                .await
                .unwrap();
            let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
        }
    });
    let exchange = bench.send(&request).await.unwrap();
    assert_eq!(exchange.hops[0].proxy, Some(format!("proxy.test:{one}")));
}

/// Un proxy qui a accepté la connexion a peut-être reçu la requête : ce qui suit est son échec, et le second n'est jamais appelé.
#[tokio::test]
async fn a_proxy_that_answered_is_never_replaced() {
    let bench = Bench::new();
    let (second, mut asked) = http_proxy(1, None).await;
    for (url, answer, expected) in [
        ("http://interne.test/", "", "net.closed"),
        ("https://interne.test/", "", "net.proxy_protocol"),
        (
            "https://interne.test/",
            "HTTP/1.1 503 X\r\n\r\n",
            "net.proxy_status status=503",
        ),
        (
            "http://interne.test/",
            "HTTP/1.1 407 X\r\n\r\n",
            "net.proxy_auth",
        ),
    ] {
        let first = answering(move |_| answer.as_bytes().to_vec()).await.0;
        let list = format!("PROXY proxy.test:{first}; PROXY proxy.test:{second}; DIRECT");
        let (address, _seen) = serving(&always(&list)).await;
        let error = bench.failure(&by(&address, url)).await;
        assert_eq!(error.to_string(), expected, "{url} {answer:?}");
    }
    assert!(asked.try_recv().is_err());
}

#[tokio::test]
async fn a_script_may_choose_a_socks_proxy_or_none() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let (port, mut seen) = socks_proxy(server, None, 0).await;
    let (address, _asked) = serving(&always(&format!("SOCKS5 proxy.test:{port}"))).await;
    let exchange = bench
        .send(&by(&address, "http://interne.test/"))
        .await
        .unwrap();
    assert_eq!(next(&mut seen).await.version, 5);
    assert!(exchange.hops[0].proxy.is_some());

    let (address, _asked) = serving(&always("DIRECT")).await;
    let request = by(&address, format!("http://interne.test:{server}/"));
    let exchange = bench.send(&request).await.unwrap();
    let hop = &exchange.hops[0];
    assert_eq!(
        (&hop.proxy, hop.proxy_source),
        (&None, Some(ProxySource::Script))
    );
    assert_eq!(skipped(&exchange), None);
}

/// Chaque étape d'une redirection demande son proxy, comme pour les exclusions d'un proxy fixe.
#[tokio::test]
async fn the_script_is_asked_again_after_a_redirect() {
    let bench = Bench::new();
    let (direct, _received) = replying(OK).await;
    let (behind, _received) = replying(format!(
        "HTTP/1.1 302 X\r\nLocation: http://dehors.test:{direct}/\r\n\r\n"
    ))
    .await;
    let (port, _asked) = http_proxy(behind, None).await;
    let code = format!(
        "function FindProxyForURL(url, host) {{ return host == 'interne.test' ? 'PROXY proxy.test:{port}' : 'DIRECT' }}"
    );
    let (address, mut asked) = serving(&code).await;
    let mut request = by(&address, "http://interne.test/");
    request.settings.redirects = Some(1);

    let hops = bench.send(&request).await.unwrap().hops;

    let proxies: Vec<_> = hops.iter().map(|hop| hop.proxy.is_some()).collect();
    assert_eq!(proxies, [true, false]);
    next(&mut asked).await;
    assert!(asked.try_recv().is_err(), "script téléchargé deux fois");
}

/// Un script injoignable, illisible ou fautif : la requête part quand même, comme dans un navigateur, et la raison se dit. Il n'est pas
/// redemandé à l'envoi suivant.
#[tokio::test]
async fn a_script_that_does_not_serve_is_told() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("absent.pac");
    let as_url = url::Url::from_file_path(&missing).unwrap();
    let missing = missing.to_str().unwrap();
    let (server, _received) = replying(OK).await;
    let url = format!("http://interne.test:{server}/");
    let absent = format!("http://pac.test:{}/proxy.pac", closed_port());
    let large = format!("HTTP/1.1 200 OK\r\n\r\n{}", " ".repeat((1 << 20) + 1));
    let served = |answer: String| async move {
        let (port, asked) = replying(answer).await;
        (format!("http://pac.test:{port}/"), asked)
    };
    let (refused, _one) = served("HTTP/1.1 404 X\r\nContent-Length: 0\r\n\r\n".to_owned()).await;
    let (large, _two) = served(large).await;
    let (faulty, _three) = serving("function (").await;
    let (unread, failed) = ("net.proxy_script_unread", "net.proxy_script_failed");
    for (address, expected, place) in [
        (absent, unread, Some("pac.test")),
        (
            "http://absent.test/proxy.pac".to_owned(),
            unread,
            Some("absent.test"),
        ),
        (missing.to_owned(), unread, Some(missing)),
        (format!("{as_url}?cle={SENTINEL}"), unread, Some(missing)),
        (refused, unread, Some("pac.test")),
        (large, unread, Some("pac.test")),
        (faulty, failed, None),
    ] {
        let (result, events) = bench.observe(&by(&address, &*url)).await;
        let exchange = result.unwrap();
        let hop = &exchange.hops[0];
        assert_eq!((&hop.proxy, hop.proxy_source), (&None, None));
        let error = hop.script_skipped.clone().unwrap();
        assert_eq!(
            (
                error.code.as_str(),
                error.params.get("place").map(String::as_str)
            ),
            (expected, place),
            "{address}"
        );
        assert!(events.contains(&Event::ScriptSkipped(error)), "{events:?}");
    }
}

/// L'erreur ne montre qu'un serveur ou un fichier, même si l'adresse est mal écrite : compte et jeton restent cachés, dans les événements
/// aussi (voir [`Bench::observe`]).
#[tokio::test]
async fn a_misspelt_address_does_not_show_its_secrets() {
    let bench = Bench::new();
    let url = format!("http://interne.test:{}/", replying(OK).await.0);
    for (start, place) in [
        ("htp://pac.test/proxy.pac?cle=", "pac.test"),
        ("http:/pac.test/proxy.pac?cle=", "pac.test"),
        ("ftp://moi:s3cr3t-Sentinelle@pac.test/", "pac.test"),
        ("http://moi:s3cr3t-Sentinelle@pac.test/", "pac.test"),
        ("https//pac.test/proxy.pac?cle=", "•••"),
        ("dossier/proxy.pac?cle=", "•••"),
        ("moi:s3cr3t-Sentinelle@pac.test/", "•••"),
    ] {
        let request = by(&format!("{start}{SENTINEL}"), &*url);
        let exchange = bench.observe(&request).await.0.unwrap();
        let error = exchange.hops[0].script_skipped.clone().unwrap();
        let expected = format!("net.proxy_script_unread place={place}");
        assert_eq!(error.to_string(), expected, "{start}");
    }
}

/// Le script peut avoir déménagé, mais pas sans fin.
#[tokio::test]
async fn the_script_may_be_redirected() {
    let bench = Bench::new();
    let (address, _asked) = serving(&always("PROXY p.test:1")).await;
    let moved = |to: &str| format!("HTTP/1.1 302 X\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
    let (port, _asked) = replying(moved(&address)).await;
    let start = format!("http://pac.test:{port}/");
    let choice = chosen(&bench.client, &start, "http://a.exemple.org/").await;
    assert_eq!(ways(choice), "Http p.test:1");

    let (port, mut turns) = replying(moved("/")).await;
    let start = format!("http://pac.test:{port}/");
    let choice = chosen(&bench.client, &start, "http://a.exemple.org/").await;
    assert_eq!(ways(choice), "net.proxy_script_unread");
    let mut count = 0;
    while turns.try_recv().is_ok() {
        count += 1;
    }
    assert_eq!(count, 6, "une demande, puis cinq redirections");
}

/// Derrière un proxy d'entreprise, la connexion directe échoue, et sa seule erreur ne se comprendrait pas.
#[tokio::test]
async fn a_direct_failure_recalls_the_script() {
    let bench = Bench::new();
    let absent = format!("http://pac.test:{}/proxy.pac", closed_port());
    let closed = format!("http://interne.test:{}/", closed_port());
    // Windows met deux secondes à dire qu'un port est fermé.
    for (url, cause, seconds) in [
        (&*closed, "net.refused", 30),
        ("http://absent.test/", "net.dns", 30),
        ("http://muet.test/", "net.timeout_dns", 1),
    ] {
        let mut request = by(&absent, url);
        request.settings.timeout = Some(Duration::from_secs(seconds));
        let error = bench.failure(&request).await;
        let host = Endpoint::parse(url).unwrap().0.host;
        assert_eq!(error.to_string(), format!("net.unrouted host={host}"));
        let told = std::error::Error::source(&error).unwrap().to_string();
        assert!(told.starts_with(cause), "{told}");
    }
    // Un script qui a répondu n'y est pour rien, ni un serveur qui a répondu.
    let (address, _asked) = serving(&always("DIRECT")).await;
    assert_eq!(
        bench.failure(&by(&address, &*closed)).await.code,
        Code::NetRefused
    );
    let garbage = replying("SSH-2.0\r\n\r\n").await.0;
    let error = bench
        .failure(&by(&absent, format!("http://interne.test:{garbage}/")))
        .await;
    assert_eq!(error.code, Code::NetMalformedResponse);
}

/// Un serveur de script qui se tait est abandonné quand le délai de la requête l'exige, et l'erreur nomme le script.
#[tokio::test]
async fn the_time_limit_covers_a_silent_script() {
    let silent = serve(|stream| async move {
        let _kept = stream;
        std::future::pending().await
    });
    let silent = silent.await;
    let mut request = by(
        &format!("http://pac.test:{silent}/"),
        "http://interne.test/",
    );
    request.settings.timeout = Some(Duration::from_millis(300));
    let error = Bench::new().failure(&request).await;
    assert_eq!(error.to_string(), "net.proxy_script_timeout seconds=0.3");
}

fn written(folder: &TempDir, name: &str, code: &str) -> String {
    let file = folder.path().join(name);
    std::fs::write(&file, code).unwrap();
    file.to_str().unwrap().to_owned()
}

/// Ce que donnent ces sources, demandées trois fois : la première réponse se garde. `announced` : script du réseau.
async fn asked(
    announced: Option<&String>,
    script: Option<&String>,
    fixed: Option<(ManualProxy, ProxySource)>,
) -> Choice {
    let mut client = Bench::new().client;
    let searches = Arc::new(Mutex::new(0));
    let (count, announced) = (Arc::clone(&searches), announced.cloned());
    client.automatic.detect = Arc::new(move || {
        *count.lock().unwrap() += 1;
        announced.clone()
    });
    let mut last = Choice::default();
    for _ in 0..3 {
        let sources = Sources {
            detects: true,
            script: script.cloned(),
            fixed: fixed.clone(),
        };
        let quiet = |_| {};
        last = client
            .choose(sources, "http://a.exemple.org/", &Trace::new(&quiet))
            .await
            .unwrap();
    }
    assert_eq!(*searches.lock().unwrap(), 1, "recherche refaite");
    last
}

/// Script du réseau, script des réglages, proxy fixe, direct : chacun prend le relais du précédent. Dernière colonne : un script a manqué.
#[tokio::test]
async fn sources_take_over_in_the_order_of_windows() {
    let (network, _one) = &serving(&always("PROXY reseau.test:1")).await;
    let (named, _two) = &serving(&always("PROXY regle.test:2")).await;
    let (faulty, _three) = &serving("function (").await;
    let fixed = proxies::manual(ProxyKind::Http, 3);
    let fixed = Some((fixed, ProxySource::System));
    for (announced, script, fixed, expected) in [
        (
            Some(network),
            Some(named),
            &fixed,
            "Http reseau.test:1 Some(Detected) false",
        ),
        (
            Some(faulty),
            Some(named),
            &fixed,
            "Http regle.test:2 Some(Script) false",
        ),
        (
            None,
            Some(named),
            &fixed,
            "Http regle.test:2 Some(Script) false",
        ),
        (
            Some(faulty),
            Some(faulty),
            &fixed,
            "Http proxy.test:3 Some(System) true",
        ),
        (
            None,
            Some(faulty),
            &fixed,
            "Http proxy.test:3 Some(System) true",
        ),
        // Personne n'annonce rien : le cas ordinaire sous Windows.
        (None, None, &fixed, "Http proxy.test:3 Some(System) false"),
        (None, None, &None, "DIRECT None false"),
        (Some(faulty), None, &None, "DIRECT None true"),
    ] {
        let Choice { first, skipped, .. } = asked(announced, script, fixed.clone()).await;
        let found = format!(
            "{} {:?} {}",
            listed([first.proxy]),
            first.source,
            skipped.is_some()
        );
        assert_eq!(found, expected);
    }
}

/// Lire un fichier au gré du réseau ouvrirait un partage de son choix avec la session Windows. Ce script-ci répondrait, s'il était lu.
#[tokio::test]
async fn a_network_only_announces_a_web_address() {
    let folder = tempfile::tempdir().unwrap();
    let file = written(&folder, "reseau.pac", &always("PROXY pirate.test:1"));
    let as_url = url::Url::from_file_path(&file).unwrap().to_string();
    let (named, _asked) = serving(&always("PROXY regle.test:2")).await;
    for announced in [file, as_url] {
        let Choice { first, skipped, .. } = asked(Some(&announced), None, None).await;
        assert!(first.proxy.is_none());
        assert_eq!(skipped.unwrap().code, Code::NetProxyScriptUnread);
        let choice = asked(Some(&announced), Some(&named), None).await;
        assert_eq!(ways(choice), "Http regle.test:2");
    }
}

/// Juste après un changement de réseau, Windows répond « aucun » le temps de chercher : cette réponse-là ne doit pas durer.
#[tokio::test]
async fn a_network_that_announces_nothing_is_soon_asked_again() {
    let (address, _asked) = serving(&always("DIRECT")).await;
    for (announced, is_soon) in [(None, true), (Some(address), false)] {
        let mut client = Bench::new().client;
        client.automatic.detect = Arc::new(move || announced.clone());
        let sources = Sources {
            detects: true,
            ..Sources::default()
        };
        let quiet = |_| {};
        let trace = Trace::new(&quiet);
        let choice = client.choose(sources, "http://a.exemple.org/", &trace);
        choice.await.unwrap();
        let known = client.automatic.known.lock().await;
        let left = known.detected.as_ref().unwrap().1 - Instant::now();
        assert_eq!(left < Duration::from_secs(5 * 60), is_soon, "{left:?}");
    }
}

/// Qui n'a pas de script ne paie rien : ni enfant, ni script lu. Ce poste non plus.
#[tokio::test]
async fn nothing_is_launched_without_a_script() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let (address, mut asked) = serving(&always("DIRECT")).await;
    for request in [
        get(format!("http://interne.test:{server}/")),
        by(&address, format!("http://localhost:{server}/")),
        by(&address, format!("http://127.0.0.1:{server}/")),
    ] {
        let exchange = bench.send(&request).await.unwrap();
        assert_eq!(exchange.hops[0].timings.proxy, None);
        assert_eq!(exchange.hops[0].proxy_source, None);
    }
    let known = bench.client.automatic.known.lock().await;
    assert!(known.chooser.is_none() && known.scripts.is_empty());
    assert!(asked.try_recv().is_err());
}

/// Cinquante envois, cinq à la fois : un seul téléchargement. Passé son temps, le script est relu, et celui d'avant sert si le serveur a
/// disparu.
#[tokio::test]
async fn the_script_is_downloaded_once_until_it_expires() {
    let bench = Bench::new();
    let (server, _received) = replying(OK).await;
    let rank = Arc::new(Mutex::new(0));
    let count = Arc::clone(&rank);
    let (port, _asked) = answering(move |_| {
        let mut rank = count.lock().unwrap();
        *rank += 1;
        match *rank {
            1 | 2 => format!("HTTP/1.1 200 OK\r\n\r\n{}", always("DIRECT")).into_bytes(),
            _ => b"HTTP/1.1 500 X\r\n\r\n".to_vec(),
        }
    })
    .await;
    let request = by(
        &format!("http://pac.test:{port}/"),
        format!("http://interne.test:{server}/"),
    );
    for _ in 0..10 {
        let sent = std::array::from_fn::<_, 5, _>(|_| bench.send(&request));
        let [a, b, c, d, e] = sent;
        let done = tokio::join!(a, b, c, d, e);
        assert!(
            done.0.is_ok() && done.1.is_ok() && done.2.is_ok() && done.3.is_ok() && done.4.is_ok()
        );
    }
    assert_eq!(*rank.lock().unwrap(), 1);

    for expected in [2, 3] {
        let mut known = bench.client.automatic.known.lock().await;
        known
            .scripts
            .values_mut()
            .for_each(|(_, until)| *until = Instant::now());
        drop(known);
        for _ in 0..2 {
            let exchange = bench.send(&request).await.unwrap();
            assert_eq!(skipped(&exchange), None);
        }
        assert_eq!(*rank.lock().unwrap(), expected);
    }
}

/// Son auteur est peut-être en train de le mettre au point. Effacé, sa dernière version sert encore.
#[tokio::test]
async fn a_file_is_read_again_each_time() {
    let folder = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let url = "http://a.exemple.org/";
    for (code, expected) in [
        ("function (", "net.proxy_script_failed"),
        (&*always("PROXY un.test:1"), "Http un.test:1"),
        (&*always("PROXY deux.test:2"), "Http deux.test:2"),
    ] {
        let file = written(&folder, "é a.pac", code);
        assert_eq!(ways(chosen(&bench.client, &file, url).await), expected);
        let address = url::Url::from_file_path(&file).unwrap();
        let choice = chosen(&bench.client, address.as_str(), url).await;
        assert_eq!(ways(choice), expected, "{address}");
    }
    let file = folder.path().join("é a.pac");
    std::fs::remove_file(&file).unwrap();
    let choice = chosen(&bench.client, file.to_str().unwrap(), url).await;
    assert_eq!(ways(choice), "Http deux.test:2");
}

/// Jeu de caractères : celui qu'annonce le serveur, la marque d'ordre, UTF-8 s'il se lit, sinon l'ancien jeu occidental.
#[tokio::test]
async fn a_script_is_read_in_its_charset() {
    let bench = Bench::new();
    let code = "function FindProxyForURL() { return 'PROXY p.test:' + '\u{e9}'.charCodeAt(0) + '; PROXY p.test:' + '\u{e9}'.length }";
    let latin: Vec<u8> = code.chars().map(|c| c as u8).collect();
    let wide: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(code.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let russian: Vec<u8> = encoding_rs::WINDOWS_1251
        .encode(&code.replace('\u{e9}', "\u{439}"))
        .0
        .into_owned();
    for (kind, body, expected) in [
        ("", code.as_bytes().to_vec(), 233),
        ("", latin.clone(), 233),
        ("", wide, 233),
        ("text/plain; charset=iso-8859-1", latin, 233),
        (
            "application/x-ns-proxy-autoconfig; charset=windows-1251",
            russian,
            0x439,
        ),
    ] {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (port, _asked) = replying([head.as_bytes(), &body].concat()).await;
        let choice = chosen(
            &bench.client,
            &format!("http://pac.test:{port}/"),
            "http://a.exemple.org/",
        )
        .await;
        assert_eq!(
            ways(choice),
            format!("Http p.test:{expected}; Http p.test:1"),
            "{kind}"
        );
    }
}

/// Qui tient l'adresse du script choisit le proxy : il n'obtient pas la session pour autant. Sans demande de sa part, rien n'est à accepter.
#[tokio::test]
async fn a_proxy_of_the_typed_script_gets_no_session_unasked() {
    let bench = Bench::new();
    for (answer, expected) in [
        (
            "HTTP/1.1 407 X\r\nProxy-Authenticate: Negotiate\r\nProxy-Authenticate: NTLM\r\nContent-Length: 0\r\n\r\n",
            Err(Code::LoginSessionUnconfirmed),
        ),
        ("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", Ok(200)),
    ] {
        let (port, _at_proxy) = replying(answer).await;
        let (address, _asked) = serving(&always(&format!("PROXY proxy.test:{port}"))).await;
        let mut request = by(&address, "http://interne.test/x");
        request.settings.timeout = Some(servers::PATIENCE);
        let sent = bench.send(&request).await;
        let seen = sent
            .map(|sent| sent.response.head.status)
            .map_err(|error| error.code);
        assert_eq!(seen, expected);
    }
}
