//! Adaptateur posé entre hyper et la connexion (au-dessus de TLS).
//!
//! 1. Il remplace la tête HTTP/1.1 écrite par hyper par la nôtre, à l'octet près : hyper met les noms
//!    en minuscules et regroupe les doublons, sans réglage public pour l'éviter.
//! 2. Il date le dernier octet envoyé et le premier reçu, et garde la tête reçue et l'erreur TLS, que
//!    hyper ne rend pas entières.
//! 3. Il annonce la fin normale d'une connexion.
//!
//! Il ne suppose qu'une chose de hyper : la tête se termine par la première ligne vide.

use super::identity::ClientAuth;
use super::received::ReceivedHead;
use super::tls;
use crate::error::{Code, Error};
use bytes::{Buf, BytesMut};
use http::HeaderMap;
use std::io;
use std::io::ErrorKind::{
    BrokenPipe, ConnectionAborted, ConnectionReset, InvalidData, InvalidInput, UnexpectedEof,
};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker, ready};
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(super) trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
pub(super) type BoxedIo = Box<dyn Io>;

#[derive(Default)]
pub(super) struct Marks {
    /// Tête à substituer à la prochaine que hyper écrira.
    head: Option<Vec<u8>>,
    unflushed: bool,
    pub last_write: Option<Instant>,
    pub first_read: Option<Instant>,
    /// HTTP/1.1 seulement : les trames HTTP/2 n'ont pas de ligne vide où s'arrêter.
    received: Option<ReceivedHead>,
    tls_error: Option<rustls::Error>,
    /// Connexion TLS fermée sans alerte `close_notify`.
    pub unannounced_end: bool,
    /// Échange terminé, voir [`Wire::drop`].
    pub finished: bool,
}

#[derive(Clone, Default)]
pub(super) struct Probe {
    marks: Arc<Mutex<Marks>>,
    /// Certificat client demandé pendant la négociation TLS de cette connexion.
    client: ClientAuth,
}

impl Probe {
    pub fn new(client: ClientAuth) -> Self {
        let marks = Arc::default();
        Self { marks, client }
    }

    pub fn marks(&self) -> MutexGuard<'_, Marks> {
        self.marks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// À appeler juste avant l'envoi.
    pub fn arm(&self, head: Option<Vec<u8>>) {
        let mut marks = self.marks();
        *marks = Marks {
            received: head.is_some().then(ReceivedHead::default),
            head,
            tls_error: marks.tls_error.take(),
            ..Marks::default()
        };
    }

    /// Voir [`super::Head::names`] et [`super::Head::discarded`].
    pub fn received(&self, kept: &HeaderMap) -> (Vec<String>, Vec<Vec<u8>>) {
        let marks = self.marks();
        let received = marks.received.as_ref();
        let names = || kept.iter().map(|(name, _)| name.to_string()).collect();
        received.map_or_else(
            || (names(), Vec::new()),
            |received| (received.names(kept), received.discarded(kept)),
        )
    }

    /// Le serveur a fermé cette connexion sans rien répondre au dernier message.
    pub fn is_unanswered(&self, error: &Error) -> bool {
        matches!(error.code, Code::NetClosed | Code::NetTlsClientUnasked)
            && self.marks().first_read.is_none()
    }

    /// Une erreur TLS explique mieux la coupure que celle de hyper, qui en perd le type en HTTP/2.
    /// En TLS 1.3, le certificat client manquant ou refusé n'est signalé qu'ainsi, après la négociation.
    pub fn explain(&self, error: hyper::Error, host: &str) -> Error {
        let marks = self.marks();
        if let Some(cause) = &marks.tls_error {
            return tls::interrupted(cause.clone(), host, &self.client);
        }
        let received = marks.received.as_ref();
        if received.is_some_and(ReceivedHead::is_tls_alert) {
            return Error::new(Code::NetTlsExpected, []).caused_by(error);
        }
        let found = classify(&error);
        let is_refused = match found.code {
            // Une réponse commencée : le serveur n'attendait plus rien.
            Code::NetClosed => marks.first_read.is_none(),
            // Ce que répond en HTTP/2 un serveur qui voudrait renégocier (RFC 9113, section 9.2.1).
            Code::NetHttp2Refused => found.params["reason"] == "HTTP_1_1_REQUIRED",
            _ => false,
        };
        let found = match self.client {
            ClientAuth::Withheld(_) if is_refused => tls::unasked(host),
            _ => found,
        };
        found.caused_by(error)
    }
}

/// Réponse mal formée, refus du serveur en HTTP/2, ou connexion coupée.
fn classify(error: &hyper::Error) -> Error {
    let cause = std::error::Error::source(error);
    let http2 = cause.and_then(|cause| cause.downcast_ref::<h2::Error>());
    if let Some(reason) = http2.filter(|e| e.is_remote()).and_then(h2::Error::reason) {
        // `Debug` rend le nom donné au motif par la RFC 9113, pas un message.
        let reason = ("reason", format!("{reason:?}"));
        return Error::new(Code::NetHttp2Refused, [reason]);
    }
    let kind = cause
        .and_then(|cause| cause.downcast_ref())
        .map(io::Error::kind);
    let is_malformed = error.is_parse()
        || http2.is_some_and(h2::Error::is_library)
        || matches!(kind, Some(InvalidData | InvalidInput));
    let code = if is_malformed {
        Code::NetMalformedResponse
    } else {
        Code::NetClosed
    };
    Error::new(code, [])
}

pub(super) struct Wire {
    io: BoxedIo,
    probe: Probe,
    pending: BytesMut,
    /// Nombre d'octets de `\r\n\r\n` déjà reconnus dans la tête de hyper.
    matched: usize,
    /// Le serveur a coupé : les écritures suivantes sont ignorées.
    cut: bool,
}

impl Wire {
    pub fn new(io: BoxedIo, probe: Probe) -> Self {
        Self {
            io,
            probe,
            pending: BytesMut::new(),
            matched: 0,
            cut: false,
        }
    }

    fn write_through(&mut self, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        if self.cut {
            return Poll::Ready(Ok(buf.len()));
        }
        // Daté avant : le serveur ne peut pas avoir déjà commencé à réfléchir.
        let at = Instant::now();
        let written = match ready!(Pin::new(&mut self.io).poll_write(cx, buf)) {
            Ok(written) => written,
            Err(error) => return Poll::Ready(self.hide_reset(error).map(|()| buf.len())),
        };
        let mut marks = self.probe.marks();
        marks.last_write = Some(at);
        marks.unflushed = true;
        Poll::Ready(Ok(written))
    }

    /// Après une coupure, seule la lecture sait pourquoi : réponse anticipée (413), alerte TLS ou
    /// simple fermeture. hyper abandonnerait sur l'échec d'écriture ; on lui cache donc celui-ci, et
    /// la lecture, qui se conclut toujours après un RST, rend la réponse ou la vraie erreur.
    fn hide_reset(&mut self, error: io::Error) -> io::Result<()> {
        if !matches!(
            error.kind(),
            BrokenPipe | ConnectionAborted | ConnectionReset
        ) {
            return Err(error);
        }
        self.cut = true;
        Ok(())
    }

    fn drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while !self.pending.is_empty() {
            let pending = std::mem::take(&mut self.pending);
            let written = self.write_through(cx, &pending);
            self.pending = pending;
            match ready!(written)? {
                0 => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
                written => self.pending.advance(written),
            }
        }
        Poll::Ready(Ok(()))
    }

    /// Position qui suit la ligne vide, même si elle est à cheval sur deux écritures.
    fn end_of_head(&mut self, buf: &[u8]) -> Option<usize> {
        for (at, &byte) in buf.iter().enumerate() {
            self.matched = match (byte, self.matched) {
                (b'\r', 2) => 3,
                (b'\r', _) => 1,
                (b'\n', 1) => 2,
                (b'\n', 3) => {
                    self.matched = 0;
                    return Some(at + 1);
                }
                _ => 0,
            };
        }
        None
    }
}

/// Annonce la fin d'un échange terminé, ce que TLS exige (`close_notify`, RFC 8446, section 6.1).
/// hyper ne le ferait qu'après avoir fini l'envoi, parfois long, d'un corps que le serveur a refusé.
/// Un seul essai : seul un serveur qui ne lit plus manquerait l'annonce, et il ne doit pas nous retenir.
impl Drop for Wire {
    fn drop(&mut self) {
        if self.probe.marks().finished {
            let mut context = Context::from_waker(Waker::noop());
            let _ = Pin::new(&mut self.io).poll_shutdown(&mut context);
        }
    }
}

impl AsyncRead for Wire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        if let Err(error) = ready!(Pin::new(&mut self.io).poll_read(cx, buf)) {
            // Bien des serveurs ferment TLS sans l'annoncer. hyper traite cela comme une fin de TCP : il
            // refuse encore un corps plus court que sa taille ou que son découpage.
            if error.kind() == UnexpectedEof {
                self.probe.marks().unannounced_end = true;
                return Poll::Ready(Ok(()));
            }
            if let Some(cause) = tls::find_rustls(&error) {
                self.probe.marks().tls_error = Some(cause.clone());
            }
            return Poll::Ready(Err(error));
        }
        if buf.filled().len() > before {
            let mut marks = self.probe.marks();
            marks.first_read.get_or_insert_with(Instant::now);
            if let Some(received) = &mut marks.received {
                received.push(&buf.filled()[before..]);
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Wire {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        if this.probe.marks().head.is_none() {
            return this.write_through(cx, buf);
        }
        if let Some(end) = this.end_of_head(buf) {
            let head = this.probe.marks().head.take().unwrap_or_default();
            // Un seul bloc pour la tête et le début du corps : un seul paquet pour une petite requête.
            this.pending.extend_from_slice(&head);
            this.pending.extend_from_slice(&buf[end..]);
            // S'il en reste, le prochain `poll_write` ou `poll_flush` termine.
            if let Poll::Ready(Err(error)) = this.drain(cx) {
                return Poll::Ready(Err(error));
            }
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        if this.cut {
            return Poll::Ready(Ok(()));
        }
        let at = Instant::now();
        if let Err(error) = ready!(Pin::new(&mut this.io).poll_flush(cx)) {
            return Poll::Ready(this.hide_reset(error));
        }
        let mut marks = this.probe.marks();
        // TLS garde du chiffré en attente : l'envoi n'est fini qu'une fois ce tampon vidé.
        if std::mem::take(&mut marks.unflushed) {
            marks.last_write = Some(at);
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.io).poll_shutdown(cx)
    }
}
