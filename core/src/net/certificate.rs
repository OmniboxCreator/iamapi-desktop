//! Défaut exact d'un certificat, tiré de la chaîne reçue.
//!
//! Le système ne suffit pas : sous Windows, il ne rend qu'un code.

use super::authority::is_authority;
use super::endpoint::Endpoint;
use crate::error::{Code, Error};
use aws_lc_rs::digest::{SHA256, digest};
use rustls::CertificateError as Refusal;
use rustls::pki_types::CertificateDer;
use std::net::IpAddr;
use std::time::{SystemTime, UNIX_EPOCH};
use x509_parser::prelude::{ASN1Time, FromDer, GeneralName, X509Certificate, X509Name};

/// Un nom ou une liste de noms venus du serveur sont coupés au-delà.
const MAX_TEXT: usize = 200;
const UNKNOWN: &str = "–";

/// Défaut d'un certificat, et de quoi le montrer à la personne qui gère ce serveur.
///
/// Ces textes viennent du serveur : longueur bornée, sans caractère de contrôle ni d'inversion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertificateProblem {
    pub defect: Defect,
    /// Émetteur du certificat en cause, ou autorité qui manque si [`Defect::UnknownIssuer`].
    pub issuer: String,
    /// SHA-256 du certificat en cause : `AB:CD:…`.
    pub fingerprint: String,
    pub port: u16,
    /// Adresse jointe : celle du proxy s'il y en a un.
    pub address: IpAddr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Defect {
    /// `date` : RFC 3339, temps universel.
    Expired {
        subject: String,
        date: String,
    },
    NotYetValid {
        subject: String,
        date: String,
    },
    WrongName {
        names: String,
    },
    /// Aucun nom de serveur, le plus souvent faute de `subjectAltName`.
    NoName {
        subject: String,
    },
    /// Auto-signé, et qui ne peut pas être ajouté aux autorités.
    SelfSigned {
        subject: String,
    },
    /// Auto-signé, et autorité : il peut être ajouté.
    OwnAuthority {
        subject: String,
    },
    UnknownIssuer,
    Revoked,
    Other,
}

impl CertificateProblem {
    /// Même code et même texte, que le défaut arrête l'envoi ou que l'utilisateur passe outre.
    pub fn error(&self, host: &str) -> Error {
        let problem = self.clone();
        let host = ("host", host.to_owned());
        let port = ("port", problem.port.to_string());
        let ip = ("address", problem.address.to_string());
        let issuer = ("issuer", problem.issuer);
        let print = ("fingerprint", problem.fingerprint);
        match problem.defect {
            Defect::Expired { subject, date } => {
                let (subject, date) = (("subject", subject), ("date", date));
                let params = [host, port, ip, issuer, print, subject, date];
                Error::new(Code::NetTlsExpired, params)
            }
            Defect::NotYetValid { subject, date } => {
                let (subject, date) = (("subject", subject), ("date", date));
                let params = [host, port, ip, issuer, print, subject, date];
                Error::new(Code::NetTlsNotYetValid, params)
            }
            Defect::WrongName { names } => {
                let params = [host, port, ip, issuer, print, ("names", names)];
                Error::new(Code::NetTlsWrongName, params)
            }
            Defect::NoName { subject } => {
                let params = [host, port, ip, issuer, print, ("subject", subject)];
                Error::new(Code::NetTlsNoName, params)
            }
            Defect::SelfSigned { subject } => {
                let params = [host, port, ip, issuer, print, ("subject", subject)];
                Error::new(Code::NetTlsSelfSigned, params)
            }
            Defect::OwnAuthority { subject } => {
                let params = [host, port, ip, issuer, print, ("subject", subject)];
                Error::new(Code::NetTlsOwnAuthority, params)
            }
            Defect::UnknownIssuer => {
                Error::new(Code::NetTlsUnknownIssuer, [host, port, ip, issuer, print])
            }
            Defect::Revoked => Error::new(Code::NetTlsRevoked, [host, port, ip, issuer, print]),
            Defect::Other => Error::new(Code::NetTlsCertificate, [host, port, ip, issuer, print]),
        }
    }
}

/// Serveur en cause : port demandé, et adresse jointe.
pub(super) type Place = (u16, IpAddr);

/// `chain` : certificat du serveur d'abord. `error` : refus du système, ou signature fausse.
pub(super) fn diagnose(
    error: &rustls::Error,
    chain: &[CertificateDer<'_>],
    (port, address): Place,
) -> CertificateProblem {
    let parsed: Vec<_> = chain.iter().filter_map(parse).collect();
    let leaf = parsed.first();
    let problem = |defect, guilty: Option<&X509Certificate<'_>>, issuer: Option<String>| {
        let own = guilty.map(|certificate| name(certificate.issuer()));
        // Même illisible, un certificat a une empreinte.
        let der = guilty.map(X509Certificate::as_raw);
        let der = der.or_else(|| chain.first().map(AsRef::as_ref));
        CertificateProblem {
            defect,
            issuer: issuer.or(own).unwrap_or_else(|| UNKNOWN.to_owned()),
            fingerprint: der.map_or_else(|| UNKNOWN.to_owned(), fingerprint),
            port,
            address,
        }
    };
    let (Some(leaf), rustls::Error::InvalidCertificate(refusal)) = (leaf, error) else {
        return problem(Defect::Other, leaf, None);
    };
    match refusal {
        // Windows rend « expiré » dans les deux cas : seules les dates disent lequel.
        Refusal::Expired
        | Refusal::ExpiredContext { .. }
        | Refusal::NotValidYet
        | Refusal::NotValidYetContext { .. } => {
            let (defect, guilty) = outdated(&parsed, leaf);
            problem(defect, Some(guilty), None)
        }
        Refusal::NotValidForName | Refusal::NotValidForNameContext { .. } => {
            let names = covered_names(leaf);
            let subject = name(leaf.subject());
            let defect = names.map_or(Defect::NoName { subject }, |names| Defect::WrongName {
                names,
            });
            problem(defect, Some(leaf), None)
        }
        Refusal::Revoked => problem(Defect::Revoked, Some(leaf), None),
        _ if leaf.issuer() == leaf.subject() => problem(self_signed(leaf), Some(leaf), None),
        Refusal::UnknownIssuer => {
            let missing = missing_issuer(leaf, &parsed);
            problem(Defect::UnknownIssuer, Some(leaf), Some(missing))
        }
        _ => problem(Defect::Other, Some(leaf), None),
    }
}

/// Ce qu'on peut faire d'un certificat auto-signé dépend de ce qu'il dit de lui-même.
fn self_signed(leaf: &X509Certificate<'_>) -> Defect {
    let subject = name(leaf.subject());
    match covered_names(leaf) {
        // Même ajouté aux autorités, il serait refusé.
        None => Defect::NoName { subject },
        Some(_) if is_authority(leaf) => Defect::OwnAuthority { subject },
        Some(_) => Defect::SelfSigned { subject },
    }
}

/// Certificat de la chaîne hors de ses dates.
fn outdated<'c, 'a>(
    chain: &'c [X509Certificate<'a>],
    leaf: &'c X509Certificate<'a>,
) -> (Defect, &'c X509Certificate<'a>) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |elapsed| elapsed.as_secs() as i64);
    let early = |c: &&X509Certificate<'_>| c.validity().not_before.timestamp() > now;
    if let Some(guilty) = chain.iter().find(early) {
        let defect = Defect::NotYetValid {
            subject: name(guilty.subject()),
            date: instant(&guilty.validity().not_before),
        };
        return (defect, guilty);
    }
    let expired = |c: &&X509Certificate<'_>| c.validity().not_after.timestamp() < now;
    let guilty = chain.iter().find(expired).unwrap_or(leaf);
    let defect = Defect::Expired {
        subject: name(guilty.subject()),
        date: instant(&guilty.validity().not_after),
    };
    (defect, guilty)
}

pub(super) fn parse<'a>(der: &'a CertificateDer<'_>) -> Option<X509Certificate<'a>> {
    let (_, certificate) = X509Certificate::from_der(der.as_ref()).ok()?;
    Some(certificate)
}

/// Remonte la chaîne reçue jusqu'au maillon dont l'émetteur n'a pas été fourni.
fn missing_issuer(leaf: &X509Certificate<'_>, chain: &[X509Certificate<'_>]) -> String {
    let last = chain.iter().skip(1).fold(leaf, |current, _| {
        let parent = chain.iter().find(|c| c.subject() == current.issuer());
        parent.unwrap_or(current)
    });
    name(last.issuer())
}

/// `None` : aucun nom de serveur. Une adresse de courrier, par exemple, n'en est pas un.
fn covered_names(certificate: &X509Certificate<'_>) -> Option<String> {
    let extension = certificate.subject_alternative_name().ok()??;
    let names = extension.value.general_names.iter();
    let names = names.filter_map(|name| match name {
        GeneralName::DNSName(dns) => Some((*dns).to_owned()),
        GeneralName::IPAddress(ip) => Some(address(ip)),
        _ => None,
    });
    let names: Vec<_> = names.collect();
    (!names.is_empty()).then(|| shorten(&names.join(", ")))
}

fn address(bytes: &[u8]) -> String {
    let v4 = <[u8; 4]>::try_from(bytes).map(std::net::IpAddr::from);
    let ip = v4.or_else(|_| <[u8; 16]>::try_from(bytes).map(std::net::IpAddr::from));
    ip.map_or_else(|_| "?".to_owned(), |ip| ip.to_string())
}

pub(super) fn name(name: &X509Name<'_>) -> String {
    shorten(&name.to_string())
}

/// Texte fourni par le serveur : une seule ligne, de longueur bornée, qui se lit dans l'ordre où elle est
/// écrite.
fn shorten(text: &str) -> String {
    // Sens de lecture, et séparateurs de ligne et de paragraphe (U+2028, U+2029).
    let moves = |c: char| matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let is_shown = |c: &char| !c.is_control() && !moves(*c);
    let clean: String = text.chars().filter(is_shown).collect();
    match clean.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}…", &clean[..end]),
        None => clean,
    }
}

pub(super) fn fingerprint(der: &[u8]) -> String {
    let digest = digest(&SHA256, der);
    let bytes: Vec<_> = digest.as_ref().iter().map(|b| format!("{b:02X}")).collect();
    bytes.join(":")
}

/// `2026-12-23T08:30:00Z` : exact, lisible dans toutes les langues et par l'interface.
fn instant(time: &ASN1Time) -> String {
    let at = time.to_datetime();
    let (year, month, day) = (at.year(), u8::from(at.month()), at.day());
    let (hour, minute, second) = at.to_hms();
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Défaut d'un certificat, cause comprise.
pub(super) fn refused(
    problem: CertificateProblem,
    endpoint: &Endpoint,
    cause: rustls::Error,
) -> Error {
    problem.error(&endpoint.host.to_string()).caused_by(cause)
}
