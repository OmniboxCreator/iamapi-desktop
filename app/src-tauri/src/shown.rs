//! Ce qui part vers la webview, sans aucun secret (docs/06, section 4). Seul endroit où un en-tête, une réponse ou l'échec d'un
//! envoi prend sa forme montrée.

use crate::api::*;
use crate::reading::Subject;
use iamapi_core::error::Error;
use iamapi_core::net;
use iamapi_core::request::{self, HeaderOrigin, header_text};
use iamapi_core::vars;
use iamapi_core::vault::{Redactor, Secret};
use iamapi_core::view;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

pub const MASK: &str = "•••";

/// Millisecondes depuis 1970.
pub fn millis(at: SystemTime) -> i64 {
    let since = |span: Duration| i64::try_from(span.as_millis()).unwrap_or(i64::MAX);
    match at.duration_since(UNIX_EPOCH) {
        Ok(after) => since(after),
        Err(before) => -since(before.duration()),
    }
}

/// Un envoi, réponse reçue.
pub struct Sent<'a> {
    pub exchange: &'a net::Exchange,
    pub kind: view::BodyKind,
    pub subject: &'a Subject,
    pub at: SystemTime,
    /// Redirections comprises, demande de jeton exceptée.
    pub total: Duration,
    /// En-têtes retirés à chaque redirection.
    pub removed: Vec<Vec<String>>,
}

/// Rien n'y est montré sans passer par `redactor`, qui connaît aussi les cookies de chaque étape.
pub fn exchange(response: ResponseId, sent: Sent, redactor: &Redactor) -> Option<Exchange> {
    let (exchange, subject) = (sent.exchange, sent.subject);
    let text = |text: &str| redactor.redact(text).into_owned();
    let (last, before) = exchange.hops.split_last()?;
    let (head, body) = (&exchange.response.head, &exchange.response.body);
    let written = last.request.headers.iter();
    let read = head.headers.iter();
    let discarded = exchange.hops.iter().map(|hop| hop.response.discarded.len());
    Some(Exchange {
        checks: Vec::new(),
        journal: Vec::new(),
        page: false,
        response,
        environment: subject.environment.clone(),
        sent_at: millis(sent.at),
        method: last.request.method.clone(),
        address: text(&last.request.url),
        sent: written.map(|one| header(one, subject, redactor)).collect(),
        version: head.version.to_owned(),
        status: head.status,
        reason: text(&head.reason),
        headers: read
            .map(|(name, value)| received(name, value, redactor))
            .collect(),
        discarded: discarded.sum(),
        timings: timings(&last.timings, sent.total),
        remote: last.remote.to_string(),
        proxy: last.proxy.as_deref().map(text),
        proxy_source: last.proxy_source.map(ProxySource::from),
        script_skipped: (last.script_skipped.as_ref()).map(|error| masked(error.into(), redactor)),
        proxy_set_aside: last.proxy_set_aside,
        tls: tls(last, redactor),
        client_certificate: client_certificate(last),
        certificate_unasked: last.unasked().map(|error| masked(error.into(), redactor)),
        login: last.login.map(login),
        proxy_login: last.proxy_login.map(login),
        redirects: redirects(before, sent.removed, redactor),
        wire_size: body.wire_size,
        size: body.size,
        content_type: body.content_type.as_deref().map(text),
        body: sent.kind.into(),
        end_unconfirmed: body.end_unconfirmed,
    })
}

fn client_certificate(hop: &net::Hop) -> Option<SentCertificate> {
    let net::ClientAuth::Sent(sent) = &hop.tls.as_ref()?.client else {
        return None;
    };
    Some(SentCertificate {
        subject: sent.subject.clone(),
        fingerprint: sent.fingerprint.clone(),
    })
}

fn login(used: net::LoginUsed) -> LoginUsed {
    LoginUsed {
        protocol: used.protocol.to_owned(),
        is_fallback: used.is_fallback,
    }
}

fn redirects(hops: &[net::Hop], removed: Vec<Vec<String>>, redactor: &Redactor) -> Vec<Redirect> {
    let text = |text: &str| redactor.redact(text).into_owned();
    let mut removed = removed.into_iter();
    let shown = |hop: &net::Hop| Redirect {
        status: hop.response.status,
        address: text(&hop.request.url),
        removed: removed
            .next()
            .unwrap_or_default()
            .iter()
            .map(|name| text(name))
            .collect(),
    };
    hops.iter().map(shown).collect()
}

fn tls(hop: &net::Hop, redactor: &Redactor) -> Option<Tls> {
    let tls = hop.tls.as_ref()?;
    let url = Url::parse(&hop.request.url).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
    let ignored = tls.ignored.as_ref();
    Some(Tls {
        version: tls.version.to_owned(),
        cipher: tls.cipher.map(str::to_owned),
        ignored: ignored.map(|problem| masked(problem.error(host).into(), redactor)),
    })
}

/// Échec d'un envoi : l'hôte d'une redirection, par exemple, est choisi par le serveur.
pub fn masked(mut failure: Failure, redactor: &Redactor) -> Failure {
    for value in failure.params.values_mut() {
        *value = redactor.redact(value).into_owned();
    }
    failure
}

/// En-tête envoyé. Un en-tête sensible se cache en entier si rien n'y est reconnu : un secret très court, collé à d'autres
/// lettres. Sauf s'il attend une variable, dont le nom est à montrer.
pub fn header(header: &request::Header, subject: &Subject, redactor: &Redactor) -> Header {
    let is_jar = header.sensitive && header.origin == HeaderOrigin::Automatic;
    let mut value = redactor.redact(&header.value).into_owned();
    let is_plain = value == header.value && !value.contains("{{") && !value.is_empty();
    if is_jar || header.sensitive && is_plain {
        value = MASK.to_owned();
    }
    Header {
        name: redactor.redact(&header.name).into_owned(),
        masked: value != header.value,
        value,
        origin: match &header.origin {
            HeaderOrigin::Written(origin) => Some(self::origin(origin, subject)),
            _ => None,
        },
    }
}

/// En-tête reçu. Un cookie vaut une authentification.
fn received(name: &str, value: &[u8], redactor: &Redactor) -> Header {
    let read = header_text(value);
    let value = match name {
        "set-cookie" => MASK.to_owned(),
        _ => redactor.redact(&read).into_owned(),
    };
    Header {
        name: redactor.redact(name).into_owned(),
        masked: value != read,
        value,
        origin: None,
    }
}

/// Niveau qui déclare une variable ou un en-tête. Le document affiché n'a pas de chemin.
pub fn origin(origin: &vars::Origin, subject: &Subject) -> Origin {
    let (level, name, path) = match origin {
        vars::Origin::Folder(at) => (Level::Folder, at.name.clone(), at.path.to_string()),
        vars::Origin::Environment(at) => (Level::Environment, at.name.clone(), at.path.to_string()),
        vars::Origin::Global => {
            return Origin {
                level: Level::Global,
                name: String::new(),
                path: None,
            };
        }
        vars::Origin::Collection => (Level::Collection, String::new(), String::new()),
        vars::Origin::Request | vars::Origin::Runtime => {
            let level = match origin {
                vars::Origin::Runtime => Level::Session,
                _ => Level::Request,
            };
            return Origin {
                level,
                name: String::new(),
                path: None,
            };
        }
    };
    let is_shown = subject.kind != DocKind::Request
        && subject
            .path
            .as_ref()
            .is_some_and(|own| own.as_str() == path);
    Origin {
        level,
        name,
        path: (!is_shown).then_some(RelPath(path)),
    }
}

fn timings(timings: &net::Timings, total: Duration) -> Timings {
    let ms = |span: Duration| (span.as_secs_f64() * 1000.0).round() as u64;
    Timings {
        dns: timings.dns.map(ms),
        connect: ms(timings.connect),
        proxy: timings.proxy.map(ms),
        tls: timings.tls.map(ms),
        send: ms(timings.send),
        wait: ms(timings.wait),
        download: ms(timings.download),
        total: ms(total),
    }
}

/// Tous les secrets d'un envoi, chacun une fois.
pub fn redactor(mut secrets: Vec<Secret>) -> Redactor {
    secrets.sort_unstable_by(|one, other| one.expose().cmp(other.expose()));
    secrets.dedup();
    Redactor::new(&secrets)
}

/// Serveur dont le certificat vient d'être refusé : seul lui pourra s'en passer, une fois.
pub fn distrusted(error: &Error) -> Option<(String, u16)> {
    let is_certificate = error.params.contains_key("fingerprint");
    let host = error.params.get("host").filter(|_| is_certificate)?;
    Some((host.clone(), error.params.get("port")?.parse().ok()?))
}

impl From<net::ProxySource> for ProxySource {
    fn from(source: net::ProxySource) -> Self {
        match source {
            net::ProxySource::Chosen => Self::Chosen,
            net::ProxySource::Environment => Self::Environment,
            net::ProxySource::System => Self::System,
            net::ProxySource::Script => Self::Script,
            net::ProxySource::Detected => Self::Detected,
        }
    }
}

impl From<view::BodyKind> for BodyKind {
    fn from(kind: view::BodyKind) -> Self {
        match kind {
            view::BodyKind::Empty => Self::Empty,
            view::BodyKind::Json => Self::Json,
            view::BodyKind::Xml => Self::Xml,
            view::BodyKind::Html => Self::Html,
            view::BodyKind::Text => Self::Text,
            view::BodyKind::Image => Self::Image,
            view::BodyKind::Binary => Self::Binary,
        }
    }
}
