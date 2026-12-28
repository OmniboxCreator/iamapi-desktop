//! `bru.sendRequest` vu de `net` : de quoi réaliser [`super::Host`] avec un [`crate::net::Client`].

use super::{Incoming, MAX_BODY, Outgoing};
use crate::error::{Code, Error, Result};
use crate::model::{OpenCollection, Request};
use crate::net::{self, Exchange};
use crate::request::{self, Chain, Defaults, Proxy, Resolved, account_secrets, header_text};
use crate::vars::{Origin, Scopes, Var, VarValue};
use crate::vault::{Redactor, Secret};
use serde_json::json;
use std::fs;
use std::time::Duration;

/// Refusées aux pages d'un navigateur aussi. TRACE fait renvoyer la requête reçue, avec ce que `net` y a ajouté.
const REFUSED: [&str; 3] = ["TRACE", "TRACK", "CONNECT"];

fn check_method(method: &str) -> Result<()> {
    if REFUSED.contains(&method) {
        return Err(Error::new(
            Code::ScriptMethod,
            [("method", method.to_owned())],
        ));
    }
    Ok(())
}

impl Outgoing {
    /// Requête prête à partir, avec les réglages de `defaults` : proxy, certificats, redirections, délai si le script n'en donne pas.
    ///
    /// Chaque texte passe par une variable littérale : un `{{jeton}}` venu d'une réponse ne sera pas remplacé (D-SAFE-03).
    pub fn resolve(&self, defaults: &Defaults) -> Result<Resolved> {
        let mut texts = Vec::new();
        let mut literal = |text: &str| {
            let name = format!("t{}", texts.len());
            let written = format!("{{{{{name}}}}}");
            let value = VarValue::Literal(text.into());
            texts.push(Var { name, value });
            written
        };
        let headers = self.headers.iter();
        let headers = headers.map(|(name, value)| {
            // Tel quel, pour que l'erreur le cite. Avec des accolades, il n'est de toute façon pas valable.
            let name = match name.contains("{{") {
                true => literal(name),
                false => name.clone(),
            };
            json!({ "name": name, "value": literal(value) })
        });
        let headers: Vec<_> = headers.collect();
        let mut http =
            json!({ "method": self.method, "url": literal(&self.url), "headers": headers });
        if let Some(body) = &self.body {
            http["body"] = json!({ "type": "text", "data": literal(body) });
        }
        let request = json!({ "info": { "name": "", "type": "http" }, "http": http });
        let mut scopes = Scopes::default();
        scopes.add(Origin::Runtime, texts);
        let chain = Chain {
            collection: &OpenCollection::default(),
            folders: &[],
            request: &Request::from_value(&request).value,
        };
        let mut resolved = request::resolve(&chain, &scopes, defaults)?;
        check_method(&resolved.method)?;
        if let Some(milliseconds) = self.timeout {
            // Zéro : sans limite, comme dans axios.
            let timeout = (milliseconds > 0).then(|| Duration::from_millis(milliseconds));
            resolved.settings.timeout = timeout;
        }
        Ok(resolved)
    }
}

impl Incoming {
    /// Après contrôle des destinataires par l'hôte, envoie la requête et limite le corps dès la réception.
    pub async fn send(
        client: &net::Client,
        request: &Resolved,
        jar: Option<&crate::cookies::Jar>,
        events: &(dyn Fn(net::Event) + Send + Sync),
    ) -> Result<Self> {
        check_method(&request.method)?;
        let exchange = client
            .send_to(request, jar, events, net::Destination::Script)
            .await?;
        let result = Self::read(request, &exchange);
        let _ = fs::remove_file(&exchange.response.body.path);
        result
    }

    /// Réponse à `request`. Bloquant : lit le corps gardé sur le disque. Comme chez Bruno, il est lu en UTF-8, quoi qu'annonce le
    /// serveur. Un compte de proxy ou une preuve d'identité que cette réponse répéterait est masqué.
    pub fn read(request: &Resolved, exchange: &Exchange) -> Result<Self> {
        let response = &exchange.response;
        if response.body.size > MAX_BODY as u64 {
            return Err(too_large());
        }
        let body = fs::read(&response.body.path);
        let body = body.map_err(|cause| Error::new(Code::NetStore, []).caused_by(cause))?;
        let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&body);
        let redactor = Redactor::new(&kept_back(request, exchange));
        let clean = |text: &str| redactor.redact(text).into_owned();
        let headers = response.head.headers.iter();
        let headers = headers.map(|(name, value)| (name.clone(), clean(&header_text(value))));
        Ok(Self {
            status: response.head.status,
            reason: clean(&response.head.reason),
            headers: headers.collect(),
            body: clean(&String::from_utf8_lossy(body)),
        })
    }
}

/// Ce que `net` a joint à la requête sans que le script l'ait écrit : comptes de proxy, réponses aux défis.
fn kept_back(request: &Resolved, exchange: &Exchange) -> Vec<Secret> {
    let mut found = net::system_secrets();
    if let Proxy::Manual(proxy) = &request.proxy
        && let Some((user, password)) = &proxy.credentials
    {
        found.extend(account_secrets(user, password.expose()));
    }
    let proofs = exchange.hops.iter().flat_map(|hop| &hop.request.signature);
    found.extend(proofs.cloned());
    found
}

pub(crate) fn too_large() -> Error {
    let mib = ("mib", (MAX_BODY >> 20).to_string());
    Error::new(Code::ScriptBodyTooLarge, [mib])
}
