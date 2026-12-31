//! Proxy choisi par un script (PAC, F-NET-08), que désignent Windows, le réseau (WPAD) ou l'utilisateur.
//!
//! - **Ordre de Windows** : script annoncé par le réseau, script des réglages, proxy fixe, connexion directe. Chacun prend le relais si le
//!   précédent ne donne rien, comme dans un navigateur ; mais un script désigné qui n'a pas servi se dit ([`Event::ScriptSkipped`],
//!   [`super::Hop::script_skipped`]), et un envoi direct qui échoue ensuite le rappelle (`net.unrouted`).
//! - **Une réponse peut citer plusieurs chemins**, proxys et `DIRECT`. Le suivant ne sert que si le précédent ne se laisse pas joindre : nom
//!   inconnu, connexion refusée, ou rien au bout de [`PATIENCE`]. Dès que l'un a accepté une connexion, l'étape lui reste : la requête a
//!   pu partir. Un proxy qui n'a pas répondu passe après tout le reste pendant [`FALLEN`], `DIRECT` compris : il sert encore si la
//!   connexion directe échoue, et reprend alors sa place. Aucun chemin ne menant au serveur, l'erreur nomme aussi ce proxy
//!   (`net.proxy_script_down`).
//! - **Le script ne voit qu'une partie de l'adresse** : l'origine en `https`, ni compte, ni paramètres, ni ancre en `http`. Il peut faire
//!   sortir ce qu'il reçoit, par les noms qu'il demande au DNS.
//! - **Le script et l'annonce du réseau se gardent en mémoire** : [`KEPT`], ou jusqu'à ce que les adresses de ce poste changent, donc le
//!   réseau. Un script injoignable n'est pas retenté avant [`RETRIED`], ni un réseau qui n'en annonce pas. Un fichier, lui, se relit à
//!   chaque envoi : son auteur est peut-être en train de le mettre au point. Sauf s'il n'a pas répondu, comme sur un partage muet : il
//!   n'est pas retenté non plus avant [`RETRIED`]. Dans les deux cas, la dernière version lue sert encore. Rien ne se cherche avant le
//!   premier envoi : l'application ne contacte personne d'elle-même.
//! - **Un script muet ne l'est que pour le serveur demandé** : il n'est pas rejoué pour lui avant [`RETRIED`], sauf s'il a changé. Muet dès
//!   son chargement, il coûte donc une attente par serveur et par minute.
//! - **Le réseau n'annonce qu'une adresse `http` ou `https`**, comme dans un navigateur : un fichier ferait ouvrir un partage de son choix,
//!   avec la session Windows.

use super::endpoint::Endpoint;
use super::proxy::{ProxySource, Sources, from_script};
use super::redirect::{self, Step};
use super::trace::{Event, Phase, Trace};
use super::{Client, dial, store};
use crate::error::{Code, Error, Result};
use crate::request::{Defaults, ManualProxy, Proxy};
use crate::script::{Chooser, Outgoing, Visit};
use crate::vault::MASK;
use crate::view::charset;
use encoding_rs::{UTF_8, WINDOWS_1252};
use socket2::{Domain, Socket, Type};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::task::JoinHandle;
use url::Url;

/// Octets d'un script. Chromium n'en lit pas plus : un plus grand ne marche déjà pas dans Edge.
const MAX_SCRIPT: u64 = 1 << 20;
/// Redirections suivies pour l'atteindre.
const MAX_REDIRECTS: u32 = 5;
/// Pour le recevoir. Il vient du réseau de l'entreprise.
const DOWNLOAD: Duration = Duration::from_secs(5);
/// Pour que Windows dise si le réseau en annonce un.
pub(super) const DETECTION: Duration = Duration::from_secs(10);
const KEPT: Duration = Duration::from_secs(30 * 60);
const RETRIED: Duration = Duration::from_secs(60);
/// Comme Chromium.
const FALLEN: Duration = Duration::from_secs(5 * 60);
/// Pour qu'un proxy accepte la connexion, quand un autre peut le remplacer.
pub(super) const PATIENCE: Duration = match cfg!(test) {
    true => Duration::from_millis(500),
    false => Duration::from_secs(5),
};

/// Une façon de joindre le serveur.
#[derive(Default)]
pub(super) struct Way {
    /// `None` : directement.
    pub proxy: Option<ManualProxy>,
    /// `None` : aucune source n'avait d'avis.
    pub source: Option<ProxySource>,
}

/// Façons de joindre un serveur, dans l'ordre.
#[derive(Default)]
pub(super) struct Choice {
    pub first: Way,
    pub others: VecDeque<Way>,
    /// Pourquoi un script n'a pas servi.
    pub skipped: Option<Error>,
    /// Temps passé, s'il a fallu interroger un script ou le réseau.
    pub spent: Option<Duration>,
}

/// Ce qu'un client apprend, et garde.
pub(super) struct Automatic {
    /// Adresse du script que le réseau annonce. Bloquant. Les essais le remplacent : ils n'interrogent jamais le vrai réseau.
    pub detect: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub known: tokio::sync::Mutex<Known>,
    /// `hôte:port` des proxys qui n'ont pas répondu, et jusqu'à quand les éviter.
    pub fallen: Mutex<HashMap<String, Instant>>,
}

#[derive(Default)]
pub(super) struct Known {
    /// Lancé au premier script à jouer.
    pub chooser: Option<Chooser>,
    /// Adresses de ce poste au moment où le reste a été appris.
    pub own: Vec<IpAddr>,
    pub detected: Option<(Option<String>, Instant)>,
    /// Par adresse. L'erreur se garde aussi, moins longtemps.
    pub scripts: HashMap<String, (Result<Arc<str>>, Instant)>,
    /// Lectures de fichiers en cours, voir [`Known::read`].
    pub readings: HashMap<String, JoinHandle<Result<String>>>,
    /// Scripts qui n'ont pas répondu à temps, chacun pour un serveur.
    silent: HashMap<(Arc<str>, String), (Error, Instant)>,
}

impl Way {
    pub fn fixed(fixed: Option<(ManualProxy, ProxySource)>) -> Self {
        let (proxy, source) = fixed.unzip();
        Self { proxy, source }
    }
}

impl Default for Automatic {
    fn default() -> Self {
        #[cfg(windows)]
        let detect = super::winhttp::detect;
        // Linux n'a pas ce réglage.
        #[cfg(not(windows))]
        let detect = || None;
        Self {
            detect: Arc::new(detect),
            known: tokio::sync::Mutex::default(),
            fallen: Mutex::default(),
        }
    }
}

impl Automatic {
    fn fallen(&self) -> MutexGuard<'_, HashMap<String, Instant>> {
        self.fallen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ce proxy n'a pas répondu, ou répond de nouveau.
    pub fn note(&self, proxy: &ManualProxy, is_down: bool) {
        let mut fallen = self.fallen();
        match is_down {
            true => fallen.insert(authority(proxy), Instant::now() + FALLEN),
            false => fallen.remove(&authority(proxy)),
        };
    }

    /// Ceux qui viennent de tomber passent après le reste, sans être oubliés : le reste échouera peut-être aussi.
    fn sorted(&self, mut ways: Vec<Way>) -> VecDeque<Way> {
        let fallen = self.fallen();
        let is_down = |way: &Way| {
            let until = way
                .proxy
                .as_ref()
                .and_then(|one| fallen.get(&authority(one)));
            until.is_some_and(|until| Instant::now() < *until)
        };
        ways.sort_by_key(is_down);
        ways.into()
    }
}

pub(super) fn authority(proxy: &ManualProxy) -> String {
    format!("{}:{}", proxy.host, proxy.port)
}

impl Client {
    /// Ce que ces sources donnent pour `url`. Une seule question à la fois : les envois qui attendent profitent de la réponse au premier.
    pub(super) async fn choose(
        &self,
        sources: Sources,
        url: &str,
        trace: &Trace<'_>,
    ) -> Result<Choice> {
        let (endpoint, target) = Endpoint::parse(url)?;
        let started = Instant::now();
        trace.begin_choosing();
        let known = &mut *self.automatic.known.lock().await;
        if known.moved() {
            self.automatic.fallen().clear();
        }
        let mut choice = Choice::default();
        let mut has_searched = false;
        let detected = match sources.detects {
            true => {
                let detect = Arc::clone(&self.automatic.detect);
                known.detected(detect, &mut has_searched).await
            }
            false => None,
        };
        let detected = detected.map(|address| (address, ProxySource::Detected));
        let named = sources.script.map(|address| (address, ProxySource::Script));
        for (address, source) in detected.into_iter().chain(named) {
            has_searched = true;
            trace.emit(Event::Phase(Phase::Proxy));
            let is_refused = source == ProxySource::Detected && !is_web(&address);
            let asked = match is_refused {
                true => Err(unread(&address, "annoncé par le réseau")),
                false => self.ask(known, &address, &endpoint, &target).await,
            };
            match asked {
                Ok(proxies) => {
                    let source = Some(source);
                    let ways = proxies.into_iter().map(|proxy| Way { proxy, source });
                    choice.others = self.automatic.sorted(ways.collect());
                    choice.skipped = None;
                    break;
                }
                Err(error) => choice.skipped = Some(error),
            }
        }
        if let Some(error) = &choice.skipped {
            trace.emit(Event::ScriptSkipped(error.clone()));
        }
        let next = choice.others.pop_front();
        choice.first = next.unwrap_or_else(|| Way::fixed(sources.fixed));
        choice.spent = has_searched.then(|| started.elapsed());
        Ok(choice)
    }

    async fn ask(
        &self,
        known: &mut Known,
        address: &str,
        endpoint: &Endpoint,
        target: &str,
    ) -> Result<Vec<Option<ManualProxy>>> {
        let script = self.script(known, address).await?;
        let asked = (Arc::clone(&script), endpoint.authority());
        if let Some((error, until)) = known.silent.get(&asked)
            && Instant::now() < *until
        {
            return Err(error.clone());
        }
        let chooser = match &mut known.chooser {
            Some(chooser) => chooser,
            none => none.insert(Chooser::new()?),
        };
        let host = endpoint.host.to_string();
        let visit = Visit {
            url: &shown(endpoint, target),
            host: host.trim_matches(['[', ']']),
            own: &known.own,
        };
        let answer = chooser.choose(&script, &visit, addresses).await;
        if let Err(error) = &answer
            && error.code == Code::NetProxyScriptTimeout
        {
            let now = Instant::now();
            known.silent.retain(|_, (_, until)| now < *until);
            known.silent.insert(asked, (error.clone(), now + RETRIED));
        }
        from_script(&answer?).ok_or_else(|| Error::new(Code::NetProxyScriptAnswer, []))
    }

    /// Script de cette adresse, gardé ou relu. Illisible maintenant, celui d'avant sert encore.
    async fn script(&self, known: &mut Known, address: &str) -> Result<Arc<str>> {
        let before = known.scripts.get(address);
        if let Some((script, until)) = before
            && Instant::now() < *until
        {
            return script.clone();
        }
        let before = before.and_then(|(script, _)| script.as_ref().ok().cloned());
        let read = match is_web(address) {
            true => tokio::time::timeout(DOWNLOAD, self.fetch(address)).await,
            false => tokio::time::timeout(DOWNLOAD, known.read(address)).await,
        };
        let is_late = read.is_err();
        let read = read.unwrap_or_else(|late| Err(unread(address, late)));
        let script = match (read, before) {
            // Le même : l'enfant n'a pas à le relire.
            (Ok(text), Some(before)) if *text == *before => Ok(before),
            (Err(_), Some(before)) => Ok(before),
            (read, _) => read.map(Arc::from),
        };
        let lasts = match (is_web(address), &script) {
            (false, _) if !is_late => Duration::ZERO,
            (true, Ok(_)) => KEPT,
            _ => RETRIED,
        };
        known.keep(address, script.clone(), lasts);
        script
    }

    /// Sans proxy, ni cookie, ni compte. Dans une boîte : un envoi peut commencer par celui-ci.
    fn fetch<'a>(
        &'a self,
        address: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
        let quiet = |_| {};
        Box::pin(async move {
            let read = self.download(address, &Trace::new(&quiet)).await;
            read.map_err(|error| unread(address, error))
        })
    }

    async fn download(&self, address: &str, trace: &Trace<'_>) -> Result<String> {
        let request = Outgoing {
            method: "GET".to_owned(),
            url: address.to_owned(),
            headers: Vec::new(),
            body: None,
            is_base64: false,
            timeout: None,
        };
        let request = request.resolve(&Defaults {
            root: PathBuf::new(),
            allowed_files: Vec::new(),
            allowed_certificates: Vec::new(),
            allowed_sessions: Vec::new(),
            timeout: None,
            follow_redirects: false,
            max_redirects: 0,
            verify_tls: true,
            proxy: Proxy::Off,
        })?;
        let mut step = Step::first(&request);
        for _ in 0..=MAX_REDIRECTS {
            let answer = self.exchange(&mut step, None, &request, trace).await?;
            if let Some((next, _)) = redirect::next(&step, &answer.head, false)? {
                answer.connection.finish();
                step = next;
                continue;
            }
            if answer.head.status != 200 {
                let status = ("status", answer.head.status.to_string());
                return Err(Error::new(Code::NetProxyStatus, [status]));
            }
            let mut headers = answer.head.headers.iter();
            let kind = headers.find(|(name, _)| name == "content-type");
            let kind = kind.map(|(_, value)| crate::request::header_text(value));
            let bytes = store::read(answer, MAX_SCRIPT).await?;
            return Ok(decoded(kind.as_deref(), &bytes));
        }
        let max = ("max", MAX_REDIRECTS.to_string());
        Err(Error::new(Code::NetRedirectLimit, [max]))
    }
}

impl Known {
    fn keep(&mut self, address: &str, script: Result<Arc<str>>, lasts: Duration) {
        let until = Instant::now() + lasts;
        self.scripts.insert(address.to_owned(), (script, until));
    }

    /// Lit ce fichier. Rien n'arrête la lecture d'un partage muet, même abandonnée : le fil reste pris jusqu'à ce que le système renonce. Une
    /// seule par fichier, donc, que l'envoi suivant attend aussi : les noms se résolvent sur ces mêmes fils, qui finiraient par manquer.
    async fn read(&mut self, address: &str) -> Result<String> {
        // Finie après avoir été abandonnée, elle rendrait une version dépassée.
        self.readings.retain(|_, reading| !reading.is_finished());
        let reading = self.readings.entry(address.to_owned());
        let reading = reading.or_insert_with_key(|address| {
            let address = address.clone();
            tokio::spawn(async move { read_file(&address).await })
        });
        let read = reading.await;
        read.unwrap_or_else(|lost| Err(unread(address, lost)))
    }

    /// Un autre réseau : tout est à rapprendre. L'enfant, lui, n'en sait rien.
    fn moved(&mut self) -> bool {
        let own = own_addresses();
        let has_moved = self.own != own;
        if has_moved {
            *self = Self {
                chooser: self.chooser.take(),
                own,
                ..Self::default()
            };
        }
        has_moved
    }

    /// Adresse du script que le réseau annonce. L'abandonner n'arrête pas Windows, qui retient lui aussi ce qu'il trouve. `has_searched` :
    /// il a fallu le demander.
    async fn detected(
        &mut self,
        detect: Arc<dyn Fn() -> Option<String> + Send + Sync>,
        has_searched: &mut bool,
    ) -> Option<String> {
        if let Some((found, until)) = &self.detected
            && Instant::now() < *until
        {
            return found.clone();
        }
        *has_searched = true;
        let detecting = tokio::task::spawn_blocking(move || detect());
        let found = tokio::time::timeout(DETECTION, detecting).await;
        let found = found.ok().and_then(std::result::Result::ok).flatten();
        // « Aucun » ne se garde pas longtemps : juste après un changement de réseau, Windows le répond le temps de chercher.
        let lasts = if found.is_some() { KEPT } else { RETRIED };
        self.detected = Some((found.clone(), Instant::now() + lasts));
        found
    }
}

/// Ce que le script reçoit de l'adresse. Voir l'en-tête du module.
fn shown(endpoint: &Endpoint, target: &str) -> String {
    let host = endpoint.host_header();
    match endpoint.tls {
        true => format!("https://{host}/"),
        false => {
            let path = target.split('?').next().unwrap_or_default();
            format!("http://{host}{path}")
        }
    }
}

async fn addresses(name: String) -> Vec<IpAddr> {
    let found = dial::lookup(&name, 0).await.unwrap_or_default();
    found.iter().map(|address| address.ip()).collect()
}

/// Adresses de ce poste, celle qui mène à Internet d'abord : celles que le système emploierait pour joindre ces réseaux. Choisir une route
/// n'envoie rien. Une seule par route, donc celle d'un VPN aussi.
fn own_addresses() -> Vec<IpAddr> {
    // Réseau réservé aux exemples, puis réseaux privés ; de même en IPv6.
    let far = [
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1)),
        IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
        IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1)),
    ];
    let toward = |far: IpAddr| {
        let far = SocketAddr::new(far, 53);
        // Sans `bind`, que `UdpSocket` impose : sous WSL, il prend 10 ms.
        let socket = Socket::new(Domain::for_address(far), Type::DGRAM, None).ok()?;
        socket.connect(&far.into()).ok()?;
        Some(socket.local_addr().ok()?.as_socket()?.ip())
    };
    let mut own = Vec::new();
    for address in far.into_iter().filter_map(toward) {
        if !own.contains(&address) {
            own.push(address);
        }
    }
    own
}

fn is_web(address: &str) -> bool {
    let scheme = address.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_some_and(|scheme| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

/// Fichier que désigne `file:///C:/proxy.pac`, ou un chemin entier.
fn file_of(address: &str) -> Option<PathBuf> {
    let start = address.get(..5);
    match start.is_some_and(|start| start.eq_ignore_ascii_case("file:")) {
        true => Url::parse(address).ok()?.to_file_path().ok(),
        // Sous Windows, `\proxy.pac` est entier au lecteur près : la fenêtre des réglages l'accepte.
        false => Some(PathBuf::from(address)).filter(|path| path.has_root()),
    }
}

async fn read_file(address: &str) -> Result<String> {
    let path = file_of(address).ok_or_else(|| unread(address, "ni adresse, ni chemin entier"))?;
    let reading = async {
        let mut bytes = Vec::new();
        let file = tokio::fs::File::open(&path).await?;
        file.take(MAX_SCRIPT + 1).read_to_end(&mut bytes).await?;
        match bytes.len() as u64 <= MAX_SCRIPT {
            true => Ok(bytes),
            false => Err(io::Error::from(io::ErrorKind::FileTooLarge)),
        }
    };
    let bytes = reading.await.map_err(|cause| unread(address, cause))?;
    Ok(decoded(None, &bytes))
}

/// Comme les navigateurs : jeu annoncé, marque d'ordre, puis UTF-8 si le texte s'y lit, sinon l'ancien jeu occidental.
fn decoded(content_type: Option<&str>, bytes: &[u8]) -> String {
    let known = charset(content_type, bytes);
    let is_western = known == UTF_8 && std::str::from_utf8(bytes).is_err();
    let charset = if is_western { WINDOWS_1252 } else { known };
    charset.decode(bytes).0.into_owned()
}

/// `place` : le fichier, ou le serveur. Jamais l'adresse, même mal écrite : elle peut porter un compte ou un jeton.
fn unread(address: &str, cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Error {
    let file = file_of(address).map(|path| path.display().to_string());
    let host = || Some(Url::parse(address).ok()?.host_str()?.to_owned());
    let place = file.or_else(host).unwrap_or_else(|| MASK.to_owned());
    Error::new(Code::NetProxyScriptUnread, [("place", place)]).caused_by(cause)
}
