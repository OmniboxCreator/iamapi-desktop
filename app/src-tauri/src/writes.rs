//! Écrire dans un environnement protégé : ce qu'un geste y enverrait, et le refus de ce que l'utilisateur n'a pas confirmé (docs/06,
//! section 7). Une demande de jeton en est : son adresse est celle qu'écrit la collection, et le secret du client l'accompagne.

use crate::api::{Failure, Write};
use crate::preview::address;
use crate::reading::{Outgoing, Subject};
use iamapi_core::oauth::Token;
use iamapi_core::vault::Redactor;
use url::Url;

/// Sans effet sur le serveur.
pub const SAFE: [&str; 3] = ["GET", "HEAD", "OPTIONS"];

impl Outgoing {
    /// Ce que l'envoi écrirait, dans l'ordre : les demandes de jeton, puis la requête. Là où une redirection la mènerait n'y est pas :
    /// seul le serveur le sait.
    pub fn writes(&self, held: Option<&Token>, redactor: &Redactor) -> Vec<Write> {
        let resolved = &self.prepared.resolved;
        let grant = resolved.grant.as_ref();
        let asked = grant.map(|grant| grant.obtaining(held)).unwrap_or_default();
        let writes = asked.iter().map(|url| post(url, redactor));
        writes.chain(self.own_write(redactor)).collect()
    }

    /// Ce que la requête écrirait elle-même.
    pub fn own_write(&self, redactor: &Redactor) -> Option<Write> {
        let resolved = &self.prepared.resolved;
        (!SAFE.contains(&resolved.method.as_str())).then(|| Write {
            method: resolved.method.clone(),
            address: address(resolved, redactor),
        })
    }

    /// Ce qu'une demande de jeton écrirait à elle seule.
    pub fn asking(&self) -> Vec<Write> {
        let grant = self.prepared.resolved.grant.as_ref();
        let url = grant.and_then(|grant| grant.fetching());
        url.iter()
            .map(|url| post(url, &self.prepared.redactor()))
            .collect()
    }
}

impl Subject {
    /// La question citait `confirmed` : si autre chose partirait, rien ne part. Un dossier, une variable ou un jeton a pu changer
    /// pendant qu'elle attendait.
    pub fn refuse_unconfirmed(&self, writes: &[Write], confirmed: &[Write]) -> Result<(), Failure> {
        let environment = self.environment.as_ref();
        let is_protected = environment.is_some_and(|active| active.protected);
        if !is_protected || writes.iter().all(|write| confirmed.contains(write)) {
            return Ok(());
        }
        Err(Failure::ui(match confirmed.is_empty() {
            true => "ui.environment_protected",
            false => "ui.doc_stale",
        }))
    }
}

fn post(url: &Url, redactor: &Redactor) -> Write {
    Write {
        method: "POST".to_owned(),
        address: redactor.redact(url.as_str()).into_owned(),
    }
}
