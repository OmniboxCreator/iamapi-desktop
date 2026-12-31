//! `iamapi run` : de la ligne de commande au code de sortie.

use crate::MISUSED;
use crate::args::Options;
use crate::browser::{self, Agreement};
use crate::consent::Allowed;
use crate::console::{Console, status_line};
use crate::external;
use crate::files::Files;
use crate::launch::PASSPHRASE;
use crate::output::{Output, deliver};
use crate::signals::stopped;
use iamapi_core::cookies::Jar;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::external::{Access, Reader, Wanted};
use iamapi_core::net::{
    CertificateProblem, Client, ClientOptions, Event, Exchange, Phase, TlsInfo, covers,
};
use iamapi_core::request::{Defaults, ManualProxy, Missing, Proxy, Signing};
use iamapi_core::run::{
    Context, Delivery, Hooks, Ignored, Outside, Prepared, Runs, SCRIPTS, Target,
};
use iamapi_core::script::Runner;
use iamapi_core::vault::Secret;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};
use url::Url;

pub const RECEIVED: u8 = 0;
pub const FAILED: u8 = 1;

/// Mêmes réglages que Bruno, si la collection n'en dit rien.
pub const TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_REDIRECTS: u32 = 5;

pub fn run(options: &Options, console: &Console) -> u8 {
    let files = match Files::open(&options.file, options.environment.as_deref()) {
        Ok(files) => files,
        Err(error) => {
            console.tell(&error);
            return MISUSED;
        }
    };
    exchange(options, files, console).unwrap_or_else(|error| {
        console.tell(&error);
        advise(&error, console);
        match error.code {
            // Le fichier de `--output`, refusé avant l'envoi ; un coffre que rien ne désigne.
            Code::StoreWrite | Code::CliExternalUnknown => MISUSED,
            Code::ScriptSkipped => RECEIVED,
            _ => FAILED,
        }
    })
}

/// Quoi écrire pour accepter ce que cette erreur refuse, ou en sortir.
pub fn advise(error: &Error, console: &Console) {
    let param = |name| (name, error.params.get(name).cloned().unwrap_or_default());
    let advice = match error.code {
        Code::SecretsCopy => Error::new(Code::CliCopy, []),
        Code::OauthTokenNeeded => Error::new(Code::CliNoToken, []),
        Code::SignaturesAwsUnconfirmed => {
            Error::new(Code::CliAwsProfile, [param("name"), param("host")])
        }
        Code::CliServer | Code::CliScriptServer | Code::NetRedirectSecret => {
            Error::new(Code::CliHost, [param("server")])
        }
        Code::LoginSessionUnconfirmed => {
            Error::new(Code::CliSession, [param("scheme"), param("host")])
        }
        _ => return,
    };
    console.tell(&advice);
}

async fn ask(context: &mut Context, prepared: &Prepared, console: &Console) -> Result<()> {
    for name in prepared.prompts() {
        console.tell(&Error::new(
            Code::CliPrompt,
            [("name", name[1..].to_owned())],
        ));
        let read = tokio::task::spawn_blocking(|| {
            let mut answer = String::new();
            io::stdin().read_line(&mut answer).map(|_| answer)
        });
        let answer = stoppable(async { Ok(read.await) }).await?;
        let answer = answer.ok().and_then(|read| read.ok()).unwrap_or_default();
        if answer.trim().is_empty() {
            return Err(Error::new(Code::CliCancelled, []));
        }
        context.define(name, answer.trim_end_matches(['\r', '\n']));
    }
    Ok(())
}

/// Joue les scripts d'avant, et garde les autres pour la réponse. Faux : l'un d'eux a échoué, ou un de ses tests, et rien ne part.
async fn before(
    context: &mut Context,
    options: &Options,
    files: &mut Files,
    outside: &Outside<'_, Allowed<'_>>,
) -> Result<(bool, Option<Hooks>)> {
    let console = outside.consent.console;
    let wanted = context.wanted_by_scripts();
    if !wanted.is_empty() {
        read_external(options, files, context, &wanted, outside).await?;
    }
    let Some(mut hooks) = context.hooks(console.lang())? else {
        return Ok((true, None));
    };
    if options.script_modules && files.path.is_some() {
        hooks.allow_modules(&files.root);
    }
    let trace = |outcome: &_| crate::script::trace(outcome, console);
    let done = stoppable(hooks.before(context, Runner::new()?, outside, trace)).await;
    // Refusé, un script a pu continuer sans son jeton : la requête ne partirait pas comme l'auteur l'entend.
    let is_whole = outside.consent.tell(matches!(done, Ok(false)));
    Ok((done? && is_whole, Some(hooks)))
}

/// Un script lit les secrets par leur nom, écrit ou calculé : le coffre s'ouvre donc avant, si la collection en déclare, ou s'il appelle
/// d'autres requêtes, qui en ont peut-être. Sans scripts, rien à ouvrir.
pub fn open_for_scripts(
    context: &mut Context,
    files: &mut Files,
    options: &Options,
    console: &Console,
) -> Result<()> {
    if !options.scripts {
        return Ok(());
    }
    match context.withheld_from_scripts() {
        None => {
            let is_station = !options.allowed_vaults.is_empty();
            let modules = options.script_modules.then_some(&*files.root);
            let is_foreseen = !files.is_called && context.calls_requests(modules);
            if is_foreseen && files.is_locked(is_station) {
                files.unlock(passphrase(files, console)?);
            }
            Ok(())
        }
        Some(error) if error.code == Code::SecretsPassphraseRequired => {
            files.unlock(passphrase(files, console)?);
            context.retry_vault(files)
        }
        Some(error) => Err(error.clone()),
    }
}

fn exchange(options: &Options, mut files: Files, console: &Console) -> Result<u8> {
    let manifest = files.manifest.display().to_string();
    if options.is_verbose && files.path.is_some() {
        let path = ("path", manifest.clone());
        console.tell(&Error::new(Code::CliCollection, [path]));
    }
    let mut context = load(options, &files)?;
    open_for_scripts(&mut context, &mut files, options, console)?;
    let engine = Engine::start()?;
    let (jar, defaults) = (Jar::default(), defaults(files.root.clone(), options));
    let consent = Allowed {
        options,
        manifest: &manifest,
        console,
        client: &engine.client,
        jar: &jar,
        defaults: &defaults,
        reopening: files.reopening(),
        refused: Mutex::default(),
        unwritten: Mutex::default(),
        is_refused: AtomicBool::default(),
        hushed: Mutex::default(),
        has_failed: AtomicBool::default(),
    };
    let (session, runs) = (Mutex::default(), Runs::default());
    let outside = consent.outside(&session, &runs);
    let leaving = leave(&mut context, options, &mut files, &outside);
    let left = unless_lost(engine.run(leaving), &consent)?;
    let Some((mut prepared, mut hooks)) = left else {
        return Ok(FAILED);
    };
    // En dernier : dès qu'il est ouvert, plus rien ne s'arrête sans passer par `abandon`.
    let output = options.output.as_deref().map(Output::open).transpose()?;
    let sending = async {
        let (exchange, passed) = send(&mut prepared, options, hooks.as_mut(), &outside).await?;
        deliver(&exchange.response.body.path, output.as_ref()).await?;
        let is_refused = options.fails_on_status && exchange.response.head.status >= 400;
        Ok(if is_refused || !passed {
            FAILED
        } else {
            RECEIVED
        })
    };
    let done = engine.run(stoppable(sending));
    let done = done.map(|code| if consent.is_lost() { FAILED } else { code });
    drop(engine);
    if let (Err(_), Some(output)) = (&done, output) {
        output.abandon();
    }
    done
}

/// Sautée après un échec d'une requête appelée : dit aussi, sans devenir une réussite.
fn unless_lost<T>(left: Result<Option<T>>, consent: &Allowed<'_>) -> Result<Option<T>> {
    match left {
        Err(error) if error.code == Code::ScriptSkipped && consent.is_lost() => {
            consent.console.tell(&error);
            Ok(None)
        }
        left => left,
    }
}

/// Tout ce qui précède le départ : scripts d'avant, questions, refus possibles. `None` : un script a échoué, et l'a dit.
pub async fn leave(
    context: &mut Context,
    options: &Options,
    files: &mut Files,
    outside: &Outside<'_, Allowed<'_>>,
) -> Result<Option<(Prepared, Option<Hooks>)>> {
    let (may_leave, hooks) = match options.scripts {
        true => before(context, options, files, outside).await?,
        false => (true, None),
    };
    if !may_leave {
        return Ok(None);
    }
    let prepared = ready(context, options, files, outside).await?;
    Ok(Some((prepared, hooks)))
}

/// La requête, avec tout ce qu'elle attend de l'utilisateur et des coffres externes, et tous les refus possibles avant de partir.
async fn ready(
    context: &mut Context,
    options: &Options,
    files: &mut Files,
    outside: &Outside<'_, Allowed<'_>>,
) -> Result<Prepared> {
    let Allowed {
        manifest, console, ..
    } = *outside.consent;
    let mut prepared = prepare(context, options, files, console)?;
    if io::stdin().is_terminal() && prepared.prompts().next().is_some() {
        ask(context, &prepared, console).await?;
        prepared = prepare(context, options, files, console)?;
    }
    console.hide(&prepared.resolved.secrets);
    let wanted = context.wanted(&prepared);
    if !wanted.is_empty() {
        read_external(options, files, context, &wanted, outside).await?;
        prepared = resolve(context, options, files)?;
        console.hide(&prepared.resolved.secrets);
    }
    check(context, &prepared, options, files, manifest, console)?;
    check_servers(context, &mut prepared, options, files, console)?;
    Ok(prepared)
}

/// Lit les secrets externes que la requête emploie, et dit lesquels n'ont pas pu l'être. Rien ne démarre sans eux.
async fn read_external(
    options: &Options,
    files: &mut Files,
    context: &mut Context,
    wanted: &[Wanted],
    outside: &Outside<'_, Allowed<'_>>,
) -> Result<()> {
    let console = outside.consent.console;
    let accounts = external::vaults(options, files, console)?;
    let access = Access {
        client: outside.client,
        defaults: outside.defaults,
        accounts: &accounts,
        allowed: &external::allowed(options),
    };
    let reader = Reader::default();
    let failures = stoppable(async { Ok(context.fetch(wanted, &reader, &access).await) }).await?;
    for failure in &failures {
        external::tell(failure, &accounts, console);
    }
    Ok(())
}

/// Ce que l'utilisateur doit savoir ou accepter avant tout contact avec le serveur de la requête.
fn check(
    context: &Context,
    prepared: &Prepared,
    options: &Options,
    files: &Files,
    manifest: &str,
    console: &Console,
) -> Result<()> {
    let missing = &prepared.resolved.missing;
    // Sinon l'envoi refuse avant tout contact, en nommant la variable : elle peut être l'adresse du proxy. Ce
    // proxy est aussi celui de la demande de jeton.
    if missing.is_empty() {
        check_proxy(&prepared.resolved.proxy, options, manifest, console)?;
    }
    let is_external = |one: &Missing| {
        let origin = one.origin.as_ref();
        origin.is_some_and(|origin| context.external(&one.name, origin).is_some())
    };
    if files.is_renewed() && missing.iter().any(|one| one.secret && !is_external(one)) {
        console.tell(&Error::new(Code::CliRenewed, []));
    }
    for ignored in &prepared.ignored {
        // Tous lisibles ici : ceux que la requête emploie viennent de l'être.
        if *ignored != Ignored::ExternalSecrets || context.has_unserved_external() {
            console.tell(&Error::new(warning(*ignored), []));
        }
    }
    Ok(())
}

/// De quoi envoyer. La lecture d'un coffre externe et l'envoi partagent le même.
struct Engine {
    client: Client,
    runtime: Option<Runtime>,
    /// Effacé avec son contenu, même après une erreur ou une annulation. Seul un arrêt brutal (`kill -9`) le laisse.
    _folder: TempDir,
}

impl Engine {
    fn start() -> Result<Self> {
        let local = |error: io::Error| Error::new(Code::NetStore, []).caused_by(error);
        let folder = tempfile::tempdir().map_err(local)?;
        let client = Client::new(ClientOptions::new(folder.path()))?;
        let mut runtime = Builder::new_current_thread();
        Ok(Self {
            client,
            runtime: Some(runtime.enable_all().build().map_err(local)?),
            _folder: folder,
        })
    }

    fn run<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        let cancelled = || Error::new(Code::CliCancelled, []);
        self.runtime.as_ref().ok_or_else(cancelled)?.block_on(work)
    }
}

/// Ce qui contacte quelqu'un, ou attend l'utilisateur sans rien cacher. L'arrêt s'écoute à partir de là : jusque-là, Ctrl+C tue la
/// commande, et le terminal retrouve ce qu'une phrase de passe lui avait fait cacher.
async fn stoppable<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::select! {
        biased;
        // Abandonner l'envoi ferme les connexions et l'écoute du navigateur, et retire la réponse incomplète.
        Ok(()) = stopped() => Err(Error::new(Code::CliCancelled, [])),
        done = work => done,
    }
}

impl Drop for Engine {
    /// Sans attendre une résolution de nom ou une écriture abandonnée.
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Un proxy écrit dans la collection reçoit les en-têtes en clair d'une requête `http` : il suffirait d'un `git pull`
/// pour y envoyer les secrets. L'accord vaut pour cet hôte et ce port.
pub fn check_proxy(
    proxy: &Proxy,
    options: &Options,
    manifest: &str,
    console: &Console,
) -> Result<()> {
    let Proxy::Manual(ManualProxy { host, port, .. }) = proxy else {
        return Ok(());
    };
    let proxy = format!("{host}:{port}");
    let allowed = options.allowed_proxy.as_deref().unwrap_or_default();
    if allowed.eq_ignore_ascii_case(&proxy) {
        return Ok(());
    }
    let shown = console.masked(&proxy);
    let code = match shown == proxy {
        true => Code::CliProxy,
        false => Code::CliProxySecret,
    };
    let params = [("proxy", shown), ("path", manifest.to_owned())];
    Err(Error::new(code, params))
}

/// Un secret du coffre de ce poste, ou d'un coffre externe, ne part que vers un serveur accepté pour lui dans l'application, ou par
/// `--allow-host`. Un `git pull` a pu changer l'adresse, et personne ne la relit avant une exécution (D-SEC-07).
fn check_servers(
    context: &Context,
    prepared: &mut Prepared,
    options: &Options,
    files: &Files,
    console: &Console,
) -> Result<()> {
    // L'envoi refuse alors avant tout contact, en nommant la variable.
    if !prepared.resolved.missing.is_empty() {
        return Ok(());
    }
    let known = files.servers()?;
    // Une valeur donnée par `--var` n'a pas d'autre accord que celui de la ligne de commande.
    let accepted = |one: Option<&Delivery>| {
        let known = one.and_then(|one| known.get(&(one.scope.clone(), one.name.clone())));
        let known = known.into_iter().flatten();
        let accepted = known.chain(&options.allowed_hosts).cloned();
        accepted.collect::<Vec<_>>()
    };
    let deliveries = context.deliveries(prepared);
    let is_new = |one: &&Delivery| {
        let accepted = accepted(Some(*one));
        !accepted.iter().any(|known| covers(known, &one.server))
    };
    if let Some(new) = deliveries.iter().find(is_new) {
        let server = ("server", console.masked(&new.server));
        if new.scope == SCRIPTS {
            return Err(Error::new(Code::CliScriptServer, [server]));
        }
        let params = [("name", new.name.clone()), server];
        return Err(Error::new(Code::CliServer, params));
    }
    context.let_secrets_follow(prepared, accepted);
    Ok(())
}

/// Refait ce travail avec la phrase de passe du coffre de ce poste, s'il la veut. `run` ne la réclame que pour une requête qui
/// emploie un secret.
pub fn unlocked<T>(
    files: &mut Files,
    console: &Console,
    work: impl Fn(&Files) -> Result<T>,
) -> Result<T> {
    match work(files) {
        Err(error) if error.code == Code::SecretsPassphraseRequired => {
            files.unlock(passphrase(files, console)?);
            work(files)
        }
        done => done,
    }
}

pub fn load(options: &Options, files: &Files) -> Result<Context> {
    // Hors collection, garder le nom du fichier dans les piles des scripts.
    let standalone = options
        .file
        .file_name()
        .filter(|_| options.scripts)
        .and_then(|name| iamapi_core::store::RelPath::new(&name.to_string_lossy()).ok());
    let target = Target {
        path: files.path.as_ref().or(standalone.as_ref()),
        request: &files.request,
        environment: files.environment.as_ref(),
    };
    let mut context = if options.scripts {
        Context::load_scripted(files, &target)?
    } else {
        Context::load_with_external(files, &target)?
    };
    context.add_globals(&options.globals);
    if !options.dotenv.is_empty() {
        let store = files
            .collection
            .as_ref()
            .ok_or_else(|| Error::new(Code::VarsDotenv, []))?;
        context.read_dotenv(store, &options.dotenv)?;
    }
    for (name, value) in &options.variables {
        context.define(name, value);
    }
    Ok(context)
}

fn prepare(
    context: &mut Context,
    options: &Options,
    files: &mut Files,
    console: &Console,
) -> Result<Prepared> {
    match resolve(context, options, files) {
        Err(error) if error.code == Code::SecretsPassphraseRequired => {
            files.unlock(passphrase(files, console)?);
            context.retry_vault(files)?;
            resolve(context, options, files)
        }
        done => done,
    }
}

fn resolve(context: &Context, options: &Options, files: &Files) -> Result<Prepared> {
    let mut prepared = context.prepare(&defaults(files.root.clone(), options))?;
    if let Some(Signing::AwsV4 { allowed, .. }) = &mut prepared.resolved.signing {
        allowed.clone_from(&options.allowed_profiles);
    }
    Ok(prepared)
}

fn defaults(root: PathBuf, options: &Options) -> Defaults {
    Defaults {
        root,
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: options.allowed_sessions.clone(),
        timeout: Some(TIMEOUT),
        follow_redirects: true,
        max_redirects: MAX_REDIRECTS,
        verify_tls: !options.is_insecure,
        proxy: Proxy::System,
    }
}

fn passphrase(files: &Files, console: &Console) -> Result<Secret> {
    if let Ok(given) = std::env::var(PASSPHRASE) {
        return Ok(Secret::new(given));
    }
    let variable = || ("variable", PASSPHRASE.to_owned());
    if files.is_called {
        return Err(Error::new(Code::CliNoTerminal, [variable()]));
    }
    let question = console.text(&Error::new(Code::CliPassphrase, []));
    let typed = rpassword::prompt_password(question);
    typed
        .map(Secret::new)
        .map_err(|error| Error::new(Code::CliNoTerminal, [variable()]).caused_by(error))
}

fn warning(ignored: Ignored) -> Code {
    match ignored {
        Ignored::Scripts => Code::CliScripts,
        Ignored::Assertions => Code::CliAssertions,
        Ignored::Actions => Code::CliActions,
        Ignored::ExternalSecrets => Code::CliExternalSecrets,
    }
}

/// Pose le jeton OAuth 2.0, si la requête en attend un.
async fn authorize(
    prepared: &mut Prepared,
    client: &Client,
    options: &Options,
    console: &Console,
) -> Result<()> {
    let Some(grant) = &prepared.resolved.grant else {
        return Ok(());
    };
    let config = grant.config.clone();
    let addresses = [&config.access_token_url, &config.authorization_url];
    let [token, authorization] = addresses.map(|one| one.as_deref().unwrap_or_default());
    let shown = console.server(token);
    let agreement = Arc::new(Agreement::default());
    let show = |event| {
        // L'attente du navigateur est la première étape : l'événement suivant dit que l'accord est revenu.
        agreement.set_awaited(event == Event::Phase(Phase::Authorize));
        show(event, token, &shown, options, console);
    };
    let open = |url: &Url| browser::open(url, authorization, console, &agreement);
    let done = tokio::select! {
        biased;
        done = prepared.authorize(client, None, &open, &show) => done.map(drop),
        () = agreement.failed() => Err(Error::new(Code::CliBrowserFailed, [])),
    };
    // Le retour du parcours implicite apporte le jeton : aucun événement ne le suit.
    agreement.set_awaited(false);
    done
}

/// Envoie, puis joue les scripts d'après. Second : ils ont tous réussi.
pub async fn send(
    prepared: &mut Prepared,
    options: &Options,
    hooks: Option<&mut Hooks>,
    outside: &Outside<'_, Allowed<'_>>,
) -> Result<(Exchange, bool)> {
    let (client, console) = (outside.client, outside.consent.console);
    authorize(prepared, client, options, console).await?;
    // Avant le premier événement : le jeton peut être dans l'adresse.
    console.hide(&prepared.resolved.secrets);
    let step = Mutex::new(Step::new(prepared.resolved.url.clone()));
    let show = |event: Event| {
        if let Event::Response { cookies, .. } = &event {
            // Avant de montrer cette réponse, qui peut les répéter.
            console.hide(cookies);
        }
        let mut step = step.lock().unwrap_or_else(PoisonError::into_inner);
        step.follow(&event);
        show(event, &step.address, &step.address, options, console);
    };
    let started = Instant::now();
    let exchange = prepared.send(client, outside.jar, &show).await?;
    let elapsed = started.elapsed();
    report(&exchange, elapsed, console);
    let Some(hooks) = hooks else {
        return Ok((exchange, true));
    };
    let received = (&prepared.resolved, &exchange, elapsed);
    let trace = |outcome: &_| crate::script::trace(outcome, console);
    let done = hooks.after(received, Runner::new()?, outside, trace).await;
    // La réponse est là : rien de ce qui arrive aux scripts ne doit la faire perdre.
    let passed = done.unwrap_or_else(|error| {
        console.tell(&error);
        false
    });
    outside.consent.tell(!passed);
    Ok((exchange, passed))
}

/// `address` : celle de cette étape ; `shown`, ce qui peut s'en lire.
fn show(event: Event, address: &str, shown: &str, options: &Options, console: &Console) {
    if let Event::Secured(TlsInfo {
        ignored: Some(problem),
        ..
    }) = &event
    {
        // Avant que la requête parte : elle peut ne jamais avoir de réponse.
        certificate(problem, address, console);
    }
    if let Event::ScriptSkipped(error) = &event {
        let problem = ("problem", console.text(error));
        console.tell(&Error::new(Code::CliScriptSkipped, [problem]));
    }
    if options.is_verbose {
        console.show(event, shown);
    }
}

/// Étape en cours. Son adresse n'est annoncée qu'avec sa requête, après le certificat de son serveur : d'ici là, elle suit
/// `Location`, lu comme `net` le lit.
struct Step {
    address: String,
    location: Option<String>,
}

impl Step {
    fn new(address: String) -> Self {
        Self {
            address,
            location: None,
        }
    }

    fn follow(&mut self, event: &Event) {
        match event {
            Event::Response { headers, .. } => {
                let location = headers.iter().find(|(name, _)| name == "location");
                self.location = location.and_then(|(_, value)| value.clone());
            }
            Event::Redirect { .. } => {
                let from = Url::parse(&self.address).ok();
                let to = self.location.take().unwrap_or_default();
                let next = from.and_then(|from| from.join(&to).ok());
                self.address = next.map_or_else(String::new, |mut next| {
                    next.set_fragment(None);
                    next.into()
                });
            }
            _ => {}
        }
    }
}

/// Statut et durée, puis ce que l'utilisateur doit savoir de cette réponse.
fn report(exchange: &Exchange, elapsed: Duration, console: &Console) {
    let head = &exchange.response.head;
    let status = status_line(head.version, head.status, &head.reason);
    let duration = elapsed.as_millis();
    console.say(&format!("{status} ({duration} ms)"));
    for hop in &exchange.hops {
        let count = hop.response.discarded.len();
        if count > 0 {
            let count = ("count", count.to_string());
            console.tell(&Error::new(Code::CliDiscarded, [count]));
        }
        if let Some(warning) = hop.unasked() {
            console.tell(&warning);
        }
        for (login, warning) in [
            (hop.login, Code::CliLoginFallback),
            (hop.proxy_login, Code::CliLoginProxyFallback),
        ] {
            if login.is_some_and(|login| login.is_fallback) {
                console.tell(&Error::new(warning, []));
            }
        }
    }
    if exchange.response.body.end_unconfirmed {
        console.tell(&Error::new(Code::CliEndUnconfirmed, []));
    }
}

fn certificate(problem: &CertificateProblem, address: &str, console: &Console) {
    let url = Url::parse(address).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
    let problem = console.text(&problem.error(host));
    console.tell(&Error::new(Code::CliCertificate, [("problem", problem)]));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Délai et redirections : ceux de Bruno (F-NET-01, F-NET-02). Aucun essai n'attend 30 s.
    #[test]
    fn a_collection_that_says_nothing_gets_the_documented_settings() {
        let defaults = defaults("col".into(), &Options::default());
        assert_eq!(defaults.timeout, Some(Duration::from_secs(30)));
        assert_eq!(
            (defaults.follow_redirects, defaults.max_redirects),
            (true, 5)
        );
        assert!(
            defaults.verify_tls
                && defaults.allowed_files.is_empty()
                && defaults.allowed_certificates.is_empty()
                && defaults.allowed_sessions.is_empty()
        );
        assert!(matches!(defaults.proxy, Proxy::System));
    }
}
