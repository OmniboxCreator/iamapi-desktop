//! Une étape, et autant d'allers-retours qu'il en faut pour s'y authentifier. Sans authentification par défi, un seul.
//!
//! **La requête ne s'exécute qu'une fois, et un serveur qui refuse sans réclamer le corps ne le reçoit qu'une fois.** Tant qu'un serveur
//! ou un proxy peut encore refuser, la requête annonce son corps sans l'envoyer (`Expect: 100-continue`) : un refus arrive avant lui,
//! comme avec IIS, et un serveur qui ne demande rien le réclame et exécute la vraie requête. Ensuite, le premier message de NTLM, qu'un
//! serveur NTLM refuse toujours, part sans corps. Deux limites, qui sont celles du protocole :
//!
//! - un serveur qui réclame le corps d'office (`http` de Node.js, `http.server` de Python) ou qui ignore `Expect` le reçoit deux fois,
//!   sans exécuter la première. L'éviter demanderait une première requête sans corps, qu'un serveur ouvert à tous exécuterait ;
//! - un serveur qui a demandé NTLM, puis accepte ce premier message sans défi, a exécuté une requête sans corps avant la vraie. curl
//!   fait de même.
//!
//! Une connexion gardée après un refus peut se fermer quand la suite part : sans un octet de réponse, celle-ci repart sur une neuve,
//! comme dans un navigateur.

use super::connection::{Answer, Connection, Dialer, Logins};
use super::endpoint::Endpoint;
use super::login::digest::Asked;
use super::login::{self, AUTHORIZATION, Dialogue, PROXY_AUTHORIZATION, Token};
use super::message::{Message, is_one_of};
use super::pac::{self, Way};
use super::proxy::Sources;
use super::redirect::Step;
use super::trace::{Trace, is_unreached};
use super::upload::Upload;
use super::{Client, is_verified, proxy};
use crate::cookies;
use crate::error::{Code, Error, Result};
use crate::request::{Header, HeaderOrigin, ManualProxy, Proxy, Resolved};
use crate::vault::{Redactor, Secret};
use std::collections::VecDeque;
use std::time::Duration;

const EXPECT: &str = "Expect";
const FRAMING: [&str; 3] = ["content-length", "transfer-encoding", "expect"];

/// Ce qui suit la tête de la requête.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sending {
    Whole,
    /// Un refus peut venir : le corps attend.
    Held,
    /// Un refus viendra : pas de corps.
    Bare,
}

/// Étape en cours.
struct Round<'a> {
    client: &'a Client,
    step: &'a Step,
    request: &'a Resolved,
    trace: &'a Trace<'a>,
    endpoint: Endpoint,
    target: String,
    /// Où un script peut encore choisir un autre proxy que `way`.
    sources: Option<Sources>,
    way: Way,
    /// Pour remplacer `way`, tant que rien n'a accepté de connexion.
    others: VecDeque<Way>,
    /// Dernier proxy qui ne s'est pas laissé joindre.
    down: Option<String>,
    /// De même pour la connexion directe.
    is_direct_down: bool,
    /// Pourquoi un script n'a pas servi, et le temps passé à le savoir.
    skipped: Option<Error>,
    spent: Option<Duration>,
    server: Option<&'a mut Dialogue>,
    proxy: Option<Dialogue>,
    /// Faux : ce serveur refuse `Expect`.
    can_hold: bool,
}

/// Message prêt, et ce qui s'en montre : ni l'authentification auprès du proxy, ni aucun jeton.
struct Composed {
    message: Message,
    shown: Vec<Header>,
    sending: Sending,
}

impl Client {
    /// `login` : authentification par défi de la requête, si elle en a une. `step` reçoit ce qui en est parti : ses en-têtes tels
    /// qu'envoyés, et les jetons à masquer.
    ///
    /// shortcut: une connexion neuve par étape, à garder ouvertes quand la durée des négociations
    /// gênera l'exécution en série (phase 5).
    pub(super) async fn exchange(
        &self,
        step: &mut Step,
        login: Option<&mut Dialogue>,
        request: &Resolved,
        trace: &Trace<'_>,
    ) -> Result<Answer> {
        let mut round = Round::new(self, step, login, request, trace)?;
        // Ses fichiers sont contrôlés avant tout contact.
        let mut upload = Some(open(step, request).await?);
        round.choose().await?;
        // La signature vient d'être calculée : l'appelant ne la connaît pas encore.
        let url = Redactor::new(&step.signature.secrets).redact(&step.url);
        let mut url = Some(Secret::new(url));
        let mut kept = None;
        loop {
            let is_midway = round.is_midway();
            let (connection, is_kept) = match kept.take() {
                Some(connection) => (connection, true),
                None => (round.connect().await?, false),
            };
            let composed = round.compose(&connection).await?;
            let mut body = match (composed.sending, upload.take()) {
                (Sending::Bare, opened) => {
                    upload = opened;
                    Upload::empty()
                }
                (_, Some(opened)) => opened,
                (_, None) => open(step, request).await?,
            };
            body.is_held = composed.sending == Sending::Held;
            let probe = connection.probe.clone();
            let sent = connection.send(url.take(), composed.message, body, trace);
            let mut answer = match sent.await {
                Err(error) if is_kept && probe.is_unanswered(&error) => match is_midway {
                    true => return Err(Error::new(Code::LoginClosed, []).caused_by(error)),
                    false => continue,
                },
                sent => sent?,
            };
            if !round.goes_on(&answer, composed.sending)? {
                let secrets = round.finish(&mut answer);
                step.headers = composed.shown;
                step.signature.secrets.extend(secrets);
                return Ok(answer);
            }
            // Refusé avec son corps : rien ne dit que l'autre côté l'a lu. Squid ne lit alors plus rien sur cette connexion, et la suite y
            // attendrait sans fin. NTLM, lui, doit y rester, et n'envoie pas de corps avant d'avoir fini.
            let has_body = composed.sending != Sending::Bare && !step.body(request).is_empty();
            kept = match has_body && !round.is_midway() {
                true => None,
                false => answer.into_connection().await,
            };
            if kept.is_none() && round.is_midway() {
                return Err(Error::new(Code::LoginClosed, []));
            }
        }
    }
}

async fn open(step: &Step, request: &Resolved) -> Result<Upload> {
    let upload = Upload::open(step.body(request)).await?;
    Ok(upload.checked(step.signature.check.clone()))
}

impl<'a> Round<'a> {
    /// Refuse ce qui ne peut pas partir, sans rien contacter.
    fn new(
        client: &'a Client,
        step: &'a Step,
        login: Option<&'a mut Dialogue>,
        request: &'a Resolved,
        trace: &'a Trace<'a>,
    ) -> Result<Self> {
        let (endpoint, target) = Endpoint::parse(&step.url)?;
        let plain = Message {
            method: step.method.clone(),
            target: target.clone(),
            headers: step.headers.clone(),
            exact: Vec::new(),
        };
        plain.check()?;
        let sources = proxy::sources(&request.proxy, &endpoint)?;
        let mut server = login.filter(|_| step.logs_in);
        if let Some(server) = &mut server {
            server.restart();
        }
        let mut round = Self {
            client,
            step,
            request,
            trace,
            endpoint,
            target,
            way: Way::default(),
            others: VecDeque::new(),
            down: None,
            is_direct_down: false,
            skipped: None,
            spent: None,
            proxy: None,
            sources: None,
            server,
            can_hold: true,
        };
        if sources.detects || sources.script.is_some() {
            round.sources = Some(sources);
        } else {
            round.follow(Way::fixed(sources.fixed))?;
        }
        Ok(round)
    }

    /// Demande son proxy à un script, s'il y en a un.
    async fn choose(&mut self) -> Result<()> {
        let Some(sources) = self.sources.take() else {
            return Ok(());
        };
        let asked = self.client.choose(sources, &self.step.url, self.trace);
        let choice = asked.await?;
        self.others = choice.others;
        self.skipped = choice.skipped;
        self.spent = choice.spent;
        self.follow(choice.first)
    }

    fn follow(&mut self, way: Way) -> Result<()> {
        let is_chosen = !matches!(self.request.proxy, Proxy::System);
        let settings = &self.request.settings;
        let proxy = way.proxy.as_ref();
        let login = proxy.map(|proxy| login::with_proxy(proxy, is_chosen, settings));
        self.proxy = login.transpose()?.flatten();
        self.trace.go_unrouted(self.unrouted(proxy));
        self.way = way;
        Ok(())
    }

    /// Ce qu'il faudra dire si ce chemin ne mène pas non plus au serveur : celui-ci ne répond pas en connexion directe, et ce qui devait
    /// mener à un proxy a manqué.
    fn unrouted(&self, proxy: Option<&ManualProxy>) -> Option<Error> {
        let host = ("host", self.endpoint.host.to_string());
        let down = match proxy {
            None if self.skipped.is_some() => return Some(Error::new(Code::NetUnrouted, [host])),
            None => self.down.clone(),
            Some(proxy) => self.is_direct_down.then(|| pac::authority(proxy)),
        };
        down.map(|proxy| Error::new(Code::NetProxyScriptDown, [host, ("proxy", proxy)]))
    }

    /// Un proxy ou un serveur qui ne se laisse pas joindre laisse la place au chemin suivant. Dès que l'un a répondu, même par un refus,
    /// l'étape lui reste.
    async fn connect(&mut self) -> Result<Connection> {
        loop {
            let opened = self.open().await;
            let has_answered = self.proxy.as_ref().is_some_and(Dialogue::has_begun);
            let is_unreached = opened.as_ref().is_err_and(|error| is_unreached(error.code));
            let is_down = is_unreached && !has_answered;
            match &self.way.proxy {
                Some(proxy) => {
                    self.client.automatic.note(proxy, is_down);
                    self.down = is_down.then(|| pac::authority(proxy));
                }
                None => self.is_direct_down = is_down,
            }
            match self.others.pop_front() {
                Some(next) if is_down => self.follow(next)?,
                _ => {
                    self.others.clear();
                    return opened;
                }
            }
        }
    }

    async fn open(&mut self) -> Result<Connection> {
        let certificates = self.request.certificates.iter();
        let certificates = certificates.chain(&self.client.options.certificates);
        let certificates: Vec<_> = certificates.collect();
        let dialer = Dialer {
            tls: &self.client.tls,
            verify: is_verified(&self.request.settings, &self.endpoint),
            identities: &self.client.identities,
            certificates: &certificates,
            // shortcut: Digest aussi se passe de HTTP/2, où rien ne retient encore un corps ; à lever si un serveur n'accepte que lui.
            http1_only: self.step.method == "CONNECT" || self.server.is_some(),
            source: self.way.source,
            patience: (!self.others.is_empty()).then_some(pac::PATIENCE),
            trace: self.trace,
        };
        let opening = dialer.open(&self.endpoint, self.way.proxy.as_ref(), self.proxy.as_mut());
        let mut connection = opening.await?;
        if let Some(spent) = self.spent.take() {
            *connection.timings.proxy.get_or_insert_default() += spent;
        }
        if let Some(server) = &mut self.server {
            server.connected(connection.certificate.as_deref());
        }
        Ok(connection)
    }

    /// Le dialogue avec le proxy, s'il lit cette requête : pour un tunnel, il est déjà fini.
    fn reader(&mut self, connection: &Connection) -> Option<&mut Dialogue> {
        self.proxy.as_mut().filter(|_| connection.is_forward())
    }

    async fn compose(&mut self, connection: &Connection) -> Result<Composed> {
        let (step, trace) = (self.step, self.trace);
        let body = step.body(self.request);
        let absolute = connection.target(&self.target);
        let asked = |target| Asked {
            method: &step.method,
            target,
            body,
        };
        let is_first = |token: &Option<Token>| token.as_ref().is_some_and(|one| one.is_first);
        let (mut to_proxy, mut to_server, mut is_uncertain) = (None, None, false);
        if let Some(proxy) = self.reader(connection) {
            to_proxy = proxy.token(asked(&absolute), trace).await?;
            is_uncertain = proxy.is_uncertain();
        }
        // Une requête que le proxy va refuser n'atteint pas le serveur.
        let server = self.server.as_mut().filter(|_| !is_first(&to_proxy));
        if let Some(server) = server {
            to_server = server.token(asked(&self.target), trace).await?;
            is_uncertain |= server.is_uncertain();
        }
        let sending = match is_first(&to_proxy) || is_first(&to_server) {
            _ if body.is_empty() => Sending::Whole,
            true => Sending::Bare,
            false if is_uncertain && self.can_hold => Sending::Held,
            false => Sending::Whole,
        };
        let mut message = Message {
            method: step.method.clone(),
            target: self.target.clone(),
            headers: framed(step.headers.clone(), sending),
            exact: Vec::new(),
        };
        let cookie = step.cookie.clone();
        message
            .exact
            .extend(cookie.map(|line| (cookies::HEADER, line)));
        if step.logs_in {
            message.authenticate(AUTHORIZATION, to_server);
        }
        let shown = message.headers.clone();
        if to_proxy.is_some() {
            message.authenticate(PROXY_AUTHORIZATION, to_proxy);
        }
        Ok(Composed {
            message,
            shown,
            sending,
        })
    }

    /// Cette réponse appelle-t-elle un autre message ? Un proxy qui refuse pour de bon est une erreur : ce n'est pas la réponse du
    /// serveur. Un 401 définitif, lui, se rend tel quel.
    fn goes_on(&mut self, answer: &Answer, sending: Sending) -> Result<bool> {
        let headers = answer.inner.headers();
        let status = answer.head.status;
        if status == 407 && answer.connection.is_forward() {
            let Some(proxy) = &mut self.proxy else {
                return Err(login::denied(headers, "Basic"));
            };
            return match proxy.refused(headers)? {
                true => Ok(true),
                false => Err(proxy.denied(headers)),
            };
        }
        if status == 401
            && let Some(server) = &mut self.server
        {
            return server.refused(headers);
        }
        match sending {
            // La requête sans corps a été acceptée. La vraie n'est pas encore partie.
            Sending::Bare => {
                let is_forward = answer.connection.is_forward();
                let proxy = self.proxy.as_mut().filter(|_| is_forward);
                let both = self.server.as_deref_mut().into_iter().chain(proxy);
                both.for_each(Dialogue::settle);
                Ok(true)
            }
            Sending::Held if status == 417 => {
                self.can_hold = false;
                Ok(true)
            }
            Sending::Held | Sending::Whole => Ok(false),
        }
    }

    fn is_midway(&self) -> bool {
        let server = self.server.as_deref();
        let mut both = server.into_iter().chain(&self.proxy);
        both.any(Dialogue::is_midway)
    }

    /// Note dans cette dernière réponse ce qui a authentifié l'étape. Rend les jetons partis et reçus, à masquer.
    fn finish(self, answer: &mut Answer) -> Vec<Secret> {
        let headers = answer.inner.headers();
        let mut secrets = Vec::new();
        let mut end = |login: &mut Dialogue| {
            login.hide_received(headers);
            secrets.append(&mut login.secrets);
            login.used
        };
        answer.logins = Logins {
            server: self.server.and_then(&mut end),
            proxy: self.proxy.and_then(|mut proxy| end(&mut proxy)),
        };
        answer.source = self.way.source;
        answer.skipped = self.skipped;
        secrets
    }
}

/// En-têtes qui annoncent le corps, tel qu'il part cette fois.
fn framed(mut headers: Vec<Header>, sending: Sending) -> Vec<Header> {
    let new =
        |name, value: &str| Header::automatic(name, value.to_owned(), HeaderOrigin::Automatic);
    match sending {
        Sending::Whole => {}
        Sending::Held if headers.iter().any(|header| header.is(EXPECT)) => {}
        Sending::Held => headers.push(new(EXPECT, "100-continue")),
        Sending::Bare => {
            headers.retain(|header| !is_one_of(&header.name, &FRAMING));
            headers.push(new("Content-Length", "0"));
        }
    }
    headers
}
