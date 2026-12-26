//! Fichiers de certificats : lecture bornée, et blocs PEM. Tout tampon où passe une clé s'efface à sa libération.

use super::certificate::parse;
use crate::error::{Code, Error, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use memchr::memmem::find;
use rustls::pki_types::CertificateDer;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::Path;
use zeroize::Zeroizing;

/// Les autorités de tout un système tiennent dans 300 Kio.
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// Refuse aussi un tube ou un périphérique, dont l'ouverture attendrait sans fin.
pub(super) fn metadata(path: &Path) -> Result<Metadata> {
    let found = fs::metadata(path).and_then(|found| match found.is_file() {
        true if found.len() <= MAX_FILE => Ok(found),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    });
    found.map_err(|cause| in_file(Code::NetCertificateFile, path).caused_by(cause))
}

pub(super) fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let size = metadata(path)?.len();
    // La place d'emblée : un tampon agrandi laisserait une copie derrière lui.
    let mut bytes = Zeroizing::new(Vec::with_capacity(size as usize + 1));
    let read = File::open(path).and_then(|file| file.take(size).read_to_end(&mut bytes));
    read.map_err(|cause| in_file(Code::NetCertificateFile, path).caused_by(cause))?;
    Ok(bytes)
}

/// Erreur qui ne cite que le fichier.
pub(super) fn in_file(code: Code, path: &Path) -> Error {
    Error::new(code, [("path", path.to_string_lossy().into_owned())])
}

/// Bloc PEM : `label` est `CERTIFICATE`, `PRIVATE KEY`…
pub(super) struct Section<'a> {
    pub label: &'a [u8],
    body: &'a [u8],
}

/// Ce qui entoure les blocs est ignoré : `openssl pkcs12` y écrit des noms, dans n'importe quel jeu de caractères.
pub(super) fn sections(text: &[u8]) -> impl Iterator<Item = Section<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = &rest[find(rest, b"-----BEGIN ")? + 11..];
        let (label, after) = rest.split_at(find(rest, b"-----")?);
        let (body, after) = after[5..].split_at(find(&after[5..], b"-----END ")?);
        rest = after;
        Some(Section { label, body })
    })
}

impl Section<'_> {
    /// `None` aussi pour une clé chiffrée à l'ancienne : ses en-têtes (`Proc-Type: 4,ENCRYPTED`) ne sont pas du base64.
    pub fn der(&self) -> Option<Zeroizing<Vec<u8>>> {
        let mut packed = Zeroizing::new(Vec::with_capacity(self.body.len()));
        packed.extend(self.body.iter().filter(|byte| !byte.is_ascii_whitespace()));
        let mut der = Zeroizing::new(Vec::with_capacity(packed.len()));
        STANDARD.decode_vec(&*packed, &mut der).ok()?;
        Some(der)
    }
}

/// Certificats d'un fichier PEM, ou celui d'un fichier DER.
pub(super) fn certificates(bytes: &[u8], path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    // Des certificats, sous une forme qui n'est pas prise en charge.
    const OTHERS: [&[u8]; 4] = [
        b"PKCS7",
        b"PKCS #7 SIGNED DATA",
        b"CMS",
        b"TRUSTED CERTIFICATE",
    ];
    let unreadable = || in_file(Code::NetCertificateFormat, path);
    let mut found = Vec::new();
    let (mut is_pem, mut has_others) = (false, false);
    for section in sections(bytes) {
        is_pem = true;
        has_others |= OTHERS.contains(&section.label);
        if [&b"CERTIFICATE"[..], b"X509 CERTIFICATE"].contains(&section.label) {
            let der = section.der().ok_or_else(unreadable)?;
            found.push(CertificateDer::from(der.to_vec()));
        }
    }
    if !is_pem && !bytes.trim_ascii().is_empty() {
        found.push(CertificateDer::from(bytes.to_vec()));
    }
    if found.is_empty() && has_others {
        return Err(unreadable());
    }
    checked(found, path)
}

/// Au moins un certificat, tous lisibles et sans rien à leur suite : un serveur ou webpki refuserait un octet de trop sans
/// nommer le fichier.
pub(super) fn checked(
    found: Vec<CertificateDer<'static>>,
    path: &Path,
) -> Result<Vec<CertificateDer<'static>>> {
    if found.is_empty() {
        return Err(in_file(Code::NetCertificateMissing, path));
    }
    let is_exact = |der: &CertificateDer<'_>| {
        parse(der).is_some_and(|certificate| certificate.as_raw().len() == der.len())
    };
    match found.iter().all(is_exact) {
        true => Ok(found),
        false => Err(in_file(Code::NetCertificateFormat, path)),
    }
}
