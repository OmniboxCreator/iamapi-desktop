//! Ce qui s'observe seulement sous Linux : adresse muette, socket en attente, coupure nette (RST).

use super::*;
use cancellation::endless_file;
use dial::race;
use servers::{OK, PATIENCE, acceptor, closed_port, next, replying, serve};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, Interest};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

/// Adresse locale qui ne répond jamais : sa file d'attente est pleine, Linux ignore les demandes.
struct Mute {
    address: SocketAddr,
    _held: Vec<TcpStream>,
    _listener: socket2::Socket,
}

impl Mute {
    async fn new() -> Self {
        let listener = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None);
        let listener = listener.unwrap();
        let any = SocketAddr::from(([127, 0, 0, 1], 0));
        listener.bind(&any.into()).unwrap();
        listener.listen(0).unwrap();
        let address = listener.local_addr().unwrap().as_socket().unwrap();
        let mut held = Vec::new();
        let limit = Duration::from_secs(1);
        while let Ok(stream) = tokio::time::timeout(limit, TcpStream::connect(address)).await {
            held.push(stream.unwrap());
        }
        Self {
            address,
            _held: held,
            _listener: listener,
        }
    }
}

/// RFC 8305 : une adresse muette puis une adresse qui refuse ne bloquent pas la bonne.
#[tokio::test]
async fn silent_and_refusing_addresses_do_not_block_the_others() {
    let mute = Mute::new().await;
    let refusing = SocketAddr::from(([127, 0, 0, 1], closed_port()));
    let (port, _received) = replying(OK).await;
    let good = SocketAddr::from(([127, 0, 0, 1], port));
    let events = Mutex::new(Vec::new());
    let note = |event| events.lock().unwrap().push(event);
    let trace = Trace::new(&note);

    let connected = race(vec![mute.address, refusing, good], &trace);
    let (_, address) = tokio::time::timeout(PATIENCE, connected)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(address, good);
    let failed = [Event::AddressFailed(refusing)];
    assert_eq!(*events.lock().unwrap(), failed);
}

#[tokio::test]
async fn timeout_during_the_connection_is_named() {
    let mute = Mute::new().await;
    let mut request = get(format!("http://{}/", mute.address));
    request.settings.timeout = Some(Duration::from_millis(500));

    let error = Bench::new().failure(&request).await;

    assert_eq!(error.to_string(), "net.timeout_connect seconds=0.5");
}

#[tokio::test]
async fn cancellation_during_the_connection() {
    let mute = Mute::new().await;
    let sockets = || {
        let table = std::fs::read_to_string("/proc/self/net/tcp").unwrap();
        // Colonne 2 : adresse distante ; colonne 3 : état, 02 pour une demande sans réponse.
        let suffix = format!(":{:04X}", mute.address.port());
        let rows = table.lines().map(|line| line.split_whitespace());
        let mut rows = rows.filter_map(|mut row| Some((row.nth(2)?, row.next()?)));
        rows.any(|(remote, state)| remote.ends_with(&suffix) && state == "02")
    };
    let wait_until = |wanted: bool| async move {
        while sockets() != wanted {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    // Les essais du serveur muet lui-même doivent d'abord disparaître.
    tokio::time::timeout(PATIENCE, wait_until(false))
        .await
        .unwrap();
    let request = get(format!("http://{}/", mute.address));

    let bench = Bench::new();
    let sending = {
        let send = async { bench.client.send(&request, None, &|_| {}).await.is_ok() };
        let seen = tokio::time::timeout(PATIENCE, wait_until(true));
        tokio::select! {
            _ = send => panic!("terminé seul"),
            seen = seen => seen,
        }
    };

    sending.expect("la socket en attente est visible");
    let gone = tokio::time::timeout(PATIENCE, wait_until(false)).await;
    gone.expect("la socket doit disparaître");
}

/// Un serveur qui ne lit plus apprend l'annulation lui aussi : la connexion est coupée net, sans
/// attendre que partent les octets déjà en tampon.
#[tokio::test]
async fn cancellation_while_the_server_has_stopped_reading() {
    // SETTINGS puis WINDOW_UPDATE : tout l'envoi permis d'avance.
    const WIDE_OPEN: &[u8] = b"\0\0\x06\x04\0\0\0\0\0\0\x04\x7f\xff\xff\xff\
        \0\0\x04\x08\0\0\0\0\0\x7f\xff\0\0";
    for (alpn, opening) in [("http/1.1", &b""[..]), ("h2", WIDE_OPEN)] {
        let bench = Bench::new();
        let tls = acceptor(bench.authority.identity(&["a.test"]), &[alpn], None);
        let (sender, mut told) = mpsc::unbounded_channel();
        let port = serve(move |stream| {
            let (tls, sender) = (tls.clone(), sender.clone());
            async move {
                let mut stream = tls.accept(stream).await.unwrap();
                stream.write_all(opening).await.unwrap();
                stream.flush().await.unwrap();
                sender.send("ouvert").unwrap();
                let socket = stream.get_ref().0;
                socket.ready(Interest::ERROR).await.unwrap();
                sender.send("coupe").unwrap();
            }
        });
        let (_folder, body) = endless_file();
        let request = Resolved {
            body,
            ..get(format!("https://a.test:{}/", port.await))
        };
        let silent = |_| {};
        let sending = bench.client.send(&request, None, &silent);

        // Le temps de remplir les tampons du système. Trop court, le test serait seulement indulgent.
        let filled = tokio::time::timeout(Duration::from_secs(1), sending).await;

        assert!(filled.is_err(), "terminé seul");
        assert_eq!(next(&mut told).await, "ouvert");
        assert_eq!(next(&mut told).await, "coupe", "{alpn}");
    }
}

/// Un tube ou un périphérique donné comme fichier de certificat : l'ouvrir attendrait sans fin.
#[test]
fn a_device_is_not_a_certificate_file() {
    let refused = Bench::with(|options| {
        options.authority = Some(crate::net::Authority {
            file: "/dev/zero".into(),
            replaces_system: true,
        });
    });
    let error = refused.err().unwrap();
    assert_eq!(error.to_string(), "net.certificate_file path=/dev/zero");
}
