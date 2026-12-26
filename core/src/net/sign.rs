//! Signature d'une étape, juste avant son envoi : `signatures` fait le calcul, ce qui suit lui donne le corps à lire et
//! retient ce qu'elle change.

use super::redirect::Step;
use super::trace::{Phase, Trace};
use super::upload::Check;
use crate::error::Result;
use crate::request::signing::{CONTENT_LENGTH, Signing, is_form};
use crate::request::{Body, HeaderOrigin, Resolved};
use crate::signatures::{self, Message, Moment};
use crate::vault::Secret;
use std::borrow::Cow;

/// Ce qu'une signature ajoute à une étape, hors de l'adresse et des en-têtes.
#[derive(Clone, Default)]
pub(super) struct Signature {
    /// Formulaire complété, à envoyer à la place de celui de la requête.
    pub body: Option<Body>,
    pub check: Option<Check>,
    /// Clés d'un profil et signature : personne ne les connaissait avant l'envoi.
    pub secrets: Vec<Secret>,
}

impl Step {
    /// La même étape, signée s'il le faut. `now` : heure et hasard du départ, pris une fois le corps lu.
    pub async fn signed(
        mut self,
        request: &Resolved,
        trace: &Trace<'_>,
        now: impl FnOnce() -> Result<Moment>,
    ) -> Result<Self> {
        if let Some(signing) = request.signing.as_ref().filter(|_| self.is_signed) {
            self.sign(signing, request, trace, now).await?;
        }
        // Laissé vide tant que la signature pouvait changer la taille du corps.
        let len = self.body(request).len().to_string();
        let mut headers = self.headers.iter_mut();
        let is_waiting = |header: &&mut crate::request::Header| {
            let is_ours = header.origin == HeaderOrigin::Body && header.is(CONTENT_LENGTH);
            is_ours && header.value.is_empty()
        };
        if let Some(header) = headers.find(is_waiting) {
            header.value = len;
        }
        Ok(self)
    }

    /// Corps que cette étape envoie.
    pub fn body<'a>(&'a self, request: &'a Resolved) -> &'a Body {
        match &self.signature.body {
            Some(body) => body,
            None if self.has_body => &request.body,
            None => &Body::Empty,
        }
    }

    async fn sign(
        &mut self,
        signing: &Signing,
        request: &Resolved,
        trace: &Trace<'_>,
        now: impl FnOnce() -> Result<Moment>,
    ) -> Result<()> {
        let body = self.body(request);
        let form = match body {
            Body::Bytes(bytes) => str::from_utf8(bytes).ok(),
            Body::Empty => Some(""),
            Body::File(_) | Body::Multipart { .. } => None,
        };
        let mut message = Message {
            method: &self.method,
            url: self.url.clone(),
            headers: self.headers.clone(),
            form: form
                .filter(|_| self.has_body && is_form(&self.headers))
                .map(Cow::from),
            secrets: Vec::new(),
        };
        let wanted = signatures::hashed(signing, &message, body.is_empty());
        let (digest, check) = match wanted {
            Some((algorithm, max)) => {
                // Un gros fichier se lit deux fois : le délai, s'il tombe ici, est celui de l'envoi.
                trace.begin(Phase::Send);
                Some(Check::of(body, algorithm, max).await?).unzip()
            }
            None => (None, None),
        };
        signatures::sign(signing, &mut message, digest, &now()?).await?;
        let form = match message.form {
            Some(Cow::Owned(form)) => Some(Body::Bytes(form.into_bytes())),
            _ => None,
        };
        let signature = Signature {
            body: form,
            check,
            secrets: message.secrets,
        };
        (self.url, self.headers) = (message.url, message.headers);
        self.signature = signature;
        Ok(())
    }
}
