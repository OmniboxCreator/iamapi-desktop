//! Suite officielle d'AWS (`fixtures/signatures/aws.json` dit d'où elle vient), et ce qu'elle ne couvre pas.

use super::super::aws::canonical;
use super::*;
use crate::model::AwsV4;
use crate::request::AwsFiles;
use crate::request::signing::aws_scope;

/// Aucun essai ne lit les vrais profils de ce poste.
fn nowhere() -> AwsFiles {
    AwsFiles {
        credentials: "absent".into(),
        config: "absent".into(),
    }
}

fn config(id: &str, secret: &str, service: &str, region: &str) -> AwsV4 {
    AwsV4 {
        access_key_id: Some(id.into()),
        secret_access_key: Some(secret.into()),
        service: Some(service.into()),
        region: Some(region.into()),
        ..AwsV4::default()
    }
}

fn signing(config: AwsV4) -> Signing {
    Signing::AwsV4 {
        config: Box::new(config),
        files: nowhere(),
        allowed: Vec::new(),
        is_host_secret: false,
    }
}

/// Requête de la suite : ligne, en-têtes parfois écrits sur plusieurs lignes, corps.
fn parse(raw: &str) -> (String, String, Vec<(String, String)>, String) {
    let (head, body) = raw.split_once("\n\n").unwrap_or((raw.trim_end(), ""));
    let head = head.replace("\n ", " ");
    let mut lines = head.lines();
    let line = lines.next().unwrap().strip_suffix(" HTTP/1.1").unwrap();
    let (method, target) = line.split_once(' ').unwrap();
    let headers = lines.map(|line| line.split_once(':').unwrap());
    let headers = headers.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let url = format!("https://example.amazonaws.com{target}");
    (method.to_owned(), url, headers.collect(), body.to_owned())
}

#[tokio::test]
async fn official_vectors_give_the_same_signature() {
    let suite = fixture("aws.json");
    let text = |name: &str| suite[name].as_str().unwrap();
    let (mut normalized, mut raw) = (0, 0);
    for case in suite["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let (method, url, mut headers, body) = parse(case["request"].as_str().unwrap());
        let mut config = config(
            text("accessKeyId"),
            text("secretAccessKey"),
            text("service"),
            text("region"),
        );
        config.session_token = case["token"].as_str().map(Into::into);
        let hash = hex(aws_lc_rs::digest::digest(&SHA256, body.as_bytes()).as_ref());
        if case["signsBody"] == true {
            headers.push(("X-Amz-Content-Sha256".into(), hash.clone()));
        }
        let headers: Vec<_> = headers.iter().map(|(n, v)| (&**n, &**v)).collect();
        let mut sent = message(&method, &url, &headers);

        signed(
            &signing(config),
            &mut sent,
            body.as_bytes(),
            &at(text("date")),
        )
        .await
        .unwrap();

        // Sans réduction du chemin : la règle de S3. La suite la signe sous un autre nom de service.
        let is_raw = case["normalize"] == false;
        sent.headers
            .retain(|header| !header.is("Authorization") || !is_raw);
        let (canonical, _) = canonical(&sent, is_raw, &hash);
        assert_eq!(canonical, case["canonical"].as_str().unwrap(), "{name}");
        if is_raw {
            raw += 1;
            continue;
        }
        normalized += 1;
        let signature = case["signature"].as_str().unwrap();
        let end = format!(", Signature={signature}");
        assert!(value(&sent, "Authorization").ends_with(&end), "{name}");
        assert!(exposed(&sent).contains(&signature.to_owned()), "{name}");
    }
    assert_eq!((normalized, raw), (31, 7));
}

#[test]
fn service_and_region_come_from_the_host_when_absent() {
    let none = AwsV4::default();
    for (host, service, region) in [
        ("file.eu-west-3.amazonaws.com", "file", "eu-west-3"),
        (
            "abc.execute-api.eu-west-3.amazonaws.com",
            "execute-api",
            "eu-west-3",
        ),
        ("IAM.amazonaws.com", "iam", "us-east-1"),
        ("s3.amazonaws.com:443", "s3", "us-east-1"),
        ("seau.s3.amazonaws.com", "s3", "us-east-1"),
        ("un.seau.s3.eu-west-1.amazonaws.com", "s3", "eu-west-1"),
        ("seau.s3-eu-west-1.amazonaws.com", "s3", "eu-west-1"),
        ("s3.dualstack.eu-west-1.amazonaws.com", "s3", "eu-west-1"),
        ("s3.cn-north-1.amazonaws.com.cn", "s3", "cn-north-1"),
        ("d.eu-west-3.es.amazonaws.com", "es", "eu-west-3"),
        ("d.eu-west-3.aoss.amazonaws.com", "aoss", "eu-west-3"),
        ("email.eu-west-3.amazonaws.com", "ses", "eu-west-3"),
    ] {
        let scope = aws_scope(&none, host).unwrap();
        assert_eq!(scope, (service.into(), region.into()), "{host}");
    }
    for host in [
        "exemple.test",
        "amazonaws.com",
        "127.0.0.1:80",
        "s3.amazonaws.com.exemple.test",
    ] {
        let error = aws_scope(&none, host).unwrap_err();
        assert_eq!(error.code, Code::SignaturesAwsService, "{host}");
    }
    // Ce qui est écrit l'emporte, et suffit.
    let written = config("i", "s", " lambda ", " eu-west-9 ");
    for host in ["exemple.test", "seau.s3.eu-west-1.amazonaws.com"] {
        let scope = aws_scope(&written, host).unwrap();
        assert_eq!(scope, ("lambda".into(), "eu-west-9".into()));
    }
}

/// Hôtes de S3 dont le nom de service porte un suffixe.
#[test]
fn every_kind_of_s3_host_is_signed_under_the_right_name() {
    for (host, service, region) in [
        // Points d'accès, S3 Control et FIPS signent pour `s3`, comme dans Bruno.
        (
            "a.s3-accesspoint.eu-west-3.amazonaws.com",
            "s3",
            "eu-west-3",
        ),
        ("c.s3-control.eu-west-3.amazonaws.com", "s3", "eu-west-3"),
        ("seau.s3-fips.us-east-1.amazonaws.com", "s3", "us-east-1"),
        (
            "s3-fips.dualstack.us-gov-west-1.amazonaws.com",
            "s3",
            "us-gov-west-1",
        ),
        // Ceux-ci ont leur propre nom dans les SDK d'AWS ; Bruno signe à tort les deux premiers pour `s3`.
        (
            "a.o.s3-outposts.eu-west-3.amazonaws.com",
            "s3-outposts",
            "eu-west-3",
        ),
        (
            "a.s3-object-lambda-fips.us-east-1.amazonaws.com",
            "s3-object-lambda",
            "us-east-1",
        ),
        (
            "s.s3express-usw2-az1.us-west-2.amazonaws.com",
            "s3express",
            "us-west-2",
        ),
    ] {
        let scope = aws_scope(&AwsV4::default(), host).unwrap();
        assert_eq!(scope, (service.into(), region.into()), "{host}");
    }
}

/// Un intermédiaire peut changer ces en-têtes, et `net` ajoute les cookies du bocal à chaque étape.
#[tokio::test]
async fn headers_that_change_on_the_way_are_not_signed() {
    let names = ["User-Agent", "accept-encoding", "TE", "Range", "Expect"];
    let headers: Vec<_> = names.map(|name| (name, "x")).into();
    let mut sent = message("GET", "http://h/", &headers);
    let jar = Header::automatic("Cookie", "s=1".into(), HeaderOrigin::Automatic);
    let length = Header::automatic("Content-Length", "0".into(), HeaderOrigin::Body);
    let host = Header::automatic("Host", "h".into(), HeaderOrigin::Automatic);
    sent.headers.extend([jar, length, host]);

    let signing = signing(config("i", "s", "sqs", "r"));
    signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
        .await
        .unwrap();

    let header = value(&sent, "Authorization");
    assert!(
        header.contains("SignedHeaders=host;x-amz-date,"),
        "{header}"
    );
}

/// Ce que l'utilisateur écrit l'emporte : la portée prend le jour de sa date, et un seul jeton part, le sien.
#[tokio::test]
async fn a_written_date_and_token_are_the_ones_signed() {
    let mut config = config("i", "s", "sqs", "r");
    config.session_token = Some("du champ".into());
    let written = [
        ("Host", "h"),
        ("X-Amz-Date", "20150830T123600Z"),
        ("x-amz-security-token", "de l'en-tête"),
    ];
    let mut sent = message("GET", "http://h/", &written);

    signed(&signing(config), &mut sent, b"", &at("20300102T000000Z"))
        .await
        .unwrap();

    let header = value(&sent, "Authorization");
    let expected = "Credential=i/20150830/r/sqs/aws4_request, SignedHeaders=host;x-amz-date;x-amz-security-token,";
    assert!(header.contains(expected), "{header}");
    assert_eq!(value(&sent, "X-Amz-Date"), "20150830T123600Z");
    assert_eq!(value(&sent, "X-Amz-Security-Token"), "de l'en-tête");
}

/// S3 ne lit que la première valeur d'un nom répété, dans l'ordre de l'adresse ; les autres services les lisent toutes. Mêmes
/// textes qu'aws4, exécuté, dont les essais envoient la dernière de ces adresses au vrai S3.
#[test]
fn a_repeated_parameter_is_signed_once_only_for_s3() {
    for (query, s3, other) in [
        ("a=2&a=1", "a=2", "a=1&a=2"),
        ("b=1&a=3&a=1&a=2", "a=3&b=1", "a=1&a=2&a=3&b=1"),
        ("a=1&%61=0", "a=1", "a=0&a=1"),
        ("a&A=1&a=1", "A=1&a=", "A=1&a=&a=1"),
        ("a=b&a=B&a=b&a=c", "a=b", "a=B&a=b&a=b&a=c"),
    ] {
        let sent = message("GET", &format!("https://h/x?{query}"), &[]);
        for (is_s3, expected) in [(true, s3), (false, other)] {
            let (canonical, _) = canonical(&sent, is_s3, "");
            assert_eq!(canonical.lines().nth(2), Some(expected), "{query}");
        }
    }
}

/// S3 lit un « + » du chemin comme une espace. Mêmes chemins qu'aws4, la bibliothèque de Bruno 4.4.0, exécutée.
#[test]
fn a_plus_in_the_path_is_a_space_only_for_s3() {
    let sent = message("GET", "https://h/seau/a+b%2Bc", &[]);
    for (is_s3, expected) in [(true, "/seau/a%20b%2Bc"), (false, "/seau/a%2Bb%252Bc")] {
        let (canonical, _) = canonical(&sent, is_s3, "");
        assert_eq!(canonical.lines().nth(1), Some(expected));
    }
}
