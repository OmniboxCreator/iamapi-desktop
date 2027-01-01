//! Envoi : connexions, TLS, proxy, redirections, décompression, durées, annulation.
//!
//! - Nous ouvrons les connexions, hyper parle le protocole dessus (`wire` dit pourquoi).
//! - Un bocal à cookies, s'il est donné, est consulté et rempli à chaque étape d'une redirection.
//! - Annuler, c'est abandonner le futur rendu par [`Client::send`] : la socket est fermée et le
//!   fichier de réponse incomplet supprimé.
//! - Arrêter l'exécuteur par `shutdown_background` : une résolution DNS abandonnée finit seule dans un
//!   fil du système, et retiendrait sinon l'arrêt une dizaine de secondes.

mod authority;
mod certificate;
mod connection;
mod decode;
mod dial;
mod endpoint;
mod identity;
mod login;
mod message;
mod pac;
mod pem;
mod pfx;
mod proxy;
mod received;
mod redirect;
mod round;
mod servers;
mod sign;
mod store;
#[cfg(test)]
pub(crate) mod tests;
mod tls;
mod trace;
mod tunnel;
mod updates;
mod upload;
pub use updates::published_version;
#[cfg(windows)]
mod winhttp;
mod wire;

pub use authority::Authority;
pub use certificate::{CertificateProblem, Defect};
pub(crate) use endpoint::{Endpoint, is_loopback, is_private};
pub(crate) use identity::best_domain;
pub use identity::{ClientAuth, ClientIdentity, check_certificate};
pub use login::{LoginUsed, session_wanted, session_wanted_late};
pub use proxy::{Planned, ProxySource, proxy_for};
pub(crate) use proxy::{matches_wildcard, system_secrets};
pub use servers::{common, covers, origin_of, server_of, servers_of};
pub use tls::TlsInfo;
pub(crate) use trace::Trace;
pub use trace::{Event, Phase, Timings};

use crate::cookies::{self, Jar};
use crate::error::{Code, Error, Result};
use crate::request::{ClientCertificate, Header, Proxy, Resolved, Settings, distinct, header_text};
use crate::script::Chooser;
use crate::signatures::Moment;
use crate::vault::Secret;
use connection::Answer;
use endpoint::parse_setting;
use identity::Identities;
use login::Dialogue;
use pac::Automatic;
use redirect::Step;
use rustls::pki_types::CertificateDer;
use std::net::SocketAddr;
use std::path::PathBuf;
use tls::Tls;

/// Cookies d'un échange, en octets, chacun compté une fois sous chaque forme à masquer. Un serveur choisit leur taille, et préparer leur
/// masquage (`vault::Redactor`) a un coût : pour 64 Kio, jusqu'à 23 Mo et 0,23 s selon leurs caractères et ceux
/// de la réponse (mesuré). Au-delà, l'échange est abandonné plutôt que montré sans les masquer, avant de partir
/// si ce qui part suffit à dépasser.
const MAX_COOKIES: usize = 64 * 1024;

/// Pas de `Debug` : un certificat y porte sa phrase de passe.
#[derive(Clone)]
pub struct ClientOptions {
    /// Dossier des corps de réponse. Il doit exister, et l'appelant y fait le ménage.
    pub responses: PathBuf,
    /// Taille maximale, en octets, d'un corps décompressé : une réponse minuscule peut sinon remplir
    /// le disque. Vaut aussi pour chaque niveau d'un corps compressé plusieurs fois, jamais pour un
    /// corps reçu en clair. `None` : sans limite.
    pub max_decompressed: Option<u64>,
    /// Vaut pour les serveurs et pour les proxys HTTPS. `None` : seulement celles du système.
    pub authority: Option<Authority>,
    /// Certificats client de l'application. À précision égale, ceux de la requête passent avant.
    pub certificates: Vec<ClientCertificate>,
}

impl ClientOptions {
    const MAX_DECOMPRESSED: u64 = 4 * 1024 * 1024 * 1024;

    pub fn new(responses: impl Into<PathBuf>) -> Self {
        Self {
            responses: responses.into(),
            max_decompressed: Some(Self::MAX_DECOMPRESSED),
            authority: None,
            certificates: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    User,
    Script,
}

pub struct Client {
    options: ClientOptions,
    tls: Tls,
    identities: Identities,
    automatic: Automatic,
}

/// Pas de `Debug` sur les types qui suivent : URL et en-têtes portent des secrets en clair.
pub struct Exchange {
    /// Toutes les étapes, dernière comprise : redirections suivies, puis réponse finale.
    pub hops: Vec<Hop>,
    pub response: Response,
}

pub struct Hop {
    pub request: Sent,
    pub response: Head,
    pub timings: Timings,
    /// Adresse jointe : celle du proxy s'il y en a un.
    pub remote: SocketAddr,
    /// `hôte:port` du proxy.
    pub proxy: Option<String>,
    /// Ce qui a choisi ce proxy, ou de s'en passer. `None` : rien n'en désigne pour cette adresse.
    pub proxy_source: Option<ProxySource>,
    /// Pourquoi le script qui choisit le proxy n'a pas servi. À signaler à l'utilisateur : la requête a pris un autre chemin.
    pub script_skipped: Option<Error>,
    /// Un proxy saisi à la main n'a pas servi : ce poste n'est joint que directement ou par un proxy qui s'y
    /// trouve aussi. À signaler à l'utilisateur, qui l'y attend peut-être.
    pub proxy_set_aside: bool,
    /// Certificat client demandé par le proxy, s'il est joint en HTTPS ; celui du serveur est dans `tls`.
    pub proxy_client: ClientAuth,
    pub tls: Option<TlsInfo>,
    /// Authentification par défi auprès du serveur. `None` : aucune, ou il n'en a pas demandé.
    pub login: Option<LoginUsed>,
    pub proxy_login: Option<LoginUsed>,
}

/// Requête envoyée au serveur. Ce qui n'était destiné qu'au proxy n'y figure pas.
pub struct Sent {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    /// Signature et clés lues pour elle, messages d'authentification envoyés et reçus, que `Resolved::secrets` ne connaît pas. Voir
    /// [`Exchange::cookies`].
    pub signature: Vec<Secret>,
}

pub struct Response {
    pub head: Head,
    pub body: StoredBody,
}

#[derive(Clone)]
pub struct Head {
    /// `HTTP/1.0`, `HTTP/1.1` ou `HTTP/2`.
    pub version: &'static str,
    pub status: u16,
    /// Vide en HTTP/2, qui n'en transmet pas.
    pub reason: String,
    /// Doublons compris. hyper rend les noms en minuscules et regroupe les doublons.
    pub headers: Vec<(String, Vec<u8>)>,
    /// Noms de `headers`, dans le même ordre, tels que le serveur les a écrits.
    pub names: Vec<String>,
    /// Lignes reçues mais absentes de `headers`, à signaler à l'utilisateur : nom ou valeur illisible,
    /// ou `Content-Length` annulé par `Transfer-Encoding`. Toujours vide en HTTP/2.
    pub discarded: Vec<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredBody {
    pub path: PathBuf,
    /// Octets reçus, avant décompression.
    pub wire_size: u64,
    /// Octets du fichier.
    pub size: u64,
    pub content_type: Option<String>,
    /// Le serveur a fermé TLS sans l'annoncer, et rien d'autre ne dit où finit ce corps : il est
    /// peut-être coupé. À signaler à l'utilisateur.
    pub end_unconfirmed: bool,
}

impl Client {
    /// Lit le magasin de certificats du système et le fichier de l'autorité ajoutée : à garder, pas à refaire à chaque
    /// envoi. À refaire quand ces réglages changent.
    pub fn new(options: ClientOptions) -> Result<Self> {
        Self::with_roots(options, Vec::new())
    }

    fn with_roots(options: ClientOptions, roots: Vec<CertificateDer<'static>>) -> Result<Self> {
        let tls = Tls::new(options.authority.as_ref(), roots)?;
        let identities = Identities::default();
        Ok(Self {
            options,
            tls,
            identities,
            automatic: Automatic::default(),
        })
    }

    /// Les scripts de configuration du proxy se jouent dans cet autre exécutable, pour les essais.
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.automatic.known.get_mut().chooser = Some(Chooser::with_program(program));
        self
    }

    /// `jar` : bocal de la collection, consulté et rempli à chaque étape.
    pub async fn send(
        &self,
        request: &Resolved,
        jar: Option<&Jar>,
        events: &(dyn Fn(Event) + Send + Sync),
    ) -> Result<Exchange> {
        self.send_to(request, jar, events, Destination::User).await
    }

    pub(crate) async fn send_to(
        &self,
        request: &Resolved,
        jar: Option<&Jar>,
        events: &(dyn Fn(Event) + Send + Sync),
        destination: Destination,
    ) -> Result<Exchange> {
        let trace = Trace::new(events);
        let exchange = async {
            if request.grant.is_some() {
                return Err(Error::new(Code::OauthTokenNeeded, []));
            }
            let (mut hops, answer) = self.follow(request, jar, &trace).await?;
            trace.begin(Phase::Download);
            let head = answer.head.clone();
            let first_byte = answer.first_byte;
            let body = store::save(answer, &self.options, destination).await?;
            if let Some(last) = hops.last_mut() {
                last.timings.download = first_byte.elapsed();
            }
            Ok(Exchange {
                hops,
                response: Response { head, body },
            })
        };
        trace.within(request.settings.timeout, exchange).await
    }

    /// Un seul échange, sans cookie ni redirection. Rend le statut et le corps, gardé en mémoire et de
    /// `max` octets au plus : un jeton ne passe pas par le disque. L'événement de la réponse n'en donne pas les
    /// cookies : aucune de ses valeurs n'est à montrer.
    pub(crate) async fn read(
        &self,
        request: &Resolved,
        max: u64,
        events: &(dyn Fn(Event) + Send + Sync),
    ) -> Result<(u16, Vec<u8>)> {
        let trace = Trace::new(events);
        let exchange = async {
            let mut step = Step::first(request);
            let answer = self.exchange(&mut step, None, request, &trace).await?;
            trace.emit(answer.head.event(Vec::new()));
            trace.begin(Phase::Download);
            let status = answer.head.status;
            Ok((status, store::read(answer, max).await?))
        };
        trace.within(request.settings.timeout, exchange).await
    }

    async fn follow(
        &self,
        request: &Resolved,
        jar: Option<&Jar>,
        trace: &Trace<'_>,
    ) -> Result<(Vec<Hop>, Answer)> {
        let mut step = Step::first(request);
        let mut login = Dialogue::with_server(request)?;
        // Une requête lancée par l'utilisateur est du même site, jusqu'à la première redirection qui en
        // sort. Revenir ensuite au premier site n'y change rien : c'est un autre qui y mène.
        let mut is_same_site = true;
        let mut sent = step.with_cookies(jar, is_same_site)?;
        let mut hops = Vec::new();
        // Avec d'autres cookies, ce n'est pas une boucle : un serveur en pose un, puis renvoie à la même
        // adresse.
        let identity = |sent: &Step| (sent.method.clone(), sent.url.clone(), sent.cookie.clone());
        let mut visited = vec![identity(&sent)];
        loop {
            let host = Endpoint::parse(&sent.url)?.0.host.to_string();
            check_cookies(&hops, &sent.headers, &host)?;
            sent = sent.signed(request, trace, Moment::now).await?;
            let answer = self.exchange(&mut sent, login.as_mut(), request, trace);
            let answer = answer.await?;
            if let Some(jar) = jar {
                step.remember(jar, &answer.head)?;
            }
            trace.emit(answer.head.event(carried(&sent, &answer.head, &host)?));
            let next = match request.settings.redirects {
                None => None,
                Some(_) => redirect::next(&step, &answer.head, request.settings.forward_auth)?,
            };
            let Some((mut next, removed)) = next else {
                hops.push(Hop::new(sent, &answer, &request.proxy));
                check_cookies(&hops, &[], &host)?;
                return Ok((hops, answer));
            };
            redirect::keep_secrets(&step, &next, request)?;
            if step.is_signed && !next.is_signed {
                next.unsigned(&sent);
            }
            let max = request.settings.redirects.unwrap_or_default();
            if hops.len() >= max as usize {
                return Err(Error::new(
                    Code::NetRedirectLimit,
                    [("max", max.to_string())],
                ));
            }
            is_same_site = is_same_site && step.is_same_site(&next)?;
            let following = next.with_cookies(jar, is_same_site)?;
            if visited.contains(&identity(&following)) {
                return Err(Error::new(Code::NetRedirectLoop, []));
            }
            visited.push(identity(&following));
            hops.push(Hop::new(sent, &answer, &request.proxy));
            // Le corps d'une redirection n'est pas lu : fermer la connexion l'abandonne.
            answer.connection.finish();
            trace.emit(Event::Redirect { removed });
            (step, sent) = (next, following);
        }
    }
}

/// Le certificat de ce serveur doit-il être contrôlé ? L'exception ne vaut que pour un hôte et un port :
/// une redirection vers un autre reste contrôlée.
fn is_verified(settings: &Settings, endpoint: &Endpoint) -> bool {
    let is_exempt = settings.insecure.as_ref().is_some_and(|(host, port)| {
        *port == endpoint.port && parse_setting(host).as_ref() == Some(&endpoint.host)
    });
    settings.verify_tls && !is_exempt
}

impl Exchange {
    /// Cookies envoyés et reçus à chaque étape, lignes écartées comprises, à masquer avec
    /// `Resolved::secrets`. Chacun une fois sous chaque forme qu'un serveur peut en répéter, 64 Kio en tout au plus.
    /// S'y ajoutent les signatures, calculées à l'envoi, et les clés lues pour elles.
    pub fn cookies(&self) -> Vec<Secret> {
        let mut found = cookies(&self.hops, &[]);
        let signatures = self.hops.iter().flat_map(|hop| &hop.request.signature);
        found.extend(signatures.cloned());
        distinct(found)
    }
}

/// Refuse au-delà de [`MAX_COOKIES`]. `upcoming` : en-têtes de l'étape qui va partir, à contrôler avant tout
/// contact : le serveur exécuterait une requête dont la réponse serait jetée. L'erreur dit si une étape a déjà
/// eu lieu, donc si la requête a pu être exécutée, et quel site a ces cookies.
fn check_cookies(hops: &[Hop], upcoming: &[Header], host: &str) -> Result<()> {
    let code = match hops.is_empty() {
        true => Code::NetCookiesUnsent,
        false => Code::NetCookiesSize,
    };
    bounded(cookies(hops, upcoming), code, host).map(drop)
}

/// À masquer après cette étape : ses cookies, partis et reçus, et sa signature.
fn carried(sent: &Step, head: &Head, host: &str) -> Result<Vec<Secret>> {
    let mut cookies = sent_cookies(&sent.headers);
    cookies.extend(head.cookies());
    let mut carried = bounded(distinct(cookies), Code::NetCookiesSize, host)?;
    carried.extend_from_slice(&sent.signature.secrets);
    Ok(carried)
}

fn bounded(cookies: Vec<Secret>, code: Code, host: &str) -> Result<Vec<Secret>> {
    let size: usize = cookies.iter().map(|cookie| cookie.expose().len()).sum();
    if size <= MAX_COOKIES {
        return Ok(cookies);
    }
    let limit = ("limit", MAX_COOKIES.to_string());
    Err(Error::new(code, [("host", host.to_owned()), limit]))
}

fn cookies(hops: &[Hop], upcoming: &[Header]) -> Vec<Secret> {
    let mut found = sent_cookies(upcoming);
    for hop in hops {
        found.extend(sent_cookies(&hop.request.headers));
        found.extend(hop.response.cookies());
    }
    distinct(found)
}

fn sent_cookies(headers: &[Header]) -> Vec<Secret> {
    let written = headers.iter();
    let written = written.filter(|header| header.name.eq_ignore_ascii_case(cookies::HEADER));
    let pairs = written.flat_map(|header| header.value.split(';'));
    pairs.flat_map(cookies::secrets).collect()
}

impl Hop {
    fn new(step: Step, answer: &Answer, proxy: &Proxy) -> Self {
        let connection = &answer.connection;
        Self {
            request: Sent {
                method: step.method,
                url: step.url,
                headers: step.headers,
                signature: step.signature.secrets,
            },
            response: answer.head.clone(),
            timings: connection.timings,
            remote: connection.remote,
            proxy: connection.proxy.clone(),
            proxy_source: answer.source,
            script_skipped: answer.skipped.clone(),
            proxy_set_aside: proxy::is_set_aside(proxy, &connection.endpoint),
            proxy_client: connection.proxy_client.clone(),
            tls: connection.tls.clone(),
            login: answer.logins.server,
            proxy_login: answer.logins.proxy,
        }
    }

    /// Le serveur répond 401 ou 403 sans avoir demandé le certificat client prévu pour lui. À signaler à l'utilisateur, qui
    /// croirait sinon que son certificat est parti et qu'il est refusé. Même texte que si la connexion avait été coupée.
    pub fn unasked(&self) -> Option<Error> {
        let client = &self.tls.as_ref()?.client;
        let is_refused = matches!(self.response.status, 401 | 403);
        if !is_refused || !matches!(client, ClientAuth::Withheld(_)) {
            return None;
        }
        let (endpoint, _) = Endpoint::parse(&self.request.url).ok()?;
        Some(tls::unasked(&endpoint.host.to_string()))
    }
}

impl Head {
    fn new<B>(
        response: &http::Response<B>,
        (names, discarded): (Vec<String>, Vec<Vec<u8>>),
    ) -> Self {
        let status = response.status();
        let is_http2 = response.version() == http::Version::HTTP_2;
        // hyper ne garde la phrase que si elle diffère de l'usage.
        let written = response.extensions().get::<hyper::ext::ReasonPhrase>();
        let reason = match written {
            Some(reason) => String::from_utf8_lossy(reason.as_bytes()).into_owned(),
            None if is_http2 => String::new(),
            None => status.canonical_reason().unwrap_or_default().to_owned(),
        };
        let headers = response.headers().iter();
        Self {
            version: match response.version() {
                http::Version::HTTP_2 => "HTTP/2",
                http::Version::HTTP_10 => "HTTP/1.0",
                _ => "HTTP/1.1",
            },
            status: status.as_u16(),
            reason,
            headers: headers
                .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
                .collect(),
            names,
            discarded,
        }
    }

    /// Valeurs des `Set-Cookie`, y compris de ceux que hyper a écartés.
    fn set_cookies(&self) -> impl Iterator<Item = &[u8]> {
        let kept = self.headers.iter().filter(|(name, _)| name == "set-cookie");
        let discarded = self.discarded.iter().filter_map(|line| {
            let colon = line.iter().position(|&byte| byte == b':')?;
            let name = line[..colon].trim_ascii();
            name.eq_ignore_ascii_case(b"set-cookie")
                .then_some(&line[colon + 1..])
        });
        kept.map(|(_, value)| &**value).chain(discarded)
    }

    /// Cookies reçus, à masquer.
    fn cookies(&self) -> impl Iterator<Item = Secret> {
        let pairs = self.set_cookies();
        let pairs = pairs.filter_map(|line| line.split(|&byte| byte == b';').next());
        pairs.flat_map(|pair| cookies::secrets(&header_text(pair)))
    }

    /// Un cookie reçu vaut une authentification : sa valeur est masquée. `cookies` : ceux de cette étape.
    fn event(&self, cookies: Vec<Secret>) -> Event {
        let shown = |(name, value): &(String, Vec<u8>)| {
            let text = match name.as_str() {
                "set-cookie" => None,
                "location" => Some(redirect::target(value)),
                _ => Some(header_text(value)),
            };
            (name.clone(), text)
        };
        Event::Response {
            version: self.version,
            status: self.status,
            reason: self.reason.clone(),
            headers: self.headers.iter().map(shown).collect(),
            discarded: self.discarded.len(),
            cookies,
        }
    }
}
