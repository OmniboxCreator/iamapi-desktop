//! Règles de redirection : celles des navigateurs (norme Fetch), sans fuite d'authentification.

use super::Head;
use super::endpoint::{Endpoint, is_loopback};
use super::message::{is_one_of, is_sensitive};
use super::servers::covers;
use super::sign::Signature;
use crate::cookies::{self, Jar, SiteContext};
use crate::error::{Code, Error, Result};
use crate::request::url::without_pairs;
use crate::request::{Body, Header, HeaderOrigin, Resolved};
use percent_encoding::{CONTROLS, percent_encode};
use url::{Url, form_urlencoded};
use zeroize::Zeroizing;

/// Une étape : ce qui part, et vers où.
#[derive(Clone)]
pub(super) struct Step {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    pub has_body: bool,
    /// Octets exacts de l'en-tête `Cookie` tiré du bocal. `headers` ne porte que du texte.
    pub cookie: Option<Zeroizing<Vec<u8>>>,
    /// À signer avant de partir : voir `sign`. Faux pour toujours après une redirection vers une autre origine.
    pub is_signed: bool,
    /// Répond au défi du serveur. Faux pour toujours après une redirection vers une autre origine, même acceptée ailleurs.
    pub logs_in: bool,
    pub signature: Signature,
}

impl Step {
    pub fn first(request: &Resolved) -> Self {
        Self {
            method: request.method.clone(),
            url: request.url.clone(),
            headers: request.headers.clone(),
            has_body: true,
            cookie: None,
            is_signed: request.signing.is_some(),
            logs_in: request.login.is_some(),
            signature: Signature::default(),
        }
    }

    /// Ce qui part vraiment : cette étape et les cookies du bocal pour son adresse. Celle-ci n'est pas
    /// modifiée : ils ne doivent pas suivre jusqu'à la redirection suivante.
    ///
    /// Un en-tête `Cookie` écrit par l'utilisateur les remplace tous.
    pub fn with_cookies(&self, jar: Option<&Jar>, is_same_site: bool) -> Result<Self> {
        let mut sent = self.clone();
        let is_written = |header: &Header| header.name.eq_ignore_ascii_case(cookies::HEADER);
        let Some(jar) = jar.filter(|_| !self.headers.iter().any(is_written)) else {
            return Ok(sent);
        };
        let context = SiteContext::new(is_same_site, &self.method);
        sent.cookie = jar.line(&self.location()?, context);
        let shown = sent.cookie.as_deref().map(|line| cookies::header(line));
        sent.headers.extend(shown);
        Ok(sent)
    }

    /// Range les cookies de cette réponse.
    pub fn remember(&self, jar: &Jar, head: &Head) -> Result<()> {
        let url = self.location()?;
        let received = head.headers.iter();
        for (_, value) in received.filter(|(name, _)| name == "set-cookie") {
            jar.receive(&url, value);
        }
        Ok(())
    }

    pub fn is_same_site(&self, other: &Self) -> Result<bool> {
        Ok(cookies::same_site(&self.location()?, &other.location()?))
    }

    /// Un serveur recopie volontiers dans `Location` ce qu'il a reçu : vers une autre origine, l'adresse perd les
    /// paramètres d'OAuth 1.0 que portait celle de l'étape signée `sent`. Une paire qu'elle ne portait pas reste.
    pub fn unsigned(&mut self, sent: &Self) {
        let (_, query) = sent.url.split_once('?').unwrap_or_default();
        let pairs = form_urlencoded::parse(query.as_bytes());
        let signed: Vec<_> = pairs
            .filter(|(name, _)| name.starts_with("oauth_"))
            .collect();
        let is_signed = |name: &str, value: &str| {
            let mut signed = signed.iter();
            signed.any(|(one, other)| one == name && other == value)
        };
        self.url = without_pairs(&self.url, is_signed);
    }

    /// Adresse telle que la lit un navigateur : c'est elle que visent les cookies.
    fn location(&self) -> Result<Url> {
        Url::parse(&self.url).map_err(|cause| Error::new(Code::NetUrl, []).caused_by(cause))
    }
}

/// Décrivent le corps : partent avec lui.
const BODY_HEADERS: [&str; 6] = [
    "content-encoding",
    "content-language",
    "content-length",
    "content-location",
    "content-type",
    "transfer-encoding",
];

/// Étape suivante et noms des en-têtes retirés, ou `None` si cette réponse est la dernière.
///
/// Comme dans un navigateur, le corps suit quand la méthode ne change pas : [`keep_secrets`] dit ensuite s'il en a le droit.
pub(super) fn next(
    step: &Step,
    head: &Head,
    forward_auth: bool,
) -> Result<Option<(Step, Vec<String>)>> {
    let Some(location) = location(head) else {
        return Ok(None);
    };
    // La bibliothèque `url` suit la norme des navigateurs, y compris pour une adresse relative.
    // Ses erreurs ne citent pas l'adresse.
    let unusable = |cause| Error::new(Code::NetRedirectTarget, []).caused_by(cause);
    let base = Url::parse(&step.url).map_err(unusable)?;
    let mut target = base.join(&location).map_err(unusable)?;
    target.set_fragment(None);
    let refused = |cause: Error| Error::new(Code::NetRedirectTarget, []).caused_by(cause);
    let (endpoint, _) = Endpoint::parse(target.as_str()).map_err(refused)?;

    let mut next = step.clone();
    next.url = target.into();
    let is_post = step.method == "POST";
    let is_read = matches!(step.method.as_str(), "GET" | "HEAD");
    if (matches!(head.status, 301 | 302) && is_post) || (head.status == 303 && !is_read) {
        next.method = "GET".to_owned();
        next.has_body = false;
        next.headers.retain(|header| {
            header.origin != HeaderOrigin::Body && !is_one_of(&header.name, &BODY_HEADERS)
        });
    }
    let mut removed = Vec::new();
    if Endpoint::parse(&step.url)?.0 != endpoint {
        for header in &mut next.headers {
            if header.name.eq_ignore_ascii_case("host") {
                header.value = endpoint.host_header();
                // Tiré d'un secret ou non, l'ancien hôte n'y est plus : l'en-tête n'a pas à être retiré.
                header.sensitive = false;
            }
        }
        // Une signature ou une session ne vaut que pour son serveur : un autre ne la reçoit pas, même à la demande de
        // l'utilisateur. Comme dans Bruno, ni aucun en-tête d'AWS.
        let is_signing = |header: &Header| {
            let name = header.name.to_ascii_lowercase();
            let is_auth = header.origin == HeaderOrigin::Auth;
            is_auth && step.logs_in || step.is_signed && (is_auth || name.starts_with("x-amz-"))
        };
        let is_dropped =
            |header: &mut Header| is_signing(header) || !forward_auth && is_sensitive(header);
        let dropped = next.headers.extract_if(.., is_dropped);
        removed = dropped.map(|header| header.name).collect();
        next.is_signed = false;
        next.logs_in = false;
    }
    Ok(Some((next, removed)))
}

/// Un corps ou un en-tête qui porte un secret ne quitte son serveur que pour l'un de ceux que l'utilisateur a acceptés, ou pour le même
/// passé en TLS : voir [`Resolved::body_servers`]. Un en-tête sensible n'est encore là que si `forward_auth` le garde, un réglage que
/// la collection choisit seule.
pub(super) fn keep_secrets(step: &Step, next: &Step, request: &Resolved) -> Result<()> {
    let [from, to] = [step, next].map(|step| Endpoint::parse(&step.url));
    let (from, to) = (from?.0, to?.0);
    let is_here = is_loopback(&from.host) && is_loopback(&to.host);
    let (from, to) = (from.origin(), to.origin());
    if is_here || covers(&from, &to) {
        return Ok(());
    }
    let has_header = next.headers.iter().any(is_sensitive);
    let has_body = next.has_body && !matches!(request.body, Body::Empty);
    let body = request.body_servers.iter().filter(|_| has_body);
    let headers = request.header_servers.iter().filter(|_| has_header);
    let is_accepted = |servers: &Vec<String>| servers.iter().any(|one| covers(one, &to));
    match body.chain(headers).all(is_accepted) {
        true => Ok(()),
        false => Err(Error::new(Code::NetRedirectSecret, [("server", to)])),
    }
}

/// Sans adresse, un statut 3xx est une réponse comme une autre.
fn location(head: &Head) -> Option<String> {
    if !matches!(head.status, 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    let mut headers = head.headers.iter();
    let (_, value) = headers.find(|(name, _)| name.eq_ignore_ascii_case("location"))?;
    Some(target(value)).filter(|text| !text.is_empty())
}

/// `Location` tel qu'il est suivi, et montré par [`super::Event::Response`] : un appelant en déduit la même adresse.
/// Hors UTF-8, chaque octet est encodé : le remplacer mènerait à une autre ressource.
pub(super) fn target(value: &[u8]) -> String {
    match std::str::from_utf8(value) {
        Ok(text) => text.to_owned(),
        Err(_) => percent_encode(value, CONTROLS).to_string(),
    }
}
