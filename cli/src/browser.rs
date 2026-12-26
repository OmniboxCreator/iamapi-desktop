//! Accord que l'utilisateur donne dans le navigateur du système, pour un jeton OAuth 2.0.

use crate::console::Console;
use crate::launch::launch;
use iamapi_core::error::{Code, Error, Result};
use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;
use url::Url;

/// Attente de l'accord, partagée avec le fil qui ouvre le navigateur.
#[derive(Default)]
pub struct Agreement {
    is_awaited: AtomicBool,
    failed: Notify,
}

impl Agreement {
    pub fn set_awaited(&self, is_awaited: bool) {
        self.is_awaited.store(is_awaited, Ordering::Relaxed);
    }

    fn is_awaited(&self) -> bool {
        self.is_awaited.load(Ordering::Relaxed)
    }

    /// Finit si l'accord ne peut plus venir. Une fois qu'il est revenu, le navigateur peut bien se fermer en erreur.
    pub async fn failed(&self) {
        self.failed.notified().await;
        if !self.is_awaited() {
            std::future::pending::<()>().await;
        }
    }
}

/// Ouvre l'adresse, et la montre pour qui devrait l'ouvrir lui-même. Sans terminal, personne n'est là pour répondre :
/// mieux vaut échouer que d'attendre cinq minutes. De même si elle contient un secret et que rien ne s'est ouvert :
/// masquée, elle ne peut pas être recopiée. [`Agreement::failed`] le dit, parfois bien après : un programme peut chercher
/// longtemps avant de renoncer, ou attendre que le navigateur se ferme.
///
/// `written` : ce que la configuration en dit. L'adresse à ouvrir, normalisée, peut porter un secret méconnaissable.
pub fn open(url: &Url, written: &str, console: &Console, agreement: &Arc<Agreement>) -> Result<()> {
    if !io::stderr().is_terminal() {
        return Err(Error::new(Code::CliNoBrowser, []));
    }
    let is_public = |text: &str| console.masked(text) == text;
    let is_public = is_public(written) && is_public(url.as_str());
    if is_public {
        console.tell(&Error::new(Code::CliBrowser, []));
        console.say(url.as_str());
    } else {
        console.tell(&Error::new(Code::CliBrowserSecret, []));
        console.say(&console.server(written));
    }
    let (address, agreement) = (url.to_string(), Arc::clone(agreement));
    std::thread::spawn(move || {
        if !launch(&address, || agreement.is_awaited()) && !is_public {
            agreement.failed.notify_one();
        }
    });
    Ok(())
}

/// Ailleurs, tout s'essaie avec la commande entière, dans `tests/unix`. Un terminal de Windows ne s'imite pas ainsi.
#[cfg(windows)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::PASSPHRASE;
    use std::path::Path;
    use std::process::Command;
    use std::thread::sleep;
    use std::time::Duration;

    const TARGET: &str = "IAMAPI_ESSAI_CIBLE";

    /// Relance cet essai pour cette cible, avec ou sans la phrase de passe.
    fn again(name: &str, target: &Path, phrase: Option<&str>) -> bool {
        let mut again = Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", &format!("browser::tests::{name}")]);
        again.env(TARGET, target).env_remove(PASSPHRASE);
        again.envs(phrase.map(|phrase| (PASSPHRASE, phrase)));
        again.status().unwrap().success()
    }

    /// Fait ouvrir un fichier de commandes qui note la phrase de passe.
    #[test]
    fn the_passphrase_does_not_reach_what_is_opened() {
        if let Ok(target) = std::env::var(TARGET) {
            assert!(launch(&target, || true));
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("ouvrir.cmd");
        let script = "@echo off\r\ncd /d \"%~dp0\"\r\necho [%IAMAPI_PASSPHRASE%]> note\r\nren note phrase\r\n";
        std::fs::write(&target, script).unwrap();
        for phrase in [None, Some("une phrase de passe")] {
            let name = "the_passphrase_does_not_reach_what_is_opened";
            assert!(again(name, &target, phrase));

            let file = folder.path().join("phrase");
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while !file.exists() && std::time::Instant::now() < deadline {
                sleep(Duration::from_millis(50));
            }
            assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "[]");
            std::fs::remove_file(&file).unwrap();
        }
    }

    /// Seulement avec la phrase de passe : sans elle, Windows dirait dans une fenêtre, à fermer, qu'il ne trouve rien.
    #[test]
    fn what_powershell_cannot_open_is_known() {
        if let Ok(target) = std::env::var(TARGET) {
            assert!(!launch(&target, || true));
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("absent.xyz");
        let name = "what_powershell_cannot_open_is_known";
        assert!(again(name, &target, Some("une phrase de passe")));
    }
}
