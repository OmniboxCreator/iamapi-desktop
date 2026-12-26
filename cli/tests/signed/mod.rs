//! Requêtes signées : l'accord que demande un profil AWS du poste, l'adresse montrée, et aucune signature.

use crate::bench::{Bench, PASSPHRASE, echo, serve};
use crate::token::requests;
use crate::{SENTINEL, text};
use iamapi_core::error::Code;

/// Valeur qui suit `mark`, jusqu'à `end`.
fn after<'a>(sent: &'a str, mark: &str, end: char) -> &'a str {
    sent.split_once(mark).unwrap().1.split(end).next().unwrap()
}

/// Collection et profil « atelier », dans un fichier de l'essai : jamais ceux de `~/.aws`.
fn with_profile() -> (Bench, [(&'static str, String); 2]) {
    let bench = Bench::with_collection();
    bench.write("comptes", "[atelier]\naws_access_key_id = AKIAESSAI\naws_secret_access_key = S3nt-cle\naws_session_token = S3nt-jeton\n");
    let path = |name: &str| bench.root().join(name).to_str().unwrap().to_owned();
    let variables = [
        ("AWS_SHARED_CREDENTIALS_FILE", path("comptes")),
        ("AWS_CONFIG_FILE", path("absent")),
    ];
    (bench, variables)
}

/// Requête `r.yml` signée avec ce profil. `headers` : bloc YAML, ou rien.
fn sign_with(bench: &Bench, profile: &str, port: u16, headers: &str) {
    let auth = format!("  auth:\n    type: awsv4\n    service: s3\n    profileName: {profile}\n");
    let url = format!("http://127.0.0.1:{port}/seau/a");
    bench.request("r.yml", "PUT", &url, &format!("{headers}{auth}"));
}

fn accept(host: &str) -> String {
    format!("--allow-aws-profile=atelier@{host}")
}

/// Un fichier reçu d'un inconnu ne fait pas signer le compte du poste (D-SEC-07) : il faut un accord pour chaque serveur,
/// celui qui est joint et celui que nomme l'en-tête `Host`, chez qui la signature vaudrait.
#[test]
fn an_aws_profile_needs_consent_for_each_server() {
    let (port, received) = serve(echo);
    let (bench, variables) = with_profile();
    let variables = variables.each_ref().map(|(name, path)| (*name, &**path));
    let headers = "  headers:\n    - name: Host\n      value: IAM.amazonaws.com\n";
    sign_with(&bench, "atelier", port, headers);
    let joined = format!("http://127.0.0.1:{port}");
    let named = "http://iam.amazonaws.com:80";
    let [here, there, elsewhere] = [&*joined, named, "http://127.0.0.1:9"].map(accept);
    for (accepted, refused) in [
        (&[][..], &*joined),
        (&[&*elsewhere], &joined),
        (&[&there], &joined),
        (&[&here], named),
    ] {
        let shown = bench.run_with(&[&["r.yml"], accepted].concat(), &variables);
        let params = [("name", "atelier"), ("host", refused)];
        let codes = [Code::SignaturesAwsUnconfirmed, Code::CliAwsProfile];
        let expected = codes.map(|code| text(code, params)).join("\n");
        assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
    }
    assert!(requests(&received).is_empty());

    let shown = bench.run_with(&["r.yml", &here, &there], &variables);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(requests(&received)[0].contains("\r\nHost: IAM.amazonaws.com\r\n"));
}

/// Le serveur répète tout ce qu'il a reçu.
#[test]
fn a_request_signed_with_an_aws_profile_shows_neither_keys_nor_signature() {
    let (port, received) = serve(echo);
    let (bench, variables) = with_profile();
    let variables = variables.each_ref().map(|(name, path)| (*name, &**path));
    let accepted = accept(&format!("http://127.0.0.1:{port}"));
    sign_with(&bench, "atelier", port, "");

    let shown = bench.run_with(&["r.yml", "-v", &accepted], &variables);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert!(sent[0].contains("Credential=AKIAESSAI/"), "{}", sent[0]);
    shown.hides("S3nt-cle");
    shown.hides("S3nt-jeton");
    shown.hides(after(&sent[0], "Signature=", '\r'));
    assert!(shown.errors.contains("X-Amz-Date: 20"), "{}", shown.errors);

    sign_with(&bench, "absent", port, "");
    let accepted = accepted.replace("atelier", "absent");
    let shown = bench.run_with(&["r.yml", &accepted], &variables);
    let expected = text(Code::SignaturesAwsProfile, [("name", "absent")]);
    assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));
    assert!(requests(&received).is_empty());
}

/// Tiré d'un secret, l'hôte à accepter ne se montre pas, même remis en forme.
#[test]
fn a_secret_host_to_accept_is_not_shown() {
    let (port, received) = serve(echo);
    let bench = Bench::with_secret("S3nt.exemple.test");
    let auth = "  headers:\n    - name: Host\n      value: \"{{s}}\"\n  auth:\n    type: awsv4\n    \
                service: iam\n    profileName: atelier\n";
    bench.request("r.yml", "POST", &format!("http://127.0.0.1:{port}/"), auth);

    let accepted = accept(&format!("http://127.0.0.1:{port}"));
    // Même si le refus venait à manquer, jamais les vrais profils.
    let variables = [
        ("IAMAPI_PASSPHRASE", PASSPHRASE),
        ("AWS_SHARED_CREDENTIALS_FILE", "absent"),
        ("AWS_CONFIG_FILE", "absent"),
    ];
    let shown = bench.run_with(&["r.yml", &accepted], &variables);

    let expected = text(Code::CliAwsProfile, [("name", "atelier"), ("host", "•••")]);
    assert_eq!(shown.errors.lines().last(), Some(&*expected));
    assert!(
        !shown.errors.to_lowercase().contains("s3nt"),
        "{}",
        shown.errors
    );
    assert!(requests(&received).is_empty());
}

/// Dans l'adresse, un serveur la répète volontiers : ici dans `Location`, vers le même hôte, puis dans la réponse.
#[test]
fn an_oauth1_signature_in_the_address_is_masked_everywhere() {
    let (port, received) = serve(|request: &[u8]| {
        let line = String::from_utf8_lossy(request).into_owned();
        let target = line.split(' ').nth(1).unwrap();
        match target.strip_prefix("/avant") {
            Some(query) => {
                format!("HTTP/1.1 302 x\r\nLocation: /apres{query}\r\nContent-Length: 0\r\n\r\n")
                    .into()
            }
            None => echo(request),
        }
    });
    let bench = Bench::with_secret(SENTINEL);
    let auth = "  auth:\n    type: oauth1\n    consumerKey: k\n    consumerSecret: \"{{s}}\"\n    \
                signatureMethod: PLAINTEXT\n    placement: query\n";
    bench.request(
        "r.yml",
        "GET",
        &format!("http://127.0.0.1:{port}/avant?a=1"),
        auth,
    );

    let shown = bench.with_passphrase(&["r.yml", "-v"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received);
    assert_eq!(sent.len(), 2);
    let again = "GET /apres?a=1&oauth_consumer_key=k&";
    assert!(sent[1].starts_with(again), "{}", sent[1]);
    // Les deux adresses envoyées se montrent, signature masquée : celle de la première ne vient d'aucun en-tête reçu.
    let asked = shown.errors.lines();
    let asked: Vec<_> = asked.filter(|line| line.starts_with("> GET ")).collect();
    assert_eq!(asked.len(), 2, "{}", shown.errors);
    for (shown, sent) in asked.into_iter().zip(&sent) {
        let target = sent.split(' ').nth(1).unwrap();
        let (public, signature) = target.split_once("oauth_signature=").unwrap();
        // Signée de nouveau, sans garder la première signature.
        assert!(!signature.contains("oauth_"), "{sent}");
        let expected = format!("> GET http://127.0.0.1:{port}{public}oauth_signature=•••");
        assert_eq!(shown, expected);
    }
    shown.hides(SENTINEL);
}
