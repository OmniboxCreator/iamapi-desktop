//! Les envois qu'un script lance pendant un envoi (`bru.sendRequest`, axios, node-fetch) : préparés comme la requête elle-même, proxy
//! et certificats de la collection compris, et partis seulement avec l'accord de l'utilisateur pour leur serveur (D-SEC-07).

use super::*;
use crate::net::{covers, servers_of};
use crate::request::{Body, HeaderOrigin};
use crate::script::{Change, Host, Incoming, Outgoing, Ran};
use std::sync::Mutex;

/// Sans lui, un corps qui suit une redirection acceptée arriverait illisible. Il ne le quitte pas : voir [`Resolved::body_servers`].
pub(in crate::run) fn describes_body(name: &str, body: &Body) -> bool {
    name.eq_ignore_ascii_case("content-type") && !matches!(body, Body::Empty)
}

/// Ce que l'appelant prête aux scripts d'un envoi.
pub struct Outside<'a, C> {
    pub client: &'a Client,
    /// Cookies de l'envoi : une session ouverte par un script sert à la requête, comme dans Postman.
    pub jar: Option<&'a Jar>,
    pub defaults: &'a Defaults,
    pub consent: &'a C,
    /// Ce que les scripts ont écrit, envois d'avant compris : une requête qu'ils appellent le lit, et le complète.
    pub session: &'a Mutex<Session>,
    pub runs: &'a Runs,
}

/// Envoi qu'un script demande, tel qu'il peut se montrer : masqué.
pub struct Call<'a> {
    pub method: &'a str,
    pub address: String,
    /// Voir [`servers_of`]. Aucun : ce poste, d'où rien ne sort.
    pub servers: Vec<Reached>,
    pub proxy: &'a Proxy,
}

/// Un serveur qui recevrait un envoi.
#[derive(Clone)]
pub struct Reached {
    pub server: String,
    /// Le même, masqué. Différent, il est tiré d'un secret : l'utilisateur n'accepte pas ce qu'il ne voit pas.
    pub shown: String,
}

/// L'accord donné à un envoi.
#[derive(Default)]
pub struct Agreed {
    /// Tous les serveurs acceptés pour les scripts : une redirection n'emmène un corps que vers eux.
    pub servers: Vec<String>,
    /// Serveur dont l'utilisateur a accepté de ne pas contrôler le certificat.
    pub insecure: Option<(String, u16)>,
}

/// La collection choisit l'adresse, et un `git pull` la change : c'est à l'utilisateur de dire où ses scripts peuvent parler.
pub trait Consent: Sync {
    /// Peut attendre l'utilisateur. Un refus arrive au script comme une erreur de cet envoi.
    fn agree(&self, call: Call<'_>) -> impl Future<Output = Result<Agreed>> + Send;

    /// Joue une autre requête de la collection, en entier, sous le même environnement. L'abandonner l'arrête. Un refus de
    /// l'utilisateur doit aussi arrêter l'envoi du script qui l'a appelée.
    fn play(&self, errand: Errand) -> impl Future<Output = Played> + Send;

    /// Temps passé à attendre l'utilisateur, question en cours comprise : il ne compte pas dans le délai du script.
    fn waited(&self) -> Duration {
        Duration::ZERO
    }
}

/// Ce dont la collection dispose pour tout envoi, et les variables qu'y citent ses réglages.
pub(super) struct Link {
    pub collection: OpenCollection,
    pub scopes: Scopes,
}

pub(super) struct Network<'a, C> {
    pub outside: &'a Outside<'a, C>,
    pub hooks: &'a Hooks,
    pub calls: Calls,
}

impl<C: Consent> Host for Network<'_, C> {
    async fn send(&self, request: Outgoing) -> Result<Incoming> {
        let Link { collection, scopes } = &self.hooks.link;
        let defaults = self.outside.defaults;
        let mut resolved = request.resolve_in(defaults, collection, scopes.clone())?;
        let servers = servers_of(&resolved.url, &resolved.headers);
        let mut agreed = self.agree(&resolved, servers).await?;
        resolved.settings.insecure = agreed.insecure;
        // Aucun secret en vue : une redirection se suit comme dans un navigateur.
        if !self.hooks.saw_secret && !hold(self.outside.session).saw_secret {
            return self.sent(&resolved).await;
        }
        // Aucun en-tête que le script a écrit ne quitte son serveur par une redirection : rien ne dit lequel porte un secret.
        for header in &mut resolved.headers {
            let is_written = matches!(header.origin, HeaderOrigin::Written(_));
            header.sensitive |= is_written && !describes_body(&header.name, &resolved.body);
        }
        loop {
            resolved.body_servers = Some(agreed.servers.clone());
            resolved.header_servers = Some(agreed.servers);
            let answer = self.sent(&resolved).await;
            let Some(next) = redirected(&answer) else {
                return answer;
            };
            // Le corps n'est pas parti plus loin : accepté là aussi, l'envoi reprend du début.
            agreed = self.agree(&resolved, vec![next.clone()]).await?;
            if !agreed.servers.iter().any(|one| covers(one, &next)) {
                return answer;
            }
        }
    }

    async fn run_request(&self, path: String, written: Vec<Change>) -> Ran {
        self.call(&path, written).await
    }

    fn waited(&self) -> Duration {
        self.outside.consent.waited() + self.calls.waited()
    }
}

/// Serveur où une redirection emmènerait un corps, et qui n'est pas accepté.
fn redirected(answer: &Result<Incoming>) -> Option<String> {
    let error = answer.as_ref().err()?;
    let is_refused = error.code == Code::NetRedirectSecret;
    error.params.get("server").filter(|_| is_refused).cloned()
}

impl<C: Consent> Network<'_, C> {
    async fn sent(&self, resolved: &Resolved) -> Result<Incoming> {
        Incoming::send(self.outside.client, resolved, self.outside.jar, &|_| {}).await
    }

    async fn agree(&self, resolved: &Resolved, servers: Vec<String>) -> Result<Agreed> {
        let job = &self.hooks.job;
        let given = secrets_in(&job.variables);
        let known = job.secrets.iter().chain(&resolved.secrets);
        let redactor = {
            let learned = hold(&self.calls.learned);
            Redactor::new(given.chain(known).chain(&learned.secrets))
        };
        let servers = servers.into_iter().map(|server| Reached {
            shown: redactor.redact(&server).into_owned(),
            server,
        });
        let call = Call {
            method: &resolved.method,
            address: redactor.redact(&resolved.url).into_owned(),
            servers: servers.collect(),
            proxy: &resolved.proxy,
        };
        self.outside.consent.agree(call).await
    }
}
