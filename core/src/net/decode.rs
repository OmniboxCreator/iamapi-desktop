//! Décompression au fil de l'eau, sans jamais tenir le corps en mémoire.

use crate::error::{Code, Error, Result};
use async_compression::tokio::bufread::{
    BrotliDecoder, DeflateDecoder, GzipDecoder, ZlibDecoder, ZstdDecoder,
};
use async_compression::zstd::DParameter;
use http::HeaderMap;
use http::header::CONTENT_ENCODING;
use std::io;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, BufReader, ReadBuf};
use tokio::task::yield_now;

/// Fenêtre zstd maximale pour HTTP : 8 Mio (RFC 9659). Sans plafond, un serveur peut en imposer 128.
const ZSTD_WINDOW_LOG_MAX: u32 = 23;
const BUFFER: usize = 64 * 1024;
/// Chaque codage emboîte un décodeur : sans borne, un en-tête épuise la pile ou la mémoire. Un seul
/// est courant, deux se voient ; curl s'arrête aussi à cinq.
const MAX_CODINGS: usize = 5;

pub(super) type Reader<'a> = Box<dyn AsyncBufRead + Send + Unpin + 'a>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Coding {
    Gzip,
    Deflate,
    Brotli,
    Zstd,
}

impl Coding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Deflate => "deflate",
            Self::Brotli => "br",
            Self::Zstd => "zstd",
        }
    }
}

/// Codages à défaire, dans l'ordre inverse de `Content-Encoding`. Un codage inconnu arrête tout : le
/// corps est rendu tel qu'il est à ce niveau, et son en-tête reste visible dans la réponse.
pub(super) fn codings(headers: &HeaderMap) -> Result<Vec<Coding>> {
    let values = headers.get_all(CONTENT_ENCODING).iter();
    let listed: Vec<_> = values
        .map(|value| String::from_utf8_lossy(value.as_bytes()).to_ascii_lowercase())
        .collect();
    let listed = listed.join(",");
    let mut codings = Vec::new();
    for name in listed.rsplit(',').map(str::trim) {
        codings.push(match name {
            "" | "identity" => continue,
            "gzip" | "x-gzip" => Coding::Gzip,
            "deflate" => Coding::Deflate,
            "br" => Coding::Brotli,
            "zstd" => Coding::Zstd,
            _ => break,
        });
        if codings.len() > MAX_CODINGS {
            let max = ("max", MAX_CODINGS.to_string());
            return Err(Error::new(Code::NetEncodings, [max]));
        }
    }
    Ok(codings)
}

/// `limit` : octets que chaque décodeur peut rendre. Le corps reçu n'est pas limité.
pub(super) async fn decoder<'a>(
    codings: &[Coding],
    body: Reader<'a>,
    limit: Option<u64>,
) -> io::Result<Reader<'a>> {
    let mut reader: Reader<'a> = Box::new(Stage::new(body, None));
    // Réponse à HEAD, 204, 304 : un codage annoncé mais aucun octet.
    if codings.is_empty() || reader.fill_buf().await?.is_empty() {
        return Ok(reader);
    }
    for coding in codings {
        reader = match coding {
            Coding::Gzip => decoded(Members(GzipDecoder::new(reader)), limit),
            Coding::Brotli => decoded(BrotliDecoder::new(reader), limit),
            Coding::Zstd => {
                let window = DParameter::window_log_max(ZSTD_WINDOW_LOG_MAX);
                let mut zstd = ZstdDecoder::with_params(reader, &[window]);
                zstd.multiple_members(true);
                decoded(zstd, limit)
            }
            // « deflate » désigne zlib (RFC 9110), mais des serveurs envoient du deflate brut.
            // Le premier octet suffit : zlib y a toujours 8 en quartet bas.
            Coding::Deflate => match reader.fill_buf().await?.first() {
                Some(byte) if byte & 0x0f == 8 => decoded(ZlibDecoder::new(reader), limit),
                _ => decoded(DeflateDecoder::new(reader), limit),
            },
        };
    }
    Ok(reader)
}

/// Lit le reste sans le garder.
pub(super) async fn drain(reader: Reader<'_>) -> io::Result<()> {
    let mut paused = Stage::new(reader, None);
    tokio::io::copy_buf(&mut paused, &mut tokio::io::sink()).await?;
    Ok(())
}

fn decoded<'a>(decoder: impl AsyncRead + Send + Unpin + 'a, limit: Option<u64>) -> Reader<'a> {
    Box::new(Stage::new(BufReader::with_capacity(BUFFER, decoder), limit))
}

/// Entrée ou sortie d'un décodeur : compte, limite et rend la main.
///
/// - La limite vaut à chaque étage : une sortie intermédiaire énorme peut ne rien donner à la fin.
/// - Un décodeur lit tant que son entrée est prête et qu'il n'a rien à rendre. Sans pause, il ne
///   s'arrêterait ni au délai, ni à l'annulation, et figerait les autres tâches de l'exécuteur.
struct Stage<R> {
    inner: R,
    limit: Option<u64>,
    consumed: u64,
    since_pause: usize,
}

impl<R> Stage<R> {
    fn new(inner: R, limit: Option<u64>) -> Self {
        Self {
            inner,
            limit,
            consumed: 0,
            since_pause: 0,
        }
    }
}

impl<R: AsyncBufRead + Unpin> AsyncBufRead for Stage<R> {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<&[u8]>> {
        let this = self.get_mut();
        if this.since_pause >= BUFFER {
            this.since_pause = 0;
            // Un réveil immédiat repasserait avant les minuteurs ; `yield_now` les laisse passer.
            let _ = pin!(yield_now()).poll(cx);
            return Poll::Pending;
        }
        let chunk = ready!(Pin::new(&mut this.inner).poll_fill_buf(cx))?;
        let produced = this.consumed + chunk.len() as u64;
        if let Some(limit) = this.limit.filter(|limit| produced > *limit) {
            let limit = ("limit", limit.to_string());
            let exceeded = Error::new(Code::NetDecompressedSize, [limit]);
            return Poll::Ready(Err(io::Error::other(exceeded)));
        }
        Poll::Ready(Ok(chunk))
    }

    fn consume(mut self: Pin<&mut Self>, amount: usize) {
        self.consumed += amount as u64;
        self.since_pause += amount;
        Pin::new(&mut self.inner).consume(amount);
    }
}

/// Exigé par `AsyncBufRead`.
impl<R: AsyncBufRead + Unpin> AsyncRead for Stage<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let chunk = ready!(self.as_mut().poll_fill_buf(cx))?;
        let amount = chunk.len().min(buf.remaining());
        buf.put_slice(&chunk[..amount]);
        self.consume(amount);
        Poll::Ready(Ok(()))
    }
}

/// Membres gzip à la suite. Un reste qui n'en est pas un (bourrage, saut de ligne) est ignoré : le
/// corps est déjà complet et sa somme de contrôle vérifiée.
struct Members<'a>(GzipDecoder<Reader<'a>>);

impl AsyncRead for Members<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        loop {
            ready!(Pin::new(&mut self.0).poll_read(cx, buf))?;
            if buf.filled().len() > before {
                return Poll::Ready(Ok(()));
            }
            let rest = ready!(Pin::new(self.0.get_mut()).poll_fill_buf(cx))?;
            // `1f` seul : la suite n'est pas arrivée, le décodeur jugera.
            if !matches!(rest, [0x1f] | [0x1f, 0x8b, ..]) {
                return Poll::Ready(Ok(()));
            }
            let reader = std::mem::replace(self.0.get_mut(), Box::new(tokio::io::empty()));
            self.0 = GzipDecoder::new(reader);
        }
    }
}
