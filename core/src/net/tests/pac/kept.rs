//! Ce qui se garde d'un envoi à l'autre, et jusqu'à quand.

use super::*;
#[cfg(unix)]
use std::fs::OpenOptions;
use std::net::IpAddr;

/// Un fichier qui s'ouvre, ou même pas, sans rien rendre : un partage muet. Abandonné, il libère les fils qui le lisent : la fin de l'essai
/// les attend.
struct Silent {
    path: String,
    #[cfg(windows)]
    _pipe: tokio::net::windows::named_pipe::NamedPipeServer,
}

impl Silent {
    #[cfg(unix)]
    fn new(folder: &TempDir) -> Self {
        let path = folder.path().join("muet.pac");
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        let path = path.to_str().unwrap().to_owned();
        Self { path }
    }

    #[cfg(windows)]
    fn new(folder: &TempDir) -> Self {
        let name = folder.path().file_name().unwrap().to_str().unwrap();
        let path = format!(r"\\.\pipe\iamapi-{name}");
        let pipe = tokio::net::windows::named_pipe::ServerOptions::new();
        let _pipe = pipe.create(&path).unwrap();
        Self { path, _pipe }
    }
}

#[cfg(unix)]
impl Drop for Silent {
    fn drop(&mut self) {
        // En écriture seule, ouvrir un tube sans lecteur attendrait aussi.
        let opened = OpenOptions::new().read(true).write(true).open(&self.path);
        drop(opened);
    }
}

/// `before` : ce que ce fichier contenait quand il répondait encore.
async fn waits_once(before: Option<&str>, expected: &str) {
    let folder = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let file = Silent::new(&folder);
    // La première question oublie tout ce qui n'a pas été appris avec les adresses de ce poste.
    let url = "http://a.exemple.org/";
    let other = written(&folder, "autre.pac", &always("DIRECT"));
    chosen(&bench.client, &other, url).await;
    if let Some(script) = before {
        let read = (Ok(Arc::from(script)), Instant::now());
        let mut known = bench.client.automatic.known.lock().await;
        known.scripts.insert(file.path.clone(), read);
    }

    // Deux envois abandonnés avant la fin attendent la même lecture.
    let mut readings = Vec::new();
    for _ in 0..2 {
        let hasty = chosen(&bench.client, &file.path, url);
        let ended = tokio::time::timeout(Duration::from_millis(200), hasty).await;
        assert!(ended.is_err());
        let known = bench.client.automatic.known.lock().await;
        readings.push(known.readings[&file.path].id());
    }
    assert_eq!(readings[0], readings[1]);

    let choice = chosen(&bench.client, &file.path, url).await;
    assert_eq!(ways(choice), expected);
    // Bien moins que l'attente, bien plus qu'il n'en faut.
    let again = chosen(&bench.client, &file.path, url);
    let again = tokio::time::timeout(Duration::from_secs(4), again).await;
    assert_eq!(ways(again.expect("attendu de nouveau")), expected);
}

/// Un partage muet coûte une attente, pas une par envoi. La version lue avant qu'il se taise sert encore.
#[tokio::test]
async fn a_silent_file_is_waited_for_once() {
    let before = always("PROXY un.test:1");
    tokio::join!(
        waits_once(None, "net.proxy_script_unread"),
        waits_once(Some(&before), "Http un.test:1"),
    );
}

/// Les adresses de ce poste ont changé, donc le réseau : le script, l'annonce et les proxys tombés sont à rapprendre.
#[tokio::test]
async fn another_network_is_learned_anew() {
    let mut client = Bench::new().client;
    let (address, mut asked) = serving(&always("PROXY proxy.test:1; DIRECT")).await;
    let searches = Arc::new(Mutex::new(0));
    let count = Arc::clone(&searches);
    client.automatic.detect = Arc::new(move || {
        *count.lock().unwrap() += 1;
        Some(address.clone())
    });
    let ask = async || {
        let sources = Sources {
            detects: true,
            ..Sources::default()
        };
        let quiet = |_| {};
        let trace = Trace::new(&quiet);
        let choice = client.choose(sources, "http://a.exemple.org/", &trace);
        ways(choice.await.unwrap())
    };
    let mut downloads = || std::iter::from_fn(|| asked.try_recv().ok()).count();

    assert_eq!(ask().await, "Http proxy.test:1; DIRECT");
    let fallen = proxies::manual(ProxyKind::Http, 1);
    client.automatic.note(&fallen, true);
    assert_eq!(ask().await, "DIRECT; Http proxy.test:1");
    assert_eq!((*searches.lock().unwrap(), downloads()), (1, 1));

    client.automatic.known.lock().await.own = vec![IpAddr::from([192, 0, 2, 99])];
    for _ in 0..2 {
        assert_eq!(ask().await, "Http proxy.test:1; DIRECT");
    }
    assert_eq!((*searches.lock().unwrap(), downloads()), (2, 1));
}

/// Évité quelques minutes, un proxy tombé reprend ensuite sa place, sans avoir servi entre-temps.
#[tokio::test]
async fn a_fallen_proxy_takes_its_place_back() {
    let client = Bench::new().client;
    let (address, _asked) =
        serving(&always("PROXY proxy.test:1; PROXY proxy.test:2; DIRECT")).await;
    let ask = async || ways(chosen(&client, &address, "http://a.exemple.org/").await);
    let own = "Http proxy.test:1; Http proxy.test:2; DIRECT";
    assert_eq!(ask().await, own);

    client
        .automatic
        .note(&proxies::manual(ProxyKind::Http, 1), true);
    assert_eq!(ask().await, "Http proxy.test:2; DIRECT; Http proxy.test:1");
    for until in client.automatic.fallen.lock().unwrap().values_mut() {
        let left = *until - Instant::now();
        let minutes = Duration::from_secs(4 * 60)..=Duration::from_secs(5 * 60);
        assert!(minutes.contains(&left), "{left:?}");
        *until = Instant::now();
    }
    assert_eq!(ask().await, own);
}
