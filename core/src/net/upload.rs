//! Corps envoyé en flux depuis `Body::chunks` : un fichier n'est jamais chargé en mémoire.

use crate::error::{Code, Error, Result};
use crate::files;
use crate::request::{Body, Chunk, FileRef};
use aws_lc_rs::digest::{Algorithm, Context as Hash, Digest};
use bytes::{Bytes, BytesMut};
use http_body_util::Either;
use hyper::body::{Frame, SizeHint};
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::fs::File;
use tokio::io::{AsyncReadExt, Take};
use tokio::sync::{Notify, oneshot};
use tokio_util::io::poll_read_buf;

const BUFFER: usize = 64 * 1024;

/// Attente d'un serveur qui ne connaît pas `Expect: 100-continue`, avant de lui envoyer le corps quand même. Celle de curl.
const EXPECTATION: Duration = Duration::from_secs(1);

type Piece = Either<Bytes, Source>;
type Gate = Pin<Box<dyn Future<Output = ()> + Send>>;

struct Source {
    file: FileRef,
    left: u64,
    reader: Take<File>,
    buffer: BytesMut,
}

pub(super) struct Upload {
    pieces: VecDeque<Piece>,
    left: u64,
    pub framing: Framing,
    check: Option<Check>,
    /// Le corps attend que le serveur le demande : voir [`Upload::hold`].
    pub is_held: bool,
    gate: Option<Gate>,
    failure: Failure,
    /// Reçoit l'instant où tout a été remis à hyper.
    done: Option<oneshot::Sender<Instant>>,
}

/// Contrôle d'un corps dont l'empreinte a été signée : un fichier qui a changé depuis, même sans changer de taille, arrête
/// l'envoi avant son dernier octet.
#[derive(Clone)]
pub(super) struct Check {
    hash: Hash,
    /// Octets encore à compter. EdgeGrid ne signe que le début du corps.
    left: u64,
    /// Empreintes attendues : à la fin de chaque fichier, puis du corps entier.
    expected: VecDeque<Digest>,
}

impl Check {
    /// Lit le corps une première fois. Rend son empreinte, et de quoi la contrôler pendant l'envoi.
    pub async fn of(
        body: &Body,
        algorithm: &'static Algorithm,
        max: u64,
    ) -> Result<(Digest, Self)> {
        let mut upload = Upload::open(body).await?;
        let mut read = Self {
            hash: Hash::new(algorithm),
            left: max,
            expected: VecDeque::new(),
        };
        while read.left > 0
            && let Some(data) = upload.piece().await
        {
            read.update(&data?);
            if upload.file_read().is_some() {
                read.expected.push_back(read.digest());
            }
            // Un corps déjà en mémoire ne rend jamais la main : ni annulation, ni délai.
            tokio::task::yield_now().await;
        }
        let whole = read.digest();
        read.expected.push_back(whole);
        let check = Self {
            hash: Hash::new(algorithm),
            left: max,
            ..read
        };
        Ok((whole, check))
    }

    fn update(&mut self, data: &[u8]) {
        let len = usize::try_from(self.left).map_or(data.len(), |left| left.min(data.len()));
        self.hash.update(&data[..len]);
        self.left -= len as u64;
    }

    fn digest(&self) -> Digest {
        self.hash.clone().finish()
    }

    /// Le fichier qui vient d'être lu en entier est-il celui de la première lecture ? Celle-ci s'arrête au dernier octet
    /// signé : la dernière empreinte vaut aussi pour les fichiers qui suivent.
    fn is_same(&mut self) -> bool {
        let found = self.digest();
        let expected = match self.expected.len() {
            1 => self.expected.front().copied(),
            _ => self.expected.pop_front(),
        };
        expected.is_some_and(|expected| expected.as_ref() == found.as_ref())
    }
}

/// Ce que hyper sait de la taille du corps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Framing {
    /// HTTP/1.1 : taille exacte.
    Length,
    /// HTTP/1.1, `Transfer-Encoding` demandé : même vide, le corps a son morceau final.
    Chunked,
    /// HTTP/2 : cachée, sinon hyper ajoute un `Content-Length` que `Resolved` ne contient pas.
    Hidden,
}

/// Première erreur de lecture d'un fichier. hyper ne la rend pas telle quelle à l'appelant.
#[derive(Clone, Default)]
pub(super) struct Failure(Arc<Mutex<Option<Error>>>);

impl Failure {
    fn set(&self, error: Error) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    pub fn take(&self) -> Option<Error> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Upload {
    /// Ouvre tous les fichiers et contrôle leur taille avant que rien ne parte.
    pub async fn open(body: &Body) -> Result<Self> {
        let mut upload = Self::empty();
        for chunk in body.chunks() {
            let (size, piece) = match chunk {
                Chunk::Bytes(bytes) => (bytes.len() as u64, Either::Left(bytes.into())),
                Chunk::File(file) => (file.size, Either::Right(Source::open(file).await?)),
            };
            upload.left += size;
            upload.pieces.push_back(piece);
        }
        Ok(upload)
    }

    /// Contrôle aussi que les fichiers sont restés ceux dont l'empreinte a été signée.
    pub fn checked(mut self, check: Option<Check>) -> Self {
        self.check = check;
        self
    }

    pub fn empty() -> Self {
        Self {
            pieces: VecDeque::new(),
            left: 0,
            framing: Framing::Length,
            check: None,
            is_held: false,
            gate: None,
            failure: Failure::default(),
            done: None,
        }
    }

    /// Rend l'instant de la fin de l'envoi. `failure` recevra l'erreur éventuelle de lecture.
    pub fn watch(&mut self, failure: &Failure) -> oneshot::Receiver<Instant> {
        let (done, finished) = oneshot::channel();
        self.done = Some(done);
        self.failure = failure.clone();
        finished
    }

    /// Retient le corps jusqu'à ce que le serveur le demande (`100 Continue`), ou un instant s'il ne dit rien. Un refus arrive
    /// ainsi avant que le corps ne parte.
    pub fn hold(&mut self) -> Arc<Notify> {
        let wanted = Arc::new(Notify::new());
        let waited = wanted.clone();
        self.gate = Some(Box::pin(async move {
            let _ = tokio::time::timeout(EXPECTATION, waited.notified()).await;
        }));
        wanted
    }

    /// Morceau suivant, pour qui lit le corps sans l'envoyer.
    pub async fn piece(&mut self) -> Option<Result<Bytes>> {
        poll_fn(|cx| self.poll_piece(cx)).await
    }

    /// Un corps lâché en route (échec, réponse anticipée) n'annonce rien.
    fn signal_end(&mut self) {
        if let Some(done) = self.done.take_if(|_| self.left == 0) {
            // Plus personne n'écoute si la réponse est arrivée avant.
            let _ = done.send(Instant::now());
        }
    }

    /// Fichier dont le dernier octet vient d'être lu.
    fn file_read(&self) -> Option<&FileRef> {
        match self.pieces.front()? {
            Either::Right(source) if source.left == 0 => Some(&source.file),
            _ => None,
        }
    }

    fn control(&mut self, data: &[u8]) -> Result<()> {
        let Some(mut check) = self.check.take() else {
            return Ok(());
        };
        check.update(data);
        let ended = self.file_read();
        if let Some(file) = ended.filter(|_| !check.is_same()) {
            return Err(changed(file, file.size));
        }
        self.check = Some(check);
        Ok(())
    }

    fn poll_piece(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Bytes>>> {
        loop {
            let data = match self.pieces.front_mut() {
                None => return Poll::Ready(None),
                // Par morceaux : donné d'un bloc, un gros corps paraîtrait envoyé aussitôt.
                Some(Either::Left(bytes)) => bytes.split_to(bytes.len().min(BUFFER)),
                Some(Either::Right(source)) => match ready!(source.poll(cx)) {
                    Ok(data) => data,
                    Err(error) => return Poll::Ready(Some(Err(error))),
                },
            };
            if !data.is_empty() {
                if let Err(error) = self.control(&data) {
                    return Poll::Ready(Some(Err(error)));
                }
                self.left -= data.len() as u64;
                return Poll::Ready(Some(Ok(data)));
            }
            self.pieces.pop_front();
        }
    }
}

impl Source {
    async fn open(file: FileRef) -> Result<Self> {
        let unreadable = |cause: io::Error| unreadable(&file, cause);
        let opened = File::open(&file.path).await.map_err(unreadable)?;
        let metadata = opened.metadata().await.map_err(unreadable)?;
        if metadata.len() != file.size || !metadata.is_file() {
            return Err(changed(&file, metadata.len()));
        }
        Ok(Self {
            left: file.size,
            reader: opened.take(file.size),
            buffer: BytesMut::new(),
            file,
        })
    }

    /// Vide : tout le fichier est lu.
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<Result<Bytes>> {
        self.buffer.reserve(BUFFER);
        let read = ready!(poll_read_buf(
            Pin::new(&mut self.reader),
            cx,
            &mut self.buffer
        ));
        let read = read.map_err(|cause| unreadable(&self.file, cause))? as u64;
        if read == 0 && self.left > 0 {
            return Poll::Ready(Err(changed(&self.file, self.file.size - self.left)));
        }
        self.left -= read;
        Poll::Ready(Ok(self.buffer.split().freeze()))
    }
}

/// hyper ne lit pas un corps vide : il le lâche.
impl Drop for Upload {
    fn drop(&mut self) {
        self.signal_end();
    }
}

impl hyper::body::Body for Upload {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        let this = self.get_mut();
        if let Some(gate) = &mut this.gate {
            ready!(gate.as_mut().poll(cx));
            this.gate = None;
        }
        let frame = match ready!(this.poll_piece(cx)) {
            None => None,
            Some(Ok(data)) => Some(Ok(Frame::data(data))),
            Some(Err(error)) => {
                this.failure.set(error);
                Some(Err(io::ErrorKind::InvalidData.into()))
            }
        };
        this.signal_end();
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0 && self.framing != Framing::Chunked
    }

    fn size_hint(&self) -> SizeHint {
        match self.framing {
            Framing::Hidden => SizeHint::default(),
            Framing::Length | Framing::Chunked => SizeHint::with_exact(self.left),
        }
    }
}

fn unreadable(file: &FileRef, cause: io::Error) -> Error {
    Error::new(Code::NetFileRead, [("path", path(file))]).caused_by(cause)
}

fn changed(file: &FileRef, actual: u64) -> Error {
    let params = [
        ("path", path(file)),
        ("expected", file.size.to_string()),
        ("actual", actual.to_string()),
    ];
    Error::new(Code::NetFileChanged, params)
}

fn path(file: &FileRef) -> String {
    files::shown(&file.path)
}
