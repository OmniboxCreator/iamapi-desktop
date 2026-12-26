//! Phases, durées et événements d'un envoi.

use super::login::LoginUsed;
use super::message::is_sensitive;
use super::proxy::ProxySource;
use super::tls::TlsInfo;
use crate::error::{Code, Error, Result};
use crate::request::Header;
use crate::vault::Secret;
use std::net::SocketAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Jeton OAuth 2.0 : le navigateur attend l'accord de l'utilisateur.
    Authorize,
    Dns,
    Connect,
    /// Négociation avec le proxy, TLS compris s'il est joint en HTTPS. Avant elle, le temps qu'un script le choisisse.
    Proxy,
    Tls,
    Send,
    Wait,
    Download,
}

/// `None` : phase qui n'a pas eu lieu (adresse IP littérale ou `localhost`, pas de proxy, pas de TLS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    pub dns: Option<Duration>,
    pub connect: Duration,
    pub proxy: Option<Duration>,
    pub tls: Option<Duration>,
    /// Jusqu'au dernier octet remis au système. En HTTP/2, jusqu'à la fin du corps remis à la
    /// bibliothèque, qui peut en garder 1 Mio à écrire.
    pub send: Duration,
    /// Jusqu'au premier octet de la réponse, ou à sa tête complète en HTTP/2. Une réponse provisoire
    /// (100, 103) ne compte pas.
    pub wait: Duration,
    /// Nul pour une redirection suivie : son corps n'est pas lu.
    pub download: Duration,
}

/// Ce qui se passe, au fil de l'eau. Une étape redirigée repasse par les mêmes événements.
///
/// Une valeur d'en-tête absente (`None`) est masquée. Les autres peuvent encore citer un secret que
/// le serveur renvoie : l'appelant passe le tout au masquage avant de l'afficher ou de le garder, avec les `cookies`
/// annoncés jusque-là.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Phase(Phase),
    /// Adresse sans réponse ou qui refuse ; les autres adresses de l'hôte sont essayées.
    AddressFailed(SocketAddr),
    /// Le script qui choisit le proxy n'a pas servi : l'erreur dit pourquoi. La source suivante prend le relais, au besoin la connexion
    /// directe. À signaler à l'utilisateur, même si la suite échoue.
    ScriptSkipped(Error),
    /// Adresse jointe. Celle du proxy, nommé dans `proxy`, s'il y en a un. `source` : ce qui l'a choisi, ou a choisi de s'en passer.
    Connected {
        address: SocketAddr,
        proxy: Option<String>,
        source: Option<ProxySource>,
    },
    Secured(TlsInfo),
    /// Le serveur, ou le proxy, reçoit de quoi s'assurer de qui demande. Les messages eux-mêmes ne sont jamais montrés, ni les
    /// refus qui les précèdent. `Request` et `Response` n'arrivent qu'une fois par étape.
    Login {
        is_proxy: bool,
        used: LoginUsed,
    },
    Request {
        method: String,
        /// Adresse envoyée, avec les paramètres qu'une signature y ajoute ; la signature elle-même est déjà masquée. `None` :
        /// demande de jeton, dont l'adresse se masque telle qu'écrite dans la configuration.
        url: Option<Secret>,
        headers: Vec<(String, Option<String>)>,
    },
    Response {
        version: &'static str,
        status: u16,
        reason: String,
        headers: Vec<(String, Option<String>)>,
        /// Nombre de lignes écartées, voir [`super::Head::discarded`].
        discarded: usize,
        /// Envoyés et reçus à cette étape, à masquer dans cette réponse et dans la suite : un serveur répète volontiers
        /// une session dans l'adresse où il renvoie, ou dans un autre en-tête. Avec la signature de cette étape, s'il y en a une.
        cookies: Vec<Secret>,
    },
    /// Redirection suivie, et noms des en-têtes retirés parce que l'origine change.
    Redirect {
        removed: Vec<String>,
    },
}

/// Transmet les événements et retient ce qui est en cours, que nomme l'erreur de délai.
pub(crate) struct Trace<'a> {
    events: &'a (dyn Fn(Event) + Send + Sync),
    timeout: Mutex<Code>,
    /// Ce que dira l'échec du dernier chemin vers le serveur, quand un proxy ou le script qui le choisit a manqué avant lui.
    unrouted: Mutex<Option<Error>>,
}

impl<'a> Trace<'a> {
    pub fn new(events: &'a (dyn Fn(Event) + Send + Sync)) -> Self {
        Self {
            events,
            timeout: Mutex::new(Code::NetTimeoutDns),
            unrouted: Mutex::default(),
        }
    }

    pub fn emit(&self, event: Event) {
        (self.events)(event);
    }

    pub fn begin(&self, phase: Phase) {
        self.expect(match phase {
            Phase::Authorize => Code::OauthTimeout,
            Phase::Dns => Code::NetTimeoutDns,
            Phase::Connect => Code::NetTimeoutConnect,
            Phase::Proxy => Code::NetTimeoutProxy,
            Phase::Tls => Code::NetTimeoutTls,
            Phase::Send => Code::NetTimeoutSend,
            Phase::Wait => Code::NetTimeoutWait,
            Phase::Download => Code::NetTimeoutDownload,
        });
        self.emit(Event::Phase(phase));
    }

    /// Un certificat client s'ouvre peut-être : ce n'est pas une phase de l'échange, mais le délai peut y tomber.
    pub fn begin_opening(&self) {
        self.expect(Code::NetTimeoutCertificate);
    }

    /// De même quand un contrôleur de domaine doit répondre, mais seulement le temps de `work` : l'échange reprend ensuite où il en
    /// était, et un proxy muet n'est pas un contrôleur muet.
    pub async fn logging_in<T>(&self, work: impl Future<Output = T>) -> T {
        let before = self.expect(Code::LoginTimeout);
        let done = work.await;
        self.expect(before);
        done
    }

    /// Un script va choisir le proxy.
    pub fn begin_choosing(&self) {
        self.expect(Code::NetProxyScriptTimeout);
    }

    /// Voir [`Trace::unrouted`], pour l'étape en cours.
    pub fn go_unrouted(&self, told: Option<Error>) {
        *self.unrouted.lock().unwrap_or_else(PoisonError::into_inner) = told;
    }

    /// Rend ce qui était attendu jusque-là.
    fn expect(&self, timeout: Code) -> Code {
        let mut current = self.timeout.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut current, timeout)
    }

    /// Abandonne `work` au bout de `limit`. `None` : sans limite.
    pub async fn within<T>(
        &self,
        limit: Option<Duration>,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let ended = match limit {
            None => work.await,
            Some(limit) => {
                let ended = tokio::time::timeout(limit, work).await;
                ended.unwrap_or_else(|_| Err(self.timeout(limit)))
            }
        };
        ended.map_err(|error| self.explained(error))
    }

    /// Un serveur que seul un proxy atteint ne répond pas : dire ce qui devait y mener.
    fn explained(&self, error: Error) -> Error {
        let unrouted = self.unrouted.lock();
        let told = unrouted.unwrap_or_else(PoisonError::into_inner).take();
        match told.filter(|_| is_unreached(error.code)) {
            Some(told) => told.caused_by(error),
            None => error,
        }
    }

    fn timeout(&self, limit: Duration) -> Error {
        let code = *self.timeout.lock().unwrap_or_else(PoisonError::into_inner);
        Error::new(code, [("seconds", limit.as_secs_f64().to_string())])
    }
}

/// Personne n'a accepté la connexion : rien n'est parti.
pub(super) fn is_unreached(code: Code) -> bool {
    matches!(
        code,
        Code::NetDns
            | Code::NetRefused
            | Code::NetUnreachable
            | Code::NetTimeoutDns
            | Code::NetTimeoutConnect
            | Code::NetProxyUnreachable
    )
}

/// En-têtes de la requête, valeurs sensibles masquées.
pub(super) fn masked(headers: &[Header]) -> Vec<(String, Option<String>)> {
    let shown = |header: &Header| (!is_sensitive(header)).then(|| header.value.clone());
    headers
        .iter()
        .map(|header| (header.name.clone(), shown(header)))
        .collect()
}
