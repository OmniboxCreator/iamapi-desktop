//! Poser une question à un script de configuration du proxy (PAC), côté application. L'enfant, ses limites et ses messages sont ceux des
//! autres scripts ; il ne sert qu'à celui-ci, dont `net` a la charge.

use super::parent::answer;
use super::parent::{Process, Runner, gone, tell};
use super::report::protocol;
use super::wire::{FromChild, Numbered, Question, Reply, Thrown, ThrownKind, ToChild};
use crate::error::{Code, Error, Result};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Pour une réponse, noms compris.
pub(crate) const PATIENCE: Duration = Duration::from_secs(5);
/// Pour un nom : au-delà, il compte comme inconnu, et le script répond quand même. Un DNS d'entreprise qui ignore les noms d'Internet peut
/// se taire bien plus longtemps, alors que le script ne demandait qu'à savoir si ce nom est à lui.
const LOOKUP: Duration = Duration::from_secs(2);
/// Longueur d'une réponse, en octets : trois fois plus que les seize proxys que `net` en retient.
pub(super) const MAX_ANSWER: usize = 16 << 10;
/// Longueur d'un nom. Le DNS n'en connaît pas de plus long.
pub(super) const MAX_NAME: usize = 253;
/// Noms différents demandés pour une réponse : chacun reste en mémoire jusqu'à elle.
pub(super) const MAX_NAMES: usize = 256;

pub(crate) struct Chooser {
    runner: Runner,
    /// Celui que l'enfant garde chargé.
    loaded: Option<Arc<str>>,
}

/// Ce que reçoit `FindProxyForURL`, et les adresses de ce poste.
pub(crate) struct Visit<'a> {
    pub url: &'a str,
    pub host: &'a str,
    pub own: &'a [IpAddr],
}

impl Chooser {
    pub fn new() -> Result<Self> {
        Ok(Self::with(Runner::new()?))
    }

    pub fn with_program(program: PathBuf) -> Self {
        Self::with(Runner::with_program(program))
    }

    fn with(runner: Runner) -> Self {
        let loaded = None;
        Self { runner, loaded }
    }

    /// Texte rendu par le script, vide s'il n'a pas d'avis. `lookup` : adresses d'un nom, aucune s'il est inconnu.
    ///
    /// Comme dans un navigateur, une erreur du script le laisse chargé pour la question suivante. L'enfant est tué quand il est abandonné,
    /// trop lent, à court de mémoire ou de noms : le suivant repart de rien.
    pub async fn choose<L, F>(
        &mut self,
        script: &Arc<str>,
        visit: &Visit<'_>,
        lookup: L,
    ) -> Result<String>
    where
        L: Fn(String) -> F,
        F: Future<Output = Vec<IpAddr>>,
    {
        let (mut process, is_new) = self.runner.take()?;
        let loaded = self.loaded.take().filter(|_| !is_new);
        let is_loaded = loaded.is_some_and(|loaded| Arc::ptr_eq(&loaded, script));
        let question = Question {
            script: (!is_loaded).then(|| script.to_string()),
            url: visit.url.to_owned(),
            host: visit.host.to_owned(),
            own: visit.own.to_vec(),
        };
        let run = self.runner.next();
        let asked = tokio::time::timeout(PATIENCE, ask(&mut process, run, question, lookup));
        let (answer, is_loaded) = asked.await.unwrap_or_else(|_| {
            let seconds = ("seconds", PATIENCE.as_secs().to_string());
            Err(Error::new(Code::NetProxyScriptTimeout, [seconds]))
        })?;
        // `null` : ce que lève un moteur qui n'a plus de quoi créer une erreur.
        let is_worn =
            |thrown: &Thrown| matches!(thrown.kind, ThrownKind::Memory | ThrownKind::Null);
        if !answer.as_ref().is_err_and(is_worn) {
            self.runner.keep(process);
            self.loaded = is_loaded.then(|| Arc::clone(script));
        }
        answer.map_err(|thrown| failed(said(&thrown)))
    }
}

/// Réponse du script, et s'il reste chargé. Une erreur d'ici condamne l'enfant.
pub(super) async fn ask<L, F>(
    process: &mut Process,
    run: u32,
    question: Question,
    lookup: L,
) -> Result<(std::result::Result<String, Thrown>, bool)>
where
    L: Fn(String) -> F,
    F: Future<Output = Vec<IpAddr>>,
{
    let link = &mut process.link;
    tell(&mut link.input, run, &ToChild::Choose(Box::new(question))).await?;
    // Un script demande volontiers dix fois le même nom.
    let mut known = HashMap::new();
    loop {
        let message = link
            .output
            .next()
            .await
            .map_err(|cause| failed(gone(cause)))?;
        let Numbered { run: from, message } = message;
        match message {
            _ if from != run => return Err(failed(protocol())),
            FromChild::Lookup { id, name } if name.len() <= MAX_NAME => {
                if !known.contains_key(&name) {
                    if known.len() == MAX_NAMES {
                        return Err(failed("trop de noms demandés"));
                    }
                    let found = tokio::time::timeout(LOOKUP, lookup(name.clone())).await;
                    known.insert(name.clone(), found.unwrap_or_default());
                }
                let reply = Reply::Addresses(known.get(&name).cloned().unwrap_or_default());
                tell(&mut link.input, run, &answer(id, reply)).await?;
            }
            FromChild::Chosen { answer, is_loaded }
                if answer.as_ref().map_or(0, String::len) <= MAX_ANSWER =>
            {
                return Ok((answer, is_loaded));
            }
            _ => return Err(failed(protocol())),
        }
    }
}

fn failed(cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error {
    Error::new(Code::NetProxyScriptFailed, []).caused_by(cause)
}

fn said(thrown: &Thrown) -> String {
    match thrown.kind {
        ThrownKind::Exception => format!("{} {}\n{}", thrown.name, thrown.message, thrown.stack),
        kind => format!("{kind:?}"),
    }
}
