//! Où les scripts d'un envoi peuvent parler. La question est posée par le système pendant que le script attend, une par serveur, et
//! retenue avec la collection.

use super::{Journey, Order, Outgoing, Ticket, shown_proxy};
use crate::api::*;
use crate::collections::Space;
use crate::flights::cancelled;
use crate::shell::{Shell, hold};
use crate::writes::SAFE;
use iamapi_core::error::{Code, Error, Result as CoreResult};
use iamapi_core::net::Client;
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::run::{Agreed, Call, Consent, Errand, Outside, Played, Reached, Rewrite};
use iamapi_core::vault::Redactor;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::spawn_blocking;
use url::Url;
use uuid::Uuid;

/// Ce que l'application prête aux scripts d'un envoi.
pub struct Loan {
    pub asking: Asking,
    pub client: Arc<Client>,
    pub defaults: Defaults,
}

pub struct Asking {
    pub(super) shell: Arc<Shell>,
    pub space: Arc<Space>,
    doc: DocId,
    /// L'accord de jouer ces scripts.
    granted: Uuid,
    pub(super) ticket: Arc<Ticket>,
    pub(super) journey: Arc<Journey>,
    /// Celui de l'envoi. Une requête appelée joue sous le même, quoi que montre l'écran entre-temps.
    pub(super) environment: Option<Environment>,
    /// Serveurs dont l'utilisateur a accepté de ne pas contrôler le certificat, pour cette requête.
    unchecked: Vec<crate::db::Server>,
    /// Proxys de la collection déjà acceptés. `None` : le proxy n'est pas écrit par elle.
    proxies: Option<Vec<String>>,
    /// Son nom peut être tiré d'un secret.
    redactor: Redactor,
    is_protected: bool,
    /// Une question à la fois, dans toute la série s'il y en a une. Refusée une fois, plus aucune n'est posée : un script en ouvrirait autant qu'il veut.
    turn: Arc<tokio::sync::Mutex<()>>,
    clock: Mutex<Clock>,
}

/// Temps passé à attendre l'utilisateur.
#[derive(Default)]
struct Clock {
    past: Duration,
    since: Option<Instant>,
}

impl Loan {
    pub(super) fn new(
        shell: &Arc<Shell>,
        space: &Arc<Space>,
        outgoing: &Outgoing,
        (order, granted): (&Order, Uuid),
        (ticket, journey): (&Arc<Ticket>, Arc<Journey>),
    ) -> Result<Self, Failure> {
        let subject = &outgoing.subject;
        let environment = subject.environment.as_ref();
        let proxies = outgoing
            .is_collection_proxy
            .then(|| subject.allowed_proxies.clone());
        let series = journey.stage.as_ref().map(|stage| &stage.series);
        let turn = series.map(|series| Arc::clone(&series.turn));
        Ok(Self {
            asking: Asking {
                shell: Arc::clone(shell),
                space: Arc::clone(space),
                doc: order.doc.clone(),
                granted,
                ticket: Arc::clone(ticket),
                journey,
                environment: subject.environment.clone(),
                unchecked: subject.unchecked_servers().to_vec(),
                proxies,
                redactor: outgoing.prepared.redactor(),
                is_protected: environment.is_some_and(|active| active.protected),
                turn: turn.unwrap_or_default(),
                clock: Mutex::default(),
            },
            client: shell.client()?,
            defaults: outgoing.defaults.clone(),
        })
    }

    pub fn outside(&self) -> Outside<'_, Asking> {
        let Asking { journey, space, .. } = &self.asking;
        Outside {
            client: &self.client,
            jar: Some(journey.jar(space)),
            defaults: &self.defaults,
            consent: &self.asking,
            session: &journey.session,
            runs: &journey.runs,
            turn: journey.stage.as_ref().map(|stage| &*stage.turn),
        }
    }
}

/// Question posée pour ce que des scripts envoient eux-mêmes.
const SCRIPT: &str = "ui.scripts.server_question";

impl Consent for Asking {
    async fn agree(&self, call: Call<'_>) -> CoreResult<Agreed> {
        // Attendre la fin de la question d'une autre file, c'est encore attendre l'utilisateur.
        let _turn = self.waiting(self.turn.lock()).await;
        let place = call.servers.first().map_or(&call.address, |one| &one.shown);
        let place = place.clone();
        let refused = || Error::new(Code::ScriptServer, [("server", place.clone())]);
        if self.closed().is_some() {
            return Err(refused());
        }
        if let (Some(known), Proxy::Manual(proxy)) = (&self.proxies, call.proxy) {
            let name = shown_proxy(proxy);
            if !known.contains(&name) {
                let name = self.redactor.redact(&name);
                let failure = Failure::ui("ui.proxy_unconfirmed").with("proxy", name);
                self.refuse(failure);
                return Err(refused());
            }
        }
        if self.is_protected && !SAFE.contains(&call.method) {
            let write = Write {
                method: call.method.to_owned(),
                address: call.address.clone(),
            };
            let stage = self.journey.stage.clone();
            let asked = self.ask(move |shell, space| {
                shell.agree_to_write(space, &[write], &[], stage.as_ref())
            });
            if !asked.await {
                self.refuse(self.journey.declined());
                return Err(refused());
            }
        }
        for Reached { server, shown } in call.servers {
            // Tiré d'un secret, il ne se montre pas : on n'accepte pas ce qu'on ne voit pas.
            let is_seen = server == shown;
            let asked =
                self.ask(move |shell, space| shell.agree_script_server(space, SCRIPT, &server));
            if !is_seen || !asked.await {
                let failure = Failure::ui("ui.scripts.server_refused").with("server", shown);
                self.refuse(failure);
                return Err(refused());
            }
        }
        Ok(Agreed {
            servers: self.space.lock().choices.allowed_script_servers.clone(),
            insecure: self.unchecked_at(&call.address),
        })
    }

    async fn play(&self, errand: Errand) -> Played {
        self.call(errand).await
    }

    async fn rewrite(&self, secret: Rewrite) -> CoreResult<()> {
        // Attendre la fin de la question d'une autre file, c'est encore attendre l'utilisateur.
        let _turn = self.waiting(self.turn.lock()).await;
        let name = secret.name.clone();
        let refused = Error::new(Code::ScriptSecretRefused, [("name", name.clone())]);
        if self.closed().is_some() {
            return Err(refused);
        }
        let own = (self.doc.clone(), self.granted);
        let asked = self
            .asked(move |shell, space| shell.rewrite_secret(space, (&own.0, own.1), secret))
            .await;
        let failure = match asked {
            Ok(true) => return Ok(()),
            Ok(false) => Failure::ui("ui.scripts.secret_refused").with("secret", name),
            // Le coffre n'a pas voulu : c'est lui qui dit pourquoi, et rien ne part sans ce que le script croyait rangé.
            Err(failure) => failure,
        };
        self.refuse(failure);
        Err(refused)
    }

    async fn present(&self, origin: &str) -> bool {
        let _turn = self.waiting(self.turn.lock()).await;
        if self.closed().is_some() {
            return false;
        }
        let (doc, wanted) = (self.doc.clone(), origin.to_owned());
        let asked = move |shell: &Shell, space: &Space| {
            shell.agree_origin(space, &doc, &wanted).map(|()| true)
        };
        let is_agreed = self.ask(asked).await;
        if !is_agreed {
            self.refuse(Failure::ui("ui.session_refused").with("origin", origin));
        }
        is_agreed
    }

    fn waited(&self) -> Duration {
        let clock = hold(&self.clock);
        clock.past + clock.since.map_or(Duration::ZERO, |since| since.elapsed())
    }
}

impl Asking {
    /// Voir [`Journey::refusal`].
    pub fn refusal(&self) -> Option<Failure> {
        hold(&self.journey.refusal).clone()
    }

    /// À lire avant toute question : ce qui a été refusé ici, ou dans une autre file de la série, arrête aussi cette requête.
    pub(super) fn closed(&self) -> Option<Failure> {
        let stage = self.journey.stage.as_ref();
        if stage.is_some_and(|stage| stage.series.refusal().is_some()) {
            // Refusée à une autre file, comme dans `stage::in_turn` : pas encore partie, celle-ci n'aura pas joué.
            hold(&self.journey.refusal).get_or_insert_with(cancelled);
        }
        self.refusal()
    }

    /// Les variables de la collection ont changé.
    pub fn tell(&self) {
        self.shell.tell_agreement(&self.space, false);
    }

    /// Le premier refus est celui qui explique les autres.
    pub(super) fn refuse(&self, failure: Failure) {
        if let Some(stage) = &self.journey.stage {
            stage.series.refuse(&failure);
        }
        hold(&self.journey.refusal).get_or_insert(failure);
    }

    /// Hors de l'exécuteur : la réponse peut tarder. Une erreur vaut un refus.
    async fn ask(
        &self,
        question: impl FnOnce(&Shell, &Space) -> Result<bool, Failure> + Send + 'static,
    ) -> bool {
        matches!(self.asked(question).await, Ok(true))
    }

    async fn asked(
        &self,
        question: impl FnOnce(&Shell, &Space) -> Result<bool, Failure> + Send + 'static,
    ) -> Result<bool, Failure> {
        let (shell, space) = (Arc::clone(&self.shell), Arc::clone(&self.space));
        let answer = spawn_blocking(move || question(&shell, &space));
        let answer = self.waiting(answer).await;
        answer.unwrap_or_else(|_| Err(Failure::ui("ui.cancelled")))
    }

    /// Ce temps-là ne compte pas dans le délai du script.
    async fn waiting<T>(&self, work: impl Future<Output = T>) -> T {
        hold(&self.clock).since = Some(Instant::now());
        let done = work.await;
        let mut clock = hold(&self.clock);
        if let Some(since) = clock.since.take() {
            clock.past += since.elapsed();
        }
        done
    }

    fn unchecked_at(&self, address: &str) -> Option<crate::db::Server> {
        let url = Url::parse(address).ok()?;
        let server = (url.host_str()?.to_owned(), url.port_or_known_default()?);
        self.unchecked.contains(&server).then_some(server)
    }
}
