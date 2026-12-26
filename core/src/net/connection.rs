//! Une connexion neuve, directe ou par un proxy, et l'échange qui passe dessus.

use super::endpoint::Endpoint;
use super::identity::{ClientAuth, Identities, Identity};
use super::login::digest::Asked;
use super::login::{self, Dialogue, LoginUsed, PROXY_AUTHORIZATION};
use super::message::Message;
use super::proxy::ProxySource;
use super::tls::{Tls, TlsInfo};
use super::trace::{Event, Phase, Timings, Trace, masked};
use super::upload::{Failure, Framing, Upload};
use super::wire::{BoxedIo, Probe, Wire};
use super::{Head, dial, tunnel};
use crate::error::{Code, Error, Result};
use crate::request::{Body, ClientCertificate, Header, HeaderOrigin, ManualProxy, ProxyKind};
use crate::vault::Secret;
use http::StatusCode;
use http_body_util::{BodyExt, Limited};
use hyper::body::Incoming;
use hyper::client::conn::{http1, http2};
use hyper::ext::on_informational;
use hyper::rt::Executor;
use hyper_util::rt::TokioIo;
use rustls::pki_types::CertificateDer;
use socket2::{SockRef, Socket};
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio::task::JoinSet;
use tokio_rustls::client::TlsStream;

/// hyper refuse par défaut une réponse de plus de 100 en-têtes, et de plus de 16 Kio en HTTP/2.
const MAX_HEADERS: usize = 1000;
const MAX_HEADER_BYTES: u32 = 400 * 1024;
/// Page d'un refus, en octets. Une plus longue n'est pas lue : la connexion se ferme.
const MAX_REFUSAL: usize = 1024 * 1024;

/// Ce qu'il faut pour ouvrir une connexion.
pub(super) struct Dialer<'a> {
    pub tls: &'a Tls,
    pub verify: bool,
    pub identities: &'a Identities,
    /// Ceux de la requête, puis de l'application.
    pub certificates: &'a [&'a ClientCertificate],
    /// CONNECT demandé par l'utilisateur : HTTP/2 lui donne un autre sens. NTLM, lui, authentifie une connexion, ce que HTTP/2
    /// ne permet pas.
    pub http1_only: bool,
    /// Ce qui a choisi ce proxy, ou de s'en passer.
    pub source: Option<ProxySource>,
    /// Pour que ce proxy, ou ce serveur, accepte une connexion. `None` : aucun autre chemin ne peut le remplacer.
    pub patience: Option<Duration>,
    pub trace: &'a Trace<'a>,
}

enum Sender {
    H1(http1::SendRequest<Upload>),
    H2(http2::SendRequest<Upload>),
}

/// Tâches qui font vivre la connexion, y compris celle que hyper lance lui-même en HTTP/2 et
/// qui, seule, attendrait un serveur muet sans fin.
#[derive(Clone, Default)]
struct Tasks(Arc<Mutex<JoinSet<()>>>);

impl Tasks {
    fn set(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<F: Future<Output = ()> + Send + 'static> Executor<F> for Tasks {
    fn execute(&self, task: F) {
        self.set().spawn(task);
    }
}

/// Ferme la socket quand la connexion est lâchée, sans attendre la fin d'un échange. Un simple
/// compte de références ne suffit pas : les tâches gardent elles-mêmes une copie de `Tasks`.
struct AbortOnDrop(Tasks);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.set().abort_all();
    }
}

/// Flux ouvert jusqu'au serveur ou au proxy.
struct Link {
    io: BoxedIo,
    /// Seconde poignée sur la socket, pour régler sa fermeture.
    socket: Socket,
    remote: SocketAddr,
    proxy: Option<String>,
    proxy_client: ClientAuth,
    /// Celui du proxy, joint en TLS.
    certificate: Option<CertificateDer<'static>>,
    timings: Timings,
}

pub(super) struct Connection {
    pub remote: SocketAddr,
    pub proxy: Option<String>,
    pub proxy_client: ClientAuth,
    pub tls: Option<TlsInfo>,
    /// Celui du serveur, auquel une authentification se lie.
    pub certificate: Option<CertificateDer<'static>>,
    pub timings: Timings,
    pub endpoint: Endpoint,
    /// `http://` à travers un proxy HTTP : cible absolue, et compte destiné au proxy.
    forward: Option<Option<Header>>,
    sender: Sender,
    pub probe: Probe,
    /// Échec de lecture d'un fichier envoyé, avant ou après le début de la réponse.
    upload_failure: Failure,
    socket: Socket,
    _tasks: AbortOnDrop,
}

pub(super) struct Answer {
    pub head: Head,
    pub inner: http::Response<Incoming>,
    pub connection: Connection,
    pub first_byte: Instant,
    /// Tout le corps est parti avant la réponse.
    is_sent: bool,
    /// Rempli par `round`, comme les deux suivants.
    pub logins: Logins,
    pub source: Option<ProxySource>,
    pub skipped: Option<Error>,
}

/// Authentification par défi auprès du serveur, puis du proxy.
#[derive(Clone, Copy, Default)]
pub(super) struct Logins {
    pub server: Option<LoginUsed>,
    pub proxy: Option<LoginUsed>,
}

impl Dialer<'_> {
    /// `login` : dialogue avec ce proxy, mené ici jusqu'au bout pour un tunnel.
    pub async fn open(
        &self,
        endpoint: &Endpoint,
        proxy: Option<&ManualProxy>,
        mut login: Option<&mut Dialogue>,
    ) -> Result<Connection> {
        // Avant tout contact, proxy compris : son fichier peut être illisible.
        let identity = self.identity(endpoint).await?;
        let Some(proxy) = proxy else {
            let link = self.connect(endpoint, None).await?;
            return self.over(link, endpoint, identity).await;
        };
        let mut link = self.to_proxy(proxy).await?;
        if let Some(login) = &mut login {
            login.connected(link.certificate.as_deref());
        }
        let started = Instant::now();
        match proxy.kind {
            ProxyKind::Http | ProxyKind::Https if !endpoint.tls => {
                let plain = self.over(link, endpoint, None).await?;
                let forward = Some(tunnel::authorization(proxy));
                return Ok(Connection { forward, ..plain });
            }
            ProxyKind::Http | ProxyKind::Https => {
                self.trace.begin(Phase::Proxy);
                link = self.connect_tunnel(link, proxy, endpoint, login).await?;
            }
            ProxyKind::Socks4 | ProxyKind::Socks5 => {
                self.trace.begin(Phase::Proxy);
                tunnel::socks(proxy, &mut link.io, endpoint).await?;
            }
        }
        *link.timings.proxy.get_or_insert_default() += started.elapsed();
        self.over(link, endpoint, identity).await
    }

    /// Certificat client prévu pour ce serveur ou ce proxy.
    async fn identity(&self, endpoint: &Endpoint) -> Result<Option<Arc<Identity>>> {
        if !endpoint.tls {
            return Ok(None);
        }
        self.trace.begin_opening();
        self.identities.find(self.certificates, endpoint).await
    }

    async fn connect(&self, endpoint: &Endpoint, proxy: Option<String>) -> Result<Link> {
        let mut timings = Timings::default();
        let connecting = dial::tcp(&endpoint.host, endpoint.port, &mut timings, self.trace);
        let connected = match self.patience {
            None => connecting.await,
            Some(patience) => {
                let ended = tokio::time::timeout(patience, connecting).await;
                ended.unwrap_or_else(|_| {
                    let seconds = ("seconds", patience.as_secs_f64().to_string());
                    Err(Error::new(Code::NetTimeoutConnect, [seconds]))
                })
            }
        };
        let (stream, remote) = connected?;
        let socket = SockRef::from(&stream).try_clone().map_err(closed)?;
        self.trace.emit(Event::Connected {
            address: remote,
            proxy: proxy.clone(),
            source: self.source,
        });
        Ok(Link {
            io: Box::new(stream),
            socket,
            remote,
            proxy,
            proxy_client: ClientAuth::NotAsked,
            certificate: None,
            timings,
        })
    }

    async fn to_proxy(&self, proxy: &ManualProxy) -> Result<Link> {
        let tls = proxy.kind == ProxyKind::Https;
        let unreachable = || {
            let host = ("host", proxy.host.clone());
            Error::new(
                Code::NetProxyUnreachable,
                [host, ("port", proxy.port.to_string())],
            )
        };
        let endpoint = Endpoint::of_proxy(proxy)?;
        let identity = self.identity(&endpoint).await?;
        let connected = self.connect(&endpoint, Some(endpoint.authority())).await;
        let mut link = connected.map_err(|cause| unreachable().caused_by(cause))?;
        if tls {
            self.trace.begin(Phase::Proxy);
            let started = Instant::now();
            // Toujours vérifié : `verify_tls` vise le serveur, et le compte du proxy passe ici.
            let (alpn, address) = (&[&b"http/1.1"[..]], link.remote.ip());
            let secured = self
                .tls
                .handshake(link.io, &endpoint, alpn, true, address, identity);
            let (stream, info) = secured.await?;
            link.certificate = leaf(&stream);
            (link.io, link.proxy_client) = (Box::new(stream), info.client);
            link.timings.proxy = Some(started.elapsed());
        }
        Ok(link)
    }

    /// Autant d'allers-retours qu'il en faut pour que le proxy ouvre le tunnel.
    async fn connect_tunnel(
        &self,
        link: Link,
        proxy: &ManualProxy,
        endpoint: &Endpoint,
        mut login: Option<&mut Dialogue>,
    ) -> Result<Link> {
        let mut connection = self.toward_proxy(link, endpoint).await?;
        let mut is_kept = false;
        loop {
            let is_midway = login.as_deref().is_some_and(Dialogue::is_midway);
            let connect = self.connect_message(proxy, endpoint, login.as_deref_mut());
            let connect = connect.await?;
            let exchanged = connection.exchange(connect, Upload::empty(), None).await;
            let (response, _) = match exchanged {
                Ok(exchanged) => exchanged,
                // Voir `round` : fermée entre deux messages.
                Err(error) if is_kept && connection.probe.is_unanswered(&error) => {
                    if is_midway {
                        return Err(Error::new(Code::LoginClosed, []).caused_by(error));
                    }
                    let again = self.connect_again(proxy, endpoint, login.as_deref_mut());
                    (connection, is_kept) = (again.await?, false);
                    continue;
                }
                Err(error) => return Err(refused_tunnel(error)),
            };
            match response.status().as_u16() {
                200..=299 => return connection.tunnelled(response).await,
                407 => {}
                status => {
                    let params = [("status", status.to_string())];
                    return Err(Error::new(Code::NetProxyStatus, params));
                }
            }
            let headers = response.headers();
            let Some(login) = login.as_deref_mut() else {
                return Err(login::denied(headers, "Basic"));
            };
            if !login.refused(headers)? {
                return Err(login.denied(headers));
            }
            (connection, is_kept) = match connection.reuse(response).await {
                Some(connection) => (connection, true),
                None if login.is_midway() => return Err(Error::new(Code::LoginClosed, [])),
                None => {
                    let again = self.connect_again(proxy, endpoint, Some(login));
                    (again.await?, false)
                }
            };
        }
    }

    async fn connect_again(
        &self,
        proxy: &ManualProxy,
        endpoint: &Endpoint,
        login: Option<&mut Dialogue>,
    ) -> Result<Connection> {
        let link = self.to_proxy(proxy).await?;
        if let Some(login) = login {
            login.connected(link.certificate.as_deref());
        }
        self.trace.begin(Phase::Proxy);
        self.toward_proxy(link, endpoint).await
    }

    /// Cette connexion mène au proxy : c'est lui que nomme une erreur.
    async fn toward_proxy(&self, link: Link, endpoint: &Endpoint) -> Result<Connection> {
        let plain = Endpoint {
            tls: false,
            ..endpoint.clone()
        };
        let connection = self.over(link, &plain, None).await?;
        Ok(Connection {
            forward: Some(None),
            ..connection
        })
    }

    async fn connect_message(
        &self,
        proxy: &ManualProxy,
        endpoint: &Endpoint,
        login: Option<&mut Dialogue>,
    ) -> Result<Message> {
        let authority = endpoint.authority();
        let host = authority.clone();
        let mut headers = vec![Header::automatic("Host", host, HeaderOrigin::Automatic)];
        headers.extend(tunnel::authorization(proxy));
        let mut connect = Message {
            method: "CONNECT".to_owned(),
            target: authority,
            headers,
            exact: Vec::new(),
        };
        if let Some(login) = login {
            // CONNECT n'a pas de corps, et n'exécute rien.
            login.demand();
            let asked = Asked {
                method: &connect.method,
                target: &connect.target,
                body: &Body::Empty,
            };
            let token = login.token(asked, self.trace).await?;
            connect.authenticate(PROXY_AUTHORIZATION, token);
        }
        Ok(connect)
    }

    /// TLS si le serveur le demande, puis HTTP/2 ou HTTP/1.1 selon ce qu'il choisit (ALPN).
    async fn over(
        &self,
        mut link: Link,
        endpoint: &Endpoint,
        identity: Option<Arc<Identity>>,
    ) -> Result<Connection> {
        let (mut tls, mut is_http2, mut certificate) = (None, false, None);
        let mut client = link.proxy_client.clone();
        if endpoint.tls {
            let alpn: &[&[u8]] = if self.http1_only {
                &[b"http/1.1"]
            } else {
                &[b"h2", b"http/1.1"]
            };
            self.trace.begin(Phase::Tls);
            let started = Instant::now();
            let address = link.remote.ip();
            let secured =
                self.tls
                    .handshake(link.io, endpoint, alpn, self.verify, address, identity);
            let (stream, info) = secured.await?;
            client = info.client.clone();
            link.timings.tls = Some(started.elapsed());
            self.trace.emit(Event::Secured(info.clone()));
            is_http2 = stream.get_ref().1.alpn_protocol() == Some(b"h2");
            certificate = leaf(&stream);
            (link.io, tls) = (Box::new(stream), Some(info));
        }
        let probe = Probe::new(client);
        let tasks = AbortOnDrop(Tasks::default());
        let sender = start(link.io, is_http2, &probe, &tasks.0)
            .await
            .map_err(|error| probe.explain(error, &endpoint.host.to_string()))?;
        Ok(Connection {
            remote: link.remote,
            proxy: link.proxy,
            proxy_client: link.proxy_client,
            tls,
            certificate,
            timings: link.timings,
            endpoint: endpoint.clone(),
            forward: None,
            sender,
            probe,
            upload_failure: Failure::default(),
            socket: link.socket,
            _tasks: tasks,
        })
    }
}

async fn start(io: BoxedIo, is_http2: bool, probe: &Probe, tasks: &Tasks) -> hyper::Result<Sender> {
    let wire = TokioIo::new(Wire::new(io, probe.clone()));
    if is_http2 {
        let (sender, connection) = http2::Builder::new(tasks.clone())
            .max_header_list_size(MAX_HEADER_BYTES)
            .handshake(wire)
            .await?;
        // Ses échecs reviennent par la réponse, comme en HTTP/1.1.
        tasks.execute(async { drop(connection.await) });
        Ok(Sender::H2(sender))
    } else {
        // Des serveurs replient leurs en-têtes ou en écrivent d'illisibles : ces derniers sont écartés,
        // mais signalés (`Head::discarded`), au lieu de faire perdre toute la réponse.
        let (sender, connection) = http1::Builder::new()
            .max_headers(MAX_HEADERS)
            .allow_obsolete_multiline_headers_in_responses(true)
            .allow_spaces_after_header_name_in_responses(true)
            .ignore_invalid_headers_in_responses(true)
            .handshake(wire)
            .await?;
        tasks.execute(async { drop(connection.with_upgrades().await) });
        Ok(Sender::H1(sender))
    }
}

impl Connection {
    /// La requête passe par un proxy qui la lit, et peut la refuser lui-même.
    pub fn is_forward(&self) -> bool {
        self.forward.is_some()
    }

    /// Cible de la ligne de requête : un proxy qui la lit la veut absolue.
    pub fn target(&self, target: &str) -> String {
        match self.forward {
            Some(_) => format!("http://{}{target}", self.endpoint.host_header()),
            None => target.to_owned(),
        }
    }

    /// `url` : adresse à annoncer, la première fois.
    pub async fn send(
        mut self,
        url: Option<Secret>,
        mut message: Message,
        upload: Upload,
        trace: &Trace<'_>,
    ) -> Result<Answer> {
        message.target = self.target(&message.target);
        if let Some(account) = &self.forward {
            message.headers.extend(account.clone());
        }
        trace.begin(Phase::Send);
        if let Some(url) = url {
            trace.emit(Event::Request {
                method: message.method.clone(),
                url: Some(url),
                headers: masked(&message.headers),
            });
        }
        let started = Instant::now();
        let (response, handed_at) = self.exchange(message, upload, Some(trace)).await?;
        let head_at = Instant::now();
        let marks = self.probe.marks();
        let (sent_at, first_byte) = match &self.sender {
            Sender::H1(_) => (
                marks.last_write.unwrap_or(started),
                marks.first_read.unwrap_or(head_at),
            ),
            // La connexion porte aussi, dans les deux sens et à tout moment, des trames de service :
            // ni sa dernière écriture, ni sa première lecture ne datent la requête.
            Sender::H2(_) => (handed_at.unwrap_or(head_at), head_at),
        };
        drop(marks);
        self.timings.send = sent_at.saturating_duration_since(started);
        self.timings.wait = first_byte.saturating_duration_since(sent_at);
        let head = Head::new(&response, self.probe.discarded(response.headers()));
        Ok(Answer {
            head,
            inner: response,
            connection: self,
            first_byte,
            is_sent: handed_at.is_some(),
            logins: Logins::default(),
            source: None,
            skipped: None,
        })
    }

    /// Vide un refus et rend la connexion, si le serveur la garde ouverte.
    async fn reuse(mut self, response: http::Response<Incoming>) -> Option<Self> {
        let page = Limited::new(response.into_body(), MAX_REFUSAL)
            .collect()
            .await;
        if let (Ok(_), Sender::H1(sender)) = (page, &mut self.sender)
            && sender.ready().await.is_ok()
        {
            return Some(self);
        }
        self.finish();
        None
    }

    /// Le proxy a accepté : ce qui suit va au serveur.
    async fn tunnelled(self, response: http::Response<Incoming>) -> Result<Link> {
        let io = hyper::upgrade::on(response).await.map_err(proxy_protocol)?;
        Ok(Link {
            io: Box::new(TokioIo::new(io)),
            socket: self.socket,
            remote: self.remote,
            proxy: self.proxy,
            proxy_client: self.proxy_client,
            certificate: None,
            timings: self.timings,
        })
    }

    /// Rend aussi l'instant où tout le corps a été remis à hyper, s'il l'a été avant la réponse.
    /// `trace` : absent pour CONNECT, qui n'est ni l'envoi ni l'attente de la requête.
    async fn exchange(
        &mut self,
        message: Message,
        mut upload: Upload,
        trace: Option<&Trace<'_>>,
    ) -> Result<(http::Response<Incoming>, Option<Instant>)> {
        // Abandonner un échange coupe net (RST). Sinon le système continuerait d'envoyer les
        // mégaoctets déjà en tampon, et un serveur qui ne lit pas n'apprendrait jamais l'annulation.
        // Rétabli par `finish`. Un échec ici ne change rien à l'échange.
        let _ = self.socket.set_linger(Some(Duration::ZERO));
        let uploaded = upload.watch(&self.upload_failure);
        let result = match &mut self.sender {
            Sender::H1(sender) => {
                if message.is_chunked() {
                    upload.framing = Framing::Chunked;
                }
                let head = message.encode_head();
                let wanted = upload.is_held.then(|| upload.hold());
                let mut request = message.into_h1(upload)?;
                self.probe.arm(Some(head));
                let probe = self.probe.clone();
                on_informational(&mut request, move |response| {
                    // Une réponse provisoire (100, 103) n'est pas encore la réponse attendue.
                    probe.marks().first_read = None;
                    if let Some(wanted) = &wanted
                        && response.status() == StatusCode::CONTINUE
                    {
                        wanted.notify_one();
                    }
                });
                answered(sender.send_request(request), uploaded, trace).await
            }
            Sender::H2(sender) => {
                upload.framing = Framing::Hidden;
                let request = message.into_h2(&self.endpoint, upload)?;
                self.probe.arm(None);
                answered(sender.send_request(request), uploaded, trace).await
            }
        };
        result.map_err(|error| self.explain(error))
    }

    /// Vraie raison d'un échec de hyper, avant ou pendant la réponse.
    pub fn explain(&self, error: hyper::Error) -> Error {
        if let Some(unreadable) = self.upload_failure.take() {
            return unreadable;
        }
        // `http://` par un proxy : c'est à lui, pas au serveur, que mène cette connexion.
        let proxy = self.proxy.as_deref().filter(|_| self.forward.is_some());
        let proxy = proxy.and_then(|authority| authority.rsplit_once(':'));
        let server = || self.endpoint.host.to_string();
        let host = proxy.map_or_else(server, |(host, _)| host.to_owned());
        let explained = self.probe.explain(error, &host);
        if proxy.is_some() && explained.code == Code::NetTlsExpected {
            // « Essayez https:// » serait un mauvais conseil.
            return proxy_protocol(explained);
        }
        explained
    }

    /// Réponse lue, ou redirection suivie : la connexion se ferme normalement. Le serveur prendrait une
    /// coupure (RST) pour une erreur du client.
    pub fn finish(self) {
        let _ = self.socket.set_linger(None);
        self.probe.marks().finished = true;
    }
}

impl Answer {
    /// La connexion, pour un autre message. `None` : le serveur l'a fermée, ou attend encore un corps qui n'est pas parti.
    pub async fn into_connection(self) -> Option<Connection> {
        if self.is_sent {
            return self.connection.reuse(self.inner).await;
        }
        self.connection.finish();
        None
    }
}

fn leaf(stream: &TlsStream<BoxedIo>) -> Option<CertificateDer<'static>> {
    let chain = stream.get_ref().1.peer_certificates()?;
    chain.first().map(|leaf| leaf.clone().into_owned())
}

/// Attend la réponse, et signale le passage de l'envoi à l'attente. Voir [`Connection::exchange`].
async fn answered(
    response: impl Future<Output = hyper::Result<http::Response<Incoming>>>,
    uploaded: oneshot::Receiver<Instant>,
    trace: Option<&Trace<'_>>,
) -> hyper::Result<(http::Response<Incoming>, Option<Instant>)> {
    let mut response = pin!(response);
    let handed_at = tokio::select! {
        // La fin de l'envoi d'abord : réponse déjà là ou non, l'attente figure dans la chronologie.
        biased;
        Ok(handed_at) = uploaded => handed_at,
        response = &mut response => return Ok((response?, None)),
    };
    if let Some(trace) = trace {
        trace.begin(Phase::Wait);
    }
    Ok((response.await?, Some(handed_at)))
}

/// Échec avant la réponse du proxy à CONNECT.
fn refused_tunnel(error: Error) -> Error {
    match error.code {
        Code::NetTlsClientCertificate | Code::NetTlsClientRefused | Code::NetTlsClientUnasked => {
            error
        }
        _ => proxy_protocol(error),
    }
}

fn proxy_protocol(cause: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::new(Code::NetProxyProtocol, []).caused_by(cause)
}

fn closed(cause: std::io::Error) -> Error {
    Error::new(Code::NetClosed, []).caused_by(cause)
}
