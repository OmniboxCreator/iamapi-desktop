//! Certificats client de l'environnement et de la collection.
//!
//! Leurs chemins suivent les règles des fichiers joints, avec des accords à part, voir [`super::files`]. Un certificat écrit pour un autre hôte
//! n'empêche pas cet envoi : son défaut attend dans [`ClientCertificate::files`] qu'une redirection ou un serveur de
//! jetons mène à cet hôte.

use super::files::Purpose;
use super::values::{Values, names};
use super::{CertificateFiles, Chain, ClientCertificate, Defaults, files, text};
use crate::error::{Code, Error, Result};
use crate::model::{self, CertificateKind, Text};
use crate::net::{Endpoint, best_domain};
use crate::vault::Secret;

/// `url` : adresse de la requête. Le certificat qui lui servirait est contrôlé tout de suite, et ses variables sans
/// valeur comptent parmi celles de la requête.
pub(super) fn resolve(
    chain: &Chain,
    url: &str,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<Vec<ClientCertificate>> {
    let written: Vec<_> = model::active(&chain.collection.config.client_certificates).collect();
    let mut domains = Vec::with_capacity(written.len());
    for one in &written {
        domains.push(values.render(&one.domain)?.text);
    }
    let endpoint = Endpoint::parse(url).ok().map(|(endpoint, _)| endpoint);
    let serving = endpoint
        .filter(|endpoint| endpoint.tls)
        .and_then(|endpoint| best_domain(domains.iter().map(String::as_str), &endpoint));
    let certificates = written.into_iter().zip(domains).enumerate();
    let certificates = certificates.map(|(rank, (one, domain))| {
        let (files, passphrase) = if serving == Some(rank) {
            let (files, passphrase) = locate(one, defaults, values)?;
            (Ok(files), passphrase)
        } else {
            match values.apart(|values| locate(one, defaults, values)) {
                (Ok((files, passphrase)), missing) if missing.is_empty() => (Ok(files), passphrase),
                (Ok(_), missing) => {
                    let params = [("names", names(&missing))];
                    let missing = Error::new(Code::RequestMissingVariables, params);
                    (Err(missing), Secret::new(""))
                }
                (Err(refused), _) => (Err(refused), Secret::new("")),
            }
        };
        Ok(ClientCertificate {
            domain,
            files,
            passphrase,
        })
    });
    certificates.collect()
}

fn locate(
    written: &model::ClientCertificate,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<(CertificateFiles, Secret)> {
    let mut open = |path: &Option<Text>| {
        let path = text(path);
        if path.trim().is_empty() {
            let domain = ("domain", written.domain.to_string());
            return Err(Error::new(Code::RequestCertificateFile, [domain]));
        }
        files::open(path, Purpose::Certificate, defaults, values).map(|(file, _)| file.path)
    };
    let is_pkcs12 = match written.kind {
        Some(kind) => kind == CertificateKind::Pkcs12,
        None => written.pkcs12_file_path.is_some(),
    };
    let files = if is_pkcs12 {
        CertificateFiles::Pkcs12(open(&written.pkcs12_file_path)?)
    } else {
        let certificate = open(&written.certificate_file_path)?;
        // Les deux peuvent être dans le même fichier.
        let key = written.private_key_file_path.as_ref();
        let has_key = key.is_some_and(|path| !path.trim().is_empty());
        let key = match has_key {
            true => open(&written.private_key_file_path)?,
            false => certificate.clone(),
        };
        CertificateFiles::Pem { certificate, key }
    };
    let passphrase = values.render_sensitive(text(&written.passphrase))?;
    Ok((files, Secret::new(passphrase.text)))
}
