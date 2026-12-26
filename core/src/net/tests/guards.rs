//! Serveurs et proxys des essais qui réclament Digest ou NTLM, sur des connexions gardées ouvertes, et disent ce qu'ils ont reçu.

use super::SENTINEL;
use super::ntlm::Acceptor;
use super::servers::{read_head, serve};
use crate::net::wire::BoxedIo;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use md5::{Digest as _, Md5};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio_rustls::TlsAcceptor;

pub const ACCOUNT: (&str, &str) = ("ada", SENTINEL);

/// Une requête reçue, et le statut rendu.
#[derive(Debug)]
pub struct Got {
    pub connection: usize,
    pub head: String,
    pub body: usize,
    pub status: u16,
}

/// Statut d'une requête que le serveur laisse sans réponse, en fermant la connexion.
pub const GONE: u16 = 0;

/// Juge d'une connexion : statut et lignes d'en-tête à rendre. 200 : acceptée.
pub type Judge = Box<dyn FnMut(&str) -> (u16, String) + Send>;

pub struct Guard {
    pub tls: Option<TlsAcceptor>,
    /// Proxy : où mène une requête acceptée.
    pub target: Option<u16>,
    pub expected: Expected,
}

/// Ce que fait un serveur de `Expect: 100-continue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// Juge la requête, et ne réclame le corps que s'il l'accepte : IIS.
    Judged,
    /// Réclame le corps d'office, puis juge : `http` de Node.js, `http.server` de Python.
    Eager,
    /// N'en dit rien.
    Ignored,
}

pub const PLAIN: Guard = Guard {
    tls: None,
    target: None,
    expected: Expected::Judged,
};

impl Guard {
    /// Serveur qui garde ses connexions ouvertes, un juge par connexion.
    pub async fn open<F>(self, judge: F) -> (u16, UnboundedReceiver<Got>)
    where
        F: Fn() -> Judge + Send + 'static,
    {
        let (sender, received) = unbounded_channel();
        let (guard, rank) = (Arc::new(self), AtomicUsize::new(0));
        let port = serve(move |stream| {
            let (guard, sender, judge) = (guard.clone(), sender.clone(), judge());
            let connection = rank.fetch_add(1, Ordering::Relaxed);
            async move {
                let note = move |(head, body, status)| {
                    let _ = sender.send(Got {
                        connection,
                        head,
                        body,
                        status,
                    });
                };
                // Une coupure par le client est un cas normal.
                let _ = guard.talk(stream, judge, note).await;
            }
        });
        (port.await, received)
    }

    async fn talk(
        &self,
        stream: TcpStream,
        mut judge: Judge,
        note: impl Fn((String, usize, u16)),
    ) -> io::Result<()> {
        let mut client: BoxedIo = match &self.tls {
            Some(tls) => Box::new(tls.accept(stream).await?),
            None => Box::new(stream),
        };
        while let Some(head) = read_head(&mut client).await {
            let head = String::from_utf8(head).unwrap();
            let (status, lines) = judge(&head);
            let target = self.target.filter(|_| status == 200);
            let is_held = field(&head, "expect") == Some("100-continue")
                && self.expected != Expected::Ignored;
            // Un proxy qui accepte ne fait que relayer : c'est au serveur de réclamer le corps.
            let is_refused = (matches!(status, 401 | 407 | 417) || target.is_some())
                && self.expected == Expected::Judged;
            if is_held && !is_refused {
                client.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await?;
            }
            let length = field(&head, "content-length").filter(|_| !is_held || !is_refused);
            let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
            client.read_exact(&mut body).await?;
            note((head.clone(), body.len(), status));
            if status == GONE {
                return client.shutdown().await;
            }
            if let Some(target) = target {
                let mut server = TcpStream::connect(("127.0.0.1", target)).await?;
                if head.starts_with("CONNECT ") {
                    client.write_all(b"HTTP/1.1 200 Ouvert\r\n\r\n").await?;
                } else {
                    server.write_all(&[head.as_bytes(), &body].concat()).await?;
                }
                copy_bidirectional(&mut client, &mut server).await?;
                return Ok(());
            }
            let answer = format!("HTTP/1.1 {status} \r\n{lines}Content-Length: 2\r\n\r\nok");
            client.write_all(answer.as_bytes()).await?;
            if lines.contains("Connection: close") {
                return client.shutdown().await;
            }
        }
        Ok(())
    }
}

/// Valeur de cet en-tête.
pub fn field<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = head.lines().filter_map(|line| line.split_once(": "));
    let found = lines.find(|(one, _)| one.eq_ignore_ascii_case(name));
    found.map(|(_, value)| value)
}

pub fn open_to_all() -> Judge {
    Box::new(|_| (200, String::new()))
}

/// Refuse, et demande ces méthodes. `is_proxy` change le statut et le nom des en-têtes.
pub fn refusal(is_proxy: bool, asked: &str) -> (u16, String) {
    match is_proxy {
        true => (407, format!("Proxy-Authenticate: {asked}\r\n")),
        false => (401, format!("WWW-Authenticate: {asked}\r\n")),
    }
}

pub fn answer(head: &str, is_proxy: bool) -> Option<&str> {
    let name = if is_proxy {
        "proxy-authorization"
    } else {
        "authorization"
    };
    field(head, name)
}

/// NTLM : une connexion reconnue le reste. `binding` : liaison de canal exigée.
pub fn ntlm(is_proxy: bool, binding: Option<Vec<u8>>) -> Judge {
    let mut acceptor = Acceptor::new(ACCOUNT, binding);
    let mut is_known = false;
    Box::new(move |head| {
        let message = answer(head, is_proxy).and_then(|value| value.strip_prefix("NTLM "));
        let message = message.map(|message| BASE64_STANDARD.decode(message).unwrap());
        let judged = message.map(|message| acceptor.step(&message));
        is_known = match judged {
            None => is_known,
            Some(Ok(None)) => true,
            Some(Ok(Some(challenge))) => {
                let challenge = BASE64_STANDARD.encode(challenge);
                return refusal(is_proxy, &format!("NTLM {challenge}"));
            }
            Some(Err(reason)) => {
                return (
                    refusal(is_proxy, "NTLM").0,
                    format!("X-Raison: {reason}\r\n"),
                );
            }
        };
        match is_known {
            true => (200, String::new()),
            false => refusal(is_proxy, "Negotiate, NTLM"),
        }
    })
}

/// Paramètre d'une réponse Digest.
pub fn param<'a>(answer: &'a str, name: &str) -> &'a str {
    let start = answer.find(&format!(" {name}=")).unwrap() + name.len() + 2;
    let rest = &answer[start..];
    let end = rest.find(',').unwrap_or(rest.len());
    rest[..end].trim_matches('"')
}

/// La réponse est-elle celle du bon mot de passe, pour cette requête et ce nonce (RFC 7616, section 3.4.1) ?
pub fn is_right(head: &str, answer: &str, nonce: &str) -> bool {
    let hash = |text: String| -> String {
        let bytes = Md5::digest(text.as_bytes());
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    };
    let line: Vec<_> = head.lines().next().unwrap().split(' ').collect();
    let secret = hash(format!("{}:atelier:{}", ACCOUNT.0, ACCOUNT.1));
    let asked = hash(format!("{}:{}", line[0], line[1]));
    let (count, client) = (param(answer, "nc"), param(answer, "cnonce"));
    param(answer, "uri") == line[1]
        && param(answer, "response")
            == hash(format!("{secret}:{nonce}:{count}:{client}:auth:{asked}"))
}

pub const DIGEST: &str = "Digest realm=\"atelier\", nonce=\"n1\", qop=\"auth\"";

pub fn digest(is_proxy: bool) -> Judge {
    Box::new(move |head| match answer(head, is_proxy) {
        Some(answer) if answer.starts_with("Digest ") && is_right(head, answer, "n1") => {
            (200, String::new())
        }
        _ => refusal(is_proxy, DIGEST),
    })
}

pub fn server_digest() -> Judge {
    digest(false)
}

pub fn server_ntlm() -> Judge {
    ntlm(false, None)
}
