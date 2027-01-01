//! Répondre au défi d'un serveur ou d'un proxy : Digest, NTLM et Negotiate (F-AUTH-12, F-AUTH-13, F-AUTH-20, F-NET-12).
//!
//! - NTLM authentifie une connexion, pas une requête : ses messages 2 et 3 passent sur la même. Si le serveur la ferme entre les deux,
//!   c'est une erreur, jamais une reprise.
//! - Un jeton Kerberos est complet d'emblée : il part avec la première requête. NTLM et Digest attendent qu'on les demande.
//! - La session ouverte est un secret : y répondre donne à un serveur de quoi essayer le mot de passe Windows. Elle ne sert qu'aux
//!   adresses que l'utilisateur a acceptées ([`crate::request::Settings::allowed_sessions`]), et au proxy du système.
//! - Aucun message ne sort d'ici autrement que sur le réseau : un événement n'en dit que la méthode.

pub(super) mod binding;
pub(super) mod challenge;
pub(super) mod digest;
#[cfg(not(windows))]
mod gss;
#[cfg(not(windows))]
mod ntlm;
#[cfg(windows)]
mod sspi;

use super::endpoint::Endpoint;
use super::trace::{Event, Trace};
use crate::error::{Code, Error, Result};
use crate::request::{LoginMethod, ManualProxy, Proxy, ProxyKind, ProxyMethod, Resolved, Settings};
use crate::vault::{MASK, Secret};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use challenge::{Offer, offers};
use digest::{Asked, Challenge};
use http::HeaderMap;
use zeroize::Zeroizing;

pub(super) const AUTHORIZATION: &str = "Authorization";
pub(super) const PROXY_AUTHORIZATION: &str = "Proxy-Authorization";

/// Refus d'une même étape suivis d'un nouvel essai, au plus. NTLM en prend deux, un nonce périmé un de plus ; un serveur qui défie
/// sans fin s'arrête là.
const MAX_ROUNDS: u32 = 6;
/// En octets : au-delà, le jeton d'un serveur n'en est pas un, et le masquer coûterait trop cher.
const MAX_TOKEN: usize = 64 * 1024;

/// Contexte d'authentification du système. Appels bloquants, parfois longs : Kerberos interroge le contrôleur de domaine.
trait Mechanism: Send {
    fn step(&mut self, challenge: Option<&[u8]>) -> Result<Vec<u8>>;
}

/// Ce qu'il faut pour en ouvrir un.
#[derive(Clone)]
struct Opening {
    is_negotiate: bool,
    /// `None` : session ouverte.
    account: Option<(String, Secret)>,
    /// Serveur ou proxy, sans port : le nom de service est `HTTP/<hôte>`.
    host: String,
    /// Voir [`binding`].
    binding: Option<Vec<u8>>,
    /// Hôte à citer dans une erreur.
    shown: String,
}

/// Ce qui a répondu au défi d'un serveur ou d'un proxy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginUsed {
    /// `Digest`, `NTLM` ou `Kerberos`.
    pub protocol: &'static str,
    /// Negotiate était demandé, et Windows a employé NTLM faute de ticket Kerberos : à signaler à l'utilisateur.
    pub is_fallback: bool,
}

/// Valeur à mettre dans `Authorization` ou `Proxy-Authorization`.
pub(super) struct Token {
    pub value: Zeroizing<Vec<u8>>,
    /// Un refus suivra à coup sûr : la requête part sans son corps.
    pub is_first: bool,
}

enum State {
    /// Rien n'est parti sur cette connexion.
    Fresh,
    /// Notre message est parti. `is_final` : il ne reste rien à négocier.
    Waiting {
        mechanism: Box<dyn Mechanism>,
        is_final: bool,
    },
    /// Le serveur y a répondu : à nous.
    Challenged(Box<dyn Mechanism>, Vec<u8>),
    /// Cette connexion est authentifiée, ou n'a pas besoin de l'être.
    Settled,
}

/// Dialogue avec un serveur, pour toutes les étapes d'une même origine, ou avec un proxy, pour une étape.
pub(super) struct Dialogue {
    is_proxy: bool,
    /// `None` : la session ouverte, par la méthode que le proxy proposera.
    method: Option<LoginMethod>,
    opening: Opening,
    state: State,
    /// Refus reçus à cette étape.
    rounds: u32,
    /// Cette authentification a été réclamée à cette étape, ou est partie complète.
    is_demanded: bool,
    challenge: Option<Challenge>,
    /// Ce défi date d'une étape précédente : son nonce a pu vieillir.
    is_challenge_old: bool,
    pub used: Option<LoginUsed>,
    /// Jetons partis et reçus à cette étape, à masquer.
    pub secrets: Vec<Secret>,
    /// Proxy qu'a choisi un script saisi dans les réglages, et que l'utilisateur n'a pas accepté pour sa session : à dire s'il la demande.
    unconfirmed: Option<Error>,
}

impl Dialogue {
    /// Avec le serveur de cette requête, si elle a une authentification par défi. Refuse avant tout contact la session que
    /// l'utilisateur n'a pas acceptée pour lui.
    pub fn with_server(request: &Resolved) -> Result<Option<Self>> {
        let Some(login) = &request.login else {
            return Ok(None);
        };
        let (endpoint, _) = Endpoint::parse(&request.url)?;
        if login.account.is_none() && !is_allowed(&request.settings, &endpoint) {
            return Err(unconfirmed(login.is_host_secret, &endpoint));
        }
        let mut dialogue = Self::new(false, Some(login.method), login.account.clone(), &endpoint);
        dialogue.hide_host(login.is_host_secret);
        Ok(Some(dialogue))
    }

    fn new(
        is_proxy: bool,
        method: Option<LoginMethod>,
        account: Option<(String, Secret)>,
        endpoint: &Endpoint,
    ) -> Self {
        let host = endpoint.host.to_string();
        let host = host.trim_matches(['[', ']']).trim_end_matches('.');
        Self {
            is_proxy,
            method,
            opening: Opening {
                is_negotiate: false,
                account,
                host: host.to_owned(),
                binding: None,
                shown: host.to_owned(),
            },
            state: State::Fresh,
            rounds: 0,
            is_demanded: false,
            challenge: None,
            is_challenge_old: false,
            used: None,
            secrets: Vec::new(),
            unconfirmed: None,
        }
    }

    /// Sans son port, son point final ni ses crochets, un hôte tiré d'un secret ne serait pas reconnu par le masquage de l'appelant.
    fn hide_host(&mut self, is_secret: bool) {
        if is_secret {
            self.opening.shown = MASK.to_owned();
        }
    }

    /// Nouvelle étape vers la même origine. Elle peut ne rien demander : un premier message NTLM, qui part sans corps, y serait
    /// exécuté.
    pub fn restart(&mut self) {
        self.rounds = 0;
        self.is_demanded = false;
        self.is_challenge_old = self.challenge.is_some();
        self.used = None;
        self.secrets.clear();
    }

    /// Nouvelle connexion : tout y est à recommencer. `certificate` : celui de ce serveur ou de ce proxy, en TLS.
    pub fn connected(&mut self, certificate: Option<&[u8]>) {
        self.state = State::Fresh;
        self.opening.binding = certificate.and_then(binding::tls_server_end_point);
    }

    /// Envoie NTLM sans attendre qu'on le demande : CONNECT n'a pas de corps, et n'exécute rien.
    pub fn demand(&mut self) {
        self.is_demanded = true;
    }

    /// Un refus peut encore venir de ce côté : le corps attend. Pas pour un proxy du système, qui d'ordinaire ne demande rien : sa
    /// requête part telle quelle, et une seconde fois s'il la refuse. Le serveur n'en voit qu'une.
    pub fn is_uncertain(&self) -> bool {
        self.method.is_some() && !self.is_demanded
    }

    /// Ce serveur ou ce proxy a déjà répondu à cette étape, par un refus.
    pub fn has_begun(&self) -> bool {
        self.rounds > 0
    }

    /// Un message du serveur attend sa réponse, sur cette connexion et aucune autre.
    pub fn is_midway(&self) -> bool {
        matches!(self.state, State::Challenged(..))
    }

    /// La requête sans son corps est passée : rien n'était protégé, ou plus rien ne l'est.
    pub fn settle(&mut self) {
        self.state = State::Settled;
    }

    /// Ce qu'il faut joindre au prochain message. `None` : rien, ou rien encore.
    pub async fn token(&mut self, asked: Asked<'_>, trace: &Trace<'_>) -> Result<Option<Token>> {
        match self.method {
            None => Ok(None),
            Some(LoginMethod::Digest) => self.answer(asked, trace).await,
            Some(LoginMethod::Ntlm) if !self.is_demanded => Ok(None),
            Some(method) => {
                self.opening.is_negotiate = method == LoginMethod::Negotiate;
                self.negotiate(method, trace).await
            }
        }
    }

    async fn answer(&mut self, asked: Asked<'_>, trace: &Trace<'_>) -> Result<Option<Token>> {
        let (Some(challenge), Some((user, password))) =
            (&mut self.challenge, &self.opening.account)
        else {
            return Ok(None);
        };
        let (value, proof) = challenge.answer((user, password), asked).await?;
        self.secrets.push(Secret::new(proof));
        self.announce("Digest", trace);
        Ok(Some(Token {
            value: Zeroizing::new(value),
            is_first: false,
        }))
    }

    async fn negotiate(&mut self, method: LoginMethod, trace: &Trace<'_>) -> Result<Option<Token>> {
        let (mechanism, challenge) = match std::mem::replace(&mut self.state, State::Settled) {
            State::Fresh => (None, None),
            State::Challenged(mechanism, challenge) => (Some(mechanism), Some(challenge)),
            // Kerberos authentifie une requête : la suivante a son propre jeton. NTLM authentifie la connexion.
            State::Waiting { .. } if self.used.is_some_and(|used| used.protocol != NTLM) => {
                (None, None)
            }
            State::Waiting { .. } | State::Settled => return Ok(None),
        };
        let is_answer = challenge.is_some();
        // Windows sait parfois en tenir compte et refaire son ticket : sa réponse passe donc d'abord.
        let told = challenge.as_deref().and_then(reproach);
        let stepping = step(self.opening.clone(), mechanism, challenge);
        let (mechanism, token) = trace
            .logging_in(stepping)
            .await
            .map_err(|error| match told {
                None => error,
                Some(Code::LoginTicketRefused) => {
                    let host = [("host", self.opening.shown.clone())];
                    Error::new(Code::LoginTicketRefused, host).caused_by(error)
                }
                Some(code) => Error::new(code, []).caused_by(error),
            })?;
        let kind = Kind::of(&token);
        let is_first = kind == Kind::NtlmFirst || kind == Kind::Other && !is_answer;
        if is_first && !self.is_demanded {
            // Sans ticket Kerberos, Windows commence une négociation NTLM : elle aussi attend qu'on la demande.
            self.state = State::Fresh;
            return Ok(None);
        }
        let encoded = Zeroizing::new(BASE64_STANDARD.encode(&*token));
        self.secrets.push(Secret::new(&**encoded));
        if !is_first {
            self.is_demanded = true;
            let protocol = if kind == Kind::NtlmLast {
                NTLM
            } else {
                KERBEROS
            };
            self.announce(protocol, trace);
        }
        self.state = State::Waiting {
            mechanism,
            is_final: kind == Kind::NtlmLast,
        };
        Ok(Some(Token {
            value: Zeroizing::new([method.scheme().as_bytes(), b" ", encoded.as_bytes()].concat()),
            is_first,
        }))
    }

    fn announce(&mut self, protocol: &'static str, trace: &Trace<'_>) {
        let used = LoginUsed {
            protocol,
            is_fallback: self.method == Some(LoginMethod::Negotiate) && protocol == NTLM,
        };
        self.used = Some(used);
        trace.emit(Event::Login {
            is_proxy: self.is_proxy,
            used,
        });
    }

    /// Refus reçu, 401 ou 407 : un nouveau message y changerait-il quelque chose ?
    pub fn refused(&mut self, headers: &HeaderMap) -> Result<bool> {
        self.rounds += 1;
        let offers = offers(headers, self.header());
        if self.rounds > MAX_ROUNDS {
            return Ok(false);
        }
        let method = match self.method {
            Some(LoginMethod::Digest) => return self.challenged(&offers),
            Some(method) => method,
            None => match by_session(&offers) {
                Some(_) if self.unconfirmed.is_some() => {
                    return self.unconfirmed.take().map_or(Ok(false), Err);
                }
                Some(method) => *self.method.insert(method),
                None => return Ok(false),
            },
        };
        let mut ours = offers.iter().filter(|offer| offer.is(method.scheme()));
        let token = ours.clone().find_map(Offer::decoded);
        if token.as_deref().is_some_and(is_rejection) {
            return Ok(false);
        }
        Ok(
            match (std::mem::replace(&mut self.state, State::Fresh), token) {
                (
                    State::Waiting {
                        mechanism,
                        is_final: false,
                    },
                    Some(token),
                ) => {
                    self.state = State::Challenged(mechanism, token);
                    true
                }
                // Rien n'avait encore été dit : la demande vient d'arriver.
                (State::Fresh, _) => {
                    self.is_demanded = true;
                    ours.next().is_some()
                }
                _ => false,
            },
        )
    }

    /// Un nonce qui a vieilli n'est pas un refus des identifiants, et celui d'une étape précédente a pu ne servir qu'une fois.
    fn challenged(&mut self, offers: &[Offer]) -> Result<bool> {
        self.is_demanded = true;
        let had = self.challenge.is_some() && !self.is_challenge_old;
        let new = Challenge::strongest(offers)?.filter(|new| !had || new.is_stale);
        self.is_challenge_old = false;
        self.challenge = new;
        Ok(self.challenge.is_some())
    }

    /// Le proxy refuse. S'il ne propose pas la méthode employée, l'erreur dit celles qu'il propose.
    pub fn denied(&self, headers: &HeaderMap) -> Error {
        let method = self.method.map_or("", LoginMethod::scheme);
        denied(headers, method)
    }

    fn header(&self) -> &'static str {
        match self.is_proxy {
            true => PROXY_AUTHENTICATE,
            false => "www-authenticate",
        }
    }

    /// Jetons que la réponse finale porte encore, à masquer : suite d'une négociation, preuve du serveur.
    pub fn hide_received(&mut self, headers: &HeaderMap) {
        let (header, info) = match self.is_proxy {
            true => (PROXY_AUTHENTICATE, "proxy-authentication-info"),
            false => ("www-authenticate", "authentication-info"),
        };
        let offers = offers(headers, header);
        let tokens = offers.iter().filter_map(|offer| offer.token);
        let mut found: Vec<_> = tokens.map(<[u8]>::to_vec).collect();
        found.extend(challenge::param_of(headers, info, "rspauth"));
        let found = found
            .iter()
            .filter(|token| (1..=MAX_TOKEN).contains(&token.len()));
        let texts = found.filter_map(|token| str::from_utf8(token).ok());
        self.secrets.extend(texts.map(Secret::new));
    }
}

/// Dialogue avec un proxy, pour une étape. `None` : il n'en demande pas, ou s'en charge autrement. `is_chosen` : proxy saisi ou choisi par
/// un script saisi, et non lu dans le système. Refuse avant tout contact la session que l'utilisateur n'a pas acceptée pour lui ; celle
/// qu'un proxy choisi par un script ne demandera peut-être pas n'est refusée que s'il la demande.
pub(super) fn with_proxy(
    proxy: &ManualProxy,
    is_chosen: bool,
    settings: &Settings,
) -> Result<Option<Dialogue>> {
    let method = match (proxy.kind, proxy.method) {
        (ProxyKind::Socks4 | ProxyKind::Socks5, _) | (_, ProxyMethod::Basic) => return Ok(None),
        (_, ProxyMethod::Login(method)) => Some(method),
        (_, ProxyMethod::Session) => None,
    };
    let endpoint = Endpoint::of_proxy(proxy)?;
    let account = proxy.credentials.clone().filter(|_| method.is_some());
    let is_session = account.is_none() && method != Some(LoginMethod::Digest);
    let is_refused = is_session && is_chosen && !is_allowed(settings, &endpoint);
    let refusal = is_refused.then(|| unconfirmed(proxy.is_host_secret, &endpoint));
    let mut dialogue = Dialogue::new(true, method, account, &endpoint);
    match refusal {
        Some(refusal) if method.is_some() => return Err(refusal),
        refusal => dialogue.unconfirmed = refusal,
    }
    dialogue.hide_host(proxy.is_host_secret);
    Ok(Some(dialogue))
}

const PROXY_AUTHENTICATE: &str = "proxy-authenticate";
const NTLM: &str = "NTLM";
const KERBEROS: &str = "Kerberos";

/// Le schéma compte : accepté en TLS, un serveur ne l'est pas en clair, où n'importe qui sur le chemin répondrait à sa place.
fn is_allowed(settings: &Settings, endpoint: &Endpoint) -> bool {
    let mut allowed = settings.allowed_sessions.iter();
    allowed.any(|one| Endpoint::parse(one).is_ok_and(|(one, _)| one == *endpoint))
}

fn unconfirmed(is_host_secret: bool, endpoint: &Endpoint) -> Error {
    let scheme = if endpoint.tls { "https" } else { "http" };
    let host = match is_host_secret {
        true => MASK.to_owned(),
        false => endpoint.authority(),
    };
    let params = [("scheme", scheme.to_owned()), ("host", host)];
    Error::new(Code::LoginSessionUnconfirmed, params)
}

/// Origine dont `send` refuserait la session ouverte, faute d'accord : à demander avant. Le proxy saisi passe d'abord, puis le
/// serveur. Un hôte tiré d'un secret ne s'enregistre pas : `send` le dira.
pub fn session_wanted(request: &Resolved) -> Option<String> {
    let proxy = match &request.proxy {
        Proxy::Manual(proxy) => with_proxy(proxy, true, &request.settings).err(),
        _ => None,
    };
    let refusal = proxy.or_else(|| Dialogue::with_server(request).err())?;
    let param = |name| refusal.params.get(name).map(String::as_str);
    let (scheme, host) = (param("scheme")?, param("host")?);
    let is_due = refusal.code == Code::LoginSessionUnconfirmed && host != MASK;
    is_due.then(|| format!("{scheme}://{host}"))
}

/// La même origine, une fois l'envoi refusé : le proxy que choisit un script saisi n'est connu qu'à ce moment. Le serveur n'a rien reçu de
/// cette étape. Masquée, elle est celle du serveur, tirée d'un secret : là non plus, elle ne se demande pas.
pub fn session_wanted_late(error: &Error, request: &Resolved) -> Option<String> {
    let (scheme, host) = (error.params.get("scheme")?, error.params.get("host")?);
    let is_late =
        error.code == Code::LoginSessionUnconfirmed && matches!(request.proxy, Proxy::Script(_));
    (is_late && host != MASK).then(|| format!("{scheme}://{host}"))
}

/// Méthode de la session ouverte, comme un navigateur la choisit.
fn by_session(offers: &[Offer]) -> Option<LoginMethod> {
    let mut known = vec![LoginMethod::Negotiate];
    if cfg!(windows) {
        known.push(LoginMethod::Ntlm);
    }
    let is_offered = |method: &LoginMethod| offers.iter().any(|offer| offer.is(method.scheme()));
    known.into_iter().find(is_offered)
}

/// 407 définitif. `used` : schéma employé, vide si aucun.
pub(super) fn denied(headers: &HeaderMap, used: &str) -> Error {
    let offers = offers(headers, PROXY_AUTHENTICATE);
    let known = ["Negotiate", "NTLM", "Digest", "Basic"].into_iter();
    let offered = known.filter(|name| offers.iter().any(|offer| offer.is(name)));
    let offered: Vec<_> = offered.collect();
    if offered.is_empty() || offered.contains(&used) {
        return Error::new(Code::NetProxyAuth, []);
    }
    let offered = offered.join(", ");
    Error::new(Code::LoginProxyMethod, [("offered", offered)])
}

/// Hors des fils de l'exécuteur : abandonner ce futur rend la main aussitôt, même si le contrôleur de domaine ne répond pas.
async fn step(
    opening: Opening,
    mechanism: Option<Box<dyn Mechanism>>,
    challenge: Option<Vec<u8>>,
) -> Result<(Box<dyn Mechanism>, Zeroizing<Vec<u8>>)> {
    let work = tokio::task::spawn_blocking(move || {
        let mut mechanism = match mechanism {
            Some(mechanism) => mechanism,
            None => open(opening)?,
        };
        let token = mechanism.step(challenge.as_deref())?;
        Ok((mechanism, Zeroizing::new(token)))
    });
    // Une panique d'une bibliothèque, devant un défi mal formé.
    let failed = |cause| Error::new(Code::LoginChallenge, []).caused_by(cause);
    work.await.map_err(failed)?
}

#[cfg(windows)]
fn open(opening: Opening) -> Result<Box<dyn Mechanism>> {
    Ok(Box::new(sspi::Context::new(opening)?))
}

#[cfg(not(windows))]
fn open(opening: Opening) -> Result<Box<dyn Mechanism>> {
    Ok(match opening.is_negotiate {
        true => Box::new(gss::Context::new(opening)?),
        false => Box::new(ntlm::Context::new(opening)?),
    })
}

/// Ce que dit un jeton. Negotiate cache le choix entre NTLM et Kerberos, et l'état rendu par Windows ne dit pas s'il faut attendre un
/// défi : seul le contenu le dit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    NtlmFirst,
    NtlmLast,
    Kerberos,
    Other,
}

impl Kind {
    fn of(token: &[u8]) -> Self {
        /// Demande `AP-REQ`, sous l'identifiant de Kerberos (RFC 4121, section 4.1).
        const REQUEST: &[u8] = b"\x2a\x86\x48\x86\xf7\x12\x01\x02\x02\x01\x00";
        const NTLM: &[u8] = b"NTLMSSP\0";
        let position = |text: &[u8]| token.windows(text.len()).position(|window| window == text);
        match position(NTLM).and_then(|at| token.get(at + NTLM.len())) {
            Some(1) => Self::NtlmFirst,
            Some(_) => Self::NtlmLast,
            None if position(REQUEST).is_some() => Self::Kerberos,
            None => Self::Other,
        }
    }
}

/// Ce que le serveur reproche au ticket, s'il l'écrit dans son refus (`KRB-ERROR`, RFC 4120, section 5.9.1). Le système, lui, n'en tire
/// qu'un numéro sans nom sous Linux, et « mot de passe faux » sous Windows.
fn reproach(token: &[u8]) -> Option<Code> {
    /// Annonce d'une erreur (RFC 4121, section 4.1), puis son étiquette.
    const ERROR: &[u8] = b"\x03\x00\x7e";
    /// Le champ `error-code`, un entier d'un octet.
    const NUMBER: &[u8] = b"\xa6\x03\x02\x01";
    let after = |bytes: &[u8], text: &[u8]| {
        let at = bytes.windows(text.len()).position(|one| one == text)?;
        bytes.get(at + text.len()..).map(<[u8]>::to_vec)
    };
    let number = after(&after(token, ERROR)?, NUMBER)?;
    Some(match number.first()? {
        32 => Code::LoginTicketExpired,
        33 | 37 => Code::LoginClock,
        _ => Code::LoginTicketRefused,
    })
}

/// Refus sans explication (`negState` à `reject`, RFC 4178, section 4.2.2) : le système n'aurait rien à y répondre, et en ferait une erreur
/// de ce poste. Le 401 du serveur en dit plus.
fn is_rejection(token: &[u8]) -> bool {
    const REJECT: &[u8] = b"\xa0\x03\x0a\x01\x02";
    let mut starts = token.windows(REJECT.len()).take(8);
    token.first() == Some(&0xa1) && starts.any(|one| one == REJECT) && reproach(token).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::tests::get;

    /// Le proxy du système dit sa méthode, et la session y répond comme dans un navigateur : Negotiate d'abord, NTLM sous Windows,
    /// jamais une méthode qui demande un compte.
    #[test]
    fn the_session_answers_only_what_it_can() {
        let (endpoint, _) = Endpoint::parse("http://proxy.test:3128/").unwrap();
        for (offered, expected) in [
            ("NTLM, Negotiate", Some(LoginMethod::Negotiate)),
            ("NTLM", cfg!(windows).then_some(LoginMethod::Ntlm)),
            ("Basic realm=x, Digest realm=x", None),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(PROXY_AUTHENTICATE, offered.parse().unwrap());
            let mut dialogue = Dialogue::new(true, None, None, &endpoint);
            assert_eq!(dialogue.refused(&headers).unwrap(), expected.is_some());
            assert_eq!(dialogue.method, expected, "{offered}");
        }
    }

    #[test]
    fn a_proxy_named_by_a_secret_is_never_cited() {
        for (host, cited) in [("proxy.test.", "proxy.test"), ("[::1]", "::1")] {
            for (is_host_secret, shown) in [(false, cited), (true, MASK)] {
                let proxy = ManualProxy {
                    kind: ProxyKind::Http,
                    host: host.to_owned(),
                    port: 3128,
                    credentials: Some(("ada".to_owned(), Secret::new("x"))),
                    method: ProxyMethod::Login(LoginMethod::Negotiate),
                    is_host_secret,
                    bypass: Vec::new(),
                };
                let settings = get("http://a.test/").settings;
                let dialogue = with_proxy(&proxy, true, &settings).unwrap().unwrap();
                assert_eq!(dialogue.opening.shown, shown);
            }
        }
    }

    /// Ce qui se demande avant l'envoi est exactement ce que l'envoi refuserait.
    #[test]
    fn a_session_is_asked_for_the_origin_that_send_refuses() {
        let proxy = ManualProxy {
            kind: ProxyKind::Http,
            host: "proxy.test".to_owned(),
            port: 3128,
            credentials: None,
            method: ProxyMethod::Login(LoginMethod::Ntlm),
            is_host_secret: false,
            bypass: Vec::new(),
        };
        let mut request = get("https://a.test/x");
        request.login = Some(crate::request::Login {
            method: LoginMethod::Negotiate,
            account: None,
            is_host_secret: false,
        });
        request.proxy = Proxy::Manual(proxy);
        for wanted in ["http://proxy.test:3128", "https://a.test:443"] {
            assert_eq!(session_wanted(&request).as_deref(), Some(wanted));
            request.settings.allowed_sessions.push(wanted.to_owned());
        }
        assert_eq!(session_wanted(&request), None);
        assert_eq!(session_wanted(&request), None);
        request.settings.allowed_sessions.clear();
        request.proxy = Proxy::Off;
        request.login.as_mut().unwrap().is_host_secret = true;
        assert_eq!(session_wanted(&request), None);

        // Refusée pendant l'envoi : celle d'un proxy choisi par un script se demande, celle d'un hôte secret toujours pas.
        request.proxy = Proxy::Script("http://pac.test/".to_owned());
        let (endpoint, _) = Endpoint::parse("http://proxy.test:3128/").unwrap();
        for (is_host_secret, wanted) in [(false, Some("http://proxy.test:3128")), (true, None)] {
            let refused = unconfirmed(is_host_secret, &endpoint);
            assert_eq!(session_wanted_late(&refused, &request).as_deref(), wanted);
        }
    }

    /// Refus d'Apache et de MIT, relevés sur un domaine de test : poste en avance de dix minutes, puis nom de service d'un autre compte.
    #[test]
    fn a_refusal_says_what_is_wrong_with_the_ticket() {
        let late = "oX0we6ADCgEConQEcmBwBgkqhkiG9xIBAgIDAH5hMF+gAwIBBaEDAgEepBEYDzIwMjcwMTAxMTIzNDU5WqUFAgMOIDemAwIBJakOGwxBVEVM\
                    SUVSLlRFU1SqJDAioAMCAQGhGzAZGwRIVFRQGxFzaXRlLmF0ZWxpZXIudGVzdA==";
        let other = "oYGAMH6gAwoBAqJ3BHVgcwYJKoZIhvcSAQICAwB+ZDBioAMCAQWhAwIBHqQRGA8yMDI3MDEwMTEyMzUyNVqlBQIDBANzpgMCASOpDhsMQVRF\
                     TElFUi5URVNUqicwJaADAgEDoR4wHBsESFRUUBsUZGVwbGFjZS5hdGVsaWVyLnRlc3Q=";
        for (token, expected) in [
            (late, Some(Code::LoginClock)),
            (other, Some(Code::LoginTicketRefused)),
            // Refus sans explication, et suite ordinaire de NTLM.
            ("oQcwBaADCgEC", None),
            ("TlRMTVNTUAACAAAA", None),
        ] {
            let token = BASE64_STANDARD.decode(token).unwrap();
            assert_eq!(reproach(&token), expected);
            assert_eq!(is_rejection(&token), token[0] == 0xa1 && expected.is_none());
        }
    }

    #[test]
    fn a_token_tells_its_protocol_wrapped_or_not() {
        for (token, expected) in [
            (&b"NTLMSSP\0\x01\0\0\0"[..], Kind::NtlmFirst),
            (b"\x60\x20\x06NTLMSSP\0\x01\0\0\0", Kind::NtlmFirst),
            (b"NTLMSSP\0\x03\0\0\0", Kind::NtlmLast),
            (
                b"\x60\x2a\x86\x48\x86\xf7\x12\x01\x02\x02\x01\x00\x6e",
                Kind::Kerberos,
            ),
            (b"NTLMSSP\0", Kind::Other),
            (b"", Kind::Other),
        ] {
            assert_eq!(Kind::of(token), expected, "{token:?}");
        }
    }
}
