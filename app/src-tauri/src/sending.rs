//! Envoyer une requête (docs/06, section 7).
//!
//! Dans l'ordre : la requête que montre l'écran, et tous les refus possibles sans contacter personne ; puis le jeton OAuth 2.0
//! s'il en faut un ; puis l'envoi. Rien n'est tenu pendant qu'un serveur répond : tout ce dont l'envoi dépend est figé avant, et
//! changer d'environnement ou fermer un onglet n'y touche plus.

mod scripts;
use scripts::Scripts;

use crate::agreements::shown_proxy;
use crate::api::*;
use crate::collections::Space;
use crate::fields::on_field;
use crate::flights::{Ticket, cancelled};
use crate::kept::Kept;
use crate::preview::refuse_lost;
use crate::reading::{Cited, Outgoing, Part, Subject};
use crate::shell::{Shell, hold};
use crate::shown::{self, Sent, masked, redactor};
use iamapi_core::error::{Error, Result as CoreResult};
use iamapi_core::net::{self, Client, Event};
use iamapi_core::oauth::Token as Granted;
use iamapi_core::request::Proxy;
use iamapi_core::run::Prepared;
use iamapi_core::vault::Secret;
use iamapi_core::view;
use std::fs;
use std::mem;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::task::spawn_blocking;
use url::Url;

/// Ce que la webview demande d'envoyer.
struct Order {
    doc: DocId,
    cited: Cited,
    confirmed: Vec<Write>,
    insecure: bool,
    allow_missing: bool,
}

/// Une requête que plus rien n'empêche de partir.
pub struct Ready {
    pub doc: DocId,
    pub space: Arc<Space>,
    pub subject: Subject,
    pub prepared: Prepared,
    /// Jeton gardé, même expiré : celui d'après lequel les demandes à confirmer ont été dites.
    pub held: Option<Granted>,
    pub client: Arc<Client>,
}

/// Réponse et durée de l'échange, ou l'erreur et si c'est la requête elle-même, pas sa demande de jeton, qui l'a eue.
type Done = Result<(net::Exchange, Duration), (Error, bool)>;

/// Ce que les événements d'un envoi apprennent. Seule la phase en sort vers la webview.
pub struct Track {
    shell: Arc<Shell>,
    send: SendId,
    started: Instant,
    heard: Mutex<Heard>,
}

#[derive(Default)]
struct Heard {
    phase: Option<Phase>,
    /// Envoyés et reçus à chaque étape : un serveur les répète, dans l'adresse où il renvoie par exemple.
    cookies: Vec<Secret>,
    /// En-têtes retirés à chaque redirection.
    removed: Vec<Vec<String>>,
}

impl Shell {
    #[expect(
        clippy::too_many_arguments,
        reason = "signature d'index.ts, un argument par champ"
    )]
    pub async fn request_send(
        self: Arc<Self>,
        doc: DocId,
        revision: u32,
        environment: Option<RelPath>,
        send: SendId,
        confirmed: Vec<Write>,
        insecure: bool,
        allow_missing: bool,
        scripts: Option<String>,
        answers: Vec<(String, String)>,
    ) -> Result<Exchange, Failure> {
        let ticket = Arc::new(self.board(send, &doc)?);
        let order = Order {
            doc,
            cited: Cited {
                revision: Some(revision),
                environment: Some(environment),
                answers,
            },
            confirmed,
            insecure,
            allow_missing,
        };
        let shell = Arc::clone(&self);
        let stop = Arc::clone(&ticket);
        let ready = in_background(move || shell.check_send(order, scripts, &stop));
        let (mut ready, scripts) = ticket.or_stopped(ready).await??;
        ticket.depart()?;
        let at = SystemTime::now();
        let track = Track::new(Arc::clone(&self), ticket.id.clone());
        let done = ticket
            .or_stopped(self.travel(&mut ready, &ticket, &track))
            .await?;
        let heard = mem::take(&mut *hold(&track.heard));
        in_background(move || self.arrive(&ready, &ticket, done, heard, at, scripts)).await
    }

    fn for_send(
        &self,
        space: &Space,
        order: &Order,
        scripts: Option<String>,
        ticket: &Ticket,
    ) -> Result<(Outgoing, Option<Scripts>), Failure> {
        let mut modules = None;
        let part = match scripts.as_deref() {
            None => Part::Whole,
            Some(scope) if space.id.is_some() => {
                let store = self.ready(space)?.store()?.clone();
                let identity = store.id()?;
                let folder = space.root.as_deref().and_then(crate::data::identity);
                let inside = space.lock();
                let expected = space.script_scope(&inside.choices);
                let scope = scope
                    .split_once(':')
                    .filter(|(nonce, _)| uuid::Uuid::parse_str(nonce).is_ok())
                    .map_or(scope, |(_, scope)| scope);
                if scope == format!("modules:{expected}") {
                    modules = space.root.as_deref();
                }
                if (scope != expected && modules.is_none())
                    || identity != inside.choices.uuid
                    || folder != inside.choices.folder
                {
                    return Err(Failure::ui("ui.doc_stale"));
                }
                Part::Scripted
            }
            Some(_) => return Err(Failure::ui("ui.doc_stale")),
        };
        let mut outgoing = self.outgoing_now(space, &order.doc, &order.cited, part)?;
        if outgoing.subject.kind != DocKind::Request {
            return Err(Failure::internal("ce document ne s'envoie pas"));
        }
        let scripts = if let Some(scope) = scripts {
            let (key, restored) = Scripts::restore(space, &mut outgoing, scope);
            let scripts = Scripts::before(&mut outgoing, self.lang(), ticket, modules, key)?;
            if scripts.is_none() && restored {
                outgoing.prepare_again()?;
            }
            scripts
        } else {
            None
        };
        Ok((outgoing, scripts))
    }

    /// Tout ce qui refuse un envoi avant le moindre contact (docs/06, section 7, point 2).
    fn check_send(
        &self,
        order: Order,
        scripts: Option<String>,
        ticket: &Ticket,
    ) -> Result<(Ready, Option<Scripts>), Failure> {
        let space = self.place(&order.doc)?;
        let (mut outgoing, scripts) = self.for_send(&space, &order, scripts, ticket)?;
        self.agree_dotenv(&space, &order.doc, &mut outgoing)?;
        let held = outgoing.held(&space);
        let writes = outgoing.writes(held.as_ref(), &outgoing.prepared.redactor());
        outgoing
            .subject
            .refuse_unconfirmed(&writes, &order.confirmed)?;
        refuse_lost(&outgoing.prepared.resolved.missing)?;
        if order.allow_missing {
            outgoing
                .prepared
                .resolved
                .missing
                .retain(|one| !one.secret && one.name.starts_with('?'));
        }
        let Subject { kind, value, .. } = &outgoing.subject;
        let checked = outgoing.prepared.check();
        checked.map_err(|error| on_field(error.into(), *kind, value))?;
        refuse_proxy(&outgoing)?;
        self.agree_servers(&space, &order.doc, &mut outgoing)?;
        self.agree_session(&space, &order.doc, &mut outgoing)?;
        self.agree_profile(&space, &order.doc, &mut outgoing)?;
        let client = self.client()?;
        // Une seule fois, que l'on s'en serve ou non : ce n'est plus l'erreur que l'on vient de rendre.
        let distrusted = hold(&self.distrusted).remove(&order.doc);
        let Outgoing {
            subject,
            mut prepared,
            ..
        } = outgoing;
        let resolved = &mut prepared.resolved;
        // shortcut: un seul serveur sans contrôle à la fois. Une requête dont le certificat n'est jamais contrôlé, et qui redirige
        // vers un second serveur au mauvais certificat, ne passe pas ; à lever quand `Settings::insecure` sera une liste.
        resolved.settings.insecure = match distrusted.filter(|_| order.insecure) {
            Some(server) => Some(server),
            None => subject.unchecked(&resolved.url),
        };
        Ok((
            Ready {
                doc: order.doc,
                space,
                subject,
                prepared,
                held,
                client,
            },
            scripts,
        ))
    }

    async fn travel(&self, ready: &mut Ready, ticket: &Ticket, track: &Track) -> Done {
        let authorized = self.authorize(ready, ticket, track).await;
        authorized.map_err(|error| (error, false))?;
        let left = Instant::now();
        // L'erreur de `Prepared::send` est déjà masquée : elle ne dirait plus quel serveur est en cause.
        let events = |event| track.sending(event);
        let (request, jar) = (&ready.prepared.resolved, &ready.space.jar);
        let sent = ready.client.send(request, Some(jar), &events).await;
        let exchange = sent.map_err(|error| (error, true))?;
        Ok((exchange, left.elapsed()))
    }

    /// Pose le jeton OAuth 2.0, si la requête en attend un, et le garde pour les suivantes.
    async fn authorize(&self, ready: &mut Ready, ticket: &Ticket, track: &Track) -> CoreResult<()> {
        let Some(grant) = &ready.prepared.resolved.grant else {
            return Ok(());
        };
        // Avant `authorize`, qui vide `grant`.
        let key = ready.subject.token_key(grant);
        let held = ready.held.take();
        let open = |url: &Url| self.open_browser(ticket, url);
        let events = |event| track.authorizing(ticket, &event);
        let token = ready
            .prepared
            .authorize(&ready.client, held.as_ref(), &open, &events)
            .await;
        ticket.browsing(None);
        if let Some(token) = token? {
            hold(&ready.space.tokens).insert(key, token);
        }
        Ok(())
    }

    /// Un navigateur qui ne s'ouvre pas n'arrête pas la demande : l'adresse se copie (`authorization_copy`).
    pub(crate) fn open_browser(&self, ticket: &Ticket, url: &Url) -> CoreResult<()> {
        ticket.browsing(Some(url.as_str()));
        self.host.browse(url.as_str());
        Ok(())
    }

    /// Range la réponse, et rend ce que la webview peut en voir.
    fn arrive(
        &self,
        ready: &Ready,
        ticket: &Ticket,
        done: Done,
        heard: Heard,
        at: SystemTime,
        scripts: Option<Scripts>,
    ) -> Result<Exchange, Failure> {
        let mut secrets = ready.prepared.resolved.secrets.clone();
        secrets.extend(heard.cookies);
        let (exchange, total) = done.map_err(|(error, is_own)| {
            if let Some(server) = shown::distrusted(&error).filter(|_| is_own) {
                hold(&self.distrusted).insert(ready.doc.clone(), server);
            }
            ready.refused(error, mem::take(&mut secrets))
        })?;
        secrets.extend(exchange.cookies());
        let redactor = redactor(secrets);
        let body = &exchange.response.body;
        let kind = view::body_kind(&body.path, body.content_type.as_deref());
        let kind = kind.inspect_err(|_| drop(fs::remove_file(&body.path)))?;
        // Abandonnée ici ou plus bas, elle efface son corps.
        let kept = Kept {
            doc: ready.doc.clone(),
            exchange,
            redactor,
            kind,
        };
        let sent = Sent {
            exchange: &kept.exchange,
            kind,
            subject: &ready.subject,
            at,
            total,
            removed: heard.removed,
        };
        // Imprévisible, jamais réemployé.
        let id = ResponseId(uuid::Uuid::new_v4().to_string());
        let shown = shown::exchange(id.clone(), sent, &kept.redactor);
        let mut shown = shown.ok_or_else(|| Failure::internal("réponse sans étape"))?;
        if let Some(scripts) = scripts {
            (shown.checks, shown.tables) = scripts.after(ready, &kept, total, ticket)?;
        }
        match self.keep_response(&id, kept, || ticket.is_stopped()) {
            true => Ok(shown),
            false => Err(cancelled()),
        }
    }
}

impl Ready {
    /// Échec d'un envoi ou d'une demande de jeton, tel que la webview peut le lire.
    pub fn refused(&self, error: Error, secrets: Vec<Secret>) -> Failure {
        let failure = on_field(error.into(), self.subject.kind, &self.subject.value);
        masked(failure, &redactor(secrets))
    }
}

impl Track {
    pub fn new(shell: Arc<Shell>, send: SendId) -> Self {
        Self {
            shell,
            send,
            started: Instant::now(),
            heard: Mutex::default(),
        }
    }

    /// Les étapes de la demande de jeton ne sont pas celles de la requête : elles ne font qu'une phase. Le premier échange qui suit
    /// l'accord dit que le navigateur n'est plus attendu.
    pub fn authorizing(&self, ticket: &Ticket, event: &Event) {
        if matches!(event, Event::Phase(phase) if *phase != net::Phase::Authorize) {
            ticket.browsing(None);
        }
        self.enter(Phase::Authorize);
    }

    fn sending(&self, event: Event) {
        match event {
            Event::Phase(phase) => self.enter(match phase {
                net::Phase::Authorize => Phase::Authorize,
                net::Phase::Dns => Phase::Dns,
                net::Phase::Connect => Phase::Connect,
                net::Phase::Proxy => Phase::Proxy,
                net::Phase::Tls => Phase::Tls,
                net::Phase::Send => Phase::Send,
                net::Phase::Wait => Phase::Wait,
                net::Phase::Download => Phase::Download,
            }),
            Event::Response { cookies, .. } => hold(&self.heard).cookies.extend(cookies),
            Event::Redirect { removed } => hold(&self.heard).removed.push(removed),
            _ => {}
        }
    }

    fn enter(&self, phase: Phase) {
        if hold(&self.heard).phase.replace(phase) == Some(phase) {
            return;
        }
        self.shell.emit(AppEvent::SendProgress {
            send: self.send.clone(),
            phase,
            at: self.started.elapsed().as_secs_f64() * 1000.0,
        });
    }
}

/// Ce qui attend un disque, le coffre ou l'utilisateur ne retient pas l'exécuteur, où les autres envois avancent.
pub async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let done = spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(Failure::internal("envoi interrompu")))
}

/// Un proxy écrit par la collection reçoit les en-têtes en clair d'une requête `http` : un `git pull` suffirait pour y envoyer les
/// secrets.
pub fn refuse_proxy(outgoing: &Outgoing) -> Result<(), Failure> {
    let Proxy::Manual(proxy) = &outgoing.prepared.resolved.proxy else {
        return Ok(());
    };
    let name = shown_proxy(proxy);
    if !outgoing.is_collection_proxy || outgoing.subject.allowed_proxies.contains(&name) {
        return Ok(());
    }
    let shown = outgoing.prepared.redactor().redact(&name).into_owned();
    Err(Failure::ui("ui.proxy_unconfirmed").with("proxy", shown))
}
