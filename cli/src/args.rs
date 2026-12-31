//! Lecture de la ligne de commande. À la main : les messages sont dans nos catalogues, en deux langues, et il n'y a
//! que deux commandes.

use iamapi_core::error::{Code, Error, Result};
use iamapi_core::net::origin_of;
use iamapi_core::request::AllowedProfile;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

pub enum Command {
    Help,
    Run(Box<Options>),
    Script(ScriptOptions),
}

/// `iamapi script`.
#[derive(Default)]
pub struct ScriptOptions {
    pub file: PathBuf,
    /// Requête, réponse et variables factices, en JSON.
    pub setting: Option<PathBuf>,
    pub timeout: Option<Duration>,
}

/// Pas de `Debug` : une variable donnée à la main peut être un secret.
#[derive(Default)]
pub struct Options {
    pub file: PathBuf,
    pub environment: Option<String>,
    pub globals: serde_json::Map<String, serde_json::Value>,
    pub dotenv: Vec<String>,
    pub variables: Vec<(String, String)>,
    pub scripts: bool,
    pub script_modules: bool,
    pub is_insecure: bool,
    /// `hôte:port` du proxy que la collection a le droit d'imposer.
    pub allowed_proxy: Option<String>,
    /// Profils AWS de ce poste que la requête a le droit d'employer, chacun pour un serveur.
    pub allowed_profiles: Vec<AllowedProfile>,
    /// Serveurs où les secrets de la requête peuvent partir, tels que les retient le coffre.
    pub allowed_hosts: Vec<String>,
    /// Secrets du coffre de ce poste que des scripts ont le droit de changer.
    pub secret_writes: Vec<String>,
    /// `https://hôte:port` des serveurs et des proxys qui peuvent demander la session ouverte.
    pub allowed_sessions: Vec<String>,
    /// Coffres où l'environnement a le droit de lire ses secrets externes.
    pub allowed_vaults: Vec<String>,
    pub output: Option<PathBuf>,
    pub fails_on_status: bool,
    pub is_verbose: bool,
}

impl Options {
    /// `value` : celle écrite avec l'option, sinon l'argument suivant.
    fn set(&mut self, name: &str, value: impl FnOnce() -> Option<OsString>) -> Result<()> {
        let value = || value().ok_or_else(|| refused(Code::CliOptionValue, name));
        match name {
            "--globals" => {
                self.globals = iamapi_core::run::parse_globals(&text(value()?, name)?)
                    .ok_or_else(|| Error::new(Code::CliOptionGlobals, []))?;
            }
            "--allow-dotenv" => self.dotenv.push(text(value()?, name)?),
            "--env" => self.environment = Some(text(value()?, name)?),
            "--var" => self.variables.push(variable(text(value()?, name)?)?),
            "--output" => {
                let output = Some(value()?).filter(|output| !output.is_empty());
                let output = output.ok_or_else(|| refused(Code::CliOptionValue, name))?;
                self.output = Some(output.into());
            }
            "--allow-proxy" => self.allowed_proxy = Some(text(value()?, name)?),
            "--allow-aws-profile" => {
                let profile = profile(&text(value()?, name)?);
                let profile = profile.ok_or_else(|| refused(Code::CliOptionValue, name))?;
                self.allowed_profiles.push(profile);
            }
            "--allow-host" => {
                let host = host(&text(value()?, name)?);
                let host = host.ok_or_else(|| refused(Code::CliOptionValue, name))?;
                self.allowed_hosts.push(host);
            }
            "--allow-secret-write" => self.secret_writes.push(text(value()?, name)?),
            "--allow-session" => self.allowed_sessions.push(text(value()?, name)?),
            "--allow-vault" => {
                let vault = text(value()?, name)?;
                if !self.allowed_vaults.contains(&vault) {
                    self.allowed_vaults.push(vault);
                }
            }
            "--scripts" => self.scripts = true,
            "--script-modules" => self.script_modules = true,
            "--insecure" => self.is_insecure = true,
            "--fail" => self.fails_on_status = true,
            "-v" => self.is_verbose = true,
            _ => return Err(refused(Code::CliOption, name)),
        }
        Ok(())
    }
}

/// Une option s'écrit `--env nom` ou `--env=nom`. Après `--`, tout est un fichier.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let first = args.next();
    match first.as_ref().and_then(|first| first.to_str()) {
        Some("run") => {}
        Some("script") => return script(args),
        Some("-h" | "--help") => return Ok(Command::Help),
        _ => return Err(Error::new(Code::CliUsage, [])),
    }
    let mut options = Options::default();
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        let written = arg
            .to_str()
            .filter(|arg| arg.starts_with('-') && *arg != "-");
        let Some(written) = written else {
            files.push(arg);
            continue;
        };
        let (name, value) = match written.split_once('=') {
            Some((name, value)) => (name, Some(OsString::from(value))),
            None => (written, None),
        };
        let is_alone = [
            "-h",
            "--help",
            "--",
            "--insecure",
            "--scripts",
            "--script-modules",
            "--fail",
            "-v",
        ]
        .contains(&name);
        if is_alone && value.is_some() {
            // `--insecure=false` ne doit pas couper le contrôle du certificat.
            return Err(refused(Code::CliOptionAlone, name));
        }
        match name {
            "-h" | "--help" => return Ok(Command::Help),
            "--" => files.extend(args.by_ref()),
            _ => options.set(name, || value.or_else(|| args.next()))?,
        }
    }
    options.file = single(files)?;
    Ok(Command::Run(Box::new(options)))
}

fn script(mut args: impl Iterator<Item = OsString>) -> Result<Command> {
    let mut options = ScriptOptions::default();
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = |name| {
            args.next()
                .ok_or_else(|| refused(Code::CliOptionValue, name))
        };
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("--with") => options.setting = Some(value("--with")?.into()),
            Some("--timeout") => {
                let written = text(value("--timeout")?, "--timeout")?;
                let seconds = crate::script::seconds(&written);
                let seconds = seconds.ok_or_else(|| refused(Code::CliOptionValue, "--timeout"))?;
                options.timeout = Some(seconds);
            }
            Some(name) if name.starts_with('-') => return Err(refused(Code::CliOption, name)),
            _ => files.push(arg),
        }
    }
    options.file = single(files)?;
    Ok(Command::Script(options))
}

fn single(files: Vec<OsString>) -> Result<PathBuf> {
    let mut files = files.into_iter();
    let file = files.next();
    let file = file.ok_or_else(|| Error::new(Code::CliNoFile, []))?;
    match files.next() {
        None => Ok(file.into()),
        Some(_) => Err(Error::new(Code::CliManyFiles, [])),
    }
}

/// Cite l'option, jamais sa valeur : elle peut être un secret.
fn refused(code: Code, option: &str) -> Error {
    Error::new(code, [("name", option.to_owned())])
}

fn text(value: OsString, option: &str) -> Result<String> {
    let text = value.into_string();
    text.map_err(|_| refused(Code::CliOptionValue, option))
}

/// `https://hôte:port`, ou le royaume Kerberos que cite un refus : `kerberos://ROYAUME`.
fn host(written: &str) -> Option<String> {
    let realm = written.strip_prefix("kerberos://");
    let is_realm = realm.is_some_and(|realm| !realm.is_empty());
    let realm = is_realm.then(|| written.to_owned());
    realm.or_else(|| origin_of(written))
}

/// `profil@https://hôte:port`. Un nom de profil peut contenir « @ », pas un hôte.
fn profile(written: &str) -> Option<AllowedProfile> {
    let (name, host) = written.rsplit_once('@')?;
    let is_whole = !name.is_empty() && !host.is_empty();
    is_whole.then(|| AllowedProfile {
        name: name.to_owned(),
        host: host.to_owned(),
    })
}

fn variable(written: String) -> Result<(String, String)> {
    let pair = written.split_once('=').filter(|(name, _)| !name.is_empty());
    let (name, value) = pair.ok_or_else(|| Error::new(Code::CliOptionVariable, []))?;
    Ok((name.to_owned(), value.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Command> {
        parse(args.iter().map(OsString::from))
    }

    fn options(args: &[&str]) -> Options {
        match parsed(args) {
            Ok(Command::Run(options)) => *options,
            Ok(_) => panic!("autre commande : {args:?}"),
            Err(error) => panic!("{args:?} : {error}"),
        }
    }

    #[test]
    fn every_option_is_read_in_any_order() {
        let separate = [
            "run", "-v", "--env", "Recette", "r.yml", "--var", "a=1", "--output", "o",
        ];
        let joined = [
            "run",
            "--var=a=1",
            "--output=o",
            "r.yml",
            "--env=Recette",
            "-v",
        ];
        for args in [&separate[..], &joined] {
            let found = options(args);
            assert_eq!(found.file, PathBuf::from("r.yml"));
            assert_eq!(found.environment.as_deref(), Some("Recette"));
            assert_eq!(found.variables, [("a".to_owned(), "1".to_owned())]);
            assert_eq!(found.output, Some("o".into()));
            assert!(found.is_verbose && !found.is_insecure && !found.fails_on_status);
        }
        let found = options(&["run", "--insecure", "--fail", "--", "-v"]);
        assert!(found.is_insecure && found.fails_on_status && !found.is_verbose);
        assert_eq!(found.file, PathBuf::from("-v"));
    }

    #[test]
    fn a_variable_keeps_its_value_whole() {
        let args = [
            "run",
            "r.yml",
            "--var",
            "url=http://h/?a=b",
            "--var",
            "vide=",
            "--var=a=--x",
        ];
        let found = options(&args).variables;
        let pairs = [("url", "http://h/?a=b"), ("vide", ""), ("a", "--x")];
        assert_eq!(
            found,
            pairs.map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn each_allowed_profile_has_its_server() {
        let args = [
            "run",
            "r.yml",
            "--allow-aws-profile",
            "default@https://s3.amazonaws.com:443",
            "--allow-aws-profile=ada@atelier@http://[::1]:4566",
        ];
        let found = options(&args).allowed_profiles;
        let found: Vec<_> = found.iter().map(|one| (&*one.name, &*one.host)).collect();
        let expected = [
            ("default", "https://s3.amazonaws.com:443"),
            ("ada@atelier", "http://[::1]:4566"),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn an_allowed_host_is_read_as_it_is_joined() {
        let args = [
            "run",
            "r.yml",
            "--allow-host",
            "https://API.test:443/a",
            "--allow-host=kerberos://ATELIER",
        ];
        let expected = ["https://api.test", "kerberos://ATELIER"];
        assert_eq!(options(&args).allowed_hosts, expected);
    }

    #[test]
    fn an_allowed_vault_counts_once() {
        let args = [
            "run",
            "r.yml",
            "--allow-vault",
            "a b",
            "--allow-vault=c",
            "--allow-vault",
            "c",
        ];
        assert_eq!(options(&args).allowed_vaults, ["a b", "c"]);
    }

    #[test]
    fn a_script_has_its_own_options() {
        let args = ["script", "--with", "r.json", "a.js", "--timeout", "0.5"];
        let Ok(Command::Script(options)) = parsed(&args) else {
            panic!("autre commande");
        };
        assert_eq!(options.file, PathBuf::from("a.js"));
        assert_eq!(options.setting, Some("r.json".into()));
        assert_eq!(options.timeout, Some(Duration::from_millis(500)));
        for (args, expected) in [
            (&["script"][..], "cli.no_file"),
            (&["script", "a.js", "b.js"], "cli.many_files"),
            (&["script", "a.js", "--env"], "cli.option name=--env"),
            (
                &["script", "a.js", "--with"],
                "cli.option_value name=--with",
            ),
            (
                &["script", "a.js", "--timeout", "0"],
                "cli.option_value name=--timeout",
            ),
        ] {
            let error = parsed(args).err();
            let error = error.unwrap_or_else(|| panic!("{args:?} accepté"));
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn a_misused_command_says_why_without_citing_a_value() {
        for (args, expected) in [
            (&[][..], "cli.usage"),
            (&["envoyer"], "cli.usage"),
            (&["run"], "cli.no_file"),
            (&["run", "a.yml", "b.yml"], "cli.many_files"),
            (
                &["run", "a.yml", "--jeton=s3cr3t"],
                "cli.option name=--jeton",
            ),
            (&["run", "a.yml", "-x"], "cli.option name=-x"),
            (&["run", "a.yml", "--env"], "cli.option_value name=--env"),
            (
                &["run", "a.yml", "--output="],
                "cli.option_value name=--output",
            ),
            (
                &["run", "a.yml", "--insecure=false"],
                "cli.option_alone name=--insecure",
            ),
            (
                &["run", "a.yml", "--fail=0"],
                "cli.option_alone name=--fail",
            ),
            (&["run", "a.yml", "-v=1"], "cli.option_alone name=-v"),
            (
                &["run", "a.yml", "--help=1"],
                "cli.option_alone name=--help",
            ),
            (&["run", "--=a.yml"], "cli.option_alone name=--"),
            (
                &["run", "a.yml", "--allow-aws-profile", "s3cr3t"],
                "cli.option_value name=--allow-aws-profile",
            ),
            (
                &["run", "a.yml", "--allow-aws-profile", "@s3cr3t:443"],
                "cli.option_value name=--allow-aws-profile",
            ),
            // Sans schéma, rien ne dit si l'accord vaut en clair.
            (
                &["run", "a.yml", "--allow-host", "s3cr3t:443"],
                "cli.option_value name=--allow-host",
            ),
            (&["run", "a.yml", "--var", "s3cr3t"], "cli.option_variable"),
            (&["run", "a.yml", "--var", "=s3cr3t"], "cli.option_variable"),
        ] {
            let error = parsed(args)
                .err()
                .unwrap_or_else(|| panic!("{args:?} accepté"));
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn help_can_be_asked_anywhere() {
        for args in [
            &["--help"][..],
            &["-h"],
            &["run", "--help"],
            &["run", "a", "b", "-h"],
            &["script", "a.js", "-h"],
        ] {
            assert!(matches!(parsed(args), Ok(Command::Help)), "{args:?}");
        }
    }
}
