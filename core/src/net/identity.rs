//! Certificat client : choix pour un hôte, lecture de ses fichiers, et ce que le serveur en a fait.
//!
//! - Le motif le plus précis l'emporte ; à précision égale, le premier. L'appelant range l'environnement, puis la
//!   collection, puis l'application.
//! - La clé n'est lue et déchiffrée qu'une fois, tant que ni ses fichiers ni sa phrase de passe ne changent. Elle reste
//!   ensuite en mémoire, dans la bibliothèque qui signe et qui l'efface à sa libération.
//! - Un envoi abandonné laisse finir l'ouverture en cours : son coût est borné, voir [`super::pfx::MAX_COST`].

use super::certificate::{fingerprint, name, parse};
use super::endpoint::{Endpoint, parse_setting};
use super::pem;
use super::pfx::{self, MAX_COST, Refusal, cost};
use super::proxy::{matches_wildcard, split_port};
use crate::error::{Code, Result};
use crate::request::{CertificateFiles, ClientCertificate};
use crate::vault::Secret;
use aws_lc_rs::hmac;
use pkcs8::EncryptedPrivateKeyInfoRef;
use pkcs8::der::SecretDocument;
use pkcs8::pkcs5::Error as Pkcs5Error;
use rustls::SignatureScheme;
use rustls::client::ResolvesClientCert;
use rustls::crypto::aws_lc_rs::sign::any_supported_type;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::sign::{CertifiedKey, SigningKey};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;
use url::Host;
use x509_parser::prelude::X509Certificate;
use zeroize::Zeroizing;

/// Certificat présenté à un serveur. Public : la clé n'y est pas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientIdentity {
    pub subject: String,
    /// SHA-256 : `AB:CD:…`.
    pub fingerprint: String,
}

/// Ce qu'un serveur, ou un proxy HTTPS, a demandé comme certificat client.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ClientAuth {
    /// Rien, et aucun certificat n'est prévu pour cet hôte.
    #[default]
    NotAsked,
    /// Rien, alors que ce certificat est prévu pour cet hôte : il n'est pas parti. Voir [`super::Hop::unasked`].
    ///
    /// shortcut: un serveur qui ne le réclame qu'après avoir lu la requête (renégociation de TLS 1.2, authentification après
    /// négociation de TLS 1.3) ne l'aura jamais, rustls ne fait ni l'un ni l'autre ; à lever le jour où il le fera.
    Withheld(ClientIdentity),
    /// Demandé, sans qu'aucun certificat convienne à cet hôte. Le serveur peut s'en passer.
    Unanswered,
    Sent(ClientIdentity),
}

/// Ouvre ce certificat sans rien envoyer : de quoi refuser un réglage fautif au moment où il s'enregistre.
pub fn check_certificate(certificate: &ClientCertificate) -> Result<ClientIdentity> {
    let files = certificate.files.clone()?;
    open(&files, &certificate.passphrase).map(|found| found.shown.clone())
}

/// Rang du domaine le plus précis qui couvre cet hôte et ce port.
pub(crate) fn best_domain<'a>(
    domains: impl Iterator<Item = &'a str>,
    endpoint: &Endpoint,
) -> Option<usize> {
    let ranked = domains.enumerate();
    let ranked = ranked.filter_map(|(at, domain)| Some((at, precision(domain, endpoint)?)));
    // À égalité, `min_by_key` rend le premier.
    let best = ranked.min_by_key(|(_, precision)| Reverse(*precision));
    best.map(|(at, _)| at)
}

/// Hôte exact d'abord, puis motif le plus long, puis port écrit. `None` : cet hôte n'est pas couvert.
///
/// Comme dans Bruno, `*` vaut tout texte, points compris, et `https://` peut précéder. À la différence de Bruno, rien
/// n'est permis après : `interne.example` n'y couvre pas `interne.example.ailleurs.test`. Un motif d'adresses ne couvre que
/// des adresses : `10.0.*` ne vaut pas pour `10.0.ailleurs.test`, que n'importe qui peut déposer.
fn precision(domain: &str, endpoint: &Endpoint) -> Option<(bool, usize, bool)> {
    let domain = domain.trim();
    let domain = domain
        .split_once("://")
        .map_or(domain, |(_, domain)| domain);
    let (pattern, port) = split_port(domain.trim_end_matches('/'));
    if port.is_some_and(|port| port != endpoint.port) {
        return None;
    }
    let plain = |host: &Host| match host {
        Host::Domain(name) => name.trim_end_matches('.').to_owned(),
        address => address.to_string().replace(['[', ']'], ""),
    };
    let host = plain(&endpoint.host);
    let pattern = if !is_address_pattern(pattern) {
        // Met aussi en minuscules et en punycode, comme l'hôte de l'adresse.
        plain(&parse_setting(pattern)?)
    } else if matches!(endpoint.host, Host::Domain(_)) {
        return None;
    } else {
        pattern.replace(['[', ']'], "").to_lowercase()
    };
    let is_exact = !pattern.contains('*');
    let is_covered = match is_exact {
        true => pattern == host,
        false => matches_wildcard(&pattern, &host),
    };
    is_covered.then_some((is_exact, pattern.len(), port.is_some()))
}

/// `192.168.*.10` ou `2001:db8::*` : comparé tel quel à l'adresse, dont la lecture refuserait l'étoile.
fn is_address_pattern(pattern: &str) -> bool {
    let is_digit = |c: char| c.is_ascii_digit();
    let is_v4 =
        pattern.contains(is_digit) && pattern.chars().all(|c| is_digit(c) || ".*".contains(c));
    pattern.contains('*') && (is_v4 || pattern.contains(':'))
}

/// Certificat prêt à servir.
#[derive(Debug)]
pub(super) struct Identity {
    key: Arc<CertifiedKey>,
    shown: ClientIdentity,
}

/// Clé déjà ouverte. Que ses fichiers ou la phrase de passe changent, et elle est relue : un autre certificat aux mêmes
/// fichiers, sans la bonne phrase de passe, ne l'emploie donc pas.
struct Known {
    stamp: Stamp,
    seal: Zeroizing<Vec<u8>>,
    identity: Arc<Identity>,
}

/// Taille et date de chaque fichier.
type Stamp = Vec<(u64, SystemTime)>;

#[derive(Clone, Default)]
pub(super) struct Identities(Arc<Mutex<HashMap<CertificateFiles, Known>>>);

impl Identities {
    /// `None` : aucun de ces certificats ne vise cet hôte. L'erreur nomme le fichier, et personne n'a été contacté.
    pub async fn find(
        &self,
        certificates: &[&ClientCertificate],
        endpoint: &Endpoint,
    ) -> Result<Option<Arc<Identity>>> {
        let domains = certificates.iter().map(|one| one.domain.as_str());
        let best = best_domain(domains, endpoint);
        let Some(chosen) = best.and_then(|at| certificates.get(at)) else {
            return Ok(None);
        };
        let files = chosen.files.clone()?;
        let (known, passphrase) = (self.clone(), chosen.passphrase.clone());
        let path = files.first().to_owned();
        // Lire et dériver une clé bloque.
        let loaded = tokio::task::spawn_blocking(move || known.load(files, &passphrase)).await;
        let failed = |cause| pem::in_file(Code::NetCertificateFormat, &path).caused_by(cause);
        loaded.map_err(failed)?.map(Some)
    }

    fn load(&self, files: CertificateFiles, passphrase: &Secret) -> Result<Arc<Identity>> {
        let stamp = stamp(&files)?;
        let known = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(one) = known().get(&files)
            && one.stamp == stamp
            && one.seal == one.identity.seal(passphrase)
        {
            return Ok(one.identity.clone());
        }
        let identity = Arc::new(open(&files, passphrase)?);
        let one = Known {
            stamp,
            seal: identity.seal(passphrase),
            identity: identity.clone(),
        };
        known().insert(files, one);
        Ok(identity)
    }
}

impl Identity {
    /// De quoi reconnaître la phrase de passe qui l'a ouverte, sans la garder.
    ///
    /// shortcut: qui lit la mémoire de l'application peut essayer des phrases contre ce sceau, mais il y trouve déjà la clé
    /// ouverte ; à lever si la clé en sort un jour, par exemple vers le magasin de Windows.
    fn seal(&self, passphrase: &Secret) -> Zeroizing<Vec<u8>> {
        // Propre à ce certificat : des condensats calculés d'avance n'y servent à rien.
        let key = hmac::Key::new(hmac::HMAC_SHA256, self.shown.fingerprint.as_bytes());
        let seal = hmac::sign(&key, passphrase.expose().as_bytes());
        Zeroizing::new(seal.as_ref().to_vec())
    }
}

impl CertificateFiles {
    fn first(&self) -> &Path {
        let (Self::Pem { certificate, .. } | Self::Pkcs12(certificate)) = self;
        certificate
    }
}

fn stamp(files: &CertificateFiles) -> Result<Stamp> {
    let paths = match files {
        CertificateFiles::Pem { certificate, key } => vec![certificate, key],
        CertificateFiles::Pkcs12(path) => vec![path],
    };
    let mut seen = Vec::with_capacity(paths.len());
    for path in paths {
        let metadata = pem::metadata(path)?;
        let modified = metadata.modified();
        let failed = |cause| pem::in_file(Code::NetCertificateFile, path).caused_by(cause);
        seen.push((metadata.len(), modified.map_err(failed)?));
    }
    Ok(seen)
}

fn open(files: &CertificateFiles, passphrase: &Secret) -> Result<Identity> {
    let (certificates, keys, path) = match files {
        CertificateFiles::Pem { certificate, key } => {
            let certificates = pem::certificates(&pem::read(certificate)?, certificate)?;
            (certificates, vec![pem_key(key, passphrase)?], key)
        }
        CertificateFiles::Pkcs12(path) => {
            let (certificates, keys) = pkcs12(path, passphrase)?;
            (certificates, keys, path)
        }
    };
    let parsed = certificates.iter();
    let parsed: Vec<_> = parsed.filter_map(|der| Some((der, parse(der)?))).collect();
    let mut found = keys
        .into_iter()
        .filter_map(|key| Some((chain(&parsed, &key)?, key)));
    let Some((chain, key)) = found.next() else {
        return Err(pem::in_file(Code::NetKeyMismatch, path));
    };
    let leaf = chain.first().and_then(|der| Some((parse(der)?, der)));
    let shown = leaf.map(|(leaf, der)| ClientIdentity {
        subject: name(leaf.subject()),
        fingerprint: fingerprint(der),
    });
    let shown = shown.ok_or_else(|| pem::in_file(Code::NetCertificateFormat, path))?;
    let key = Arc::new(CertifiedKey::new(chain, key));
    Ok(Identity { key, shown })
}

/// Bien plus qu'une chaîne réelle. Un fichier piégé ferait sinon vérifier des millions de signatures.
const MAX_CHAIN: usize = 10;

/// Le certificat de cette clé, puis ceux qui le relient à son autorité, où qu'ils soient dans le fichier. La racine
/// n'est pas envoyée : le serveur a la sienne (RFC 8446, section 4.4.2).
fn chain(
    parsed: &[(&CertificateDer<'static>, X509Certificate<'_>)],
    key: &Arc<dyn SigningKey>,
) -> Option<Vec<CertificateDer<'static>>> {
    let key = key.public_key()?;
    // Comparé ici : rustls refuse de lire un certificat de version 1, qu'`openssl x509 -req` fait encore.
    let is_own = |(_, one): &&(_, X509Certificate<'_>)| one.public_key().raw == key.as_ref();
    let (own, leaf) = parsed.iter().find(is_own)?;
    let (mut chain, mut last) = (vec![(*own).clone()], leaf);
    while chain.len() < MAX_CHAIN {
        let named = || {
            parsed
                .iter()
                .filter(|(_, one)| one.subject() == last.issuer())
        };
        // Une autorité renouvelée garde son nom : seule la signature dit laquelle a émis. À défaut, quand son algorithme
        // n'est pas de ceux que notre lecteur vérifie, la première de ce nom.
        let signer = named().find(|(_, one)| last.verify_signature(Some(one.public_key())).is_ok());
        let Some((der, issuer)) = signer.or_else(|| named().next()) else {
            break;
        };
        if issuer.subject() == issuer.issuer() || chain.contains(der) {
            break;
        }
        chain.push((*der).clone());
        last = issuer;
    }
    Some(chain)
}

fn pem_key(path: &Path, passphrase: &Secret) -> Result<Arc<dyn SigningKey>> {
    let unsupported = || pem::in_file(Code::NetKeyFormat, path);
    let bytes = pem::read(path)?;
    let mut sections = pem::sections(&bytes);
    let section = sections.find(|section| section.label.ends_with(b"PRIVATE KEY"));
    let Some(section) = section else {
        let is_binary = PrivateKeyDer::try_from(&bytes[..]).is_ok()
            || EncryptedPrivateKeyInfoRef::try_from(&bytes[..]).is_ok();
        return Err(match is_binary {
            true => unsupported(),
            false => pem::in_file(Code::NetKeyMissing, path),
        });
    };
    let der = section.der().ok_or_else(unsupported)?;
    let clear;
    let key = match section.label {
        b"PRIVATE KEY" => PrivateKeyDer::Pkcs8(der[..].into()),
        b"RSA PRIVATE KEY" => PrivateKeyDer::Pkcs1(der[..].into()),
        b"EC PRIVATE KEY" => PrivateKeyDer::Sec1(der[..].into()),
        b"ENCRYPTED PRIVATE KEY" => {
            clear = decrypt(&der, passphrase, path)?;
            PrivateKeyDer::Pkcs8(clear.as_bytes().into())
        }
        _ => return Err(unsupported()),
    };
    signing_key(&key, path)
}

fn signing_key(key: &PrivateKeyDer<'_>, path: &Path) -> Result<Arc<dyn SigningKey>> {
    let unsupported = |cause| pem::in_file(Code::NetKeyType, path).caused_by(cause);
    any_supported_type(key).map_err(unsupported)
}

fn decrypt(der: &[u8], passphrase: &Secret, path: &Path) -> Result<SecretDocument> {
    let unsupported = || pem::in_file(Code::NetKeyFormat, path);
    let locked = EncryptedPrivateKeyInfoRef::try_from(der);
    let locked = locked.map_err(|cause| unsupported().caused_by(cause))?;
    if cost(&locked.encryption_algorithm).is_none_or(|cost| cost > MAX_COST) {
        return Err(unsupported());
    }
    if passphrase.expose().is_empty() {
        return Err(pem::in_file(Code::NetPassphraseMissing, path));
    }
    let clear = locked.decrypt(passphrase.expose());
    clear.map_err(|cause| match cause {
        pkcs8::Error::EncryptedPrivateKey(
            Pkcs5Error::UnsupportedAlgorithm { .. } | Pkcs5Error::AlgorithmParametersInvalid { .. },
        ) => unsupported().caused_by(cause),
        // Le contenu déchiffré n'est pas une clé, ou son remplissage est faux.
        _ => pem::in_file(Code::NetPassphraseWrong, path).caused_by(cause),
    })
}

type Unlocked = (Vec<CertificateDer<'static>>, Vec<Arc<dyn SigningKey>>);

fn pkcs12(path: &Path, passphrase: &Secret) -> Result<Unlocked> {
    let contents = pfx::read(&pem::read(path)?, passphrase.expose(), MAX_COST);
    let contents = contents.map_err(|refusal| match refusal {
        Refusal::Unreadable(cause) => {
            pem::in_file(Code::NetCertificateFormat, path).caused_by(cause)
        }
        Refusal::Locked if passphrase.expose().is_empty() => {
            pem::in_file(Code::NetPassphraseMissing, path)
        }
        Refusal::Locked => pem::in_file(Code::NetPassphraseWrong, path),
    })?;
    if contents.keys.is_empty() {
        return Err(pem::in_file(Code::NetKeyMissing, path));
    }
    let certificates = pem::checked(contents.certificates, path)?;
    let keys = contents.keys.iter();
    let keys = keys.map(|der| signing_key(&PrivateKeyDer::Pkcs8(der[..].into()), path));
    Ok((certificates, keys.collect::<Result<_>>()?))
}

/// Présente le certificat prévu si le serveur le demande, et retient ce qu'il a demandé.
#[derive(Debug)]
pub(super) struct Presenter {
    identity: Option<Arc<Identity>>,
    done: Mutex<ClientAuth>,
}

impl Presenter {
    pub fn new(identity: Option<Arc<Identity>>) -> Self {
        let kept = identity.as_ref().map(|one| one.shown.clone());
        let done = Mutex::new(kept.map_or(ClientAuth::NotAsked, ClientAuth::Withheld));
        Self { identity, done }
    }

    pub fn done(&self) -> ClientAuth {
        let done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.clone()
    }
}

impl ResolvesClientCert for Presenter {
    /// Les autorités que le serveur dit accepter ne filtrent rien : sa liste est souvent incomplète, et son refus, lui,
    /// se dit.
    fn resolve(
        &self,
        _authorities: &[&[u8]],
        schemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        let usable = self.identity.as_ref();
        let usable = usable.filter(|one| one.key.key.choose_scheme(schemes).is_some());
        let done = usable.map_or(ClientAuth::Unanswered, |one| {
            ClientAuth::Sent(one.shown.clone())
        });
        *self.done.lock().unwrap_or_else(PoisonError::into_inner) = done;
        usable.map(|one| one.key.clone())
    }

    fn has_certs(&self) -> bool {
        self.identity.is_some()
    }
}
