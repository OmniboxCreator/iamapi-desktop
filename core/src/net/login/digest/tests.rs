//! Exemples de la RFC 7616, puis valeurs calculées à part (`hashlib` de Python).

use super::super::challenge::offers;
use super::*;
use http::{HeaderMap, HeaderValue};

const GET: Asked<'static> = Asked {
    method: "GET",
    target: "/dir/index.html",
    body: &Body::Empty,
};

fn challenge(written: &[&[u8]]) -> Option<Challenge> {
    let mut headers = HeaderMap::new();
    for value in written {
        let value = HeaderValue::from_bytes(value).unwrap();
        headers.append("www-authenticate", value);
    }
    Challenge::strongest(&offers(&headers, "www-authenticate")).unwrap()
}

/// Réponse à ce défi, avec ce nonce de client.
async fn answered(
    written: &[&[u8]],
    client_nonce: &str,
    (user, password): (&str, &str),
    asked: Asked<'_>,
) -> (Vec<u8>, String) {
    let mut challenge = challenge(written).unwrap();
    challenge.client_nonce = client_nonce.to_owned();
    let account = (user, &Secret::new(password));
    challenge.answer(account, asked).await.unwrap()
}

/// Section 3.9.1.
#[tokio::test]
async fn md5_and_sha_256_are_those_of_the_rfc() {
    let common = "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm=ALGO, \
                  nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
                  opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\"";
    for (algorithm, expected) in [
        ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
        (
            "SHA-256",
            "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1",
        ),
    ] {
        let written = common.replace("ALGO", algorithm);
        let client = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        let account = ("Mufasa", "Circle of Life");

        let (header, proof) = answered(&[written.as_bytes()], client, account, GET).await;

        assert_eq!(proof, expected);
        assert_eq!(
            String::from_utf8(header).unwrap(),
            format!(
                "Digest username=\"Mufasa\", realm=\"http-auth@example.org\", \
                 nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", uri=\"/dir/index.html\", \
                 response=\"{expected}\", algorithm={algorithm}, qop=auth, nc=00000001, cnonce=\"{client}\", \
                 opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
            )
        );
    }
}

/// Section 3.9.2, corrigée par l'erratum 4897 : la RFC y tronque SHA-512 au lieu d'employer SHA-512/256.
#[tokio::test]
async fn sha_512_256_hides_the_name_or_encodes_it() {
    let written = "Digest realm=\"api@example.org\", qop=\"auth\", algorithm=SHA-512-256, \
                   nonce=\"5TsQWLVdgBdmrQ0XsxbDODV+57QdFR34I9HAbC/RVvkK\", \
                   opaque=\"HRPCssKJSGjCrkzDg8OhwpzCiGPChXYjwrI2QmXDnsOS\", charset=UTF-8";
    let hashed = "username=\"793263caabb707a56211940d90411ea4a575adeccb7e360aeb624ed06ece9b0b\", userhash=true, ";
    let encoded = "username*=UTF-8''J%C3%A4s%C3%B8n%20Doe, ";
    let asked = Asked {
        target: "/doe.json",
        ..GET
    };
    for (written, expected) in [
        (format!("{written}, userhash=true"), hashed),
        (format!("{written}, userhash=false"), encoded),
    ] {
        let client = "NTg6RKcb9boFIAS3KrFK9BGeh+iDa/sm6jUMp2wds69v";
        let account = ("Jäsøn Doe", "Secret, or not?");

        let (header, proof) = answered(&[written.as_bytes()], client, account, asked).await;

        let header = String::from_utf8(header).unwrap();
        assert!(header[7..].starts_with(expected), "{header}");
        assert_eq!(
            proof,
            "3798d4131c277846293534c3edc11bd8a5e4cdcbff78b05db9d95eeb1cec68a5"
        );
    }
}

/// `realm` en ISO-8859-1, guillemets et barres dans les noms, session, corps couvert, compteur ; puis l'ancienne forme, sans `qop`.
#[tokio::test]
async fn hostile_texts_and_every_form_are_hashed_as_written() {
    let body = Body::Bytes(b"corps".to_vec());
    let asked = Asked {
        method: "POST",
        target: "/a?b=1",
        body: &body,
    };
    let account = ("an\"dr\\é", &Secret::new("é€"));
    let realm = b"Digest realm=\"r\xe9serv\xe9 \\\"a\\\"\\\\b\", nonce=n0";
    let echoed = b"Digest username=\"an\\\"dr\\\\\xc3\xa9\", realm=\"r\xe9serv\xe9 \\\"a\\\"\\\\b\", nonce=\"n0\", uri=\"/a?b=1\"";

    let session = [&realm[..], b", algorithm=sha-256-SESS, qop=\"auth-int\""].concat();
    let mut session = challenge(&[&session]).unwrap();
    session.client_nonce = "c0".to_owned();
    session.answer(account, asked).await.unwrap();
    let (header, proof) = session.answer(account, asked).await.unwrap();
    assert_eq!(
        proof,
        "00407bf6e87d81372a06e12e65e4d041d527176f3e1f5f6e31cf600151b83b1d"
    );
    assert!(header.starts_with(echoed));
    let end = b"algorithm=SHA-256-sess, qop=auth-int, nc=00000002, cnonce=\"c0\"";
    assert!(
        header.ends_with(end),
        "{}",
        String::from_utf8_lossy(&header)
    );

    let mut old = challenge(&[realm]).unwrap();
    let (header, proof) = old.answer(account, asked).await.unwrap();
    assert_eq!(proof, "9013a2d1190cfcdc9cabe112c156f6f8");
    assert!(header.starts_with(echoed) && header.ends_with(b"\", algorithm=MD5"));
}

#[test]
fn the_strongest_known_challenge_is_taken() {
    let digest = |rest: &str| format!("Digest realm=r, nonce=n, {rest}").into_bytes();
    let [md5, sha, best, unknown] = [
        "qop=auth",
        "algorithm=SHA-256, qop=auth",
        "algorithm=SHA-512-256-sess, qop=auth",
        "algorithm=SHA-1, qop=auth",
    ]
    .map(digest);
    let taken = |written: &[&[u8]]| challenge(written).map(|one| one.algorithm);
    assert_eq!(taken(&[&md5, &best, &sha]), Some(Algorithm::Sha512_256));
    assert_eq!(taken(&[&sha, &unknown, &md5]), Some(Algorithm::Sha256));
    assert_eq!(
        taken(&[
            b"NTLM, Basic realm=x",
            &unknown,
            b"Digest nonce=n",
            b"Digest realm=r"
        ]),
        None
    );
    assert_eq!(taken(&[&digest("qop=\"auth-conf\"")]), None);
    // Tout ce que le serveur donne à répéter est borné.
    let long = digest(&format!("opaque=\"{}\"", "o".repeat(MAX_ECHO)));
    assert_eq!(taken(&[&long]), None);
    // À force égale, le premier : le serveur les range par préférence.
    let first = challenge(&[b"Digest realm=un, nonce=n, Digest realm=deux, nonce=n"]);
    assert_eq!(first.unwrap().realm, b"un");
}
