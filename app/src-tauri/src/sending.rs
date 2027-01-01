//! Envoyer une requête (docs/06, section 7).
//!
//! Dans l'ordre : la requête que montre l'écran, et tous les refus possibles sans contacter personne ; puis le jeton OAuth 2.0
//! s'il en faut un ; puis l'envoi. Rien n'est tenu pendant qu'un serveur répond : tout ce dont l'envoi dépend est figé avant, et
//! changer d'environnement ou fermer un onglet n'y touche plus.

mod called;
pub mod consent;
mod scripts;
pub mod stage;
pub use called::{Journey, Sort, Told, is_refusal};
use scripts::Scripts;
use stage::{Stage, in_turn, is_alike};

use crate::agreements::{allow_origin, listed, shown_proxy};
use crate::api::*;
use crate::collections::Space;
use crate::documents::find;
use crate::fields::on_field;
use crate::flights::{Ticket, cancelled};
use crate::kept::Kept;
use crate::preview::{address, refuse_lost};
use crate::reading::{Called, Cited, Outgoing, Part, Subject};
use crate::shell::{Shell, hold};
use crate::shown::{self, Sent, masked, redactor};
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::net::{self, Client, Event, session_wanted_late};
use iamapi_core::oauth::Token as Granted;
use iamapi_core::request::Proxy;
use iamapi_core::run::{Prepared, Session};
use iamapi_core::series::Turn;
use iamapi_core::store::RelPath as StorePath;
use iamapi_core::vault::Secret;
use iamapi_core::view;
use std::fs;
use std::mem;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::runtime::Handle;
use tokio::task::spawn_blocking;
use url::Url;

/// Ce que la webview demande d'envoyer.
struct Order {
    doc: DocId,
    cited: Cited,
    confirmed: Vec<Write>,
    insecure: bool,
    allow_missing: bool,
    /// Ce que montrait l'écran : les scripts jouent, ou non.
    scripts: bool,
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

/// Une requête partie, sa réponse pas encore rangée.
pub struct Trip {
    pub ready: Ready,
    scripts: Option<Scripts>,
    /// `travel`.
    done: Done,
    heard: Heard,
    at: SystemTime,
}

/// Une réponse, et ce que la webview peut en voir. Abandonnée, elle efface son corps.
pub struct Arrived {
    pub id: ResponseId,
    pub ready: Ready,
    pub kept: Kept,
    pub shown: Exchange,
    pub told: Told,
    scripts: Option<Scripts>,
}

/// Réponse et durée de l'échange, ou l'erreur et si c'est la requête elle-même, pas sa demande de jeton, qui l'a eue.
type Done = Result<(net::Exchange, Duration), (Error, bool)>;

/// Ce que les événements d'un envoi apprennent. Seule la phase en sort vers la webview.
pub struct Track {
    shell: Arc<Shell>,
    send: SendId,
    started: Instant,
    heard: Mutex<Heard>,
    /// Une requête appelée n'a pas ses phases à l'écran, sauf l'attente du navigateur.
    is_called: bool,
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
        scripts: bool,
        answers: Vec<(String, String)>,
    ) -> Result<Exchange, Failure> {
        let ticket = Arc::new(self.board(send, &doc)?);
        let order = Order {
            doc,
            cited: Cited {
                revision: Some(revision),
                environment: Some(environment),
                answers,
                called: None,
            },
            confirmed,
            insecure,
            allow_missing,
            scripts,
        };
        let shell = Arc::clone(&self);
        let stop = Arc::clone(&ticket);
        let ready = in_background(move || {
            let space = shell.place(&order.doc)?;
            shell.check_send(&space, order, &stop, None)
        });
        let (mut ready, scripts) = ticket.or_stopped(ready).await??;
        ticket.depart()?;
        let at = SystemTime::now();
        let track = Track::new(Arc::clone(&self), ticket.id.clone());
        let done = ticket
            .or_stopped(self.travel(&mut ready, &ticket, &track, None))
            .await?;
        let heard = mem::take(&mut *hold(&track.heard));
        let trip = Trip {
            ready,
            scripts,
            done,
            heard,
            at,
        };
        in_background(move || {
            let Arrived {
                id, kept, shown, ..
            } = self.arrive(trip, &ticket)?;
            match self.keep_response(&id, kept, || ticket.is_stopped()) {
                true => Ok(shown),
                false => Err(cancelled()),
            }
        })
        .await
    }

    /// La requête, une fois joués ses scripts d'avant si l'utilisateur les a permis.
    fn for_send(
        self: &Arc<Self>,
        space: &Arc<Space>,
        order: &mut Order,
        ticket: &Arc<Ticket>,
        journey: Option<Arc<Journey>>,
    ) -> Result<(Outgoing, Option<Scripts>), Failure> {
        let stage = journey.as_ref().and_then(|journey| journey.stage.clone());
        let stage = stage.as_ref();
        let granted = self.granted(space)?;
        if order.scripts != granted.is_some() {
            return Err(Failure::ui("ui.doc_stale"));
        }
        let part = match granted {
            Some(_) => Part::Scripted,
            None => Part::Whole,
        };
        let mut outgoing = self.outgoing_now(space, &order.doc, &order.cited, part)?;
        if outgoing.subject.kind != DocKind::Request {
            return Err(Failure::internal("ce document ne s'envoie pas"));
        }
        if let Some(stage) = stage {
            order
                .confirmed
                .extend(self.still_cited(space, order, part, stage)?);
        }
        let Some(granted) = granted else {
            answer_called(&mut outgoing, order, ticket, stage)?;
            return Ok((outgoing, None));
        };
        in_turn(stage, ticket, || {
            self.agree_changed(space, &outgoing)?;
            self.agree_dotenv_of_scripts(space, &mut outgoing)
        })?;
        // La requête appelée a peut-être des secrets que celle-ci n'a pas : une phrase de passe demandée plus tard ferait tout rejouer.
        let modules = space.root.as_deref().filter(|_| granted.modules);
        if outgoing.context.calls_requests(modules)
            && let Err(refusal) = self.reader(space)
            && refusal.code == Code::SecretsPassphraseRequired.as_str()
        {
            self.owner_to_read(space)?;
        }
        let journey = journey.unwrap_or_else(|| {
            let environment = outgoing.subject.environment.as_ref();
            Arc::new(Journey::new(space.session(environment), None))
        });
        answer_called(&mut outgoing, order, ticket, stage)?;
        let loan = consent::Loan::new(
            self,
            space,
            &outgoing,
            (order, granted.id),
            (ticket, journey),
        )?;
        let scripts = Scripts::before(&mut outgoing, self.lang(), ticket, granted, loan)?;
        // Celles que ses scripts viennent d'y mettre.
        answer_called(&mut outgoing, order, ticket, stage)?;
        Ok((outgoing, scripts))
    }

    /// L'écriture que la question du départ a citée, si ses fichiers la disent encore, à un numéro près : une collection tirée par Git
    /// pendant la série peut l'envoyer ailleurs.
    fn still_cited(
        &self,
        space: &Space,
        order: &Order,
        part: Part,
        stage: &Stage,
    ) -> Result<Option<Write>, Failure> {
        let (Some(cited), Some(called)) = (&stage.cited, &order.cited.called) else {
            return Ok(None);
        };
        let environment = called.environment.clone();
        let own = self.written_write(space, &called.path, environment, &stage.turn, part)?;
        Ok(own.filter(|own| is_alike(own, cited)))
    }

    /// Ce qu'écrit cette requête d'après ses fichiers et sa ligne de données : avant ses scripts, et sans ce que d'autres ont écrit, qui
    /// peut l'envoyer ailleurs.
    pub(crate) fn written_write(
        &self,
        space: &Space,
        path: &StorePath,
        environment: Option<Environment>,
        turn: &Turn,
        part: Part,
    ) -> Result<Option<Write>, Failure> {
        let mut session = Session::default();
        session.begin(turn);
        let cited = Cited {
            called: Some(Called {
                path: path.clone(),
                environment,
                session,
            }),
            ..Cited::default()
        };
        let doc = DocId(uuid::Uuid::new_v4().to_string());
        let outgoing = self.outgoing_now(space, &doc, &cited, part)?;
        Ok(outgoing.own_write(&outgoing.prepared.redactor()))
    }

    /// Un environnement protégé demande de confirmer ce qui s'écrit. L'aperçu ne joue pas les scripts : ce qu'ils ont changé se
    /// confirme ici, tel que cela partira.
    fn agree_writes(
        &self,
        space: &Space,
        order: &Order,
        writes: &[Write],
        subject: &Subject,
        stage: Option<&Stage>,
    ) -> Result<(), Failure> {
        let refused = subject.refuse_unconfirmed(writes, &order.confirmed);
        if refused.is_ok() || !order.scripts && stage.is_none() {
            return refused;
        }
        match self.agree_to_write(space, writes, &order.confirmed, stage)? {
            true => Ok(()),
            false => Err(cancelled()),
        }
    }

    /// Dans une série, `confirmed` est ce que la question du départ citait ; le reste se demande une fois par serveur.
    pub(crate) fn agree_to_write(
        &self,
        space: &Space,
        writes: &[Write],
        confirmed: &[Write],
        stage: Option<&Stage>,
    ) -> Result<bool, Failure> {
        let is_known = |write: &Write| stage.is_some_and(|one| one.series.covers(write, confirmed));
        let new: Vec<_> = writes.iter().filter(|write| !is_known(write)).collect();
        if new.is_empty() {
            return Ok(true);
        }
        let question = match stage {
            Some(_) => "ui.series.write_question",
            None => "ui.scripts.write_question",
        };
        let lines = new.iter();
        let lines = lines.map(|write| format!("{} {}", write.method, write.address));
        let is_agreed = self.agree_in(space, question, &[("write", &listed(lines))])?;
        if let Some(stage) = stage.filter(|_| is_agreed) {
            stage.series.accept(&new);
        }
        Ok(is_agreed)
    }

    /// Tout ce qui refuse un envoi avant le moindre contact (docs/06, section 7, point 2).
    fn check_send(
        self: &Arc<Self>,
        space: &Arc<Space>,
        mut order: Order,
        ticket: &Arc<Ticket>,
        journey: Option<Arc<Journey>>,
    ) -> Result<(Ready, Option<Scripts>), Failure> {
        let stage = journey.as_ref().and_then(|journey| journey.stage.clone());
        let stage = stage.as_ref();
        let (mut outgoing, scripts) = self.for_send(space, &mut order, ticket, journey)?;
        let held = in_turn(stage, ticket, || {
            self.agree_dotenv(space, &mut outgoing)?;
            let held = outgoing.held(space);
            let writes = outgoing.writes(held.as_ref(), &outgoing.prepared.redactor());
            self.agree_writes(space, &order, &writes, &outgoing.subject, stage)?;
            Ok(held)
        })?;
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
        in_turn(stage, ticket, || {
            self.agree_servers(space, &order.doc, &mut outgoing)?;
            self.agree_session(space, &order.doc, &mut outgoing)?;
            self.agree_profile(space, &order.doc, &mut outgoing)
        })?;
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
                space: Arc::clone(space),
                subject,
                prepared,
                held,
                client,
            },
            scripts,
        ))
    }

    async fn travel(
        self: &Arc<Self>,
        ready: &mut Ready,
        ticket: &Arc<Ticket>,
        track: &Track,
        journey: Option<&Journey>,
    ) -> Done {
        let stage = journey.and_then(|journey| journey.stage.as_ref());
        let mut authorized = self.authorize(ready, ticket, track, stage).await;
        if let Err(error) = &authorized
            && self.agree_late(ready, ticket, stage, error).await
        {
            authorized = self.authorize(ready, ticket, track, stage).await;
        }
        authorized.map_err(|error| (error, false))?;
        let left = Instant::now();
        // L'erreur de `Prepared::send` est déjà masquée : elle ne dirait plus quel serveur est en cause.
        let events = |event| track.sending(event);
        let space = Arc::clone(&ready.space);
        let jar = journey.map_or(&space.jar, |journey| journey.jar(&space));
        let request = &ready.prepared.resolved;
        let mut sent = ready.client.send(request, Some(jar), &events).await;
        // Après une redirection, un serveur a déjà exécuté cette requête.
        if let Err(error) = &sent
            && hold(&track.heard).removed.is_empty()
            && self.agree_late(ready, ticket, stage, error).await
        {
            let request = &ready.prepared.resolved;
            sent = ready.client.send(request, Some(jar), &events).await;
        }
        let exchange = sent.map_err(|error| (error, true))?;
        Ok((exchange, left.elapsed()))
    }

    /// Le proxy qu'a choisi un script des réglages demande la session ouverte : l'utilisateur répond, et l'envoi peut reprendre du début.
    pub(crate) async fn agree_late(
        self: &Arc<Self>,
        ready: &mut Ready,
        ticket: &Arc<Ticket>,
        stage: Option<&Stage>,
        error: &Error,
    ) -> bool {
        let Some(origin) = session_wanted_late(error, &ready.prepared.resolved) else {
            return false;
        };
        let (shell, ticket, stage) = (Arc::clone(self), Arc::clone(ticket), stage.cloned());
        let (space, doc, wanted) = (Arc::clone(&ready.space), ready.doc.clone(), origin.clone());
        let agreed = in_background(move || {
            let ask = || shell.agree_origin(&space, &doc, &wanted);
            in_turn(stage.as_ref(), &ticket, ask)
        });
        let is_agreed = agreed.await.is_ok();
        if is_agreed {
            allow_origin(&mut ready.prepared.resolved, origin);
        }
        is_agreed
    }

    /// Pose le jeton OAuth 2.0, si la requête en attend un, et le garde pour les suivantes.
    async fn authorize(
        &self,
        ready: &mut Ready,
        ticket: &Ticket,
        track: &Track,
        stage: Option<&Stage>,
    ) -> CoreResult<()> {
        let Some(grant) = &ready.prepared.resolved.grant else {
            return Ok(());
        };
        // Avant `authorize`, qui vide `grant`.
        let key = ready.subject.token_key(grant);
        let _alone = match stage {
            Some(stage) => {
                let alone = stage.series.authorizing.lock().await;
                // Une autre file vient peut-être de l'obtenir.
                ready.held = hold(&ready.space.tokens).get(&key).cloned();
                Some(alone)
            }
            None => None,
        };
        let held = ready.held.take();
        let open = |url: &Url| self.open_browser(ticket, url);
        let events = |event| track.authorizing(ticket, &event);
        let token = ready
            .prepared
            .authorize(&ready.client, held.as_ref(), &open, &events)
            .await;
        ticket.browsing(None);
        track.authorized();
        if token.is_err() {
            ready.held = held;
        }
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

    /// Une requête sans onglet, celle qu'un script appelle ou celle d'une série : tout ce qu'un envoi contrôle, puis l'envoi. Bloquant.
    pub(crate) fn depart(
        self: &Arc<Self>,
        space: &Arc<Space>,
        called: Called,
        ticket: &Arc<Ticket>,
        journey: &Arc<Journey>,
    ) -> Result<Trip, Failure> {
        let is_known = find(&*self.ready(space)?, called.path.as_str()).is_some();
        let series = journey.stage.as_ref().map(|stage| &stage.series);
        let is_first = || series.is_none_or(|series| !series.is_reread.swap(true, Relaxed));
        if !is_known && is_first() {
            // Peut-être arrivée depuis la dernière lecture de l'arbre.
            self.reread(space);
        }
        let order = Order {
            doc: DocId(uuid::Uuid::new_v4().to_string()),
            cited: Cited {
                called: Some(called),
                ..Cited::default()
            },
            confirmed: Vec::new(),
            insecure: false,
            allow_missing: false,
            scripts: journey.stage.as_ref().is_none_or(|stage| stage.has_scripts),
        };
        let checked = self.check_send(space, order, ticket, Some(Arc::clone(journey)));
        let (mut ready, scripts) = checked?;
        let at = SystemTime::now();
        let track = Track {
            is_called: true,
            ..Track::new(Arc::clone(self), ticket.id.clone())
        };
        let travel = self.travel(&mut ready, ticket, &track, Some(journey));
        let done = Handle::current().block_on(ticket.or_stopped(travel))?;
        let heard = mem::take(&mut *hold(&track.heard));
        Ok(Trip {
            ready,
            scripts,
            done,
            heard,
            at,
        })
    }

    /// « Envoyer une fois sans vérifier » ne vaudra que pour le serveur de cette erreur.
    fn distrust(&self, doc: &DocId, error: &Error) {
        if let Some(server) = shown::distrusted(error) {
            hold(&self.distrusted).insert(doc.clone(), server);
        }
    }

    /// Lit la réponse, joue les scripts d'après, et rend ce que la webview peut en voir. Bloquant.
    pub(crate) fn arrive(&self, trip: Trip, ticket: &Ticket) -> Result<Arrived, Failure> {
        let Trip {
            ready,
            mut scripts,
            done,
            heard,
            at,
        } = trip;
        let mut secrets = ready.prepared.resolved.secrets.clone();
        secrets.extend(heard.cookies);
        let (exchange, total) = done.map_err(|(error, is_own)| {
            if is_own && !ticket.is_called {
                self.distrust(&ready.doc, &error);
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
            page: OnceLock::new(),
        };
        // Imprévisible, jamais réemployé.
        let id = ResponseId(uuid::Uuid::new_v4().to_string());
        let mut shown = ready.shown(&id, &kept, (at, total), heard.removed)?;
        let mut told = Told::default();
        if let Some(scripts) = &mut scripts {
            told = scripts.after(&ready, &kept, total, ticket)?;
            let page = scripts.page(&kept.redactor);
            shown.page = page.is_some_and(|page| kept.page.set(page).is_ok());
        }
        shown.checks = told.checks.iter().map(|(_, check)| check.clone()).collect();
        shown.journal.clone_from(&told.journal);
        Ok(Arrived {
            id,
            ready,
            kept,
            shown,
            told,
            scripts,
        })
    }
}

impl Trip {
    /// Méthode et adresse de la requête, si elle est partie, même sans réponse.
    pub fn sent(&self) -> Option<Write> {
        let Prepared { resolved, .. } = &self.ready.prepared;
        let has_left = !matches!(self.done, Err((_, false)));
        has_left.then(|| Write {
            method: resolved.method.clone(),
            address: address(resolved, &self.ready.prepared.redactor()),
        })
    }
}

impl Ready {
    /// Ce que la webview peut voir de sa réponse, scripts exceptés.
    fn shown(
        &self,
        id: &ResponseId,
        kept: &Kept,
        (at, total): (SystemTime, Duration),
        removed: Vec<Vec<String>>,
    ) -> Result<Exchange, Failure> {
        let sent = Sent {
            exchange: &kept.exchange,
            kind: kept.kind,
            subject: &self.subject,
            at,
            total,
            removed,
        };
        let shown = shown::exchange(id.clone(), sent, &kept.redactor);
        shown.ok_or_else(|| Failure::internal("réponse sans étape"))
    }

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
            is_called: false,
        }
    }

    /// Les étapes de la demande de jeton ne sont pas celles de la requête : elles ne font qu'une phase, après celle où le navigateur
    /// attend l'utilisateur, s'il y en a une.
    pub fn authorizing(&self, ticket: &Ticket, event: &Event) {
        match event {
            Event::Phase(net::Phase::Authorize) => self.enter(Phase::Authorize),
            Event::Phase(_) => {
                ticket.browsing(None);
                self.enter(Phase::Token);
            }
            _ => {}
        }
    }

    /// La demande est finie, même refusée : le navigateur n'attend plus personne.
    fn authorized(&self) {
        // D'un envoi, son échec le dit, et montre l'étape où il s'est arrêté.
        if self.is_called && hold(&self.heard).phase == Some(Phase::Authorize) {
            self.enter(Phase::Token);
        }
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
        let is_hidden = self.is_called && !matches!(phase, Phase::Authorize | Phase::Token);
        if is_hidden || hold(&self.heard).phase.replace(phase) == Some(phase) {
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

/// Valeurs `{{?…}}` d'une requête appelée. Celles de l'envoi, la webview les a demandées avant : l'aperçu les nomme.
fn answer_called(
    outgoing: &mut Outgoing,
    order: &Order,
    ticket: &Ticket,
    stage: Option<&Stage>,
) -> Result<(), Failure> {
    let names: Vec<_> = outgoing.prepared.prompts().map(str::to_owned).collect();
    let Some(called) = order.cited.called.as_ref().filter(|_| !names.is_empty()) else {
        return Ok(());
    };
    let values = match stage {
        Some(stage) => {
            let answers = stage.series.answers(ticket, &called.path, &names);
            Handle::current().block_on(answers)?
        }
        None => Handle::current().block_on(ticket.ask(&called.path, &names))?,
    };
    for (name, value) in names.iter().zip(&values) {
        outgoing.context.define(name, value);
    }
    outgoing.prepare_again()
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
