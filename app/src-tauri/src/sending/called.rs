//! `bru.runRequest` : une requête que des scripts appellent, jouée comme si l'utilisateur l'envoyait, avec les mêmes accords. Elle n'ouvre
//! pas d'onglet et ne va pas dans « Derniers envois » : ses tests et son journal vont avec ceux de l'envoi.

use super::consent::Asking;
use super::*;
use crate::reading::Called;
use iamapi_core::i18n;
use iamapi_core::run::{Errand, Hooks, Played, Runs, Session};

/// Ce qu'un envoi partage avec les requêtes que ses scripts appellent.
pub struct Journey {
    pub session: Mutex<Session>,
    pub runs: Runs,
    /// Résultats de ces requêtes, pas encore rangés avec les siens.
    pub told: Mutex<Told>,
    /// Ce que l'utilisateur a refusé, dans l'une ou l'autre : tout l'envoi s'arrête là, même si le script l'a tu.
    pub refusal: Arc<Mutex<Option<Failure>>>,
}

pub type Told = (Vec<Check>, Vec<ConsoleLine>);

impl Journey {
    pub fn new(session: Session) -> Self {
        Self {
            session: Mutex::new(session),
            runs: Runs::default(),
            told: Mutex::default(),
            refusal: Arc::default(),
        }
    }

    /// Ajoute les résultats de la requête `name`.
    fn tell(&self, name: &str, (mut checks, mut journal): Told) {
        for check in &mut checks {
            check.name = format!("{name} › {}", check.name);
        }
        for line in &mut journal {
            // Un tableau reste lisible par la webview.
            if line.level != ConsoleLevel::Table {
                line.text = format!("{name} › {}", line.text);
            }
        }
        let mut told = hold(&self.told);
        told.0.append(&mut checks);
        told.1.append(&mut journal);
    }
}

/// Ce que l'utilisateur, ou son poste, n'a pas accordé : l'envoi du script appelant s'arrête aussi, même s'il tait l'erreur.
const REFUSALS: [&str; 7] = [
    "ui.cancelled",
    "ui.proxy_unconfirmed",
    "ui.server_refused",
    "ui.session_refused",
    "ui.profile_refused",
    "ui.scripts.server_refused",
    "ui.doc_stale",
];
const CORE_REFUSALS: [Code; 5] = [
    Code::SecretsPassphraseRequired,
    Code::SecretsCopy,
    Code::LoginSessionUnconfirmed,
    Code::SignaturesAwsUnconfirmed,
    Code::NetRedirectSecret,
];

impl Asking {
    /// Le future abandonné, la requête s'arrête au prochain pas.
    pub(super) async fn call(&self, errand: Errand) -> Played {
        let name = errand.file.as_str();
        let name = name.strip_suffix(".yml").unwrap_or(name).to_owned();
        let journey = Arc::new(Journey {
            session: Mutex::new(errand.session),
            runs: errand.runs,
            told: Mutex::default(),
            refusal: Arc::clone(&self.journey.refusal),
        });
        let (ticket, _leash) = self.ticket.called();
        let called = Called {
            path: errand.file,
            environment: self.environment.clone(),
            session: hold(&journey.session).clone(),
        };
        let work = {
            let (shell, space) = (Arc::clone(&self.shell), Arc::clone(&self.space));
            let journey = Arc::clone(&journey);
            move || shell.play_called(&space, called, &Arc::new(ticket), &journey)
        };
        // Refusé une fois, plus rien ne part, même une requête qui n'a rien à demander.
        let done = match self.refusal() {
            Some(refusal) => Err(refusal),
            None => in_background(work).await,
        };
        self.journey
            .tell(&name, mem::take(&mut *hold(&journey.told)));
        let answer = match done {
            Ok(played) => return played,
            Err(failure) if failure.code == Code::ScriptSkipped.as_str() => Ok(None),
            Err(failure) => {
                let text = i18n::text(self.shell.lang(), &failure.code, &failure.params);
                let text = text.unwrap_or_else(|| failure.code.clone());
                let code = &*failure.code;
                if REFUSALS.contains(&code) || CORE_REFUSALS.iter().any(|one| one.as_str() == code)
                {
                    self.refuse(failure);
                }
                Err(text)
            }
        };
        Played {
            answer,
            session: hold(&journey.session).clone(),
            secrets: Vec::new(),
        }
    }
}

impl Shell {
    fn play_called(
        self: &Arc<Self>,
        space: &Arc<Space>,
        called: Called,
        ticket: &Arc<Ticket>,
        journey: &Arc<Journey>,
    ) -> Result<Played, Failure> {
        let is_known = find(&*self.ready(space)?, called.path.as_str()).is_some();
        if !is_known {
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
            scripts: true,
        };
        let checked = self.check_send(space, order, ticket, Some(Arc::clone(journey)));
        let (mut ready, scripts) = checked?;
        let track = Track {
            is_called: true,
            ..Track::new(Arc::clone(self), ticket.id.clone())
        };
        let travel = ticket.or_stopped(self.travel(&mut ready, ticket, &track));
        let done = Handle::current().block_on(travel)?;
        let heard = mem::take(&mut *hold(&track.heard));
        let mut secrets = ready.prepared.resolved.secrets.clone();
        secrets.extend(heard.cookies);
        let (exchange, total) =
            done.map_err(|(error, _)| ready.refused(error, mem::take(&mut secrets)))?;
        secrets.extend(exchange.cookies());
        // Abandonnée, ici ou plus bas, elle efface son corps.
        let kept = Kept {
            doc: ready.doc.clone(),
            exchange,
            redactor: redactor(secrets),
            kind: view::BodyKind::Text,
            page: OnceLock::new(),
        };
        let mut hooks: Option<Hooks> = None;
        if let Some(mut scripts) = scripts {
            *hold(&journey.told) = scripts.after(&ready, &kept, total, ticket)?;
            hooks = Some(scripts.into_hooks());
        }
        let received = (&ready.prepared.resolved, &kept.exchange);
        let session = hold(&journey.session).clone();
        Ok(Played::received(
            received,
            hooks.as_ref(),
            session,
            self.lang(),
        ))
    }
}
