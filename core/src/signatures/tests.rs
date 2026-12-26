//! Vecteurs publiés par AWS, Akamai et la RFC 5849. Ce que Bruno envoie est comparé dans `run::tests::signed`, et des serveurs
//! qui vérifient eux-mêmes ce qu'ils reçoivent sont dans `net::tests::signatures`.

mod aws;
mod edge_grid;
mod oauth1;
mod profile;

use super::*;
use crate::request::signing::FORM;
use crate::vars::Origin;
use serde_json::Value;
use std::path::Path;
use time::{Date, Month, Time};

fn fixture(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/signatures");
    serde_json::from_str(&std::fs::read_to_string(folder.join(name)).unwrap()).unwrap()
}

/// `20150830T123600Z`
pub(crate) fn at(date: &str) -> Moment {
    let part = |from: usize, to: usize| date[from..to].parse::<u16>().unwrap();
    let small = |from, to| u8::try_from(part(from, to)).unwrap();
    let month = Month::try_from(small(4, 6)).unwrap();
    let day = Date::from_calendar_date(part(0, 4).into(), month, small(6, 8)).unwrap();
    let time = Time::from_hms(small(9, 11), small(11, 13), small(13, 15)).unwrap();
    Moment {
        time: day.with_time(time).assume_utc(),
        random: [0xab; 16],
    }
}

fn message<'a>(method: &'a str, url: &str, headers: &[(&str, &str)]) -> Message<'a> {
    let written = |(name, value): &(&str, &str)| {
        Header::automatic(
            name,
            (*value).to_owned(),
            HeaderOrigin::Written(Origin::Request),
        )
    };
    Message {
        method,
        url: url.to_owned(),
        headers: headers.iter().map(written).collect(),
        form: None,
        secrets: Vec::new(),
    }
}

/// Signe en lisant le corps comme `net` le ferait.
pub(crate) async fn signed(
    signing: &Signing,
    message: &mut Message<'_>,
    body: &[u8],
    moment: &Moment,
) -> Result<()> {
    let wanted = hashed(signing, message, body.is_empty());
    let digest = wanted.map(|(algorithm, max)| {
        let len = body.len().min(usize::try_from(max).unwrap_or(usize::MAX));
        aws_lc_rs::digest::digest(algorithm, &body[..len])
    });
    sign(signing, message, digest, moment).await
}

pub(crate) fn value<'a>(message: &'a Message, name: &str) -> &'a str {
    let mut found = message.headers.iter().filter(|header| header.is(name));
    let header = found.next().unwrap_or_else(|| panic!("sans {name}"));
    assert!(found.next().is_none(), "{name} en double");
    &header.value
}

fn exposed(message: &Message) -> Vec<String> {
    let secrets = message.secrets.iter();
    secrets.map(|secret| secret.expose().to_owned()).collect()
}

#[tokio::test]
async fn wsse_hides_the_digest_and_puts_the_password_nowhere() {
    let config = crate::model::Credentials {
        username: Some("ada".into()),
        password: Some("mot de passe".into()),
    };
    let mut sent = message("GET", "http://h/", &[]);

    signed(
        &Signing::Wsse(config),
        &mut sent,
        b"",
        &at("20260102T030405Z"),
    )
    .await
    .unwrap();

    let header = value(&sent, "X-WSSE");
    // Calculé à part : sha1sum, puis base64 du texte hexadécimal.
    assert_eq!(
        header,
        "UsernameToken Username=\"ada\", PasswordDigest=\"YTlkMWJlNmVkYWYwMjdiYjQzODZkODhjOTJkYWUzZGMyNzY4YTJmMw==\", \
         Nonce=\"abababababababababababababababab\", Created=\"2026-01-02T03:04:05.000Z\""
    );
    let secrets = exposed(&sent);
    assert!(
        secrets.contains(&header.to_owned())
            && secrets
                .contains(&"YTlkMWJlNmVkYWYwMjdiYjQzODZkODhjOTJkYWUzZGMyNzY4YTJmMw==".to_owned())
    );
    assert!(sent.headers.iter().all(|header| header.sensitive));
}

#[test]
fn each_moment_has_its_own_nonce() {
    let nonces = [Moment::now(), Moment::now()].map(|moment| moment.unwrap().random);
    assert_ne!(nonces[0], nonces[1]);
}
