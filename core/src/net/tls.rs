//! TLS : autorités, vérification débrayable, certificat client, raison des refus.

use super::authority::{self, Authority};
use super::certificate::{CertificateProblem, Place, diagnose, refused};
use super::endpoint::Endpoint;
use super::identity::{ClientAuth, Identity, Presenter};
use super::wire::BoxedIo;
use crate::error::{Code, Error, Result};
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{AlertDescription, ClientConfig, DigitallySignedStruct, PeerIncompatible};
use rustls::{ProtocolVersion, SignatureScheme};
use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use url::Host;

type Chain = Vec<CertificateDer<'static>>;

/// Coûteux à construire (lecture du magasin du système) : un seul par [`super::Client`].
pub(super) struct Tls {
    config: ClientConfig,
    verifier: Arc<dyn ServerCertVerifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsInfo {
    /// `TLS 1.2` ou `TLS 1.3`.
    pub version: &'static str,
    pub cipher: Option<&'static str>,
    /// Défaut réel du certificat, passé outre parce que la vérification est désactivée.
    pub ignored: Option<CertificateProblem>,
    /// Certificat client demandé par le serveur, et celui qu'il a reçu.
    pub client: ClientAuth,
}

/// Seul endroit où le fournisseur cryptographique est choisi.
pub(super) fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

impl Tls {
    /// `system_roots` : voir [`authority::verifier`].
    pub fn new(authority: Option<&Authority>, system_roots: Chain) -> Result<Self> {
        let failed = |cause| Error::new(Code::NetTrustStore, []).caused_by(cause);
        let provider = Arc::new(provider());
        let verifier = authority::verifier(authority, system_roots, provider.clone())?;
        let mut config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth();
        // Une session reprise saute les certificats : le défaut de celui du serveur ne serait plus signalé, et le
        // serveur garderait celui du client d'avant, quel que soit le choix de cet envoi. rustls ne reprend déjà pas une
        // session quand le vérificateur ou le certificat change d'objet, et chaque négociation a les siens ; ceci n'en
        // dépend pas.
        config.resumption = Resumption::disabled();
        Ok(Self { config, verifier })
    }

    pub async fn handshake(
        &self,
        io: BoxedIo,
        endpoint: &Endpoint,
        alpn: &[&[u8]],
        verify: bool,
        address: IpAddr,
        identity: Option<Arc<Identity>>,
    ) -> Result<(TlsStream<BoxedIo>, TlsInfo)> {
        let place = (endpoint.port, address);
        let recorder = Arc::new(Recorder {
            inner: self.verifier.clone(),
            verify,
            place,
            seen: Mutex::default(),
        });
        let mut config = self.config.clone();
        let presenter = Arc::new(Presenter::new(identity));
        config.client_auth_cert_resolver = presenter.clone();
        config.alpn_protocols = alpn.iter().map(|protocol| protocol.to_vec()).collect();
        let mut dangerous = config.dangerous();
        dangerous.set_certificate_verifier(recorder.clone());

        let connector = TlsConnector::from(Arc::new(config));
        let result = connector.connect(server_name(&endpoint.host)?, io).await;
        let problem = recorder.problem();
        let client = presenter.done();
        let stream =
            result.map_err(|error| classify(error, problem.clone(), endpoint, place, &client))?;
        let session = stream.get_ref().1;
        let info = TlsInfo {
            version: match session.protocol_version() {
                Some(ProtocolVersion::TLSv1_2) => "TLS 1.2",
                _ => "TLS 1.3",
            },
            cipher: session
                .negotiated_cipher_suite()
                .and_then(|suite| suite.suite().as_str()),
            ignored: problem,
            client,
        };
        Ok((stream, info))
    }
}

fn server_name(host: &Host) -> Result<ServerName<'static>> {
    match host {
        Host::Ipv4(ip) => Ok(ServerName::from(std::net::IpAddr::from(*ip))),
        Host::Ipv6(ip) => Ok(ServerName::from(std::net::IpAddr::from(*ip))),
        // Le point final d'un nom absolu ne figure jamais dans un certificat.
        Host::Domain(name) => ServerName::try_from(name.trim_end_matches('.').to_owned())
            .map_err(|cause| Error::new(Code::NetUrl, []).caused_by(cause)),
    }
}

/// Note la chaîne et le verdict du vrai vérificateur, puis applique le choix de l'utilisateur.
#[derive(Debug)]
struct Recorder {
    inner: Arc<dyn ServerCertVerifier>,
    verify: bool,
    place: Place,
    seen: Mutex<Option<CertificateProblem>>,
}

impl Recorder {
    fn problem(&self) -> Option<CertificateProblem> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.take()
    }

    /// Une signature fausse compte comme un défaut : le serveur montre le certificat d'un autre, sans
    /// en avoir la clé.
    fn judge(
        &self,
        verdict: std::result::Result<HandshakeSignatureValid, rustls::Error>,
        certificate: &CertificateDer<'_>,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        if verdict.is_err() {
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            // La négociation est en cause, pas les dates ni le nom.
            let refusal = rustls::Error::General(String::new());
            let chain = std::slice::from_ref(certificate);
            seen.get_or_insert_with(|| diagnose(&refusal, chain, self.place));
        }
        if self.verify {
            verdict
        } else {
            Ok(HandshakeSignatureValid::assertion())
        }
    }
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let inner = &self.inner;
        let verdict = inner.verify_server_cert(end_entity, intermediates, server_name, ocsp, now);
        if let Err(error) = &verdict {
            let chain: Vec<_> = [end_entity].into_iter().chain(intermediates).collect();
            let chain: Vec<_> = chain.into_iter().cloned().collect();
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            *seen = Some(diagnose(error, &chain, self.place));
        }
        if self.verify {
            verdict
        } else {
            Ok(ServerCertVerified::assertion())
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.judge(self.inner.verify_tls12_signature(message, cert, dss), cert)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.judge(self.inner.verify_tls13_signature(message, cert, dss), cert)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        use SignatureScheme as S;
        let mut schemes = self.inner.supported_verify_schemes();
        if !self.verify {
            schemes.extend([S::ECDSA_NISTP521_SHA512, S::ED448]);
            schemes.extend([S::RSA_PKCS1_SHA1, S::ECDSA_SHA1_Legacy]);
        }
        schemes
    }
}

/// Retrouve l'erreur rustls enfouie dans une erreur d'entrée-sortie.
pub(super) fn find_rustls(error: &io::Error) -> Option<&rustls::Error> {
    error.get_ref()?.downcast_ref()
}

fn classify(
    error: io::Error,
    problem: Option<CertificateProblem>,
    endpoint: &Endpoint,
    place: Place,
    client: &ClientAuth,
) -> Error {
    use rustls::Error as T;
    let host = endpoint.host.to_string();
    let Some(cause) = find_rustls(&error).cloned() else {
        return Error::new(Code::NetClosed, []).caused_by(error);
    };
    match cause {
        T::InvalidCertificate(_) => {
            let problem = problem.unwrap_or_else(|| diagnose(&cause, &[], place));
            refused(problem, endpoint, cause)
        }
        T::AlertReceived(description) => alert(description, &host, client),
        T::InvalidMessage(_) => {
            let params = [("host", host), ("port", endpoint.port.to_string())];
            Error::new(Code::NetTlsAbsent, params).caused_by(cause)
        }
        T::PeerIncompatible(PeerIncompatible::ServerDoesNotSupportTls12Or13) => {
            Error::new(Code::NetTlsVersion, [("host", host)]).caused_by(cause)
        }
        _ => Error::new(Code::NetTls, [("host", host)]).caused_by(cause),
    }
}

/// Erreur survenue après la négociation. Un refus du serveur peut encore arriver à ce moment.
pub(super) fn interrupted(cause: rustls::Error, host: &str, client: &ClientAuth) -> Error {
    match cause {
        // La négociation a réussi sans certificat client : l'alerte ne vise ni les chiffrements, ni le nom.
        rustls::Error::AlertReceived(_)
            if matches!(client, ClientAuth::NotAsked | ClientAuth::Withheld(_)) =>
        {
            unasked(host).caused_by(cause)
        }
        rustls::Error::AlertReceived(description) => alert(description, host, client),
        _ => Error::new(Code::NetTlsDamaged, [("host", host.to_owned())]).caused_by(cause),
    }
}

/// Le serveur n'a pas demandé de certificat client pendant la négociation, et refuse la requête : il le réclame peut-être
/// trop tard. Rien ne le dit à coup sûr, le texte non plus.
pub(super) fn unasked(host: &str) -> Error {
    Error::new(Code::NetTlsClientUnasked, [("host", host.to_owned())])
}

/// Une alerte ne dit pas à elle seule qu'elle vise le certificat client : en TLS 1.2, son absence est un simple échec
/// de négociation. Ce que le serveur a demandé et reçu avant lève le doute.
fn alert(description: AlertDescription, host: &str, client: &ClientAuth) -> Error {
    use AlertDescription as A;
    let is_about_client = matches!(
        description,
        A::CertificateRequired
            | A::HandshakeFailure
            | A::BadCertificate
            | A::UnsupportedCertificate
            | A::CertificateRevoked
            | A::CertificateExpired
            | A::CertificateUnknown
            | A::UnknownCA
            | A::AccessDenied
            | A::DecryptError
    );
    // OpenSSL en TLS 1.2 : clé P-521, courbe que rustls ne propose pas pour l'échange de clés.
    let is_about_sent = is_about_client || description == A::IllegalParameter;
    let host = ("host", host.to_owned());
    let error = match (description, client) {
        (A::ProtocolVersion, _) => Error::new(Code::NetTlsVersion, [host]),
        (_, ClientAuth::Sent(identity)) if is_about_sent => {
            let subject = ("subject", identity.subject.clone());
            let print = ("fingerprint", identity.fingerprint.clone());
            // `Debug` rend le nom donné à l'alerte par la RFC 8446, pas un message.
            let reason = ("reason", format!("{description:?}"));
            Error::new(Code::NetTlsClientRefused, [host, subject, print, reason])
        }
        (A::CertificateRequired, _) => Error::new(Code::NetTlsClientCertificate, [host]),
        (_, ClientAuth::Unanswered) if is_about_client => {
            Error::new(Code::NetTlsClientCertificate, [host])
        }
        _ => Error::new(Code::NetTlsRefused, [host]),
    };
    error.caused_by(rustls::Error::AlertReceived(description))
}
