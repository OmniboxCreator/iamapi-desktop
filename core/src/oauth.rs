//! Jetons OAuth 2.0 : demande, renouvellement, placement dans la requête.
//!
//! - Tout échange passe par [`Client`] : proxy, TLS, délais et annulation compris. Abandonner le futur
//!   ferme la connexion et l'écoute du retour.
//! - Un jeton ne passe ni par le disque, ni par une erreur, ni par un événement.
//! - Quand la norme laisse le choix, la demande est celle de Bruno 4.4.0. Trois écarts voulus : `state`
//!   porte toujours une part aléatoire, PKCE sert dès que le fichier ne le coupe pas, et l'en-tête Basic
//!   suit la RFC 6749 (section 2.3.1).

mod answer;
mod browser;
mod callback;
#[cfg(test)]
mod tests;

pub use crate::request::Grant;

use crate::error::{Code, Error, Result};
use crate::model::{
    AdditionalParameter, ClientPlacement, OAuth2Flow, Placement, Text, TokenSource,
};
use crate::net::{Client, Event};
use crate::request::oauth2::{AUTHORIZATION, BEARER, query_name};
use crate::request::url::with_query;
use crate::request::{Header, HeaderOrigin, Resolved};
use crate::vault::Secret;
use aws_lc_rs::digest::{Context, SHA256};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use std::time::SystemTime;
use url::{Url, form_urlencoded};

/// Réponse d'un serveur de jetons, en octets. Un jeton en fait quelques milliers.
const MAX_ANSWER: u64 = 1024 * 1024;
/// Jetons d'une réponse, réunis, en octets. Le serveur choisit leur taille, et préparer leur masquage coûte cher : même
/// limite que pour les cookies, voir `net`.
const MAX_TOKENS: usize = 64 * 1024;

/// Ouvre une adresse dans le navigateur du système. Elle est toujours en `http` ou en `https`, mais vient d'un fichier
/// peut-être hostile : aucun interpréteur de commandes ne doit la relire.
pub type Open<'a> = &'a (dyn Fn(&Url) -> Result<()> + Send + Sync);
type Events<'a> = &'a (dyn Fn(Event) + Send + Sync);

#[derive(Clone)]
pub struct Token {
    pub access: Secret,
    pub refresh: Option<Secret>,
    pub id: Option<Secret>,
    /// `None` : le serveur ne l'a pas dit, ou pas de façon lisible.
    pub expires_at: Option<SystemTime>,
}

impl Token {
    pub fn is_expired(&self) -> bool {
        self.expires_at.is_some_and(|at| at <= SystemTime::now())
    }
}

/// Jeton à employer maintenant : `held` s'il est encore valable, sinon renouvelé, sinon demandé.
///
/// Un renouvellement refusé fait redemander un jeton : l'ancien n'est jamais envoyé. Si la configuration
/// ne permet pas d'en demander un d'office (`autoFetchToken: false`), c'est une erreur, comme sans jeton.
pub async fn obtain(
    client: &Client,
    grant: &Grant,
    held: Option<&Token>,
    open: Open<'_>,
    events: Events<'_>,
) -> Result<Token> {
    let settings = &grant.config.settings;
    let mut refused = None;
    if let Some(token) = held {
        if !token.is_expired() {
            return Ok(token.clone());
        }
        if grant.renews(token) {
            match refresh(client, grant, token, events).await {
                Ok(token) => return Ok(token),
                Err(error) => refused = Some(error),
            }
        }
    }
    if settings.auto_fetch_token == Some(false) {
        return Err(refused.unwrap_or_else(|| Error::new(Code::OauthTokenNeeded, [])));
    }
    fetch(client, grant, open, events).await
}

/// Demande un nouveau jeton, quoi que disent les réglages du fichier : c'est le geste « Obtenir un jeton ».
/// `open` ouvre le navigateur du système, pour les parcours qui en ont besoin.
pub async fn fetch(
    client: &Client,
    grant: &Grant,
    open: Open<'_>,
    events: Events<'_>,
) -> Result<Token> {
    let config = &grant.config;
    let mut form = Form::default();
    match grant.flow {
        OAuth2Flow::ClientCredentials => form.set("grant_type", "client_credentials"),
        OAuth2Flow::Password => {
            let owner = &config.resource_owner;
            form.set("grant_type", "password");
            form.set("username", required(owner.username.as_ref(), "username")?);
            form.set("password", required(owner.password.as_ref(), "password")?);
        }
        OAuth2Flow::AuthorizationCode => {
            // Contrôlée avant de déranger l'utilisateur.
            server(config.access_token_url.as_ref(), "accessTokenUrl")?;
            let granted = browser::authorize(grant, open, events).await?;
            form.set("grant_type", "authorization_code");
            form.set("code", granted.code()?);
            form.set("redirect_uri", &granted.redirect);
            if let Some(verifier) = &granted.verifier {
                form.set("code_verifier", verifier.expose());
            }
            // Pas de portée ici : elle a été accordée avec le code (RFC 6749, section 4.1.3).
            return ask(client, grant, Asked::Access, form, events).await;
        }
        OAuth2Flow::Implicit => {
            let asked_at = SystemTime::now();
            let granted = browser::authorize(grant, open, events).await?;
            return accepted(grant, answer::read(&granted.fields, asked_at)?);
        }
    }
    let scope = config.scope.as_deref().unwrap_or_default();
    if !scope.trim().is_empty() {
        form.set("scope", scope);
    }
    ask(client, grant, Asked::Access, form, events).await
}

/// Renouvelle un jeton. L'ancien jeton de renouvellement est gardé si le serveur n'en rend pas d'autre.
pub async fn refresh(
    client: &Client,
    grant: &Grant,
    token: &Token,
    events: Events<'_>,
) -> Result<Token> {
    let held = token.refresh.as_ref();
    let held = held.ok_or_else(|| Error::new(Code::OauthTokenNeeded, []))?;
    let mut form = Form::default();
    form.set("grant_type", "refresh_token");
    form.set("refresh_token", held.expose());
    let renewed = ask(client, grant, Asked::Refresh, form, events).await?;
    bounded(Token {
        refresh: renewed.refresh.or_else(|| token.refresh.clone()),
        ..renewed
    })
}

/// Champs d'un formulaire. Les nôtres n'y sont qu'une fois, comme l'exige la RFC 6749 (section 3.2).
#[derive(Default)]
struct Form(Vec<(String, String)>);

impl Form {
    fn set(&mut self, name: &str, value: &str) {
        self.0.retain(|(known, _)| known != name);
        self.0.push((name.to_owned(), value.to_owned()));
    }

    fn encoded(&self) -> String {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.extend_pairs(&self.0).finish()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Access,
    Refresh,
}

/// Une demande au serveur de jetons, client et paramètres ajoutés compris.
async fn ask(
    client: &Client,
    grant: &Grant,
    asked: Asked,
    mut form: Form,
    events: Events<'_>,
) -> Result<Token> {
    let url = grant.address(asked)?;
    let mut headers = vec![header("Accept", "application/json")];
    headers.extend(identify(grant, &mut form)?);
    add(grant.added(asked), &mut headers, &mut form);
    let asked_at = SystemTime::now();
    let request = grant.post(&url, headers, form.encoded());
    let quiet = |event| events(without_values(event));
    let (status, body) = client.read(&request, MAX_ANSWER, &quiet).await?;
    accepted(grant, answer::token(status, &body, asked_at)?)
}

/// Le jeton que la configuration demande d'envoyer doit être là : sinon, rien ne partirait à sa place.
fn accepted(grant: &Grant, token: Token) -> Result<Token> {
    grant.chosen(&token)?;
    bounded(token)
}

fn bounded(token: Token) -> Result<Token> {
    let held = [
        Some(&token.access),
        token.refresh.as_ref(),
        token.id.as_ref(),
    ];
    let sizes = held.into_iter().flatten().map(|one| one.expose().len());
    if sizes.sum::<usize>() > MAX_TOKENS {
        let limit = ("limit", MAX_TOKENS.to_string());
        return Err(Error::new(Code::OauthTokenSize, [limit]));
    }
    Ok(token)
}

/// Identifiants du client : en-tête Basic, ou champs du corps comme dans Bruno si rien n'est dit.
fn identify(grant: &Grant, form: &mut Form) -> Result<Option<Header>> {
    let client = &grant.config.credentials;
    let id = required(client.client_id.as_ref(), "clientId")?;
    let secret = client.client_secret.as_deref().unwrap_or_default();
    if client.placement == Some(ClientPlacement::BasicAuthHeader) {
        let encode =
            |text: &str| -> String { form_urlencoded::byte_serialize(text.as_bytes()).collect() };
        let pair = BASE64_STANDARD.encode(format!("{}:{}", encode(id), encode(secret)));
        return Ok(Some(header(AUTHORIZATION, &format!("Basic {pair}"))));
    }
    form.set("client_id", id);
    if !secret.trim().is_empty() {
        form.set("client_secret", secret);
    }
    Ok(None)
}

/// Paramètres ajoutés par l'utilisateur. Sans place, c'est l'en-tête, comme dans Bruno.
///
/// Chacun remplace le nôtre de même nom, jamais une autre ligne de l'utilisateur : la RFC 8707
/// (section 2) permet de répéter `resource`.
fn add<'a>(
    added: impl Iterator<Item = &'a AdditionalParameter>,
    headers: &mut Vec<Header>,
    form: &mut Form,
) {
    let (mut lines, mut fields) = (Vec::new(), Vec::new());
    for parameter in added {
        let (name, value) = (&*parameter.name, &*parameter.value);
        match parameter.placement {
            // Déjà dans l'adresse.
            Some(Placement::Query) => {}
            Some(Placement::Body) => fields.push((name.to_owned(), value.to_owned())),
            Some(Placement::Header) | None => lines.push(header(name, value)),
        }
    }
    let is_replaced = |ours: &Header| {
        let mut names = lines.iter().map(|line| &line.name);
        names.any(|name| name.eq_ignore_ascii_case(&ours.name))
    };
    headers.retain(|ours| !is_replaced(ours));
    headers.extend(lines);
    form.0
        .retain(|(ours, _)| !fields.iter().any(|(name, _)| name == ours));
    form.0.extend(fields);
}

/// En-tête d'une demande de jeton. Tous sont masqués : un paramètre ajouté peut porter un secret.
fn header(name: &str, value: &str) -> Header {
    Header {
        name: name.to_owned(),
        value: value.to_owned(),
        origin: HeaderOrigin::Auth,
        sensitive: true,
    }
}

/// Adresse d'un serveur OAuth 2.0 : `http` ou `https`, un hôte, aucun identifiant. Refusée, l'erreur désigne `field`.
fn server(address: Option<&Text>, field: &'static str) -> Result<Url> {
    let refused = || Error::new(Code::OauthUrlScheme, []).on(field);
    let url = Url::parse(required(address, field)?);
    let mut url = url.map_err(|cause| refused().caused_by(cause))?;
    let is_web = matches!(url.scheme(), "http" | "https") && url.has_host();
    if !is_web || !url.username().is_empty() || url.password().is_some() {
        return Err(refused());
    }
    url.set_fragment(None);
    Ok(url)
}

fn set(url: &Url, name: &str, value: &str) -> Result<Url> {
    let url = Url::parse(&with_query(url.as_str(), name, value));
    url.map_err(|cause| Error::new(Code::OauthUrlScheme, []).caused_by(cause))
}

fn required<'a>(text: Option<&'a Text>, field: &'static str) -> Result<&'a str> {
    let text = text
        .map(|text| &**text)
        .filter(|text| !text.trim().is_empty());
    text.ok_or_else(|| Error::new(Code::OauthMissing, [("field", field.to_owned())]))
}

/// Un serveur de jetons peut en citer un n'importe où dans sa réponse : seuls passent les noms.
fn without_values(event: Event) -> Event {
    let names = |headers: Vec<(String, Option<String>)>| {
        let names = headers.into_iter().map(|(name, _)| (name, None));
        names.collect()
    };
    match event {
        Event::Request {
            method, headers, ..
        } => Event::Request {
            method,
            url: None,
            headers: names(headers),
        },
        Event::Response {
            version,
            status,
            headers,
            discarded,
            ..
        } => Event::Response {
            version,
            status,
            reason: String::new(),
            headers: names(headers),
            discarded,
            // Rien ne reste à masquer.
            cookies: Vec::new(),
        },
        other => other,
    }
}

impl Grant {
    /// Adresses où [`obtain`] enverrait un `POST` avec ce jeton gardé, dans l'ordre : le renouvellement, puis la demande qui le
    /// remplace s'il est refusé. Vide : le jeton est encore bon, seul le navigateur sert, ou la configuration n'en permet aucun.
    pub fn obtaining(&self, held: Option<&Token>) -> Vec<Url> {
        if held.is_some_and(|token| !token.is_expired()) {
            return Vec::new();
        }
        let renewal = held.filter(|token| self.renews(token));
        let renewal = renewal.and_then(|_| self.address(Asked::Refresh).ok());
        let is_fetched = self.config.settings.auto_fetch_token != Some(false);
        let fetched = self.fetching().filter(|_| is_fetched);
        renewal.into_iter().chain(fetched).collect()
    }

    /// Celle où [`fetch`] en enverrait un.
    pub fn fetching(&self) -> Option<Url> {
        let is_asked = self.flow != OAuth2Flow::Implicit;
        self.address(Asked::Access).ok().filter(|_| is_asked)
    }

    fn renews(&self, token: &Token) -> bool {
        self.config.settings.auto_refresh_token == Some(true) && token.refresh.is_some()
    }

    /// Adresse d'une demande, paramètres ajoutés compris.
    fn address(&self, asked: Asked) -> Result<Url> {
        let config = &self.config;
        // Sans adresse propre au renouvellement, celle du jeton sert aux deux.
        let own = config.refresh_token_url.as_ref();
        let own = own.filter(|url| asked == Asked::Refresh && !url.trim().is_empty());
        let mut url = match own {
            Some(url) => server(Some(url), "refreshTokenUrl")?,
            None => server(config.access_token_url.as_ref(), "accessTokenUrl")?,
        };
        let added = self.added(asked);
        for one in added.filter(|one| one.placement == Some(Placement::Query)) {
            url.query_pairs_mut().append_pair(&one.name, &one.value);
        }
        Ok(url)
    }

    fn added(&self, asked: Asked) -> impl Iterator<Item = &AdditionalParameter> {
        let added = &self.config.additional_parameters;
        let added = match asked {
            Asked::Access => &added.access_token_request,
            Asked::Refresh => &added.refresh_token_request,
        };
        added.iter().filter(|one| !one.name.is_empty())
    }

    /// Met le jeton là où la configuration le demande, en en-tête ou dans l'adresse. La requête peut
    /// ensuite partir, et `Resolved::secrets` contient tous les jetons.
    pub fn place(&self, token: &Token, resolved: &mut Resolved) -> Result<()> {
        let chosen = self.chosen(token)?.expose();
        if let Some(name) = query_name(&self.config) {
            resolved.url = with_query(&resolved.url, name, chosen);
            // Sa forme envoyée : un serveur peut répéter l'adresse en l'encodant une fois de plus.
            let sent: String = form_urlencoded::byte_serialize(chosen.as_bytes()).collect();
            resolved.secrets.push(Secret::new(sent));
        } else {
            let prefix = self.config.token_config.placement.header.as_deref();
            // Pas le type annoncé par le serveur, qui n'en est pas toujours un (`bot`, `BearerToken`).
            let value = format!("{} {chosen}", prefix.unwrap_or(BEARER).trim());
            let headers = &mut resolved.headers;
            let is_held = |header: &&mut Header| header.name.eq_ignore_ascii_case(AUTHORIZATION);
            // La place que la résolution lui a gardée : l'envoi est celui de l'aperçu.
            match headers.iter_mut().find(is_held) {
                Some(held) => value.trim().clone_into(&mut held.value),
                None => headers.push(header(AUTHORIZATION, value.trim())),
            }
        }
        let held = [&token.refresh, &token.id].into_iter().flatten();
        resolved
            .secrets
            .extend([&token.access].into_iter().chain(held).cloned());
        resolved.grant = None;
        Ok(())
    }

    fn chosen<'a>(&self, token: &'a Token) -> Result<&'a Secret> {
        match self.config.token_config.source {
            Some(TokenSource::IdToken) => {
                let id = token.id.as_ref();
                id.ok_or_else(|| Error::new(Code::OauthIdToken, []))
            }
            Some(TokenSource::AccessToken) | None => Ok(&token.access),
        }
    }

    /// Désigne, sans rien révéler, ce qui décide du jeton : serveurs, client, compte, portée et paramètres
    /// ajoutés. À réunir avec la collection et l'environnement pour garder un jeton (D-AUTH-01).
    ///
    /// Ni `state`, différent à chaque envoi s'il cite une variable dynamique, ni la place du jeton, ni les
    /// réglages : en changer ne doit pas faire perdre un jeton encore bon.
    pub fn fingerprint(&self) -> [u8; 32] {
        let config = &self.config;
        let added = &config.additional_parameters;
        let mut digest = Context::new(&SHA256);
        // Longueur d'abord : deux champs voisins ne peuvent pas échanger un morceau.
        let mut add = |text: &str| {
            digest.update(&(text.len() as u64).to_le_bytes());
            digest.update(text.as_bytes());
        };
        add(self.flow.as_str());
        for text in [
            &config.authorization_url,
            &config.access_token_url,
            &config.refresh_token_url,
            &config.credentials.client_id,
            &config.credentials.client_secret,
            &config.resource_owner.username,
            &config.resource_owner.password,
            &config.scope,
            &config.token_config.id,
        ] {
            add(text.as_deref().unwrap_or_default());
        }
        for list in [&added.authorization_request, &added.access_token_request] {
            add(&list.len().to_string());
            for parameter in list {
                add(&parameter.name);
                add(parameter.placement.map_or("", Placement::as_str));
                add(&parameter.value);
            }
        }
        let mut fingerprint = [0; 32];
        fingerprint.copy_from_slice(digest.finish().as_ref());
        fingerprint
    }
}
