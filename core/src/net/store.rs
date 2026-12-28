//! Corps de la réponse écrit au fil de l'eau dans un fichier privé.

use super::connection::{Answer, Connection};
use super::decode::{Coding, Reader, codings, decoder, drain};
use super::message::ends_chunked;
use super::{ClientOptions, Destination, StoredBody};
use crate::error::{Code, Error, Result};
use crate::request::header_text;
use bytes::Bytes;
use http::HeaderValue;
use http::header::{CONTENT_TYPE, TRANSFER_ENCODING};
use http_body_util::{BodyDataStream, BodyExt};
use hyper::body::{Body, Incoming};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use tempfile::TempPath;
use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio_util::io::StreamReader;

/// Longueur du nom tiré au hasard.
const NAME_LENGTH: usize = 24;

/// Le fichier incomplet disparaît avec le futur ou l'erreur : il n'est gardé qu'à la fin.
pub(super) async fn save(
    answer: Answer,
    options: &ClientOptions,
    destination: Destination,
) -> Result<StoredBody> {
    let Answer {
        inner, connection, ..
    } = answer;
    let codings = codings(inner.headers())?;
    let content_type = inner.headers().get(CONTENT_TYPE).map(text);
    let ends_on_close = ends_on_close(&inner);
    let (file, path) = create(&options.responses).map_err(unwritable)?;
    let failed = |cause| unreadable(cause, &codings, &connection);
    let wire_size = Arc::new(AtomicU64::new(0));
    let raw = counted(inner.into_body(), wire_size.clone());
    let mut raw = StreamReader::new(BodyDataStream::new(raw));
    let decoding = decoder(&codings, Box::new(&mut raw), options.max_decompressed);
    let body = decoding.await.map_err(failed)?;
    let size = write(body, File::from_std(file), destination, failed).await?;
    // Un décodeur s'arrête souvent avant la fin du message, or elle seule révèle une coupure.
    drain(Box::new(&mut raw)).await.map_err(failed)?;
    let end_unconfirmed = ends_on_close && connection.probe.marks().unannounced_end;
    connection.finish();
    Ok(StoredBody {
        path: path.keep().map_err(|failed| unwritable(failed.error))?,
        wire_size: wire_size.load(Relaxed),
        size,
        content_type,
        end_unconfirmed,
    })
}

/// Corps gardé en mémoire, `max` octets au plus après décompression.
pub(super) async fn read(answer: Answer, max: u64) -> Result<Vec<u8>> {
    let Answer {
        inner, connection, ..
    } = answer;
    let codings = codings(inner.headers())?;
    let failed = |cause| unreadable(cause, &codings, &connection);
    let raw = inner.into_body().map_err(io::Error::other);
    let raw = StreamReader::new(BodyDataStream::new(raw));
    let decoding = decoder(&codings, Box::new(raw), Some(max));
    let body = decoding.await.map_err(failed)?;
    let mut bytes = Vec::new();
    // Un corps reçu en clair n'est pas limité par `decoder`.
    let mut body = body.take(max + 1);
    body.read_to_end(&mut bytes).await.map_err(failed)?;
    if bytes.len() as u64 > max {
        let limit = ("limit", max.to_string());
        return Err(Error::new(Code::NetDecompressedSize, [limit]));
    }
    connection.finish();
    Ok(bytes)
}

/// Rend la taille écrite.
async fn write(
    mut body: Reader<'_>,
    mut file: File,
    destination: Destination,
    failed: impl Fn(io::Error) -> Error,
) -> Result<u64> {
    let mut size = 0;
    loop {
        let chunk = body.fill_buf().await.map_err(&failed)?;
        let length = chunk.len();
        if length == 0 {
            break;
        }
        if matches!(destination, Destination::Script)
            && size + length as u64 > crate::script::MAX_BODY as u64
        {
            return Err(crate::script::too_large());
        }
        file.write_all(chunk).await.map_err(unwritable)?;
        body.consume(length);
        size += length as u64;
    }
    file.flush().await.map_err(unwritable)?;
    Ok(size)
}

/// Fichier privé (0600) au nom imprévisible. Création bloquante, mais brève.
fn create(folder: &Path) -> io::Result<(std::fs::File, TempPath)> {
    let mut builder = tempfile::Builder::new();
    let created = builder
        .prefix("")
        .rand_bytes(NAME_LENGTH)
        .tempfile_in(folder)?;
    Ok(created.into_parts())
}

/// Ni taille, ni découpage : seule la fermeture de la connexion marque la fin du corps.
fn ends_on_close(response: &http::Response<Incoming>) -> bool {
    let mut codings = response.headers().get_all(TRANSFER_ENCODING).iter();
    let is_chunked = codings
        .next_back()
        .is_some_and(|last| ends_chunked(&text(last)));
    let is_sized = response.body().size_hint().exact().is_some();
    response.version() != http::Version::HTTP_2 && !is_sized && !is_chunked
}

fn text(value: &HeaderValue) -> String {
    header_text(value.as_bytes())
}

/// Compte les octets reçus, avant décompression et sans le découpage « chunked ».
fn counted(
    body: Incoming,
    counter: Arc<AtomicU64>,
) -> impl Body<Data = Bytes, Error = io::Error> + Send + Unpin {
    body.map_err(io::Error::other).map_frame(move |frame| {
        let size = frame.data_ref().map_or(0, Bytes::len);
        counter.fetch_add(size as u64, Relaxed);
        frame
    })
}

/// Sépare la coupure du réseau et la limite de taille, qui traversent les décodeurs, d'un corps
/// compressé abîmé.
fn unreadable(cause: io::Error, codings: &[Coding], connection: &Connection) -> Error {
    let cause = match cause.downcast::<hyper::Error>() {
        Ok(network) => return connection.explain(network),
        Err(cause) => cause,
    };
    cause.downcast::<Error>().unwrap_or_else(|cause| {
        let names: Vec<_> = codings.iter().map(|coding| coding.name()).collect();
        Error::new(Code::NetDecode, [("encoding", names.join(", "))]).caused_by(cause)
    })
}

fn unwritable(cause: io::Error) -> Error {
    Error::new(Code::NetStore, []).caused_by(cause)
}
