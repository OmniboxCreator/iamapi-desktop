//! `bru.sendRequest` vu de `net` : de quoi réaliser [`super::Host`] avec un [`crate::net::Client`].

use super::{Incoming, MAX_BODY, Outgoing};
use crate::error::{Code, Error, Result};
use crate::model::{OpenCollection, Request};
use crate::net::{self, Exchange};
use crate::request::{self, Body, Chain, Defaults, Proxy, Resolved, account_secrets, header_text};
use crate::vars::{Origin, Scopes, Var, VarValue};
use crate::vault::{Redactor, Secret};
use crate::view::charset;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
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
        self.resolve_in(defaults, &OpenCollection::default(), Scopes::default())
    }

    /// Avec le proxy et les certificats de `collection`, qui citent des variables de `scopes`.
    pub(crate) fn resolve_in(
        &self,
        defaults: &Defaults,
        collection: &OpenCollection,
        mut scopes: Scopes,
    ) -> Result<Resolved> {
        let mut texts = Vec::new();
        let mut literal = |text: &str| {
            // Aucun script, et aucun fichier raisonnable, n'emploie ce nom.
            let name = format!("iamapi/{}", texts.len());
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
        let bytes = self.body.as_ref().filter(|_| self.is_base64);
        let bytes = bytes.map(|text| STANDARD.decode(text)).transpose();
        let bytes = bytes.map_err(|_| Error::new(Code::ScriptProtocol, []))?;
        match (&bytes, &self.body) {
            // Un texte de même longueur, que ces octets remplacent plus bas : `Content-Length` est alors le bon.
            (Some(bytes), _) => {
                http["body"] = json!({ "type": "text", "data": "x".repeat(bytes.len()) });
            }
            (None, Some(body)) => http["body"] = json!({ "type": "text", "data": literal(body) }),
            (None, None) => {}
        }
        let request = json!({ "info": { "name": "", "type": "http" }, "http": http });
        scopes.add(Origin::Runtime, texts);
        let chain = Chain {
            collection,
            folders: &[],
            request: &Request::from_value(&request).value,
        };
        let mut resolved = request::resolve(&chain, &scopes, defaults)?;
        check_method(&resolved.method)?;
        if let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) {
            resolved.body = Body::Bytes(bytes);
        }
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
        let done = Self::exchange(client, request, jar, events).await;
        done.map(|(answer, _)| answer)
    }

    /// Dit aussi si des cookies sont partis ou revenus.
    pub(crate) async fn exchange(
        client: &net::Client,
        request: &Resolved,
        jar: Option<&crate::cookies::Jar>,
        events: &(dyn Fn(net::Event) + Send + Sync),
    ) -> Result<(Self, bool)> {
        check_method(&request.method)?;
        let exchange = client
            .send_to(request, jar, events, net::Destination::Script)
            .await?;
        let result = Self::read(request, &exchange);
        let _ = fs::remove_file(&exchange.response.body.path);
        result.map(|answer| (answer, !exchange.cookies().is_empty()))
    }

    /// Les octets reçus.
    pub fn into_bytes(self) -> Vec<u8> {
        let bytes = self.bytes.and_then(|bytes| STANDARD.decode(bytes).ok());
        bytes.unwrap_or_else(|| self.body.into_bytes())
    }

    /// Réponse à `request`. Bloquant : lit le corps gardé sur le disque, dans le jeu de caractères que l'écran emploie. Un compte de
    /// proxy ou une preuve d'identité que cette réponse répéterait est masqué ; elle n'a alors pas de `bytes`.
    pub fn read(request: &Resolved, exchange: &Exchange) -> Result<Self> {
        let response = &exchange.response;
        if response.body.size > MAX_BODY as u64 {
            return Err(too_large());
        }
        let body = fs::read(&response.body.path);
        let body = body.map_err(|cause| Error::new(Code::NetStore, []).caused_by(cause))?;
        let mut types = response.head.headers.iter();
        let announced = types.find(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        let announced = announced.map(|(_, value)| header_text(value));
        let encoding = charset(announced.as_deref(), &body);
        let (text, _) = encoding.decode_with_bom_removal(&body);
        let redactor = Redactor::new(&kept_back(request, exchange));
        let clean = |text: &str| redactor.redact(text).into_owned();
        let last = exchange.hops.last().map(|hop| hop.request.url.as_str());
        let moved = last.filter(|last| *last != request.url);
        let shown = clean(&text);
        let is_whole = shown.as_bytes() == body || shown != *text;
        let headers = response.head.headers.iter();
        let headers = headers.map(|(name, value)| (name.clone(), clean(&header_text(value))));
        Ok(Self {
            status: response.head.status,
            reason: clean(&response.head.reason),
            headers: headers.collect(),
            body: shown,
            bytes: (!is_whole).then(|| STANDARD.encode(&body)),
            moved_to: moved.map(clean),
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
