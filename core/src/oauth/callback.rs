//! Écoute du retour du navigateur, sur la boucle locale seulement (RFC 8252, section 7.3).
//!
//! Tout programme de ce poste, et toute page ouverte dans le navigateur, peut frapper à cette porte : seul
//! un retour qui porte le bon `state` est entendu, les autres n'interrompent pas l'attente.

use super::answer::{Fields, form, refusal};
use crate::error::{Code, Error, Result};
use crate::net::Endpoint;
use crate::vault::Secret;
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use bytes::Bytes;
use http::{Method, StatusCode, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use percent_encoding::percent_decode_str;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{AbortHandle, JoinSet, yield_now};
use url::{Host, Url};

/// Sans adresse de retour dans la configuration. Bruno passerait par un relais en ligne.
const DEFAULT: &str = "http://127.0.0.1/callback";
/// Un navigateur ouvre des connexions d'avance, sans rien y envoyer. Au-delà, la plus ancienne est
/// abandonnée : elles ne doivent ni s'accumuler, ni retenir le vrai retour.
pub(super) const MAX_VISITS: usize = 32;
/// Ancre du parcours implicite : elle porte un jeton.
const MAX_FRAGMENT: usize = 256 * 1024;

/// Ce qu'un retour doit porter pour être entendu.
pub(super) struct Expected {
    pub state: Secret,
    /// Parcours implicite : la réponse est dans l'ancre, que le navigateur n'envoie pas de lui-même.
    pub is_fragment: bool,
}

pub(super) struct Listener {
    main: TcpListener,
    /// `localhost` peut mener aux deux boucles locales.
    twin: Option<TcpListener>,
    /// Tel que le navigateur le demandera, mais décodé : tous n'encodent pas les mêmes caractères.
    path: Vec<u8>,
    /// Adresse à annoncer : celle du fichier à l'octet près, avec le port choisi s'il n'en dit pas.
    pub redirect: String,
}

type Outcome = Option<Result<Fields>>;
type Response = http::Response<Full<Bytes>>;

impl Listener {
    pub async fn open(written: &str) -> Result<Self> {
        let refused = || Error::new(Code::OauthCallbackUrl, []);
        let written = match written.trim() {
            "" => DEFAULT,
            written => written,
        };
        let (endpoint, _) = Endpoint::parse(written).map_err(|_| refused())?;
        let opened = Url::parse(written).map_err(|cause| refused().caused_by(cause))?;
        let (address, has_twin): (IpAddr, _) = match &endpoint.host {
            Host::Ipv4(ip) if *ip == Ipv4Addr::LOCALHOST => ((*ip).into(), false),
            Host::Ipv6(ip) if *ip == Ipv6Addr::LOCALHOST => ((*ip).into(), false),
            Host::Domain(name) if name == "localhost" => (Ipv4Addr::LOCALHOST.into(), true),
            _ => return Err(refused()),
        };
        if endpoint.tls || written.contains('#') {
            return Err(refused());
        }
        let (server, port, rest) = split(written);
        let main = bind(address, port.unwrap_or(0)).await?;
        let bound = main
            .local_addr()
            .map_err(|cause| refused().caused_by(cause))?
            .port();
        let twin = if has_twin { twin(bound).await? } else { None };
        let redirect = match port {
            Some(_) => written.to_owned(),
            None => format!("{server}:{bound}{rest}"),
        };
        Ok(Self {
            main,
            twin,
            path: percent_decode_str(opened.path()).collect(),
            redirect,
        })
    }

    /// Attend le bon retour. Abandonner ce futur ferme aussi les connexions ouvertes.
    pub async fn wait(&self, expected: Expected) -> Result<Fields> {
        let expected = Arc::new((self.path.clone(), expected));
        let mut visits = JoinSet::new();
        let mut open: VecDeque<AbortHandle> = VecDeque::new();
        loop {
            tokio::select! {
                stream = self.accept() => {
                    open.retain(|visit| !visit.is_finished());
                    if open.len() >= MAX_VISITS && let Some(oldest) = open.pop_front() {
                        oldest.abort();
                    }
                    open.push_back(visits.spawn(serve(stream, expected.clone())));
                    // Une rafale serait sinon acceptée d'un trait, et chasserait des visites jamais lues.
                    yield_now().await;
                }
                Some(ended) = visits.join_next() => {
                    if let Ok(Some(outcome)) = ended {
                        return outcome;
                    }
                }
            }
        }
    }

    async fn accept(&self) -> TcpStream {
        loop {
            let twin = async {
                match &self.twin {
                    Some(twin) => twin.accept().await,
                    None => std::future::pending().await,
                }
            };
            let accepted = tokio::select! {
                accepted = self.main.accept() => accepted,
                accepted = twin => accepted,
            };
            match accepted {
                Ok((stream, _)) => return stream,
                // Trop de fichiers ouverts, par exemple : ne pas réessayer sans fin aussitôt.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

/// Découpe l'adresse telle qu'elle est écrite : `schéma://hôte`, port s'il y en a un, et la suite.
fn split(written: &str) -> (&str, Option<u16>, &str) {
    let start = written.find("://").map_or(0, |at| at + "://".len());
    let end = written[start..].find(['/', '?']);
    let (server, rest) = written.split_at(end.map_or(written.len(), |at| start + at));
    match server[start..].rsplit_once(':') {
        // Le dernier « : » d'une adresse IPv6 n'annonce pas un port ; 0 laisse le système choisir.
        Some((host, port)) if !port.contains(']') => {
            let port = port.parse().ok().filter(|&port| port != 0);
            (&server[..start + host.len()], port, rest)
        }
        _ => (server, None, rest),
    }
}

/// L'autre boucle locale. Poste sans IPv6 : `None`.
async fn twin(port: u16) -> Result<Option<TcpListener>> {
    let address = Ipv6Addr::LOCALHOST.into();
    let twin = bind(address, port).await;
    // Sans IPv6, aucun port ne s'ouvre. Si un autre s'ouvre, un programme tient celui-ci et le navigateur
    // irait chez lui : le système a plusieurs façons de le dire, aucune ne doit passer pour la première.
    if twin.is_err() && bind(address, 0).await.is_err() {
        return Ok(None);
    }
    twin.map(Some)
}

async fn bind(address: IpAddr, port: u16) -> Result<TcpListener> {
    let bound = TcpListener::bind((address, port)).await;
    let port = ("port", port.to_string());
    bound.map_err(|cause| Error::new(Code::OauthPort, [port]).caused_by(cause))
}

/// Une connexion, une réponse. Rend ce qu'elle a apporté, une fois la page remise au navigateur.
async fn serve(stream: TcpStream, expected: Arc<(Vec<u8>, Expected)>) -> Outcome {
    let found = Arc::new(Mutex::new(None));
    let service = service_fn(|request| {
        let (expected, found) = (expected.clone(), found.clone());
        async move {
            let (response, outcome) = answer(request, &expected).await;
            if outcome.is_some() {
                *found.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
            }
            Ok::<_, Infallible>(response)
        }
    });
    let mut server = http1::Builder::new();
    let served = server
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service);
    // Le navigateur a pu partir avant la fin de la page : le retour compte quand même.
    let _ = served.await;
    found.lock().unwrap_or_else(PoisonError::into_inner).take()
}

async fn answer(
    request: http::Request<Incoming>,
    expected: &(Vec<u8>, Expected),
) -> (Response, Outcome) {
    let (path, expected) = expected;
    let is_relayed = expected.is_fragment && request.method() == Method::POST;
    let is_ours = percent_decode_str(request.uri().path()).eq(path.iter().copied());
    if !is_ours || !(is_relayed || request.method() == Method::GET) {
        return (page(StatusCode::NOT_FOUND, LOST), None);
    }
    let fields = if is_relayed {
        let body = Limited::new(request.into_body(), MAX_FRAGMENT)
            .collect()
            .await;
        body.map_or_else(|_| Fields::new(), |body| form(&body.to_bytes()))
    } else {
        form(request.uri().query().unwrap_or_default().as_bytes())
    };
    let state = fields.get("state").and_then(serde_json::Value::as_str);
    if expected.is_fragment && !is_relayed && state.is_none() {
        return (relay(), None);
    }
    let state = state.unwrap_or_default().as_bytes();
    if verify_slices_are_equal(state, expected.state.expose().as_bytes()).is_err() {
        return (page(StatusCode::BAD_REQUEST, LOST), None);
    }
    match refusal(&fields) {
        Some(error) => (page(StatusCode::OK, REFUSED), Some(Err(error))),
        None => (page(StatusCode::OK, DONE), Some(Ok(fields))),
    }
}

const DONE: [&str; 2] = [
    "Retour reçu. Vous pouvez fermer cette page et revenir à IamApi.",
    "Received. You can close this page and return to IamApi.",
];
const REFUSED: [&str; 2] = [
    "L'autorisation a été refusée. Le motif est affiché dans IamApi.",
    "The authorization was refused. IamApi shows the reason.",
];
const LOST: [&str; 2] = [
    "Aucune demande en cours ne correspond à cette page. Recommencez depuis IamApi.",
    "No pending request matches this page. Start again from IamApi.",
];

/// Renvoie l'ancre à IamApi, puis l'efface de la barre d'adresse : un jeton s'y trouve.
const RELAY: &str = "fetch(location.pathname,{method:'POST',body:location.hash.slice(1)});\
    history.replaceState(null,'',location.pathname)";

fn relay() -> Response {
    let hash = BASE64_STANDARD.encode(digest(&SHA256, RELAY.as_bytes()));
    let policy = format!("script-src 'sha256-{hash}'; connect-src 'self'; ");
    document(
        StatusCode::OK,
        DONE,
        &format!("<script>{RELAY}</script>"),
        &policy,
    )
}

fn page(status: StatusCode, texts: [&str; 2]) -> Response {
    document(status, texts, "", "")
}

/// Page fixe : rien de ce que le navigateur a envoyé n'y figure.
fn document(status: StatusCode, [fr, en]: [&str; 2], script: &str, policy: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\"><title>IamApi</title>\
         <p>{fr}</p><p lang=\"en\">{en}</p>{script}</html>"
    );
    let policy = format!(
        "default-src 'none'; {policy}base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    let mut response = http::Response::new(Full::from(html));
    *response.status_mut() = status;
    for (name, value) in [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CONTENT_SECURITY_POLICY, &policy),
        (header::CACHE_CONTROL, "no-store"),
        // L'adresse porte le code d'autorisation.
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        if let Ok(value) = http::HeaderValue::from_str(value) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}
