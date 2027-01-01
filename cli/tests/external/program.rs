//! Le programme `op`, lancé pour de vrai : ce qu'il reçoit, ce qu'il en revient, et sa mort. Celui-ci est faux.

use super::*;
use iamapi_core::error::Result;
use iamapi_core::external::{
    Access, Account, Allowed, Identity, OnePassword, Reader, Service, Wanted,
};
use iamapi_core::model::SecretProvider;
use iamapi_core::net::{Client, ClientOptions};
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::vault::Secret;
use std::io::{ErrorKind, Read};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};

/// Bien au-delà du nécessaire : fait échouer un essai au lieu de le bloquer.
const PATIENCE: Duration = Duration::from_secs(30);

struct Station {
    reader: Reader,
    client: Client,
    defaults: Defaults,
    accounts: [(Account, Option<Secret>); 1],
    _folder: TempDir,
}

impl Station {
    fn new(bench: &Bench, program: &Path, identity: Identity) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let token = Secret::new(SERVICE);
        let service = OnePassword {
            program: Some(program.to_owned()),
            identity,
        };
        let account = Account {
            name: "équipe".to_owned(),
            service: Service::OnePassword(service),
        };
        let token = account.credential().map(|_| token);
        Self {
            reader: Reader::default(),
            client: Client::new(ClientOptions::new(folder.path())).unwrap(),
            defaults: Defaults {
                root: bench.root(),
                allowed_files: Vec::new(),
                allowed_certificates: Vec::new(),
                allowed_sessions: Vec::new(),
                timeout: None,
                follow_redirects: true,
                max_redirects: 5,
                verify_tls: true,
                proxy: Proxy::Off,
            },
            accounts: [(account, token)],
            _folder: folder,
        }
    }

    async fn read(&self, references: &[&str]) -> Vec<Result<Secret>> {
        let wanted = references.iter().map(|reference| Wanted {
            name: "acces".to_owned(),
            environment: "Production".to_owned(),
            provider: Some(SecretProvider::OnePassword),
            location: (*reference).to_owned(),
        });
        let allowed = Allowed {
            account: "équipe".to_owned(),
            environment: Some("Production".to_owned()),
        };
        let access = Access {
            client: &self.client,
            defaults: &self.defaults,
            accounts: &self.accounts,
            allowed: &[allowed],
        };
        self.reader.read(&access, &wanted.collect::<Vec<_>>()).await
    }
}

fn runtime() -> Runtime {
    Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn shown(read: Vec<Result<Secret>>) -> Vec<String> {
    let shown = read.into_iter().map(|one| match one {
        Ok(secret) => secret.expose().to_owned(),
        Err(error) => error.to_string(),
    });
    shown.collect()
}

/// Ni un argument de trop, ni un secret dans la ligne de commande, ni rien qui vienne d'un autre compte.
#[test]
fn the_program_gets_its_reference_and_only_its_own_account() {
    let bench = Bench::with_collection();
    let program = fake_op(&bench, &[(REFERENCE, "0", "valeur")]);
    let connect = Identity::Connect {
        address: "http://127.0.0.1:9".to_owned(),
    };
    let session = |account: Option<&str>| Identity::Session {
        account: account.map(str::to_owned),
    };
    for (identity, variables) in [
        (session(None), "OP_CACHE=false".to_owned()),
        (
            session(Some("ada")),
            "OP_ACCOUNT=ada OP_CACHE=false".to_owned(),
        ),
        (
            Identity::ServiceAccount,
            format!("OP_CACHE=false OP_SERVICE_ACCOUNT_TOKEN={SERVICE}"),
        ),
        (
            connect,
            format!("OP_CACHE=false OP_CONNECT_HOST=http://127.0.0.1:9 OP_CONNECT_TOKEN={SERVICE}"),
        ),
    ] {
        let station = Station::new(&bench, &program, identity);
        assert_eq!(
            shown(runtime().block_on(station.read(&[REFERENCE]))),
            ["valeur"]
        );
        let expected = format!("read --no-newline {REFERENCE} | {variables}");
        assert_eq!(journal(&program).last(), Some(&expected));
    }
}

/// La commande donne à l'enfant son environnement, moins ce qui n'est pas pour lui.
#[test]
fn the_program_does_not_get_our_secrets() {
    let bench = collection();
    let program = fake_op(&bench, &[(REFERENCE, "0", "valeur")]);
    settle(&bench, "http://127.0.0.1:9", &program);
    let (port, _) = serve(ok);
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/{{{{acces}}}}"),
        "",
    );
    let stray = [
        ("IAMAPI_PASSPHRASE", crate::bench::PASSPHRASE),
        ("VAULT_TOKEN", TOKEN),
        ("OP_CONNECT_HOST", "http://127.0.0.1:9"),
        ("OP_CONNECT_TOKEN", "S3nt"),
        ("OP_ACCOUNT", "autre"),
        ("OP_FORMAT", "json"),
        ("OP_DEBUG", "true"),
    ];
    let shown = bench.run_with(&[&ARGS[..], &["--allow-vault", "équipe"]].concat(), &stray);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let expected = expected_call();
    assert_eq!(journal(&program), [expected]);
}

#[test]
fn each_answer_of_the_program_has_its_own_result() {
    let bench = Bench::with_collection();
    let references = [
        "op://a/b/vide",
        "op://a/b/c",
        "op://a/b/enorme",
        "op://a/b/octets",
        "op://a/b/casse",
    ];
    let answers = [
        ("0", ""),
        ("1", "could not find field"),
        ("énorme", ""),
        ("octets", ""),
        ("7", "panique S3nt"),
    ];
    let answers: Vec<_> = references
        .into_iter()
        .zip(answers)
        .map(|(one, (code, text))| (one, code, text))
        .collect();
    let program = fake_op(&bench, &answers);
    let station = Station::new(&bench, &program, Identity::ServiceAccount);
    let mut asked = references.to_vec();
    asked.push("op://a/b/--out-file=x");
    let expected = [
        "",
        "external.missing",
        "external.value max=1",
        "external.value max=1",
        "external.program_failed status=7",
        "external.location",
    ];
    assert_eq!(shown(runtime().block_on(station.read(&asked))), expected);
    assert_eq!(journal(&program).len(), 5);
}

/// Le nom choisi par la collection figure deux fois dans le diagnostic. Il ne dit rien de la session.
#[test]
fn a_missing_field_cannot_refuse_the_next_reference() {
    let bench = Bench::with_collection();
    let first = "op://a/authorization/signed in";
    let message = "could not read secret 'op://a/authorization/signed in': could not find field or file signed in on item authorization in vault a";
    let second = "op://a/b/c";
    let program = fake_op(&bench, &[(first, "1", message), (second, "0", "valeur")]);
    let station = Station::new(&bench, &program, Identity::ServiceAccount);
    let read = runtime().block_on(station.read(&[first, second]));
    assert_eq!(shown(read), ["external.missing", "valeur"]);
    assert_eq!(journal(&program).len(), 2);
}

/// L'application de bureau demanderait autant d'accords qu'il y a de secrets. Son message est supposé : aucun compte n'a servi à ces
/// essais.
#[test]
fn a_refused_session_is_not_asked_for_each_secret() {
    let bench = Bench::with_collection();
    let message = "[ERROR] 2026/12/26 02:24:05 error initializing client: authorization prompt dismissed, please try again";
    let references = ["op://a/b/1", "op://a/b/2", "op://a/b/3"];
    let program = fake_op(&bench, &references.map(|one| (one, "1", message)));
    let station = Station::new(&bench, &program, Identity::Session { account: None });
    assert_eq!(
        shown(runtime().block_on(station.read(&references))),
        ["external.login"; 3]
    );
    assert_eq!(journal(&program).len(), 1);

    let absent = Station::new(
        &bench,
        &program.with_file_name("absent"),
        Identity::ServiceAccount,
    );
    assert_eq!(
        shown(runtime().block_on(absent.read(&references))),
        ["external.program"; 3]
    );
    let inside = bench.root().join(program.file_name().unwrap());
    fs::copy(&program, &inside).unwrap();
    let inside = Station::new(&bench, &inside, Identity::ServiceAccount);
    assert_eq!(
        shown(runtime().block_on(inside.read(&references))),
        ["external.program_place"; 3]
    );
}

/// Un code à usage unique ne vaut que quelques secondes. `op` 2.44.0 en rend un pour chacune de ces écritures.
#[test]
fn a_one_time_code_is_never_kept() {
    let bench = Bench::with_collection();
    let codes = ["otp", "totp", "OTP"].map(|name| format!("op://a/b/code?attribute={name}"));
    let mut answers = vec![(REFERENCE, "0", "valeur")];
    answers.extend(codes.iter().map(|code| (&**code, "0", "123456")));
    let program = fake_op(&bench, &answers);
    let station = Station::new(&bench, &program, Identity::ServiceAccount);
    let runtime = runtime();
    let mut asked = vec![REFERENCE];
    asked.extend(codes.iter().map(String::as_str));
    for _ in 0..2 {
        let read = shown(runtime.block_on(station.read(&asked)));
        assert_eq!(read, ["valeur", "123456", "123456", "123456"]);
    }
    let count = |reference: &str| {
        let called = format!("read --no-newline {reference} |");
        let lines = journal(&program).into_iter();
        lines.filter(|line| line.starts_with(&called)).count()
    };
    assert_eq!(
        asked.into_iter().map(count).collect::<Vec<_>>(),
        [1, 2, 2, 2]
    );
}

/// Écrite entre guillemets dans le fichier, elle garde ses blancs ; `op` la refuserait.
#[test]
fn blanks_around_a_reference_do_not_count() {
    let bench = Bench::with_collection();
    let program = fake_op(&bench, &[(REFERENCE, "0", "0123")]);
    let station = Station::new(&bench, &program, Identity::ServiceAccount);
    let around = format!(" {REFERENCE} \n");
    let read = runtime().block_on(station.read(&[&around, REFERENCE]));
    assert_eq!(shown(read), ["0123", "0123"]);
    assert_eq!(journal(&program), [expected_call()]);
}

/// Un dossier de travail reçu d'ailleurs apporterait le sien.
#[test]
fn a_program_in_the_current_folder_is_never_run() {
    let bench = collection();
    let program = fake_op(&bench, &[(REFERENCE, "0", "valeur")]);
    settle(&bench, "http://127.0.0.1:9", &program);
    let (port, received) = serve(ok);
    let url = format!("http://127.0.0.1:{port}/{{{{acces}}}}");
    bench.request("r.yml", "GET", &url, "");
    let request = bench.root().join("r.yml");
    let request = request.to_str().unwrap();
    let args = [request, "--env", "Production", "--allow-vault", "équipe"];
    let run_in = |folder: &Path| {
        let mut command = bench.command(&args);
        command.env("IAMAPI_PASSPHRASE", crate::bench::PASSPHRASE);
        crate::bench::Shown::of(command.current_dir(folder).output().unwrap())
    };

    let refused = run_in(program.parent().unwrap());
    let problem = text(Code::ExternalProgramPlace, []);
    let expected = failed("acces", &format!("équipe, {REFERENCE}"), &problem);
    assert_eq!(
        (refused.code, refused.errors.lines().next()),
        (6, Some(&*expected))
    );
    assert!(journal(&program).is_empty() && requests(&received).is_empty());

    let accepted = run_in(&bench.data_dir());
    assert_eq!(accepted.code, 0, "{}", accepted.errors);
    assert_eq!(journal(&program).len(), 1);
}

/// Abandonner la lecture tue le programme : la connexion qu'il gardait ouverte se ferme.
#[test]
fn giving_up_kills_the_program() {
    let bench = Bench::with_collection();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let program = fake_op(&bench, &[(REFERENCE, "sans fin", &port)]);
    let station = Arc::new(Station::new(&bench, &program, Identity::ServiceAccount));
    let runtime = runtime();
    let reading = runtime.spawn({
        let station = Arc::clone(&station);
        async move { station.read(&[REFERENCE]).await.len() }
    });
    listener.set_nonblocking(true).unwrap();
    let started = Instant::now();
    let mut link = loop {
        assert!(started.elapsed() < PATIENCE, "programme jamais lancé");
        match listener.accept() {
            Ok((link, _)) => break link,
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    link.set_nonblocking(false).unwrap();
    link.set_read_timeout(Some(PATIENCE)).unwrap();
    link.read_exact(&mut [0]).unwrap();

    let asked = Instant::now();
    reading.abort();
    assert!(runtime.block_on(reading).unwrap_err().is_cancelled());
    let end = link.read(&mut [0]).map_err(|error| error.kind());
    // Windows coupe la connexion d'un programme tué, au lieu de la finir.
    assert!(
        matches!(end, Ok(0) | Err(ErrorKind::ConnectionReset)),
        "{end:?}"
    );
    println!("programme arrêté en {:?}", asked.elapsed());
}
