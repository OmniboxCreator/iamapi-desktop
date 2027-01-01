//! Où les scripts d'une collection peuvent parler : aux seuls serveurs de `--allow-host`. La commande ne pose pas de question, elle
//! refuse et dit quoi écrire. Et les requêtes que ces scripts appellent (`bru.runRequest`), jouées comme celle de la ligne de commande.

use crate::args::Options;
use crate::command::{advice, check_proxy, depart, send};
use crate::console::Console;
use crate::exit;
use crate::files::{Files, Reopening};
use crate::script::{journal, reason, trace};
use iamapi_core::cookies::Jar;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::external::Reader;
use iamapi_core::net::{Client, covers};
use iamapi_core::oauth::Token;
use iamapi_core::request::Defaults;
use iamapi_core::run::{
    Agreed, Call, Consent, Errand, Hooks, Ignored, Outside, Played, Reached, Rewrite, Runs, Session,
};
use iamapi_core::script::Outcome;
use iamapi_core::series::{Check, Turn};
use iamapi_core::store::RelPath;
use std::collections::{BTreeSet, HashMap};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// Ce qui vaut pour toute la commande : une requête, ou une série et ses files.
pub struct Run<'a> {
    pub options: &'a Options,
    pub client: &'a Client,
    pub defaults: &'a Defaults,
    pub manifest: String,
    pub reopening: Reopening,
    /// Ce que des coffres externes viennent de rendre.
    pub reader: Reader,
    /// Jetons OAuth 2.0 et réponses aux `{{?nom}}`. Chaque verrou se garde pendant la demande : deux files ne demandent pas deux fois.
    pub tokens: tokio::sync::Mutex<HashMap<[u8; 32], Token>>,
    pub answers: tokio::sync::Mutex<HashMap<String, String>>,
    /// Ce qu'une série laisse de côté faute d'option, à dire une fois, dans son bilan.
    pub ignored: Mutex<BTreeSet<Ignored>>,
}

impl<'a> Run<'a> {
    pub fn new(
        options: &'a Options,
        files: &Files,
        client: &'a Client,
        defaults: &'a Defaults,
    ) -> Self {
        Self {
            options,
            client,
            defaults,
            manifest: files.manifest.display().to_string(),
            reopening: files.reopening(),
            reader: Reader::default(),
            tokens: Default::default(),
            answers: Default::default(),
            ignored: Mutex::default(),
        }
    }
}

/// Une requête, et celles que ses scripts appellent.
pub struct Allowed<'a> {
    pub run: &'a Run<'a>,
    pub console: &'a Console,
    jar: &'a Jar,
    /// `None` : hors d'une série, où tout se dit au fur et à mesure.
    pub turn: Option<&'a Turn>,
    /// Ce qu'une série dira de cette requête.
    pub noted: Mutex<Noted>,
    /// Un secret n'a pas de valeur.
    pub lacks_secret: AtomicBool,
    refused: Mutex<BTreeSet<String>>,
    /// Secrets que des scripts n'ont pas eu le droit de changer.
    unwritten: Mutex<BTreeSet<String>>,
    /// Un accord a manqué, ici ou dans une requête appelée : plus rien ne part, même si le script l'a tu.
    refusal: OnceLock<Error>,
    /// Un de ces refus, tant que rien ne l'a dit.
    hushed: Mutex<Option<Error>>,
    /// Un test ou un script d'une requête appelée a échoué : l'envoi échouera, mais le script qui l'a appelée décide de la suite.
    has_failed: AtomicBool,
    is_full: AtomicBool,
}

#[derive(Default)]
pub struct Noted {
    pub checks: Vec<Check>,
    /// Pourquoi elle a échoué, ses tests exceptés.
    pub errors: Vec<String>,
}

pub fn hold<T>(one: &Mutex<T>) -> MutexGuard<'_, T> {
    one.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Consent for Allowed<'_> {
    async fn agree(&self, call: Call<'_>) -> Result<Agreed> {
        let proxy = check_proxy(call.proxy, self);
        proxy.inspect_err(|error| self.refuse(error.clone()))?;
        let servers = self.run.options.allowed_hosts.clone();
        let is_known = |one: &Reached| servers.iter().any(|known| covers(known, &one.server));
        if let Some(Reached { shown, .. }) = call.servers.into_iter().find(|one| !is_known(one)) {
            hold(&self.refused).insert(shown.clone());
            let refused = Error::new(Code::ScriptServer, [("server", shown)]);
            self.refuse(refused.clone());
            return Err(refused);
        }
        self.check()?;
        Ok(Agreed {
            servers,
            insecure: None,
        })
    }

    async fn play(&self, errand: Errand) -> Played {
        self.called(errand).await
    }

    async fn rewrite(&self, secret: Rewrite) -> Result<()> {
        self.check()?;
        if !self.run.options.secret_writes.contains(&secret.name) {
            let refused = Error::new(Code::ScriptSecretRefused, [("name", secret.name.clone())]);
            hold(&self.unwritten).insert(secret.name);
            self.refuse(refused.clone());
            return Err(refused);
        }
        let trusted = &self.run.options.allowed_hosts;
        // Le script croirait rangé ce qui ne l'est pas : rien ne part.
        let written = self.run.reopening.rewrite(secret, trusted);
        written.inspect_err(|error| self.refuse(error.clone()))
    }
}

impl<'a> Allowed<'a> {
    pub fn new(
        run: &'a Run<'a>,
        console: &'a Console,
        jar: &'a Jar,
        turn: Option<&'a Turn>,
    ) -> Self {
        Self {
            run,
            console,
            jar,
            turn,
            noted: Mutex::default(),
            lacks_secret: AtomicBool::default(),
            refused: Mutex::default(),
            unwritten: Mutex::default(),
            refusal: OnceLock::new(),
            hushed: Mutex::default(),
            has_failed: AtomicBool::default(),
            is_full: AtomicBool::default(),
        }
    }

    pub fn outside<'o>(&'o self, session: &'o Mutex<Session>, runs: &'o Runs) -> Outside<'o, Self> {
        Outside {
            client: self.run.client,
            jar: Some(self.jar),
            defaults: self.run.defaults,
            consent: self,
            session,
            runs,
            turn: self.turn,
        }
    }

    /// Ce qu'un script vient de donner.
    pub fn note(&self, outcome: &Outcome) {
        if self.turn.is_none() {
            return trace(outcome, self.console);
        }
        journal(outcome, self.console);
        let place = self.console.place();
        let mut noted = hold(&self.noted);
        noted.checks.extend(outcome.tests.iter().map(|test| {
            let failure = test.failure.as_ref();
            Check {
                name: format!("{place}{}", test.name),
                failure: failure.map(|failure| reason(failure, self.console)),
            }
        }));
        let failures = outcome.rejections.iter().chain(&outcome.failure);
        let failures = failures.map(|failure| format!("{place}{}", reason(failure, self.console)));
        noted.errors.extend(failures);
    }

    /// Dit pourquoi elle échoue, ou quoi faire pour que non : aussitôt, ou sous sa ligne et dans le bilan de la série.
    pub fn blame(&self, error: &Error) {
        match self.turn {
            None => self.console.tell(error),
            Some(_) => {
                let text = self.console.place() + &self.console.text(error);
                hold(&self.noted).errors.push(text);
            }
        }
    }

    /// Sur le tas : elle peut en appeler d'autres.
    fn called(&self, errand: Errand) -> Pin<Box<dyn Future<Output = Played> + Send + '_>> {
        Box::pin(async move {
            let Errand {
                file,
                session,
                runs,
            } = errand;
            let name = file.as_str();
            let _under = self
                .console
                .under(name.strip_suffix(".yml").unwrap_or(name));
            let session = Mutex::new(session);
            let done = self.play_called(&file, &session, &runs).await;
            let answer = match done {
                Ok(played) => return played,
                Err(error) if error.code == Code::ScriptSkipped => Ok(None),
                Err(error) => {
                    if is_refusal(error.code) {
                        self.refuse(error.clone());
                    }
                    if let Some(advice) = advice(&error) {
                        self.blame(&advice);
                    }
                    Err(self.console.masked(&self.console.text(&error)))
                }
            };
            Played {
                answer,
                session: session.into_inner().unwrap_or_else(PoisonError::into_inner),
                secrets: Vec::new(),
            }
        })
    }

    async fn play_called(
        &self,
        file: &RelPath,
        session: &Mutex<Session>,
        runs: &Runs,
    ) -> Result<Played> {
        self.check()?;
        let mut files = self.run.reopening.open(file)?;
        let outside = self.outside(session, runs);
        let Some((mut prepared, mut hooks)) = depart(&mut files, &outside).await? else {
            self.has_failed.store(true, Ordering::Relaxed);
            return Err(Error::new(Code::ScriptCalledStopped, []));
        };
        let sent = send(&mut prepared, hooks.as_mut(), &outside).await?;
        if !sent.passed {
            self.has_failed.store(true, Ordering::Relaxed);
        }
        let exchange = sent.exchange;
        let received = (&prepared.resolved, &exchange);
        let session = hold(session).clone();
        let played = Played::received(received, hooks.as_ref(), session, self.console.lang());
        // Plus personne ne le lira ; le dossier entier part à la fin.
        let _ = std::fs::remove_file(&exchange.response.body.path);
        Ok(played)
    }

    fn check(&self) -> Result<()> {
        match self.refusal() {
            Some(_) => Err(Error::new(Code::ScriptRefused, [])),
            None => Ok(()),
        }
    }

    /// Dans une série, la requête suivante partirait sans ce que les scripts de celle-ci voulaient lui laisser : c'est un échec, dit une fois,
    /// même si elle est sautée.
    pub fn check_room(&self, hooks: &Hooks) {
        if self.turn.is_some() && hooks.is_full() && !self.is_full.swap(true, Ordering::Relaxed) {
            self.blame(&Error::new(Code::ScriptSession, []));
            self.has_failed.store(true, Ordering::Relaxed);
        }
    }

    /// Le premier accord qui a manqué.
    pub fn refusal(&self) -> Option<&Error> {
        self.refusal.get()
    }

    /// Ce que les requêtes appelées ont donné suffit à faire échouer l'envoi.
    pub fn is_lost(&self) -> bool {
        self.has_failed.load(Ordering::Relaxed) || self.refusal().is_some()
    }

    /// Code de sortie que vaut son échec.
    pub fn failure(&self) -> u8 {
        let refusal = self.refusal().map(|error| exit::of(error.code));
        match refusal {
            Some(exit::STOPPED) => exit::STOPPED,
            Some(_) => exit::REFUSED,
            None if self.lacks_secret.load(Ordering::Relaxed) => exit::REFUSED,
            None => exit::FAILED,
        }
    }

    pub fn refuse(&self, error: Error) {
        hold(&self.hushed).get_or_insert_with(|| error.clone());
        self.refusal.get_or_init(|| error);
    }

    /// À la fin des scripts : pourquoi rien ne partira, si le script l'a tu (`is_said` : il a échoué, et l'erreur s'est lue), et quoi écrire
    /// pour accepter ce qui vient d'être refusé. Vrai : rien ne l'a été.
    pub fn tell(&self, is_said: bool) -> bool {
        let hushed = hold(&self.hushed).take();
        if let Some(error) = hushed.filter(|_| !is_said) {
            self.blame(&error);
        }
        let refused = std::mem::take(&mut *hold(&self.refused));
        for server in refused {
            self.blame(&Error::new(Code::CliHost, [("server", server)]));
        }
        for name in std::mem::take(&mut *hold(&self.unwritten)) {
            self.blame(&Error::new(Code::CliSecretWrite, [("name", name)]));
        }
        self.check().is_ok()
    }
}

/// L'utilisateur n'a pas donné cet accord, ou a renoncé.
pub fn is_refusal(code: Code) -> bool {
    matches!(
        code,
        Code::CliCancelled
            | Code::CliNoTerminal
            | Code::CliServer
            | Code::CliScriptServer
            | Code::CliTokenServer
            | Code::CliProxy
            | Code::CliProxySecret
            | Code::LoginSessionUnconfirmed
            | Code::SignaturesAwsUnconfirmed
            | Code::NetRedirectSecret
            | Code::SecretsCopy
            | Code::ScriptSecretRefused
    )
}
