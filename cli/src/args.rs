//! Lecture de la ligne de commande. À la main : les messages sont dans nos catalogues, en deux langues, et il n'y a
//! que deux commandes.

use iamapi_core::error::{Code, Error, Result};
use iamapi_core::net::origin_of;
use iamapi_core::request::AllowedProfile;
use iamapi_core::series::{Filter, MAX_ITERATIONS, MAX_LANES};
use std::env::consts::EXE_SUFFIX;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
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

/// Options de `iamapi run` qui n'attendent pas de valeur.
const FLAGS: [&str; 12] = [
    "-h",
    "--help",
    "--",
    "--insecure",
    "--scripts",
    "--script-modules",
    "--fail",
    "-v",
    "--tests-only",
    "--no-subfolders",
    "--bail",
    "--reporter-details",
];

/// Entre deux requêtes d'une série, en millisecondes : une heure au plus, comme à l'écran.
const MAX_DELAY: usize = 3_600_000;

/// Pas de `Debug` : une variable donnée à la main peut être un secret.
#[derive(Default)]
pub struct Options {
    /// Une requête, ou ce qu'une série doit jouer.
    pub files: Vec<PathBuf>,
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
    pub series: Series,
}

/// Ce qui ne vaut que pour une série. Les noms sont ceux de Bruno 4.4.0 là où le sens est le même.
#[derive(Default)]
pub struct Series {
    pub filter: Filter,
    /// Sans les sous-dossiers.
    pub is_flat: bool,
    pub iterations: Option<usize>,
    pub data: Option<PathBuf>,
    pub delay: Duration,
    pub lanes: Option<usize>,
    pub bail: bool,
    pub reports: Vec<(Format, PathBuf)>,
    /// En-têtes et corps dans les rapports.
    pub has_details: bool,
    /// Celles de ces options qui sont écrites, pour les citer.
    given: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Json,
    Junit,
    Html,
}

impl Series {
    /// `value` : voir [`Options::set`].
    fn set(&mut self, name: &str, value: impl FnOnce() -> Result<OsString>) -> Result<()> {
        match name {
            "--tags" => self.filter.tags.extend(tags(value()?, name)?),
            "--exclude-tags" => self.filter.without.extend(tags(value()?, name)?),
            "--tests-only" => self.filter.tested_only = true,
            "--no-subfolders" => self.is_flat = true,
            "--iteration-count" => {
                self.iterations = Some(number(value()?, name, 1, MAX_ITERATIONS)?);
            }
            "--data" => self.data = Some(path(value()?, name)?),
            "--delay" => {
                let delay = number(value()?, name, 0, MAX_DELAY)?;
                self.delay = Duration::from_millis(delay as u64);
            }
            "--parallel" => self.lanes = Some(number(value()?, name, 1, MAX_LANES)?),
            "--bail" => self.bail = true,
            "--reporter-json" => self.reports.push((Format::Json, path(value()?, name)?)),
            "--reporter-junit" => self.reports.push((Format::Junit, path(value()?, name)?)),
            "--reporter-html" => self.reports.push((Format::Html, path(value()?, name)?)),
            "--reporter-details" => self.has_details = true,
            _ => return Err(refused(Code::CliOption, name)),
        }
        self.given.push(name.to_owned());
        Ok(())
    }

    /// Ce qui se contredit, ou n'a aucun effet : le dire vaut mieux que de jouer autre chose que ce qui est demandé.
    fn check(&self, scripts: bool) -> Result<()> {
        let needs = |name: &str, others: &str| {
            let params = [("name", name.to_owned()), ("others", others.to_owned())];
            Err(Error::new(Code::CliOptionNeeds, params))
        };
        if self.iterations.is_some() && self.data.is_some() {
            let [name, other] = ["--data", "--iteration-count"].map(str::to_owned);
            let params = [("name", name), ("other", other)];
            return Err(Error::new(Code::CliOptionConflict, params));
        }
        if self.lanes.is_some() && !self.repeats() {
            return needs("--parallel", "--iteration-count, --data");
        }
        if self.filter.tested_only && !scripts {
            return needs("--tests-only", "--scripts");
        }
        if self.has_details && self.reports.is_empty() {
            let reports = "--reporter-json, --reporter-junit, --reporter-html";
            return needs("--reporter-details", reports);
        }
        Ok(())
    }

    /// Même une requête seule devient une série.
    pub fn is_asked(&self) -> bool {
        !self.given.is_empty()
    }

    fn repeats(&self) -> bool {
        self.iterations.is_some() || self.data.is_some()
    }

    /// Première option sans effet sur une requête seule : elle choisit parmi plusieurs, ou attend une suite qui ne viendra pas.
    pub fn idle(&self) -> Option<&str> {
        let count = match self.data {
            // Le nombre de lignes ne se sait pas encore.
            Some(_) => usize::MAX,
            None => self.iterations.unwrap_or(1),
        };
        let is_idle = |name: &&String| match name.as_str() {
            "--tags" | "--exclude-tags" | "--tests-only" | "--no-subfolders" => true,
            "--bail" => count == 1,
            // Une itération par file : aucune n'attend la suivante.
            "--delay" => count <= self.lanes.unwrap_or(1),
            _ => false,
        };
        self.given.iter().find(is_idle).map(String::as_str)
    }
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
            "--output" => self.output = Some(path(value()?, name)?),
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
            _ => return self.series.set(name, value),
        }
        Ok(())
    }
}

/// Mode d'emploi, au nom sous lequel la commande est lancée : `iamapi-cli` dans l'archive d'une version, `iamapi` depuis les sources.
pub fn usage() -> Error {
    let program = std::env::args_os().next().map(PathBuf::from);
    let name = program.as_deref().and_then(Path::file_name);
    let name = name.and_then(OsStr::to_str).unwrap_or("iamapi");
    let name = name.strip_suffix(EXE_SUFFIX).unwrap_or(name);
    Error::new(Code::CliUsage, [("program", name.to_owned())])
}

/// Une option s'écrit `--env nom` ou `--env=nom`. Après `--`, tout est un fichier.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let first = args.next();
    match first.as_ref().and_then(|first| first.to_str()) {
        Some("run") => {}
        Some("script") => return script(args),
        Some("-h" | "--help") => return Ok(Command::Help),
        _ => return Err(usage()),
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
        let is_alone = FLAGS.contains(&name);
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
    if files.is_empty() {
        return Err(Error::new(Code::CliNoFile, []));
    }
    options.files = files.into_iter().map(PathBuf::from).collect();
    options.series.check(options.scripts)?;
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

fn path(value: OsString, option: &str) -> Result<PathBuf> {
    match value.is_empty() {
        true => Err(refused(Code::CliOptionValue, option)),
        false => Ok(value.into()),
    }
}

fn number(value: OsString, option: &str, min: usize, max: usize) -> Result<usize> {
    let written = value.to_str().and_then(|text| text.parse().ok());
    let number = written.filter(|number| (min..=max).contains(number));
    number.ok_or_else(|| {
        let [min, max] = [min, max].map(|bound| bound.to_string());
        let params = [("name", option.to_owned()), ("min", min), ("max", max)];
        Error::new(Code::CliOptionNumber, params)
    })
}

/// `a,b`, comme dans Bruno.
fn tags(value: OsString, option: &str) -> Result<Vec<String>> {
    let text = text(value, option)?;
    let tags = text.split(',').map(str::trim).filter(|tag| !tag.is_empty());
    let tags: Vec<_> = tags.map(str::to_owned).collect();
    match tags.is_empty() {
        true => Err(refused(Code::CliOptionValue, option)),
        false => Ok(tags),
    }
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
mod tests;
