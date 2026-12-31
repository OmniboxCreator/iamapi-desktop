//! Où les scripts d'une collection peuvent parler : aux seuls serveurs de `--allow-host`. La commande ne pose pas de question, elle
//! refuse et dit quoi écrire. Et les requêtes que ces scripts appellent (`bru.runRequest`), jouées comme celle de la ligne de commande.

use crate::args::Options;
use crate::command::{advise, check_proxy, leave, load, open_for_scripts, send};
use crate::console::Console;
use crate::files::Reopening;
use iamapi_core::cookies::Jar;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::net::{Client, covers};
use iamapi_core::request::Defaults;
use iamapi_core::run::{
    Agreed, Call, Consent, Errand, Outside, Played, Reached, Rewrite, Runs, Session,
};
use iamapi_core::store::RelPath;
use std::collections::BTreeSet;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub struct Allowed<'a> {
    pub options: &'a Options,
    pub manifest: &'a str,
    pub console: &'a Console,
    pub client: &'a Client,
    pub jar: &'a Jar,
    pub defaults: &'a Defaults,
    pub reopening: Reopening,
    pub refused: Mutex<BTreeSet<String>>,
    /// Secrets que des scripts n'ont pas eu le droit de changer.
    pub unwritten: Mutex<BTreeSet<String>>,
    /// Un accord a manqué, ici ou dans une requête appelée : plus rien ne part, même si le script l'a tu.
    pub is_refused: AtomicBool,
    /// Le premier de ces refus, tant que rien ne l'a dit.
    pub hushed: Mutex<Option<Error>>,
    /// Un test ou un script d'une requête appelée a échoué : la commande échouera, mais le script qui l'a appelée décide de la suite.
    pub has_failed: AtomicBool,
}

fn hold<T>(one: &Mutex<T>) -> MutexGuard<'_, T> {
    one.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Consent for Allowed<'_> {
    async fn agree(&self, call: Call<'_>) -> Result<Agreed> {
        let proxy = check_proxy(call.proxy, self.options, self.manifest, self.console);
        proxy.inspect_err(|error| self.refuse(error.clone()))?;
        let servers = self.options.allowed_hosts.clone();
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
        if !self.options.secret_writes.contains(&secret.name) {
            let refused = Error::new(Code::ScriptSecretRefused, [("name", secret.name.clone())]);
            hold(&self.unwritten).insert(secret.name);
            self.refuse(refused.clone());
            return Err(refused);
        }
        let trusted = &self.options.allowed_hosts;
        // Le script croirait rangé ce qui ne l'est pas : rien ne part.
        let written = self.reopening.rewrite(secret, trusted);
        written.inspect_err(|error| self.refuse(error.clone()))
    }
}

impl Allowed<'_> {
    pub fn outside<'o>(&'o self, session: &'o Mutex<Session>, runs: &'o Runs) -> Outside<'o, Self> {
        Outside {
            client: self.client,
            jar: Some(self.jar),
            defaults: self.defaults,
            consent: self,
            session,
            runs,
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
                    advise(&error, self.console);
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
        let mut files = self.reopening.open(file)?;
        let mut context = load(self.options, &files)?;
        open_for_scripts(&mut context, &mut files, self.options, self.console)?;
        context.resume(&hold(session));
        let outside = self.outside(session, runs);
        let left = leave(&mut context, self.options, &mut files, &outside).await?;
        let Some((mut prepared, mut hooks)) = left else {
            self.has_failed.store(true, Ordering::Relaxed);
            return Err(Error::new(Code::ScriptCalledStopped, []));
        };
        let sent = send(&mut prepared, self.options, hooks.as_mut(), &outside).await;
        let (exchange, passed) = sent?;
        if !passed {
            self.has_failed.store(true, Ordering::Relaxed);
        }
        let received = (&prepared.resolved, &exchange);
        let session = hold(session).clone();
        let played = Played::received(received, hooks.as_ref(), session, self.console.lang());
        // Plus personne ne le lira ; le dossier entier part à la fin.
        let _ = std::fs::remove_file(&exchange.response.body.path);
        Ok(played)
    }

    fn check(&self) -> Result<()> {
        match self.is_refused.load(Ordering::Relaxed) {
            true => Err(Error::new(Code::ScriptRefused, [])),
            false => Ok(()),
        }
    }

    /// Ce que les requêtes appelées ont donné suffit à faire échouer la commande.
    pub fn is_lost(&self) -> bool {
        self.has_failed.load(Ordering::Relaxed) || self.check().is_err()
    }

    fn refuse(&self, error: Error) {
        hold(&self.hushed).get_or_insert(error);
        self.is_refused.store(true, Ordering::Relaxed);
    }

    /// À la fin des scripts : pourquoi rien ne partira, si le script l'a tu (`is_said` : il a échoué, et l'erreur s'est lue), et quoi écrire
    /// pour accepter ce qui vient d'être refusé. Vrai : rien ne l'a été.
    pub fn tell(&self, is_said: bool) -> bool {
        let hushed = hold(&self.hushed).take();
        if let Some(error) = hushed.filter(|_| !is_said) {
            self.console.tell(&error);
        }
        let refused = std::mem::take(&mut *hold(&self.refused));
        for server in refused {
            self.console
                .tell(&Error::new(Code::CliHost, [("server", server)]));
        }
        for name in std::mem::take(&mut *hold(&self.unwritten)) {
            self.console
                .tell(&Error::new(Code::CliSecretWrite, [("name", name)]));
        }
        self.check().is_ok()
    }
}

/// L'utilisateur n'a pas donné cet accord, ou a renoncé.
fn is_refusal(code: Code) -> bool {
    matches!(
        code,
        Code::CliCancelled
            | Code::CliNoTerminal
            | Code::CliServer
            | Code::CliScriptServer
            | Code::CliProxy
            | Code::CliProxySecret
            | Code::LoginSessionUnconfirmed
            | Code::SignaturesAwsUnconfirmed
            | Code::NetRedirectSecret
            | Code::SecretsCopy
            | Code::ScriptSecretRefused
    )
}
