//! Autorité de certification ajoutée à celles du système, ou mise à leur place.

use super::certificate::{name, parse};
use super::pem;
use crate::error::{Code, Error, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{WebPkiServerVerifier, verify_server_name};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, DigitallySignedStruct, RootCertStore, SignatureScheme};
use rustls_platform_verifier::Verifier;
use std::path::PathBuf;
use std::sync::Arc;
use x509_parser::prelude::{X509Certificate, X509Version};

type Verdict<T> = std::result::Result<T, rustls::Error>;

/// Tout certificat qu'elle a signé est accepté, pour n'importe quel nom : c'est aussi vrai du certificat d'un serveur ajouté
/// parce qu'il est sa propre autorité. L'écran qui propose de l'ajouter doit le dire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
    /// PEM, d'un ou plusieurs certificats, ou DER.
    pub file: PathBuf,
    /// Seule cette autorité compte, celles du système ne servent plus.
    pub replaces_system: bool,
}

/// `system` : autorités que les tests ajoutent à celles du système, et qui s'effacent avec elles.
pub(super) fn verifier(
    authority: Option<&Authority>,
    system: Vec<CertificateDer<'static>>,
    provider: Arc<CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>> {
    let Some(authority) = authority else {
        let system = Verifier::new_with_extra_roots(system, provider).map_err(unusable)?;
        return Ok(Arc::new(system));
    };
    let certificates = load(authority)?;
    let mut roots = RootCertStore::empty();
    for certificate in &certificates {
        // webpki est plus strict que notre lecteur. Le fichier est en cause, pas le système.
        let failed =
            |cause| pem::in_file(Code::NetCertificateFormat, &authority.file).caused_by(cause);
        roots.add(certificate.clone()).map_err(failed)?;
    }
    let roots = WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone());
    let roots = roots.build().map_err(unusable)?;
    let system = (!authority.replaces_system).then(|| {
        let known = certificates.iter().cloned().chain(system);
        Verifier::new_with_extra_roots(known, provider)
    });
    Ok(Arc::new(Added {
        system: system.transpose().map_err(unusable)?,
        roots,
        certificates,
    }))
}

fn unusable(cause: impl std::error::Error + Send + Sync + 'static) -> Error {
    Error::new(Code::NetTrustStore, []).caused_by(cause)
}

fn load(authority: &Authority) -> Result<Vec<CertificateDer<'static>>> {
    let path = &authority.file;
    let found = pem::certificates(&pem::read(path)?, path)?;
    let mut parsed = found.iter().filter_map(parse);
    if let Some(other) = parsed.find(|one| !is_authority(one)) {
        let path = ("path", path.to_string_lossy().into_owned());
        let subject = ("subject", name(other.subject()));
        return Err(Error::new(Code::NetNotAuthority, [path, subject]));
    }
    Ok(found)
}

/// Peut être ajouté. Sert aussi au diagnostic, qui ne doit pas conseiller un ajout refusé ici.
pub(super) fn is_authority(certificate: &X509Certificate<'_>) -> bool {
    // La version 1 n'a pas de quoi le dire : `openssl x509 -req -signkey` en fait encore des racines.
    let is_old_root =
        certificate.version() == X509Version::V1 && certificate.subject() == certificate.issuer();
    let can_sign = match certificate.key_usage() {
        Ok(Some(usage)) => usage.value.key_cert_sign(),
        _ => true,
    };
    is_old_root || certificate.is_ca() && can_sign
}

/// Le système juge d'abord, avec ses propres règles (révocation sous Windows). Il ne sait pas tout faire d'un
/// certificat ajouté :
/// - Windows ne se fie qu'à une racine, pas à une autorité intermédiaire ajoutée seule ;
/// - webpki, sous Linux, refuse un serveur qui est sa propre autorité, comme en fait `openssl req -x509`.
#[derive(Debug)]
struct Added {
    /// `None` : remplacé.
    system: Option<Verifier>,
    roots: Arc<WebPkiServerVerifier>,
    certificates: Vec<CertificateDer<'static>>,
}

impl ServerCertVerifier for Added {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Verdict<ServerCertVerified> {
        if self.certificates.contains(end_entity) {
            return verify_itself(end_entity, server_name, now);
        }
        let system = self.system.as_ref();
        let verdict = system.map(|system| {
            system.verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
        });
        match verdict {
            None
            | Some(Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer))) => {
                let roots = &self.roots;
                roots.verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            }
            Some(verdict) => verdict,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Verdict<HandshakeSignatureValid> {
        let roots = &self.roots;
        roots.verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Verdict<HandshakeSignatureValid> {
        let roots = &self.roots;
        roots.verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.roots.supported_verify_schemes()
    }
}

/// Le serveur présente le certificat même que l'utilisateur a ajouté : restent son nom et ses dates. La négociation
/// prouve ensuite qu'il en a la clé.
fn verify_itself(
    certificate: &CertificateDer<'_>,
    server_name: &ServerName<'_>,
    now: UnixTime,
) -> Verdict<ServerCertVerified> {
    let refused = |cause| Err(rustls::Error::InvalidCertificate(cause));
    let Some(parsed) = parse(certificate) else {
        return refused(CertificateError::BadEncoding);
    };
    let (now, validity) = (now.as_secs() as i64, parsed.validity());
    if now < validity.not_before.timestamp() {
        return refused(CertificateError::NotValidYet);
    }
    if now > validity.not_after.timestamp() {
        return refused(CertificateError::Expired);
    }
    verify_server_name(&ParsedCertificate::try_from(certificate)?, server_name)?;
    Ok(ServerCertVerified::assertion())
}
