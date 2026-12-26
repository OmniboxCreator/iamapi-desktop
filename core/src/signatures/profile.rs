//! Clés d'un profil AWS de ce poste, relues à chaque signature et jamais recopiées ailleurs.
//! <https://docs.aws.amazon.com/sdkref/latest/guide/file-format.html>

use super::aws::Keys;
use crate::error::{Code, Error, Result};
use crate::request::AwsFiles;
use crate::vault::Secret;
use std::collections::HashMap;
use std::io;
use std::path::Path;

const MAX_BYTES: u64 = 1024 * 1024;

type Settings = HashMap<String, Secret>;

/// Un profil absent ou sans clés est refusé, même si la requête en porte d'autres : Bruno, lui, signe alors avec celles-là,
/// et la requête part sous un autre compte que celui qu'elle nomme.
///
/// shortcut: seules les clés écrites dans les fichiers servent. Un rôle, SSO ou un programme (`credential_process`) sont
/// refusés, à lever si l'équipe s'en sert : il faudra contacter AWS, ou lancer ce que le fichier dit.
pub(super) async fn keys(files: &AwsFiles, name: &str) -> Result<Keys> {
    let mut settings = section(&files.config, name, true).await?;
    let own = section(&files.credentials, name, false).await?;
    let refused = |code| Error::new(code, [("name", name.to_owned())]);
    if settings.is_none() && own.is_none() {
        return Err(refused(Code::SignaturesAwsProfile));
    }
    // Pour une même clé, `credentials` l'emporte.
    let mut settings = settings.take().unwrap_or_default();
    settings.extend(own.unwrap_or_default());
    let mut take = |key: &str| {
        let value = settings.remove(key);
        value.filter(|value| !value.expose().is_empty())
    };
    let role = take("role_arn");
    match (take("aws_access_key_id"), take("aws_secret_access_key")) {
        (Some(id), Some(secret)) if role.is_none() => Ok(Keys {
            id: id.expose().to_owned(),
            secret,
            token: take("aws_session_token"),
        }),
        _ => Err(refused(Code::SignaturesAwsKeys)),
    }
}

/// Réglages de ce profil. `None` : il n'est pas dans ce fichier, ou il n'y a pas de fichier.
async fn section(path: &Path, name: &str, is_config: bool) -> Result<Option<Settings>> {
    let text = match super::read(path, MAX_BYTES).await {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            let path = ("path", path.display().to_string());
            return Err(Error::new(Code::SignaturesAwsFile, [path]).caused_by(error));
        }
    };
    let mut found: Option<Settings> = None;
    let mut is_ours = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        // En retrait : la suite d'un réglage à plusieurs lignes, dont aucun n'est lu ici.
        if line.starts_with([' ', '\t']) {
            continue;
        }
        let line = without_comment(line).trim();
        if let Some(title) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            is_ours = title_of(title, is_config) == Some(name);
            if is_ours {
                found.get_or_insert_default();
            }
        } else if let (true, Some(settings)) = (is_ours, &mut found)
            && let Some((key, value)) = line.split_once('=')
        {
            settings.insert(key.trim().to_owned(), Secret::new(value.trim()));
        }
    }
    Ok(found)
}

/// `[profile recette]` dans `config`, `[recette]` dans `credentials`. `default` s'écrit partout sans préfixe.
fn title_of(title: &str, is_config: bool) -> Option<&str> {
    let title = title.trim();
    let named = title
        .strip_prefix("profile")
        .filter(|rest| rest.starts_with([' ', '\t']));
    match (is_config, named) {
        (true, Some(name)) => Some(name.trim().trim_matches(['"', '\''])),
        (true, None) => Some(title).filter(|title| *title == "default"),
        (false, _) => Some(title),
    }
}

/// Un commentaire commence la ligne, ou suit un blanc : une clé peut contenir un « # ».
fn without_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let starts = |(at, _): &(usize, &str)| *at == 0 || matches!(bytes[at - 1], b' ' | b'\t');
    let mut marks = line.match_indices(['#', ';']);
    marks.find(starts).map_or(line, |(at, _)| &line[..at])
}
