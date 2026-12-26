//! Parcours qui demandent l'accord de l'utilisateur, dans le navigateur du système (D-AUTH-03).

use super::answer::Fields;
use super::callback::{Expected, Listener};
use super::{Events, Grant, Open, required, server, set};
use crate::error::{Code, Error, Result};
use crate::model::{OAuth2Flow, PkceMethod, Placement};
use crate::net::{Phase, Trace};
use crate::vault::Secret;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde_json::Value;
use std::time::Duration;
use url::Url;

/// Temps laissé à l'utilisateur, comme dans Bruno.
const PATIENCE: Duration = Duration::from_secs(5 * 60);

/// Retour accepté : son `state` est le nôtre, et ce n'est pas un refus.
pub(super) struct Granted {
    pub fields: Fields,
    /// Adresse de retour telle qu'elle a été annoncée.
    pub redirect: String,
    pub verifier: Option<Secret>,
}

impl Granted {
    pub fn code(&self) -> Result<&str> {
        let code = self.fields.get("code").and_then(Value::as_str);
        let code = code.filter(|code| !code.is_empty());
        code.ok_or_else(|| Error::new(Code::OauthResponse, []))
    }
}

pub(super) async fn authorize(
    grant: &Grant,
    open: Open<'_>,
    events: Events<'_>,
) -> Result<Granted> {
    authorize_within(PATIENCE, grant, open, events).await
}

pub(super) async fn authorize_within(
    patience: Duration,
    grant: &Grant,
    open: Open<'_>,
    events: Events<'_>,
) -> Result<Granted> {
    let config = &grant.config;
    let is_implicit = grant.flow == OAuth2Flow::Implicit;
    let base = server(config.authorization_url.as_ref(), "authorizationUrl")?;
    let written = config.callback_url.as_deref().unwrap_or_default();
    let listener = Listener::open(written).await?;
    let expected = Expected {
        state: Secret::new(state(config.state.as_deref().unwrap_or_default())?),
        is_fragment: is_implicit,
    };
    let is_cut = config.pkce.as_ref().is_some_and(|pkce| pkce.disabled);
    let verifier = (!is_implicit && !is_cut).then(random).transpose()?;
    let verifier = verifier.map(Secret::new);
    let url = address(
        grant,
        base,
        &listener.redirect,
        &expected,
        verifier.as_ref(),
    )?;

    let trace = Trace::new(events);
    trace.begin(Phase::Authorize);
    open(&url)?;
    let waiting = listener.wait(expected);
    let fields = trace.within(Some(patience), waiting).await?;
    Ok(Granted {
        fields,
        redirect: listener.redirect,
        verifier,
    })
}

/// Demande d'autorisation. Un paramètre ajouté remplace le nôtre, sauf ceux qui protègent le retour :
/// `redirect_uri`, `state` et ceux de PKCE.
fn address(
    grant: &Grant,
    mut url: Url,
    redirect: &str,
    expected: &Expected,
    verifier: Option<&Secret>,
) -> Result<Url> {
    let config = &grant.config;
    let added = &config.additional_parameters.authorization_request;
    let added: Vec<_> = added.iter().filter(|one| !one.name.is_empty()).collect();
    if added
        .iter()
        .any(|one| one.placement != Some(Placement::Query))
    {
        return Err(Error::new(Code::OauthAuthorizationParameter, []));
    }
    let is_implicit = expected.is_fragment;
    let scope = config.scope.as_deref();
    let scope = scope.filter(|scope| !scope.trim().is_empty());
    let mut ours = vec![
        ("response_type", if is_implicit { "token" } else { "code" }),
        (
            "client_id",
            required(config.credentials.client_id.as_ref(), "clientId")?,
        ),
    ];
    ours.extend(scope.map(|scope| ("scope", scope)));
    ours.retain(|(name, _)| !added.iter().any(|one| *one.name == **name));
    for (name, value) in ours {
        url = set(&url, name, value)?;
    }
    for one in added {
        url.query_pairs_mut().append_pair(&one.name, &one.value);
    }
    let proof = verifier.map(|verifier| proof(grant, verifier));
    let mut guards = vec![
        ("redirect_uri", redirect),
        ("state", expected.state.expose()),
    ];
    if let Some((method, challenge)) = &proof {
        guards.push(("code_challenge", challenge));
        guards.push(("code_challenge_method", method.as_str()));
    }
    for (name, value) in guards {
        url = set(&url, name, value)?;
    }
    Ok(url)
}

/// PKCE : méthode et condensat du vérificateur.
fn proof(grant: &Grant, verifier: &Secret) -> (PkceMethod, String) {
    let method = grant.config.pkce.as_ref().and_then(|pkce| pkce.method);
    let method = method.unwrap_or(PkceMethod::S256);
    let challenge = match method {
        PkceMethod::S256 => {
            BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.expose().as_bytes()))
        }
        PkceMethod::Plain => verifier.expose().to_owned(),
    };
    (method, challenge)
}

/// Texte de l'utilisateur, toujours suivi d'une part que personne ne peut prévoir.
fn state(written: &str) -> Result<String> {
    let random = random()?;
    Ok(match written.trim() {
        "" => random,
        written => format!("{written}.{random}"),
    })
}

/// 256 bits, en 43 caractères : la forme conseillée d'un vérificateur PKCE (RFC 7636, section 4.1).
fn random() -> Result<String> {
    let mut bytes = [0; 32];
    // Sans hasard, rien ne protège le retour : la demande s'arrête là.
    getrandom::fill(&mut bytes).map_err(|cause| {
        Error::new(Code::OauthTokenNeeded, []).caused_by(std::io::Error::other(cause))
    })?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}
