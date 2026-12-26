//! 1Password, par son programme `op` : la session de l'application de bureau, un compte de service ou un serveur Connect.
//!
//! - **Le programme n'est jamais cherché dans `PATH`**, qu'un projet peut compléter : il est à l'une des places où l'installent
//!   les paquets officiels, ou choisi par l'utilisateur. Jamais dans la collection, ni dans le dossier courant.
//! - **Aucun interpréteur de commandes** : chaque argument part seul, et la référence n'a que les caractères que 1Password
//!   admet. `op` y remplacerait sinon `$NOM` par une variable d'environnement.
//! - **Le jeton passe par l'environnement de l'enfant** : la ligne de commande d'un processus se lit de l'extérieur.
//! - Abandonner la lecture tue le programme.
//!
//! Messages relevés sur `op` 2.44.0, sans compte et contre un faux serveur Connect. Ceux d'un vrai compte viennent de sa
//! documentation.

use super::{TOGETHER, together};
use crate::error::{Code, Error, Result};
use crate::files;
use crate::vault::Secret;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use std::{env, fs};
use tokio::io::{AsyncRead, AsyncReadExt, copy, sink};
use tokio::process::Command;
use zeroize::Zeroizing;

/// L'utilisateur doit parfois confirmer dans l'application.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Valeur, en octets. Une clé privée en fait quelques milliers.
const MAX_VALUE: u64 = 1 << 20;
const MAX_MESSAGE: u64 = 16 << 10;

const SERVICE_TOKEN: &str = "OP_SERVICE_ACCOUNT_TOKEN";
const CONNECT_HOST: &str = "OP_CONNECT_HOST";
const CONNECT_TOKEN: &str = "OP_CONNECT_TOKEN";
const ACCOUNT: &str = "OP_ACCOUNT";
/// Ce que l'enfant ne reçoit pas de nous : nos secrets, et de quoi changer de compte ou de sortie sans que rien ne le dise.
const WITHHELD: [&str; 8] = [
    SERVICE_TOKEN,
    CONNECT_HOST,
    CONNECT_TOKEN,
    ACCOUNT,
    "OP_DEBUG",
    "OP_FORMAT",
    "IAMAPI_PASSPHRASE",
    "VAULT_TOKEN",
];

/// Sans fenêtre de console, même lancé par l'application.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OnePassword {
    /// Chemin absolu de `op`. `None` : là où l'installent les paquets officiels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    #[serde(rename = "login")]
    pub identity: Identity,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "kebab-case")]
pub enum Identity {
    /// Celle de l'application de bureau, qui demande elle-même l'accord de l'utilisateur.
    Session {
        /// Adresse ou identifiant du compte, s'il y en a plusieurs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
    },
    ServiceAccount,
    /// Serveur Connect de l'équipe.
    ///
    /// shortcut: `op` le joint lui-même, sans le proxy ni les certificats de l'application ; parler son API avec `net::Client`
    /// si une équipe en a besoin.
    Connect {
        address: String,
    },
}

impl Identity {
    pub(super) fn credential(&self) -> Option<&'static str> {
        match self {
            Self::Session { .. } => None,
            Self::ServiceAccount | Self::Connect { .. } => Some("token"),
        }
    }
}

/// Un code à usage unique ne vaut que quelques secondes, et `op` en rend un pour `?attribute=otp`, `totp` ou `OTP` : ce qui porte
/// un attribut est toujours relu.
pub(super) fn is_lasting(reference: &str) -> bool {
    !reference.contains('?')
}

/// Lit ces références, dans l'ordre. `root` : le dossier de la collection.
pub(super) async fn read(
    service: &OnePassword,
    token: Option<&Secret>,
    root: &Path,
    references: &[&str],
) -> Vec<Result<Secret>> {
    let program = match (service.identity.credential(), token) {
        (Some(_), None) => Err(Error::new(Code::ExternalCredential, [])),
        _ => program(service.program.as_deref(), root),
    };
    let program = match program {
        Ok(program) => program,
        Err(error) => return vec![Err(error); references.len()],
    };
    let (program, identity) = (&*program, &service.identity);
    // La première seule : c'est elle qui ouvre la session. Refusée, les autres poseraient la même question.
    let Some((first, rest)) = references.split_first() else {
        return Vec::new();
    };
    let opened = value(program, identity, token, first).await;
    if let Err(error) = &opened
        && !concerns_reference(error)
    {
        return vec![opened; references.len()];
    }
    let mut done = vec![opened];
    for group in rest.chunks(TOGETHER) {
        let group = group.iter().map(|one| value(program, identity, token, one));
        done.extend(together(group).await);
    }
    done
}

/// Une autre référence peut-elle réussir quand même ?
fn concerns_reference(error: &Error) -> bool {
    let own = [
        Code::ExternalLocation,
        Code::ExternalMissing,
        Code::ExternalValue,
    ];
    own.contains(&error.code)
}

async fn value(
    program: &Path,
    identity: &Identity,
    token: Option<&Secret>,
    reference: &str,
) -> Result<Secret> {
    if !is_reference(reference) {
        return Err(Error::new(Code::ExternalLocation, []));
    }
    let mut command = command(program, identity, token);
    command.arg(reference);
    let ended = tokio::time::timeout(TIMEOUT, output(command)).await;
    let (status, value, message) = ended.unwrap_or_else(|_| {
        let seconds = ("seconds", TIMEOUT.as_secs().to_string());
        Err(Error::new(Code::ExternalTimeout, [seconds]))
    })?;
    if status != Some(0) {
        return Err(refusal(status, &message));
    }
    let text = std::str::from_utf8(&value);
    text.map(Secret::new).map_err(|_| not_text())
}

fn command(program: &Path, identity: &Identity, token: Option<&Secret>) -> Command {
    let mut command = Command::new(program);
    command.args(["read", "--no-newline"]);
    for name in WITHHELD {
        command.env_remove(name);
    }
    // Sinon une valeur changée resterait l'ancienne, même après [`super::Reader::forget`].
    command.env("OP_CACHE", "false");
    let token = token.map(Secret::expose).unwrap_or_default();
    match identity {
        Identity::Session { account } => {
            command.envs(account.iter().map(|account| (ACCOUNT, account)));
        }
        Identity::ServiceAccount => {
            command.env(SERVICE_TOKEN, token);
        }
        Identity::Connect { address } => {
            command.env(CONNECT_HOST, address).env(CONNECT_TOKEN, token);
        }
    }
    // Le dossier courant est souvent la collection.
    command.current_dir(program.parent().unwrap_or(program));
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Code de sortie, valeur et message d'erreur.
async fn output(mut command: Command) -> Result<(Option<i32>, Zeroizing<Vec<u8>>, String)> {
    let failed = |cause| Error::new(Code::ExternalProgram, []).caused_by(cause);
    let mut child = command.spawn().map_err(failed)?;
    let (value, message) = tokio::join!(
        bounded(child.stdout.take(), MAX_VALUE + 1),
        bounded(child.stderr.take(), MAX_MESSAGE),
    );
    let (value, message) = (value.map_err(failed)?, message.map_err(failed)?);
    if value.len() as u64 > MAX_VALUE {
        return Err(not_text());
    }
    let status = child.wait().await.map_err(failed)?;
    let message = String::from_utf8_lossy(&message).into_owned();
    Ok((status.code(), value, message))
}

/// Le début de ce flux. La suite est lue aussi, sans être gardée : le programme attendrait sinon qu'on le fasse.
async fn bounded(
    from: Option<impl AsyncRead + Unpin>,
    limit: u64,
) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let mut read = Zeroizing::new(Vec::new());
    if let Some(mut from) = from {
        (&mut from).take(limit).read_to_end(&mut read).await?;
        copy(&mut from, &mut sink()).await?;
    }
    Ok(read)
}

fn not_text() -> Error {
    let max = ("max", (MAX_VALUE >> 20).to_string());
    Error::new(Code::ExternalValue, [max])
}

/// Cause d'un échec, d'après ce qu'en dit `op`. Son message ne se montre pas : il va dans la cause.
fn refusal(status: Option<i32>, message: &str) -> Error {
    let error = match diagnosis(message) {
        Some(code) => Error::new(code, []),
        None => {
            // Tué par un signal : pas de code.
            let status = status.map_or("?".to_owned(), |status| status.to_string());
            Error::new(Code::ExternalProgramFailed, [("status", status)])
        }
    };
    error.caused_by(message.to_owned())
}

/// `op` sépare les causes par « : », suivi d'une espace, impossible dans une référence.
/// Ne jamais chercher un indice de connexion dans les noms que la collection a choisis.
fn diagnosis(message: &str) -> Option<Code> {
    let mut cause = None;
    for part in message.split(": ") {
        let says = |texts: &[&str]| texts.iter().any(|text| part.contains(text));
        if part.contains("op://") || part.ends_with("could not read secret") {
            continue;
        }
        if says(&["could not retrieve item", "could not get item"]) {
            // Le détail qui suit peut encore dire que le jeton ou le réseau est en cause.
            cause = Some(Code::ExternalMissing);
        } else if part.starts_with("Found 0 ")
            || says(&[
                "could not find field",
                "does not have a field",
                "isn't a vault",
                "isn't an item",
            ])
        {
            return Some(Code::ExternalMissing);
        } else if says(&["dial tcp", "no such host", "connection refused"]) {
            return None;
        } else if says(&[
            "No accounts configured",
            "signed in",
            "authorization",
            "desktop app",
            "error initializing client",
            "status 401",
            "status 403",
        ]) {
            cause = Some(Code::ExternalLogin);
        }
    }
    cause
}

/// `op://coffre/élément/[section/]champ`, puis au besoin `?attribute=…`. Les mêmes caractères que `op` : ce qui en a d'autres se
/// désigne par son identifiant.
fn is_reference(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("op://") else {
        return false;
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, "a"));
    let holds = |text: &str, more: &str| {
        let is_known = |c: char| c.is_ascii_alphanumeric() || more.contains(c);
        !text.is_empty() && text.chars().all(is_known)
    };
    let parts: Vec<_> = path.split('/').collect();
    (3..=4).contains(&parts.len())
        && parts.iter().all(|part| holds(part, "-_. "))
        && holds(query, "-_=&")
}

/// Le programme à lancer : son chemin réel, contrôlé.
fn program(chosen: Option<&Path>, root: &Path) -> Result<PathBuf> {
    let missing = || Error::new(Code::ExternalProgram, []);
    let refused = || Error::new(Code::ExternalProgramPlace, []);
    let written = match chosen {
        Some(chosen) if !chosen.is_absolute() => return Err(refused()),
        Some(chosen) => chosen.to_owned(),
        None => {
            let mut usual = usual_places().into_iter();
            usual.find(|place| place.is_file()).ok_or_else(missing)?
        }
    };
    let real = fs::canonicalize(&written).map_err(|cause| missing().caused_by(cause))?;
    if !real.is_file() {
        return Err(missing());
    }
    // Le lien et ce qu'il désigne : un `git pull` changerait l'un comme l'autre.
    let folders = [written.parent(), real.parent()].into_iter().flatten();
    let folders: Vec<_> = folders.flat_map(fs::canonicalize).collect();
    let is_in_collection = fs::canonicalize(root)
        .is_ok_and(|root| folders.iter().any(|folder| folder.starts_with(&root)));
    let is_here = env::current_dir()
        .and_then(fs::canonicalize)
        .is_ok_and(|here| folders.contains(&here));
    // Windows confierait un `.cmd` ou un `.bat` à son interpréteur de commandes.
    let is_program = !cfg!(windows)
        || real
            .extension()
            .is_some_and(|end| end.eq_ignore_ascii_case("exe"));
    match is_in_collection || is_here || !is_program {
        true => Err(refused()),
        false => Ok(files::plain(&real).into_owned()),
    }
}

/// Où l'installent les paquets et les guides de 1Password.
fn usual_places() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return ["/usr/bin/op", "/usr/local/bin/op"]
            .map(PathBuf::from)
            .into();
    }
    let places = [
        ("ProgramFiles", r"1Password CLI\op.exe"),
        ("LOCALAPPDATA", r"Microsoft\WinGet\Links\op.exe"),
    ];
    let places = places.into_iter().filter_map(|(folder, name)| {
        let folder = PathBuf::from(env::var_os(folder)?);
        folder.is_absolute().then(|| folder.join(name))
    });
    places.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_reference_reaches_the_program() {
        for accepted in [
            "op://atelier/boutique/password",
            "op://Atelier commun/boutique/connexion/mot de passe",
            "op://atelier/boutique/code?attribute=otp",
            "op://atelier/cle/private key?ssh-format=openssh",
        ] {
            assert!(is_reference(accepted), "{accepted}");
        }
        for refused in [
            "",
            "--help",
            "op://",
            "op://atelier/boutique",
            "op://atelier//password",
            "op://atelier/boutique/password/",
            "op://a/b/c/d/e",
            "op://$HOME/b/c",
            "op://a/b/${JETON}",
            "op://a/b/c\n--out-file=x",
            "op://a/b/c?",
            "op://a/b/c?x=$HOME",
            "OP://a/b/c",
            "secret/data/boutique",
        ] {
            assert!(!is_reference(refused), "{refused}");
        }
    }

    /// Noms trompeurs dans des diagnostics de la forme employée par `op` 2.44.0.
    #[test]
    fn a_reference_does_not_decide_the_cause() {
        for (message, expected) in [
            (
                "could not read secret 'op://desktop app/boutique/x': could not retrieve item 'desktop app/boutique': Found 0 vaults with title \"desktop app\"",
                Code::ExternalMissing,
            ),
            (
                "could not read secret 'op://a/b/status 401': could not find field or file status 401 on item b in vault a",
                Code::ExternalMissing,
            ),
            (
                "could not read secret 'op://a/connection refused/x': could not retrieve item 'a/connection refused': status 403: Forbidden",
                Code::ExternalLogin,
            ),
        ] {
            assert_eq!(diagnosis(message), Some(expected), "{message}");
        }
    }

    /// Textes d'`op` 2.44.0.
    #[test]
    fn a_failure_of_the_program_has_a_named_cause() {
        for (message, expected) in [
            (
                "No accounts configured for use with 1Password CLI.\n\n - Turn on the 1Password desktop app integration",
                Code::ExternalLogin,
            ),
            (
                "[ERROR] 2026/12/26 02:23:51 could not read secret 'op://a/b/c': error initializing client: Validation: (failed to \
                 session.DecodeSACredentials), Server: (failed to DecodeSACredentials), failed to parseToken, format is invalid",
                Code::ExternalLogin,
            ),
            (
                "[ERROR] 2026/12/26 03:06:30 could not read secret 'op://atelier/boutique/password': could not retrieve item \
                 'atelier/boutique': status 401: Invalid token",
                Code::ExternalLogin,
            ),
            (
                "[ERROR] 2026/12/26 02:24:05 could not read secret 'op://atelier/boutique/absent': could not find field or file \
                 absent on item boutique in vault atelier",
                Code::ExternalMissing,
            ),
            (
                "[ERROR] 2026/12/26 02:24:05 could not read secret 'op://absent/boutique/password': could not retrieve item \
                 'absent/boutique': Found 0 vaults with title \"absent\"",
                Code::ExternalMissing,
            ),
            (
                "[ERROR] 2026/12/26 02:24:06 could not read secret 'op://atelier/boutique/password': could not retrieve item \
                 'atelier/boutique': Get \"http://127.0.0.1:18777/v1/vaults\": dial tcp 127.0.0.1:18777: connect: connection refused",
                Code::ExternalProgramFailed,
            ),
        ] {
            let error = refusal(Some(1), message);
            assert_eq!(error.code, expected, "{message}");
            assert!(!error.to_string().contains("boutique"), "{error}");
        }
    }

    #[test]
    fn the_program_never_comes_from_the_collection() {
        let folder = tempfile::tempdir().unwrap();
        let (root, tools) = (
            folder.path().join("collection"),
            folder.path().join("outils"),
        );
        let name = if cfg!(windows) { "op.exe" } else { "op" };
        for folder in [&root, &tools] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join(name), "").unwrap();
        }
        let found = |chosen: &Path| program(Some(chosen), &root).map_err(|error| error.code);
        let real = fs::canonicalize(tools.join(name)).unwrap();
        assert_eq!(
            found(&tools.join(name)),
            Ok(files::plain(&real).into_owned())
        );

        let refused = Err(Code::ExternalProgramPlace);
        assert_eq!(found(&root.join(name)), refused);
        assert_eq!(
            found(&tools.join("..").join("collection").join(name)),
            refused
        );
        // Sa place dépendrait du dossier courant.
        assert_eq!(found(Path::new("op")), refused);
        assert_eq!(found(&tools.join("absent")), Err(Code::ExternalProgram));
        assert_eq!(found(&tools), Err(Code::ExternalProgram));
        #[cfg(unix)]
        {
            let link =
                |target: &Path, name: &Path| std::os::unix::fs::symlink(target, name).unwrap();
            link(&tools.join("op"), &root.join("lien"));
            link(&root.join("op"), &tools.join("lien"));
            assert_eq!(found(&root.join("lien")), refused);
            assert_eq!(found(&tools.join("lien")), refused);
        }
        #[cfg(windows)]
        {
            fs::write(tools.join("op.cmd"), "").unwrap();
            assert_eq!(found(&tools.join("op.cmd")), refused);
        }
    }
}
