//! Profils AWS, dans des fichiers écrits par l'essai.

use super::super::profile::keys;
use super::*;
use crate::model::AwsV4;
use crate::request::{AllowedProfile, AwsFiles};
use tempfile::TempDir;

fn files(credentials: Option<&str>, config: Option<&str>) -> (TempDir, AwsFiles) {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, text: Option<&str>| {
        let path = folder.path().join(name);
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
        }
        path
    };
    let files = AwsFiles {
        credentials: file("comptes", credentials),
        config: file("reglages", config),
    };
    (folder, files)
}

const CREDENTIALS: &str = "\u{feff}# comptes\r\n[default]\r\naws_access_key_id = ID0\r\naws_secret_access_key=S0\r\n\
    [ atelier ]\r\naws_access_key_id=ID1\r\naws_secret_access_key = s#1/=+ # commentaire\r\n\
    aws_session_token = J1\r\n; fin\r\n[vide]\r\n[partiel]\r\naws_access_key_id = ID3\r\n";
/// `default` y a aussi des clés : celles de l'autre fichier l'emportent.
const CONFIG: &str = "[default]\nregion = eu-west-3\naws_access_key_id = PERDU\naws_secret_access_key = PERDU\n[profile recette]\naws_access_key_id = ID2\n\
    aws_secret_access_key = S2\ns3 =\n  aws_session_token = piege\n[profile \"deux mots\"]\n\
    aws_access_key_id = ID4\naws_secret_access_key = S4\n[profile role]\nrole_arn = arn:x\n\
    source_profile = default\naws_access_key_id = ID5\naws_secret_access_key = S5\n\
    [profile sso]\nsso_session = x\n[profile partiel]\naws_secret_access_key = S3\n[atelier]\nrole_arn = arn:x\n";

#[tokio::test]
async fn keys_are_read_as_the_tools_of_aws_read_them() {
    let (_folder, files) = files(Some(CREDENTIALS), Some(CONFIG));
    for (name, id, secret, token) in [
        ("default", "ID0", "S0", None),
        ("atelier", "ID1", "s#1/=+", Some("J1")),
        ("recette", "ID2", "S2", None),
        ("partiel", "ID3", "S3", None),
        ("deux mots", "ID4", "S4", None),
    ] {
        let keys = keys(&files, name).await.unwrap();
        assert_eq!((&*keys.id, keys.secret.expose()), (id, secret), "{name}");
        assert_eq!(
            keys.token.as_ref().map(|token| token.expose()),
            token,
            "{name}"
        );
    }
}

/// Rien ne les connaissait avant l'envoi : c'est la signature qui les donne à masquer.
#[tokio::test]
async fn keys_of_a_profile_replace_those_of_the_request_and_are_hidden() {
    let (_folder, files) = files(Some(CREDENTIALS), None);
    let config = AwsV4 {
        access_key_id: Some("AUTRE".into()),
        secret_access_key: Some("AUTRE".into()),
        session_token: Some("AUTRE".into()),
        service: Some("sqs".into()),
        profile_name: Some(" atelier ".into()),
        ..Default::default()
    };
    let signing = Signing::AwsV4 {
        config: Box::new(config),
        files,
        allowed: vec![allowed("atelier", "http://h:80")],
        is_host_secret: false,
    };
    let mut sent = message("GET", "http://h/", &[("Host", "h")]);

    signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
        .await
        .unwrap();

    let header = value(&sent, "Authorization");
    assert!(header.contains("Credential=ID1/20150830/us-east-1/sqs/aws4_request,"));
    assert_eq!(value(&sent, "X-Amz-Security-Token"), "J1");
    assert_eq!(exposed(&sent)[..2], ["s#1/=+", "J1"]);
}

fn allowed(name: &str, host: &str) -> AllowedProfile {
    AllowedProfile {
        name: name.into(),
        host: host.into(),
    }
}

/// D-SEC-07 : une collection ne choisit pas seule de signer avec un compte du poste. L'accord vaut pour ce profil, pour le
/// serveur joint, et pour celui que nomme `Host` : il en faut deux s'ils diffèrent. Refusé, aucun fichier n'est lu : ceux-ci
/// n'existent pas, et ce n'est pas ce que dit l'erreur.
#[tokio::test]
async fn a_profile_signs_only_for_the_servers_the_user_accepted() {
    let (_folder, files) = files(None, None);
    let refused = |host: &str| format!("signatures.aws_unconfirmed host={host} name=atelier");
    let read = "signatures.aws_profile name=atelier".to_owned();
    let relay = "https://Relais.test/x";
    let iam = "IAM.amazonaws.com";
    let both = ["https://relais.test:443", "https://IAM.amazonaws.com"];
    let other = ["https://relais.test:80", "relais.test:443"];
    let clear = "http://relais.test/";
    let local = "http://[::1]:9/";
    let (accented, shown) = ("https://bücher.test/", "https://xn--bcher-kva.test:443");
    for (url, host, accepted, expected) in [
        (relay, "relais.test", &[][..], refused(both[0])),
        (relay, "relais.test", &both[..1], read.clone()),
        // Autre port, donc autre serveur ; puis `http`, où tout se lit en route.
        (relay, "relais.test", &other, refused(both[0])),
        (
            clear,
            "relais.test",
            &both,
            refused("http://relais.test:80"),
        ),
        // La signature vaudrait chez AWS : accepter le relais n'y suffit pas.
        (
            relay,
            iam,
            &both[..1],
            refused("https://iam.amazonaws.com:443"),
        ),
        (relay, iam, &both[1..], refused(both[0])),
        (relay, iam, &both, read.clone()),
        (local, "[::1]:9", &[local], read.clone()),
        // Un nom d'une autre écriture se montre tel qu'il sera joint.
        (accented, "bücher.test", &[], refused(shown)),
        (relay, "a b", &both, "net.header_value name=Host".to_owned()),
    ] {
        let allowed = accepted.iter().map(|host| allowed("atelier", host));
        let allowed = allowed.collect();
        let signing = Signing::AwsV4 {
            config: Box::new(AwsV4 {
                service: Some("iam".into()),
                profile_name: Some(" atelier ".into()),
                ..Default::default()
            }),
            files: files.clone(),
            allowed,
            is_host_secret: false,
        };
        let mut sent = message("GET", url, &[("Host", host)]);

        let error = signed(&signing, &mut sent, b"", &at("20150830T123600Z")).await;

        let error = error.unwrap_err();
        assert_eq!(error.to_string(), expected, "{url} {host} {accepted:?}");
        assert!(sent.headers.len() == 1 && sent.secrets.is_empty());
    }
}

/// Chaque profil a son accord, et deux en-têtes `Host` en demandent chacun un.
#[tokio::test]
async fn an_agreement_is_neither_for_another_profile_nor_hidden_by_a_second_host() {
    let (_folder, files) = files(None, None);
    let mut sent = message("GET", "http://h/", &[("Host", "h"), ("host", "iam.test")]);
    for (name, expected) in [
        ("Atelier", "http://h:80"),
        ("atelier", "http://iam.test:80"),
    ] {
        let signing = Signing::AwsV4 {
            config: Box::new(AwsV4 {
                profile_name: Some("atelier".into()),
                ..Default::default()
            }),
            files: files.clone(),
            allowed: vec![allowed(name, "http://h")],
            is_host_secret: false,
        };
        let error = signed(&signing, &mut sent, b"", &at("20150830T123600Z")).await;
        assert_eq!(error.unwrap_err().params["host"], expected);
    }
}

#[tokio::test]
async fn a_profile_without_keys_never_falls_back_on_others() {
    let (_folder, both) = files(Some(CREDENTIALS), Some(CONFIG));
    let (_empty, none) = files(None, None);
    for (files, name, expected) in [
        (&both, "vide", "signatures.aws_keys name=vide"),
        (&both, "role", "signatures.aws_keys name=role"),
        (&both, "sso", "signatures.aws_keys name=sso"),
        (&both, "Atelier", "signatures.aws_profile name=Atelier"),
        (&none, "default", "signatures.aws_profile name=default"),
    ] {
        let error = keys(files, name).await.err().unwrap();
        assert_eq!(error.to_string(), expected);
    }
}

#[tokio::test]
async fn an_unreadable_file_is_named_and_not_taken_for_an_absent_one() {
    let (_folder, mut files) = files(Some(CREDENTIALS), None);
    std::fs::write(&files.config, [0xff, 0xfe]).unwrap();
    let error = keys(&files, "default").await.err().unwrap();
    assert_eq!(error.code, Code::SignaturesAwsFile);
    assert_eq!(error.params["path"], files.config.display().to_string());

    files.config = files.config.with_file_name("gros");
    std::fs::write(&files.config, vec![b'#'; 1024 * 1024 + 1]).unwrap();
    let error = keys(&files, "default").await.err().unwrap();
    assert_eq!(error.code, Code::SignaturesAwsFile);
}
