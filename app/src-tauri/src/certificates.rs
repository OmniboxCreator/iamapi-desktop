//! Autorité ajoutée et certificats client des réglages. Leurs phrases de passe sont au coffre.

use crate::api::*;
use crate::shell::{Shell, hold};
use iamapi_core::net::{Authority, Client, ClientOptions, check_certificate};
use iamapi_core::request::{CertificateFiles, ClientCertificate};
use iamapi_core::vault::Secret;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

const SCOPE: &str = "certificate";

impl Shell {
    /// Fichier d'un certificat, d'une clé ou d'une autorité. Il est à l'utilisateur : aucun accord n'est à garder.
    pub fn certificate_pick(&self) -> Result<Option<String>, Failure> {
        let title = self.say("ui.settings.certificate_pick");
        let picked = self.host.pick_files(&title, false).into_iter().next();
        Ok(picked.map(|file| file.to_string_lossy().into_owned()))
    }

    /// Contrôle ce qui change, puis range les phrases de passe et remplace le client. Les phrases quittent `settings`.
    pub(crate) fn certificates_save(&self, settings: &mut Settings) -> Result<(), Failure> {
        let before = self.settings();
        let certificates = settings.client_certificates.iter_mut();
        let typed: HashMap<String, String> = certificates
            .filter_map(|one| Some((one.id.clone(), one.passphrase.take()?)))
            .collect();
        for one in &mut settings.client_certificates {
            let was = before.client_certificates.iter();
            let mut was = was.filter(|was| was.id == one.id);
            one.has_passphrase = match typed.get(&one.id) {
                Some(value) => !value.is_empty(),
                None => was.any(|was| was.has_passphrase),
            };
        }
        if typed.is_empty()
            && settings.certificate_authority == before.certificate_authority
            && settings.client_certificates == before.client_certificates
        {
            return Ok(());
        }
        let enabled = settings.client_certificates.iter();
        for one in enabled.filter(|one| !one.disabled) {
            check_certificate(&self.certificate(one, &typed)?)?;
        }
        let client = self.new_client(settings, &typed)?;
        self.keep_passphrases(&before, settings, typed)?;
        *hold(&self.client) = Some(Arc::new(client));
        Ok(())
    }

    /// `typed` : phrases de passe saisies, qui passent avant celles du coffre.
    ///
    /// shortcut: toutes sont lues au premier envoi, même pour un autre serveur ; à lever si l'ouverture du coffre gêne.
    pub(crate) fn new_client(
        &self,
        settings: &Settings,
        typed: &HashMap<String, String>,
    ) -> Result<Client, Failure> {
        let mut options = ClientOptions::new(self.responses());
        options.authority = settings
            .certificate_authority
            .as_ref()
            .map(|one| Authority {
                file: PathBuf::from(&one.path),
                replaces_system: one.replaces_system,
            });
        let enabled = settings.client_certificates.iter();
        for one in enabled.filter(|one| !one.disabled) {
            options.certificates.push(self.certificate(one, typed)?);
        }
        Ok(Client::new(options)?)
    }

    fn certificate(
        &self,
        setting: &CertificateSetting,
        typed: &HashMap<String, String>,
    ) -> Result<ClientCertificate, Failure> {
        let passphrase = match typed.get(&setting.id) {
            Some(value) => Secret::new(value.clone()),
            None if setting.has_passphrase => {
                let owner = self.own_owner()?;
                let kept = self.vault(|vault| vault.get(&owner, SCOPE, &setting.id))?;
                kept.unwrap_or_else(|| Secret::new(""))
            }
            None => Secret::new(""),
        };
        let certificate = PathBuf::from(&setting.certificate_path);
        let files = match setting.kind {
            CertificateKind::Pkcs12 => CertificateFiles::Pkcs12(certificate),
            CertificateKind::Pem => CertificateFiles::Pem {
                key: match setting.key_path.is_empty() {
                    true => certificate.clone(),
                    false => PathBuf::from(&setting.key_path),
                },
                certificate,
            },
        };
        Ok(ClientCertificate {
            domain: setting.domain.clone(),
            files: Ok(files),
            passphrase,
        })
    }

    /// Celle d'un certificat retiré est oubliée.
    fn keep_passphrases(
        &self,
        before: &Settings,
        after: &Settings,
        typed: HashMap<String, String>,
    ) -> Result<(), Failure> {
        let is_kept = |id: &str| after.client_certificates.iter().any(|one| one.id == id);
        let removed = before.client_certificates.iter();
        let removed = removed.filter(|one| one.has_passphrase && !is_kept(&one.id));
        let removed = removed.map(|one| (one.id.clone(), String::new()));
        let changed: Vec<_> = typed.into_iter().chain(removed).collect();
        if changed.is_empty() {
            return Ok(());
        }
        let owner = self.own_owner()?;
        for (id, value) in changed {
            self.vault(|vault| match value.is_empty() {
                true => vault.delete(&owner, SCOPE, &id),
                false => vault.set(&owner, SCOPE, &id, Secret::new(value.clone())),
            })?;
        }
        Ok(())
    }
}
