//! Serveurs locaux : ce qu'ils ont reçu, à l'octet près, et ce qu'ils répondent. Rien ici ne sort de ce poste.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(30);

pub enum Reply {
    Whole(String),
    /// Octets qui ne sont pas tous du texte.
    Raw(Vec<u8>),
    /// Rien d'autre ne viendra : la connexion reste ouverte jusqu'à ce que le client la ferme.
    Stalled(String),
}

pub fn ok(headers: &str, body: &str) -> Reply {
    let length = body.len();
    Reply::Whole(format!(
        "HTTP/1.1 200 OK\r\n{headers}Content-Length: {length}\r\n\r\n{body}"
    ))
}

pub fn json(body: &str) -> Reply {
    ok("Content-Type: application/json\r\n", body)
}

pub fn found(status: u16, to: &str, headers: &str) -> Reply {
    Reply::Whole(format!(
        "HTTP/1.1 {status} X\r\nLocation: {to}\r\n{headers}Content-Length: 0\r\n\r\n"
    ))
}

/// Requêtes reçues, une par connexion.
pub struct Server {
    pub port: u16,
    received: Mutex<Receiver<Vec<u8>>>,
    closed: Mutex<Receiver<()>>,
    /// L'essai a annulé : un serveur muet peut lire, et voir que le client est parti.
    is_over: Arc<AtomicBool>,
}

impl Server {
    pub fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        Self::over(answer, |stream| Box::new(stream))
    }

    /// `wrap` : ce qui se parle sur chaque connexion, TLS par exemple.
    pub fn over(
        answer: impl Fn(&str) -> Reply + Send + Sync + 'static,
        wrap: impl Fn(TcpStream) -> Box<dyn Talk> + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (told, received) = channel();
        let (closing, closed) = channel();
        let (answer, wrap) = (Arc::new(answer), Arc::new(wrap));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (answer, wrap) = (Arc::clone(&answer), Arc::clone(&wrap));
                let (told, closing) = (told.clone(), closing.clone());
                thread::spawn(move || serve(&mut *wrap(stream), &*answer, &told, &closing));
            }
        });
        Self {
            port,
            received: Mutex::new(received),
            closed: Mutex::new(closed),
            is_over: Arc::default(),
        }
    }

    pub fn at(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Prochaine requête reçue, tête et corps.
    pub fn next(&self) -> String {
        let received = self.received.lock().unwrap();
        let bytes = received
            .recv_timeout(PATIENCE)
            .expect("aucune requête reçue");
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Même chose, à l'octet près, sans limite de temps. `None` : ce serveur s'est arrêté.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        self.received.lock().unwrap().recv().ok()
    }

    pub fn got_nothing(&self) -> bool {
        let received = self.received.lock().unwrap();
        received.recv_timeout(Duration::from_millis(100)) == Err(RecvTimeoutError::Timeout)
    }

    /// Attend que le client abandonne une réponse retenue.
    pub fn wait_closed(&self) {
        self.is_over.store(true, Ordering::SeqCst);
        let closed = self.closed.lock().unwrap();
        closed.recv_timeout(PATIENCE).expect("connexion pas fermée");
    }
}

pub trait Talk: Read + Write {}
impl<T: Read + Write> Talk for T {}

fn serve(
    stream: &mut dyn Talk,
    answer: &dyn Fn(&str) -> Reply,
    told: &Sender<Vec<u8>>,
    closing: &Sender<()>,
) {
    let Some(request) = read(stream) else {
        // Coupée avant d'être lue : Windows jette alors ce qui était déjà arrivé.
        let _ = closing.send(());
        return;
    };
    let reply = answer(&String::from_utf8_lossy(&request));
    let _ = told.send(request);
    match reply {
        Reply::Whole(text) => {
            let _ = stream
                .write_all(text.as_bytes())
                .and_then(|()| stream.flush());
        }
        Reply::Raw(bytes) => {
            let _ = stream.write_all(&bytes).and_then(|()| stream.flush());
        }
        Reply::Stalled(text) => {
            let _ = stream
                .write_all(text.as_bytes())
                .and_then(|()| stream.flush());
            // Rend la main quand le client ferme, proprement ou non.
            let _ = stream.read(&mut [0]);
            let _ = closing.send(());
        }
    }
}

/// Une requête entière, à l'octet près. `None` : connexion ouverte sans rien demander, ou négociation TLS refusée.
fn read(stream: &mut dyn Talk) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let end = bytes.windows(4).position(|four| four == b"\r\n\r\n");
        if let Some(end) = end {
            let head = String::from_utf8_lossy(&bytes[..end]);
            let length = head.lines().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                let is_length = name.eq_ignore_ascii_case("content-length");
                is_length.then(|| value.parse::<usize>().unwrap())
            });
            if bytes.len() >= end + 4 + length.unwrap_or_default() {
                return Some(bytes);
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) => return None,
            Ok(size) => bytes.extend_from_slice(&buffer[..size]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Serveur en TLS dont le certificat n'est signé que par lui-même.
pub fn distrusted(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Server {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let own = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(own.signing_key.serialize_der());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![own.cert.der().clone()], PrivateKeyDer::Pkcs8(key))
    .unwrap();
    let config = Arc::new(config);
    Server::over(answer, move |stream| {
        let session = rustls::ServerConnection::new(Arc::clone(&config)).unwrap();
        Box::new(rustls::StreamOwned::new(session, stream))
    })
}

/// Accepte les connexions, et n'y lit ni n'y écrit rien tant que l'essai n'a pas annulé.
pub fn mute() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_, received) = channel();
    let (closing, closed) = channel();
    let is_over = Arc::new(AtomicBool::new(false));
    let is_told = Arc::clone(&is_over);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (closing, is_told) = (closing.clone(), Arc::clone(&is_told));
            thread::spawn(move || {
                while !is_told.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(5));
                }
                // Ce qui était déjà arrivé, puis la fin, propre ou non.
                while stream.read(&mut [0; 4096]).is_ok_and(|size| size > 0) {}
                let _ = closing.send(());
            });
        }
    });
    Server {
        port,
        received: Mutex::new(received),
        closed: Mutex::new(closed),
        is_over,
    }
}
