//! Proxy choisi par un script que joue un vrai enfant : la commande construite, relancée par `core::net`. Les réponses et les relais
//! s'essaient dans `core/src/net/tests/pac.rs`.

use crate::bench::{Bench, free_port, ok, reply, serve};
use iamapi_core::error::Result;
use iamapi_core::model::{OpenCollection, Request};
use iamapi_core::net::{Client, ClientOptions, Event, Exchange, Phase};
use iamapi_core::request::{self, Chain, Defaults, Proxy, Resolved};
use iamapi_core::vars::Scopes;
use serde_json::json;
use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Bien au-delà du nécessaire : ne sert qu'à faire échouer un essai au lieu de le bloquer.
const PATIENCE: Duration = Duration::from_secs(60);

struct Desk {
    bench: Bench,
    client: Client,
    _responses: TempDir,
}

impl Desk {
    fn new() -> Self {
        let bench = Bench::new();
        let responses = tempfile::tempdir().unwrap();
        let client = Client::new(ClientOptions::new(responses.path())).unwrap();
        let client = client.with_program(bench.program());
        Self {
            bench,
            client,
            _responses: responses,
        }
    }

    async fn send(&self, request: &Resolved) -> Result<Exchange> {
        self.client.send(request, None, &|_| {}).await
    }

    /// Plus aucun enfant : le sien est ce programme, sous un nom que lui seul emploie. Windows garde celui qui tourne.
    async fn is_alone(&self) {
        let program = self.bench.program();
        let deadline = Instant::now() + PATIENCE;
        while is_running(&program) {
            assert!(Instant::now() < deadline, "enfant resté là");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(windows)]
fn is_running(program: &Path) -> bool {
    program.exists() && std::fs::remove_file(program).is_err()
}

#[cfg(unix)]
fn is_running(program: &Path) -> bool {
    let processes = std::fs::read_dir("/proc").unwrap().flatten();
    let mut programs = processes.filter_map(|one| std::fs::read_link(one.path().join("exe")).ok());
    programs.any(|one| one == program)
}

/// Nom que seul un proxy peut résoudre. Aucun essai ne le demande au DNS.
const INSIDE: &str = "http://interne.invalid/";

/// GET dont ce script choisit le proxy.
fn by(script: &str, url: &str) -> Resolved {
    let request = json!({ "info": { "type": "http" }, "http": { "url": url } });
    let chain = Chain {
        collection: &OpenCollection::default(),
        folders: &[],
        request: &Request::from_value(&request).value,
    };
    let defaults = Defaults {
        root: PathBuf::new(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: Some(PATIENCE),
        follow_redirects: false,
        max_redirects: 0,
        verify_tls: true,
        proxy: Proxy::Script(script.to_owned()),
    };
    request::resolve(&chain, &Scopes::default(), &defaults).unwrap()
}

fn serving(script: &str) -> (String, Receiver<Vec<u8>>) {
    let (port, asked) = serve(reply("", script.as_bytes()));
    (format!("http://127.0.0.1:{port}/proxy.pac"), asked)
}

/// Un port fermé de ce poste, sous son adresse sur le réseau : sous `127.0.0.1`, aucun script ne serait consulté.
fn refusing() -> (IpAddr, String) {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    // N'envoie rien : le système choisit seulement sa route.
    socket.connect("192.0.2.1:9").unwrap();
    let own = socket.local_addr().unwrap().ip();
    (own, format!("http://{own}:{}/", free_port()))
}

/// 500 Kio et des milliers de lignes, comme ceux de grands groupes : chaque ligne est lue avant de conclure. Une erreur pour `faulty`.
fn large(faulty: IpAddr, answer: &str) -> String {
    let mut script = format!(
        "function FindProxyForURL(url, host) {{\n  if (host == '{faulty}') throw new Error('non')\n"
    );
    let mut rank = 0;
    while script.len() < 500 << 10 {
        rank += 1;
        script += &format!(
            "  if (dnsDomainIs(host, '.filiale-{rank}.groupe.example')) return 'DIRECT'\n"
        );
        script += &format!("  if (shExpMatch(host, '*.site-{rank}.example')) return 'DIRECT'\n");
    }
    script + &format!("  return '{answer}'\n}}\n")
}

#[tokio::test]
async fn fifty_sends_ask_a_large_script_downloaded_once() {
    let desk = Desk::new();
    let (proxy, received) = serve(ok);
    let (faulty, url) = refusing();
    let script = large(faulty, &format!("PROXY 127.0.0.1:{proxy}"));
    let lines = script.lines().count();
    let (address, asked) = serving(&script);
    let request = by(&address, INSIDE);

    let mut spent = Vec::new();
    for _ in 0..50 {
        let exchange = desk.send(&request).await.unwrap();
        assert_eq!(exchange.hops[0].proxy, Some(format!("127.0.0.1:{proxy}")));
        spent.push(exchange.hops[0].timings.proxy.unwrap());
    }

    // Une erreur pour un serveur ne le fait pas recharger pour les autres.
    let error = desk.send(&by(&address, &url)).await.err().unwrap();
    assert_eq!(error.to_string(), format!("net.unrouted host={faulty}"));
    let exchange = desk.send(&request).await.unwrap();
    let after = exchange.hops[0].timings.proxy.unwrap();

    assert_eq!(
        (received.try_iter().count(), asked.try_iter().count()),
        (51, 1)
    );
    let first = spent.remove(0);
    spent.sort();
    println!(
        "{} Kio, {lines} lignes : premier choix {first:?}, puis {:?} en médiane, {:?} au plus, et {after:?} après une erreur",
        script.len() >> 10,
        spent[24],
        spent[48]
    );
    // Vingt fois ce qui est visé : la machine peut être chargée.
    assert!(spent[24] < Duration::from_millis(100));
}

/// Ce qui ne finit pas est tué, la requête part sans, et l'envoi suivant n'attend pas de nouveau.
#[tokio::test]
async fn a_script_without_end_is_stopped() {
    for (code, expected) in [
        ("for (;;) {}", "net.proxy_script_timeout seconds=5"),
        (
            "const all = []; for (;;) all.push(new Array(1000).fill(1.5))",
            "net.proxy_script_failed",
        ),
        // Au chargement, avant toute question.
        (
            "return 1 } while (true) {} {",
            "net.proxy_script_timeout seconds=5",
        ),
    ] {
        let desk = Desk::new();
        let (address, _asked) = serving(&format!("function FindProxyForURL() {{ {code} }}"));
        let (own, url) = refusing();
        let request = by(&address, &url);
        for rank in 0..2 {
            let started = Instant::now();
            let told = std::sync::Mutex::new(None);
            let note = |event| {
                if let Event::ScriptSkipped(error) = event {
                    *told.lock().unwrap() = Some(error.to_string());
                }
            };
            let sent = desk.client.send(&request, None, &note).await;
            assert_eq!(
                sent.err().unwrap().to_string(),
                format!("net.unrouted host={own}")
            );
            assert_eq!(
                told.into_inner().unwrap().as_deref(),
                Some(expected),
                "{code}"
            );
            let is_waiting = started.elapsed() > Duration::from_secs(5);
            assert_eq!(
                is_waiting,
                rank == 0 && expected.contains("timeout"),
                "{code}"
            );
        }
        desk.is_alone().await;
    }
}

/// Muet pour un serveur, le script sert encore les autres. Corrigé dans son fichier, il sert aussitôt celui-là.
#[tokio::test]
async fn a_script_silent_for_one_server_still_serves_the_others() {
    let desk = Desk::new();
    let (proxy, received) = serve(ok);
    let (own, slow) = refusing();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("proxy.pac");
    let write = |condition: &str| {
        let code = format!(
            "function FindProxyForURL(url, host) {{ while ({condition}) {{}} return 'PROXY 127.0.0.1:{proxy}' }}"
        );
        std::fs::write(&file, code).unwrap();
    };
    write(&format!("host == '{own}'"));
    let script = file.to_str().unwrap();
    let proxied = Some(format!("127.0.0.1:{proxy}"));

    let exchange = desk.send(&by(script, INSIDE)).await.unwrap();
    assert_eq!(exchange.hops[0].proxy, proxied);
    for is_waiting in [true, false] {
        let started = Instant::now();
        let error = desk.send(&by(script, &slow)).await.err().unwrap();
        assert_eq!(error.to_string(), format!("net.unrouted host={own}"));
        let has_waited = started.elapsed() > Duration::from_secs(5);
        assert_eq!(has_waited, is_waiting);
        let exchange = desk.send(&by(script, INSIDE)).await.unwrap();
        assert_eq!(exchange.hops[0].proxy, proxied);
    }

    write("false");
    let exchange = desk.send(&by(script, &slow)).await.unwrap();
    assert_eq!(exchange.hops[0].proxy, proxied);
    assert_eq!(received.try_iter().count(), 4);
}

/// Annuler rend la main tout de suite, enfant occupé ou serveur du script muet, et l'enfant disparaît.
#[tokio::test]
async fn cancelling_does_not_wait_for_the_script() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let silent = format!("http://{}/", silent.local_addr().unwrap());
    let (busy, _asked) = serving("function FindProxyForURL() { for (;;) {} }");
    for address in [silent, busy] {
        let desk = Desk::new();
        let request = by(&address, INSIDE);
        let (sender, mut reached) = tokio::sync::mpsc::unbounded_channel();
        let note = |event| {
            let _ = sender.send(event);
        };
        let mut sending = Box::pin(desk.client.send(&request, None, &note));
        let waiting = async {
            while reached.recv().await != Some(Event::Phase(Phase::Proxy)) {}
            // Le temps que l'enfant se lance et se perde.
            tokio::time::sleep(Duration::from_secs(1)).await;
        };
        tokio::select! {
            _ = &mut sending => panic!("envoi fini trop tôt"),
            () = waiting => {}
        }
        let started = Instant::now();
        drop(sending);
        let elapsed = started.elapsed();
        println!("annulé en {elapsed:?}");
        assert!(elapsed < Duration::from_millis(500));
        desk.is_alone().await;
    }
}
