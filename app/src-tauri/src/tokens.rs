//! Jetons OAuth 2.0 hors d'un envoi : leur état, en demander un, l'oublier. Pour un dossier ou la collection, celui qu'emploierait
//! une requête posée là, qui en hérite. Leur valeur ne sort jamais d'ici.

use crate::api::*;
use crate::collections::{Space, TokenKey};
use crate::reading::{Cited, Outgoing, Part, Subject};
use crate::sending::{Ready, Track, in_background, refuse_proxy};
use crate::shell::{Shell, hold};
use crate::shown::millis;
use iamapi_core::error::Code;
use iamapi_core::oauth::{self, Grant, Token as Granted};
use std::sync::Arc;
use url::Url;

impl Outgoing {
    /// Jeton gardé pour cette requête, même expiré.
    pub fn held(&self, space: &Space) -> Option<Granted> {
        let grant = self.prepared.resolved.grant.as_ref()?;
        let key = self.subject.token_key(grant);
        hold(&space.tokens).get(&key).cloned()
    }
}

impl Subject {
    pub fn token_key(&self, grant: &Grant) -> TokenKey {
        let environment = self.environment.as_ref();
        let environment = environment.map(|active| active.path.clone());
        (environment, grant.fingerprint())
    }
}

impl Shell {
    pub fn token_read(&self, doc: DocId) -> Result<Token, Failure> {
        let space = self.place(&doc)?;
        let outgoing = self.outgoing(&space, &doc, &Cited::default(), Part::Auth)?;
        Ok(state_of(outgoing.held(&space).as_ref(), outgoing.asking()))
    }

    /// Toujours un nouveau, sans envoyer la requête.
    pub async fn token_fetch(
        self: Arc<Self>,
        doc: DocId,
        revision: u32,
        environment: Option<RelPath>,
        send: SendId,
        confirmed: Vec<Write>,
    ) -> Result<Token, Failure> {
        let ticket = Arc::new(self.board(send, &doc)?);
        let cited = Cited {
            revision: Some(revision),
            environment: Some(environment),
            answers: Vec::new(),
            called: None,
        };
        let shell = Arc::clone(&self);
        let ready = in_background(move || shell.check_fetch(doc, &cited, &confirmed));
        let (mut ready, mut grant, writes) = ticket.or_stopped(ready).await??;
        ticket.depart()?;
        let track = Track::new(Arc::clone(&self), ticket.id.clone());
        let open = |url: &Url| self.open_browser(&ticket, url);
        let events = |event| track.authorizing(&ticket, &event);
        let asked = oauth::fetch(&ready.client, &grant, &open, &events);
        let mut token = ticket.or_stopped(asked).await?;
        if let Err(error) = &token
            && self.agree_late(&mut ready, &ticket, None, error).await
        {
            let allowed = &ready.prepared.resolved.settings.allowed_sessions;
            grant.settings.allowed_sessions.clone_from(allowed);
            let asked = oauth::fetch(&ready.client, &grant, &open, &events);
            token = ticket.or_stopped(asked).await?;
        }
        let secrets = ready.prepared.resolved.secrets.clone();
        let token = token.map_err(|error| ready.refused(error, secrets))?;
        let state = state_of(Some(&token), writes);
        let key = ready.subject.token_key(&grant);
        hold(&ready.space.tokens).insert(key, token);
        self.tell_token(&ready.space);
        Ok(state)
    }

    /// Mêmes refus que pour envoyer, à ce qui ne concerne pas le jeton près.
    fn check_fetch(
        &self,
        doc: DocId,
        cited: &Cited,
        confirmed: &[Write],
    ) -> Result<(Ready, Grant, Vec<Write>), Failure> {
        let space = self.place(&doc)?;
        let mut outgoing = self.outgoing_now(&space, &doc, cited, Part::Auth)?;
        let writes = outgoing.asking();
        outgoing.subject.refuse_unconfirmed(&writes, confirmed)?;
        outgoing.refuse_missing()?;
        refuse_proxy(&outgoing)?;
        let unsupported =
            || Failure::ui(Code::RequestAuthUnsupported.as_str()).with("kind", "oauth2");
        if outgoing.prepared.resolved.grant.is_none() {
            return Err(unsupported());
        }
        self.agree_servers(&space, &doc, &mut outgoing)?;
        // Pour le proxy : une demande de jeton passe par lui.
        self.agree_session(&space, &doc, &mut outgoing)?;
        let grant = outgoing.prepared.resolved.grant.clone();
        let grant = grant.ok_or_else(unsupported)?;
        let client = self.client()?;
        let Outgoing {
            subject, prepared, ..
        } = outgoing;
        let ready = Ready {
            doc,
            space,
            subject,
            prepared,
            // Toujours un neuf.
            held: None,
            client,
        };
        Ok((ready, grant, writes))
    }

    pub fn token_forget(&self, doc: DocId) -> Result<(), Failure> {
        let space = self.place(&doc)?;
        let outgoing = self.outgoing_now(&space, &doc, &Cited::default(), Part::Auth)?;
        if let Some(grant) = &outgoing.prepared.resolved.grant {
            hold(&space.tokens).remove(&outgoing.subject.token_key(grant));
            self.tell_token(&space);
        }
        Ok(())
    }

    /// D'autres onglets ont peut-être la même authentification.
    fn tell_token(&self, space: &Space) {
        if let Some(collection) = space.id.clone() {
            self.emit(AppEvent::VariablesChanged { collection });
        }
    }
}

fn state_of(token: Option<&Granted>, writes: Vec<Write>) -> Token {
    Token {
        state: match token.map(Granted::is_expired) {
            None => TokenState::None,
            Some(true) => TokenState::Expired,
            Some(false) => TokenState::Valid,
        },
        expires_at: token.and_then(|token| token.expires_at).map(millis),
        writes,
    }
}
