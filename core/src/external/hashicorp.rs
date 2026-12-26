//! HashiCorp Vault et OpenBao, moteur KV 1 et 2. Réponses relevées sur Vault 2.2.3 et OpenBao 2.7.4 : `fixtures/coffres/`.
//!
//! - **Le chemin est celui de l'API**, montage et `data/` compris, comme dans Bruno : un seul appel. Le serveur n'est interrogé sur
//!   ses moteurs que si ce chemin échoue, car il y manque peut-être `data/`, ou si rien ne dit que la réponse vient d'un moteur KV.
//! - **Une collection choisit ce chemin, et il part avec le jeton de l'utilisateur.** `auth/token/lookup-self` rendrait ce
//!   jeton, `identity/oidc/token/…` en ferait un autre : seul un moteur KV est lu, et un moteur inconnu ne l'est pas.
//! - **Le jeton ne va qu'au serveur réglé.** Un nœud en attente renvoie vers le nœud actif : la redirection n'est suivie que
//!   vers la même adresse, ou vers une de celles que l'utilisateur a ajoutées.
//! - Le texte d'un refus n'est jamais cité : il va dans la cause.

use super::{Access, TOGETHER, together};
use crate::error::{Code, Error, Result};
use crate::net::Event;
use crate::request::{Body, Header, HeaderOrigin, Resolved, Settings};
use crate::vars::Json;
use crate::vault::Secret;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as Turn;
use url::Url;
use zeroize::Zeroizing;

/// Réponse, en octets : un secret y tient en 1 Mio, plus son écriture en JSON.
const MAX_ANSWER: u64 = 4 << 20;
/// Pour chaque appel. Un serveur interne répond en quelques millisecondes.
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 3;
/// Tout sauf ce qui n'a aucun sens dans une adresse : ce qu'une collection écrit dans un segment n'y est qu'un nom.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
/// Montages que tout serveur a, et qui ne gardent aucun secret d'équipe.
const RESERVED: [&str; 4] = ["auth", "cubbyhole", "identity", "sys"];

/// Serveur Vault ou OpenBao.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Server {
    /// Comme `VAULT_ADDR` : `https://vault.exemple:8200`.
    pub address: String,
    /// Autres nœuds du même serveur, de même forme : le jeton peut y suivre une redirection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub login: Login,
}

/// Comment s'y connecter. `mount` : où la méthode est montée, si ce n'est pas sous son nom.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum Login {
    /// Jeton, au coffre local. Renouvelable, il l'est quand il approche de sa fin.
    Token,
    AppRole {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mount: Option<String>,
        #[serde(rename = "roleId")]
        role_id: String,
    },
    UserPass {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mount: Option<String>,
        username: String,
    },
    Ldap {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mount: Option<String>,
        username: String,
    },
}

impl Login {
    pub(super) fn credential(&self) -> &'static str {
        match self {
            Self::Token => "token",
            Self::AppRole { .. } => "secret_id",
            Self::UserPass { .. } | Self::Ldap { .. } => "password",
        }
    }
}

/// Connexion ouverte à un serveur.
#[derive(Clone)]
pub(super) struct Session {
    token: Secret,
    /// À renouveler dès lors. `None` : pas renouvelable, ou le serveur ne l'a pas dit.
    renew_at: Option<Instant>,
    /// `None` : sans fin connue.
    until: Option<Instant>,
}

/// Lit ces chemins, dans l'ordre. `session` : celle de ce compte, ouverte au besoin.
pub(super) async fn read(
    server: &Server,
    credential: Option<&Secret>,
    access: &Access<'_>,
    session: &Turn<Option<Session>>,
    locations: &[&str],
) -> Vec<Result<Secret>> {
    let link = match Link::new(server, credential, access) {
        Ok(link) => link,
        Err(error) => return vec![Err(error); locations.len()],
    };
    let (token, is_new) = match link.token(session).await {
        Ok(opened) => opened,
        Err(error) => return vec![Err(error); locations.len()],
    };
    let mut read = link.read_all(&token, locations).await;
    let is_refused =
        |one: &Result<Secret>| matches!(one, Err(error) if error.code == Code::ExternalToken);
    let refused: Vec<_> = (0..read.len())
        .filter(|&at| is_refused(&read[at]))
        .collect();
    if is_new || refused.is_empty() {
        return read;
    }
    // Expiré ou révoqué depuis qu'il a servi : une nouvelle connexion, une seule fois.
    session.lock().await.take_if(|held| held.token == token);
    let again: Vec<_> = refused.iter().map(|&at| locations[at]).collect();
    let again = match link.token(session).await {
        Ok((token, _)) => link.read_all(&token, &again).await,
        Err(error) => vec![Err(error); again.len()],
    };
    for (at, result) in refused.into_iter().zip(again) {
        read[at] = result;
    }
    read
}

struct Link<'a> {
    server: &'a Server,
    credential: &'a Secret,
    access: &'a Access<'a>,
    base: Url,
    /// Adresses où le jeton peut aller.
    trusted: Vec<url::Origin>,
}

struct Asked<'a> {
    method: &'a str,
    /// Après `/v1/`, encodé.
    path: String,
    query: Option<&'a str>,
    token: Option<&'a Secret>,
    body: Option<Value>,
}

struct Answer {
    status: u16,
    /// `None` : pas du JSON.
    json: Option<Json>,
    text: Zeroizing<String>,
}

/// Moteur monté là où mène un chemin.
struct Mount {
    kind: String,
    /// Moteur KV 2 : rang du `data/` que veut son API, après le chemin du montage.
    data_at: Option<usize>,
}

impl<'a> Link<'a> {
    fn new(
        server: &'a Server,
        credential: Option<&'a Secret>,
        access: &'a Access<'a>,
    ) -> Result<Self> {
        let base = address(&server.address)?;
        let nodes = server.nodes.iter().map(|node| Ok(address(node)?.origin()));
        let trusted = [Ok(base.origin())]
            .into_iter()
            .chain(nodes)
            .collect::<Result<_>>()?;
        let credential = credential.filter(|one| is_sendable(one));
        Ok(Self {
            server,
            credential: credential.ok_or_else(|| Error::new(Code::ExternalCredential, []))?,
            access,
            base,
            trusted,
        })
    }

    /// Jeton à employer maintenant. Vrai s'il vient d'être obtenu : refusé, en redemander un n'y changerait rien.
    async fn token(&self, session: &Turn<Option<Session>>) -> Result<(Secret, bool)> {
        let mut session = session.lock().await;
        let now = Instant::now();
        session.take_if(|held| held.until.is_some_and(|until| until <= now));
        let mut is_new = false;
        // Une copie : une lecture abandonnée pendant le renouvellement perdrait sinon une session qu'un SecretID à usage unique ne
        // rouvrirait pas.
        let mut held = match session.clone() {
            Some(held) => held,
            None => {
                is_new = true;
                self.log_in().await?
            }
        };
        if held.renew_at.is_some_and(|at| at <= Instant::now()) {
            // Un refus n'empêche pas de s'en servir jusqu'à sa fin.
            let asked = self.asked("POST", "auth/token/renew-self", Some(&held.token));
            match self.call(asked).await.map(|answer| self.opened(&answer)) {
                Ok(Some(renewed)) => held = renewed,
                _ => held.renew_at = None,
            }
        }
        let token = held.token.clone();
        *session = Some(held);
        Ok((token, is_new))
    }

    async fn log_in(&self) -> Result<Session> {
        let secret = self.credential.expose();
        let (mount, usual, path, body) = match &self.server.login {
            Login::Token => return self.look_up().await,
            Login::AppRole { mount, role_id } => {
                let body = json!({ "role_id": role_id, "secret_id": secret });
                (mount, "approle", String::new(), body)
            }
            Login::UserPass { mount, username } => {
                let path = format!("/{}", encoded(username));
                (mount, "userpass", path, json!({ "password": secret }))
            }
            Login::Ldap { mount, username } => {
                let path = format!("/{}", encoded(username));
                (mount, "ldap", path, json!({ "password": secret }))
            }
        };
        let mount = mount.as_deref().unwrap_or(usual);
        let mount = joined(&segments(mount.trim_matches('/'))?);
        let answer = self
            .call(Asked {
                method: "POST",
                path: format!("auth/{mount}/login{path}"),
                query: None,
                token: None,
                body: Some(body),
            })
            .await?;
        match self.opened(&answer) {
            Some(session) => Ok(session),
            // Un second facteur demandé vaut aussi un refus : le jeton rendu est vide.
            None if matches!(answer.status, 200 | 400 | 401 | 403 | 404) => {
                Err(answer.refused(Code::ExternalLogin))
            }
            None => Err(answer.failure()),
        }
    }

    /// Un jeton dont ni la durée ni les droits ne se lisent sert quand même : sa politique peut ne permettre que les secrets.
    async fn look_up(&self) -> Result<Session> {
        let asked = self.asked("GET", "auth/token/lookup-self", Some(self.credential));
        let answer = self.call(asked).await?;
        if !answer.is_success() {
            let failure = answer.failure();
            if failure.code != Code::ExternalDenied {
                return Err(failure);
            }
        }
        // `ttl` vaut 0 pour un jeton sans fin, mais aussi dans la dernière seconde d'un autre, qui a une date.
        let ends = answer.text(&["data", "expire_time"]).is_some();
        let seconds = |name| answer.number(&["data", name]).map(Duration::from_secs);
        let left = seconds("ttl").filter(|left| ends || !left.is_zero());
        let half = seconds("creation_ttl").map(|whole| whole / 2);
        let is_renewable = answer.is_true(&["data", "renewable"]);
        let due = left.zip(half).filter(|_| is_renewable);
        let due = due.map(|(left, half)| left.saturating_sub(half));
        Ok(Session::new(self.credential.clone(), left, due))
    }

    /// Session que décrit la réponse à une connexion ou à un renouvellement.
    fn opened(&self, answer: &Answer) -> Option<Session> {
        let token = answer.text(&["auth", "client_token"])?;
        let token = Some(Secret::new(token)).filter(is_sendable)?;
        let left = answer.number(&["auth", "lease_duration"]);
        let left = left.filter(|&seconds| seconds > 0).map(Duration::from_secs);
        let is_renewable = answer.is_true(&["auth", "renewable"]);
        let due = left.map(|left| left / 2).filter(|_| is_renewable);
        Some(Session::new(token, left, due))
    }

    async fn read_all(&self, token: &Secret, locations: &[&str]) -> Vec<Result<Secret>> {
        let mut read = Vec::with_capacity(locations.len());
        for group in locations.chunks(TOGETHER) {
            read.extend(together(group.iter().map(|one| self.read(token, one))).await);
        }
        read
    }

    async fn read(&self, token: &Secret, location: &str) -> Result<Secret> {
        let (path, version) = place(location)?;
        let mut path = segments(&path)?;
        if RESERVED.contains(&path[0]) {
            return Err(Error::new(Code::ExternalEngine, []));
        }
        let answer = self.get(token, &path, version).await?;
        let refusal = match self.content(token, &path, &answer).await {
            Err(refusal) => refusal,
            read => return read,
        };
        // Copié de `vault kv get`, un chemin n'a pas le `data/` que veut l'API d'un moteur KV 2.
        if !matches!(refusal.code, Code::ExternalMissing | Code::ExternalDenied) {
            return Err(refusal);
        }
        let data_at = match self.mount(token, &path).await? {
            Some(mount) => mount.data_at,
            // Le serveur vient de dire que c'est un moteur KV 2, sans dire où : presque toujours au premier segment.
            None => answer.at(&["warnings"]).filter(Json::is_list).map(|_| 1),
        };
        // Il l'a peut-être : le secret, lui, manque vraiment. Un autre segment `data` est au secret.
        let lacks_data = |&at: &usize| path.get(at).is_some_and(|part| *part != "data");
        let Some(data_at) = data_at.filter(lacks_data) else {
            return Err(refusal);
        };
        path.insert(data_at, "data");
        let answer = self.get(token, &path, version).await?;
        self.content(token, &path, &answer).await
    }

    /// Objet rangé à ce chemin, tel que le serveur l'écrit.
    async fn content(&self, token: &Secret, path: &[&str], answer: &Answer) -> Result<Secret> {
        if !answer.is_success() {
            return Err(answer.failure());
        }
        let found = |path: &[&str]| answer.at(path).is_some();
        let is_versioned =
            found(&["data", "metadata", "version"]) && found(&["data", "metadata", "created_time"]);
        let data = match is_versioned {
            true => answer.at(&["data", "data"]),
            false => answer.at(&["data"]),
        };
        let data = data.filter(Json::is_object);
        let data = data.ok_or_else(|| answer.refused(Code::ExternalAnswer))?;
        let kind = answer.text(&["mount_type"]).filter(|kind| !kind.is_empty());
        let is_kv = |kind: String| matches!(&*kind, "kv" | "generic");
        let is_kv = match kind {
            Some(kind) => is_kv(kind),
            // OpenBao et les anciens Vault ne le disent pas. Un jeton qui lit un chemin peut demander quel moteur y répond.
            None if !is_versioned => {
                let mount = self.mount(token, path).await?;
                mount.is_some_and(|mount| is_kv(mount.kind))
            }
            None => true,
        };
        match is_kv {
            true => Ok(Secret::new(data.text())),
            false => Err(Error::new(Code::ExternalEngine, [])),
        }
    }

    /// `None` : ce jeton ne peut pas le demander, ou rien n'est monté là.
    async fn mount(&self, token: &Secret, path: &[&str]) -> Result<Option<Mount>> {
        let asked = [&["sys", "internal", "ui", "mounts"], path].concat();
        let answer = self.get(token, &asked, None).await?;
        let (Some(own), Some(kind)) = (
            answer.text(&["data", "path"]),
            answer.text(&["data", "type"]),
        ) else {
            return Ok(None);
        };
        let own: Vec<_> = own.split('/').filter(|part| !part.is_empty()).collect();
        let version = answer.text(&["data", "options", "version"]);
        let is_versioned = kind == "kv" && version.is_some_and(|version| version == "2");
        let data_at = (is_versioned && path.starts_with(&own)).then_some(own.len());
        Ok(Some(Mount { kind, data_at }))
    }

    async fn get(&self, token: &Secret, path: &[&str], query: Option<&str>) -> Result<Answer> {
        let asked = Asked {
            query,
            ..self.asked("GET", joined(path), Some(token))
        };
        self.call(asked).await
    }

    fn asked<'t>(
        &self,
        method: &'t str,
        path: impl Into<String>,
        token: Option<&'t Secret>,
    ) -> Asked<'t> {
        Asked {
            method,
            path: path.into(),
            query: None,
            token,
            body: None,
        }
    }

    async fn call(&self, asked: Asked<'_>) -> Result<Answer> {
        let base = self.base.as_str().trim_end_matches('/');
        let mut url = address(&format!("{base}/v1/{}", asked.path))?;
        url.set_query(asked.query);
        for _ in 0..=MAX_REDIRECTS {
            let location = Mutex::new(None);
            let note = |event| {
                if let Event::Response { headers, .. } = event {
                    let mut headers = headers.into_iter();
                    let found = headers.find(|(name, _)| name == "location");
                    *location.lock().unwrap_or_else(PoisonError::into_inner) =
                        found.and_then(|(_, value)| value);
                }
            };
            let request = self.request(&asked, &url);
            let (status, body) = self.access.client.read(&request, MAX_ANSWER, &note).await?;
            let body = Zeroizing::new(body);
            let location = location
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner);
            match location.filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308)) {
                Some(location) => url = self.next(&url, &location)?,
                None => return Ok(Answer::new(status, &body)),
            }
        }
        Err(Error::new(
            Code::NetRedirectLimit,
            [("max", MAX_REDIRECTS.to_string())],
        ))
    }

    /// Où mène une redirection, si le jeton peut y aller.
    fn next(&self, from: &Url, location: &str) -> Result<Url> {
        let unusable = |cause| Error::new(Code::NetRedirectTarget, []).caused_by(cause);
        let next = from.join(location).map_err(unusable)?;
        match self.trusted.contains(&next.origin()) {
            true => Ok(next),
            // Cette adresse ne se montre pas : le serveur l'écrit après avoir reçu le jeton, et peut l'y mettre, encodé ou découpé.
            false => Err(Error::new(Code::ExternalRedirect, [])),
        }
    }

    fn request(&self, asked: &Asked<'_>, url: &Url) -> Resolved {
        let header = |name, value: &str| Header {
            sensitive: true,
            ..Header::automatic(name, value.to_owned(), HeaderOrigin::Auth)
        };
        // Un agent Vault peut l'exiger ; le client officiel l'envoie toujours.
        let mut headers = vec![header("X-Vault-Request", "true")];
        let namespace = self
            .server
            .namespace
            .as_deref()
            .filter(|name| !name.is_empty());
        headers.extend(namespace.map(|name| header("X-Vault-Namespace", name)));
        headers.extend(
            asked
                .token
                .map(|token| header("X-Vault-Token", token.expose())),
        );
        let body = match &asked.body {
            Some(body) => (
                Body::Bytes(body.to_string().into()),
                Some("application/json"),
            ),
            None => (Body::Empty, None),
        };
        let defaults = self.access.defaults;
        let settings = Settings {
            timeout: Some(TIMEOUT),
            redirects: None,
            forward_auth: false,
            verify_tls: true,
            insecure: None,
            allowed_sessions: defaults.allowed_sessions.clone(),
        };
        Resolved::own(
            (asked.method, url),
            headers,
            body,
            &defaults.proxy,
            settings,
        )
    }
}

impl Session {
    fn new(token: Secret, left: Option<Duration>, due: Option<Duration>) -> Self {
        let now = Instant::now();
        Self {
            token,
            renew_at: due.and_then(|due| now.checked_add(due)),
            until: left.and_then(|left| now.checked_add(left)),
        }
    }
}

impl Answer {
    fn new(status: u16, body: &[u8]) -> Self {
        let text = Zeroizing::new(String::from_utf8_lossy(body).into_owned());
        Self {
            status,
            json: Json::parse(&text),
            text,
        }
    }

    fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    fn at(&self, path: &[&str]) -> Option<Json> {
        let path: Vec<_> = path.iter().map(|&key| Cow::Borrowed(key)).collect();
        self.json.as_ref()?.at(&path, &mut 0)
    }

    fn text(&self, path: &[&str]) -> Option<String> {
        Some(self.at(path)?)
            .filter(Json::is_text)
            .map(|json| json.text())
    }

    fn number(&self, path: &[&str]) -> Option<u64> {
        self.at(path)?.text().parse().ok()
    }

    fn is_true(&self, path: &[&str]) -> bool {
        self.at(path).is_some_and(|json| json.text() == "true")
    }

    /// Ce que veut dire ce refus.
    ///
    /// Un jeton inconnu, faux, expiré ou révoqué donne « invalid token » (Vault) ou « permission denied » seul (OpenBao, anciens
    /// Vault) ; un droit qui manque, la même chose dans une liste d'erreurs.
    fn failure(&self) -> Error {
        let errors = self
            .at(&["errors"])
            .map(|errors| errors.leaves())
            .unwrap_or_default();
        let says = |text: &str| errors.iter().any(|error| error.contains(text));
        let is_unknown =
            says("invalid token") || errors.iter().any(|one| one == "permission denied");
        self.refused(match self.status {
            403 if is_unknown => Code::ExternalToken,
            403 => Code::ExternalDenied,
            404 => Code::ExternalMissing,
            503 if says("sealed") => Code::ExternalSealed,
            _ => {
                let status = ("status", self.status.to_string());
                return Error::new(Code::ExternalStatus, [status]);
            }
        })
    }

    /// Le texte du serveur ne se montre pas : un refus peut citer ce qu'il a reçu.
    fn refused(&self, code: Code) -> Error {
        let error = Error::new(code, []);
        match self.is_success() {
            true => error,
            false => error.caused_by(self.text.to_string()),
        }
    }
}

/// `http` ou `https`, un hôte, ni identifiant, ni paramètre.
fn address(written: &str) -> Result<Url> {
    let refused = || Error::new(Code::ExternalAddress, []);
    let url = Url::parse(written.trim()).map_err(|cause| refused().caused_by(cause))?;
    let is_plain = url.query().is_none() && url.fragment().is_none();
    let is_anonymous = url.username().is_empty() && url.password().is_none();
    let is_web = matches!(url.scheme(), "http" | "https") && url.has_host();
    let is_usable = is_web && is_plain && is_anonymous;
    is_usable.then_some(url).ok_or_else(refused)
}

/// Un saut de ligne, collé avec un jeton, ajouterait un en-tête.
fn is_sendable(secret: &Secret) -> bool {
    let text = secret.expose();
    !text.trim().is_empty() && !text.contains(char::is_control)
}

/// Chemin et version que désigne cet emplacement. Bruno le colle à l'adresse du serveur : une barre de tête, un chemin déjà encodé et
/// `?version=2` y sont donc permis. Aucun autre paramètre : `?list=true` ne lirait pas un secret.
fn place(location: &str) -> Result<(Cow<'_, str>, Option<&str>)> {
    let refused = || Error::new(Code::ExternalLocation, []);
    let (path, query) = match location.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (location, None),
    };
    let version = query.map(|query| query.strip_prefix("version=").unwrap_or_default());
    if version.is_some_and(|rank| rank.is_empty() || !rank.bytes().all(|c| c.is_ascii_digit())) {
        return Err(refused());
    }
    let path = path.strip_prefix('/').unwrap_or(path);
    // Décodé avant tout contrôle, comme le fera le serveur : `%2e%2e%2f` y vaut `../`.
    let path = percent_decode_str(path).decode_utf8();
    Ok((path.map_err(|_| refused())?, query))
}

/// Un chemin et ses segments. Le serveur suivrait `..`, `.` et une barre de trop, par une redirection.
fn segments(path: &str) -> Result<Vec<&str>> {
    let segments: Vec<_> = path.split('/').collect();
    match segments.iter().all(|part| !["", ".", ".."].contains(part)) {
        true => Ok(segments),
        false => Err(Error::new(Code::ExternalLocation, [])),
    }
}

fn joined(segments: &[&str]) -> String {
    let segments: Vec<_> = segments.iter().map(|segment| encoded(segment)).collect();
    segments.join("/")
}

fn encoded(segment: &str) -> String {
    utf8_percent_encode(segment, SEGMENT).to_string()
}
