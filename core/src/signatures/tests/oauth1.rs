//! Exemples de la RFC 5849, et celui que Twitter a publié pour ses développeurs.

use super::super::oauth1::{base_string, signature};
use super::*;
use crate::model::{OAuth1, Placement, PrivateKey, PrivateKeyKind, SignatureMethod};
use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{
    KeyPair as _, RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY, RSA_PKCS1_2048_8192_SHA256,
    RSA_PKCS1_2048_8192_SHA512, UnparsedPublicKey, VerificationAlgorithm,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

fn config(consumer: [&str; 2], token: [&str; 2]) -> OAuth1 {
    let some = |text: &str| Some(text.into());
    OAuth1 {
        consumer_key: some(consumer[0]),
        consumer_secret: some(consumer[1]),
        access_token: some(token[0]),
        access_token_secret: some(token[1]),
        ..OAuth1::default()
    }
}

/// Paramètres de l'en-tête `Authorization` d'un exemple.
fn shown(parameters: &[(&str, &str)]) -> Vec<(String, String)> {
    let encoded = parameters
        .iter()
        .map(|(name, value)| (*name, encoded(value.as_bytes())));
    encoded
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

struct Example {
    method: &'static str,
    url: &'static str,
    form: Option<&'static str>,
    /// Sans `oauth_signature_method`, qui vaut toujours `HMAC-SHA1`.
    parameters: &'static [(&'static str, &'static str)],
    secrets: [&'static str; 2],
    signature: &'static str,
}

/// Sections 1.2 et 3.1. La dernière signature est celle de l'erratum 2550 : celle de la RFC ne se vérifie pas.
const EXAMPLES: [Example; 4] = [
    Example {
        method: "POST",
        url: "https://photos.example.net/initiate",
        form: None,
        parameters: &[
            ("oauth_consumer_key", "dpf43f3p2l4k3l03"),
            ("oauth_timestamp", "137131200"),
            ("oauth_nonce", "wIjqoS"),
            ("oauth_callback", "http://printer.example.com/ready"),
        ],
        secrets: ["kd94hf93k423kf44", ""],
        signature: "74KNZJeDHnMBp0EMJ9ZHt/XKycU=",
    },
    Example {
        method: "POST",
        url: "https://photos.example.net/token",
        form: None,
        parameters: &[
            ("oauth_consumer_key", "dpf43f3p2l4k3l03"),
            ("oauth_token", "hh5s93j4hdidpola"),
            ("oauth_timestamp", "137131201"),
            ("oauth_nonce", "walatlh"),
            ("oauth_verifier", "hfdp7dh39dks9884"),
        ],
        secrets: ["kd94hf93k423kf44", "hdhd0244k9j7ao03"],
        signature: "gKgrFCywp7rO0OXSjdot/IHF7IU=",
    },
    Example {
        method: "GET",
        url: "http://photos.example.net/photos?file=vacation.jpg&size=original",
        form: None,
        parameters: &[
            ("oauth_consumer_key", "dpf43f3p2l4k3l03"),
            ("oauth_token", "nnch734d00sl2jdk"),
            ("oauth_timestamp", "137131202"),
            ("oauth_nonce", "chapoH"),
        ],
        secrets: ["kd94hf93k423kf44", "pfkkdhi9sl3r4s00"],
        signature: "MdpQcU8iPSUjWoN/UDMsK2sui9I=",
    },
    Example {
        method: "POST",
        url: "HTTP://EXAMPLE.com:80/request?b5=%3D%253D&a3=a&c%40=&a2=r%20b",
        form: Some("c2&a3=2+q"),
        parameters: &[
            ("oauth_consumer_key", "9djdj82h48djs9d2"),
            ("oauth_token", "kkk9d7dh3k39sjv7"),
            ("oauth_timestamp", "137131201"),
            ("oauth_nonce", "7d8f3e4a"),
        ],
        secrets: ["j49sk3j29djd", "dh893hdasih9"],
        signature: "r6/TJjbCOr97/+UU0NsvSne7s5g=",
    },
];

/// Ces exemples n'ont pas `oauth_version`, que Bruno et nous envoyons toujours : ils entrent donc par le texte signé.
#[tokio::test]
async fn examples_of_the_rfc_give_the_same_signature() {
    for example in EXAMPLES {
        let mut sent = message(example.method, example.url, &[]);
        sent.form = example.form.map(Into::into);
        let method = [("oauth_signature_method", "HMAC-SHA1")];
        let base = base_string(&sent, &shown(&[example.parameters, &method].concat()));
        let [consumer, token] = example.secrets;

        let found = signature(&config(["", consumer], ["", token]), None, &base).await;

        assert_eq!(found.unwrap(), example.signature, "{base}");
    }
}

/// Texte signé de la section 3.4.1.1, à l'octet près.
#[test]
fn the_signed_text_is_that_of_the_rfc() {
    let url = "http://example.com/request?b5=%3D%253D&a3=a&c%40=&a2=r%20b";
    let mut sent = message("post", url, &[]);
    sent.form = Some("c2&a3=2+q".into());
    let parameters = [
        ("oauth_consumer_key", "9djdj82h48djs9d2"),
        ("oauth_token", "kkk9d7dh3k39sjv7"),
        ("oauth_signature_method", "HMAC-SHA1"),
        ("oauth_timestamp", "137131201"),
        ("oauth_nonce", "7d8f3e4a"),
        ("oauth_signature", "ignorée"),
    ];
    assert_eq!(
        base_string(&sent, &shown(&parameters)),
        "POST&http%3A%2F%2Fexample.com%2Frequest&a2%3Dr%2520b%26a3%3D2%2520q%26a3%3Da%26b5%3D%253D%25253D\
         %26c%2540%3D%26c2%3D%26oauth_consumer_key%3D9djdj82h48djs9d2%26oauth_nonce%3D7d8f3e4a\
         %26oauth_signature_method%3DHMAC-SHA1%26oauth_timestamp%3D137131201%26oauth_token%3Dkkk9d7dh3k39sjv7"
    );
}

/// <https://docs.x.com/resources/fundamentals/authentication/oauth-1-0a/creating-a-signature>
#[tokio::test]
async fn example_of_twitter_gives_the_same_header() {
    let mut config = config(
        [
            "xvz1evFS4wEEPTGEFPHBog",
            "kAcSOqF21Fu85e7zjz7ZN2U4ZRhfV3WpwPAoE3Z7kBw",
        ],
        [
            "370773112-GmHxMAgYyLbNEtIKZeRNFsMKPR9EyMZeS9weJAEb",
            "LswwdoUaIvS8ltyTt5jkRh4J50vUPVVHtR2YPi5kE",
        ],
    );
    config.nonce = Some("kYjzVBB8Y0ZFabxSWbWovY3uYSQ2pTgmZeNu2VS4cg".into());
    config.timestamp = Some("1318622958".into());
    let url = "https://api.twitter.com/1.1/statuses/update.json?include_entities=true";
    let mut sent = message("POST", url, &[("Content-Type", FORM)]);
    let form = "status=Hello%20Ladies%20%2b%20Gentlemen%2c%20a%20signed%20OAuth%20request%21";
    sent.form = Some(form.into());

    let signing = Signing::OAuth1 {
        config: Box::new(config),
        key: None,
    };
    signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
        .await
        .unwrap();

    assert_eq!(
        value(&sent, "Authorization"),
        "OAuth oauth_consumer_key=\"xvz1evFS4wEEPTGEFPHBog\", \
         oauth_nonce=\"kYjzVBB8Y0ZFabxSWbWovY3uYSQ2pTgmZeNu2VS4cg\", \
         oauth_signature=\"hCtSmYh%2BiHYCEqBWrE7C7hYmtUk%3D\", \
         oauth_signature_method=\"HMAC-SHA1\", oauth_timestamp=\"1318622958\", \
         oauth_token=\"370773112-GmHxMAgYyLbNEtIKZeRNFsMKPR9EyMZeS9weJAEb\", oauth_version=\"1.0\""
    );
    assert_eq!((&*sent.url, sent.form.as_deref()), (url, Some(form)));
}

fn pem(title: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let lines = text
        .as_bytes()
        .chunks(64)
        .map(|line| str::from_utf8(line).unwrap());
    let lines: Vec<_> = lines.collect();
    format!(
        "-----BEGIN {title}-----\n{}\n-----END {title}-----\n",
        lines.join("\n")
    )
}

/// Vérifiées par une autre bibliothèque que celle qui signe.
#[tokio::test]
async fn rsa_signatures_are_those_of_the_key() {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let pkcs8 = AsDer::<aws_lc_rs::encoding::Pkcs8V1Der>::as_der(&pair).unwrap();
    // La même clé en PKCS#1 est la fin de sa forme PKCS#8 : `OCTET STRING` de plus de 255 octets.
    let at = pkcs8
        .as_ref()
        .windows(2)
        .position(|two| two == [0x04, 0x82])
        .unwrap();
    let written = [
        pem("PRIVATE KEY", pkcs8.as_ref()),
        pem("RSA PRIVATE KEY", &pkcs8.as_ref()[at + 4..]),
        pem("PRIVATE KEY", pkcs8.as_ref()).replace('\n', "\\n"),
    ];
    let algorithms: [(_, &dyn VerificationAlgorithm); 3] = [
        (
            SignatureMethod::RsaSha1,
            &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
        ),
        (SignatureMethod::RsaSha256, &RSA_PKCS1_2048_8192_SHA256),
        (SignatureMethod::RsaSha512, &RSA_PKCS1_2048_8192_SHA512),
    ];
    for ((method, algorithm), key) in algorithms.into_iter().zip(written) {
        let config = OAuth1 {
            signature_method: Some(method),
            private_key: Some(PrivateKey {
                kind: Some(PrivateKeyKind::Text),
                value: key.into(),
            }),
            ..OAuth1::default()
        };

        let signed = signature(&config, None, "texte").await.unwrap();

        let key = UnparsedPublicKey::new(algorithm, pair.public_key().as_ref());
        let signed = STANDARD.decode(signed).unwrap();
        key.verify(b"texte", &signed).unwrap();
        assert!(key.verify(b"autre", &signed).is_err());
    }
}

#[tokio::test]
async fn an_unusable_private_key_is_refused_without_quoting_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cle.pem");
    std::fs::write(&file, "x".repeat(70 * 1024)).unwrap();
    let file = crate::request::FileRef {
        path: file,
        size: 70 * 1024,
    };
    let absent = crate::request::FileRef {
        path: folder.path().join("absente.pem"),
        size: 1,
    };
    let certificate = pem("CERTIFICATE", b"s3cr3t");
    let garbage = pem("PRIVATE KEY", b"s3cr3t");
    let locked = pem("ENCRYPTED PRIVATE KEY", b"s3cr3t");
    let files = [(Some(&file), "x"), (Some(&absent), "x")];
    let texts = [&*certificate, &garbage, &locked, "s3cr3t"].map(|text| (None, text));
    for (file, text) in files.into_iter().chain(texts) {
        let config = OAuth1 {
            signature_method: Some(SignatureMethod::RsaSha256),
            private_key: Some(PrivateKey {
                kind: None,
                value: text.into(),
            }),
            ..OAuth1::default()
        };
        let error = signature(&config, file, "texte").await.unwrap_err();
        assert_eq!(error.to_string(), "signatures.key");
    }
}

/// PLAINTEXT sans aucun secret signe « & » : le masquer ôterait tout `%26` de ce que montre la réponse. Un seul secret suffit
/// à cacher la signature entière.
#[tokio::test]
async fn a_signature_made_of_no_secret_is_not_hidden() {
    for placement in [Placement::Header, Placement::Query, Placement::Body] {
        for (consumer, token, expected) in [
            ("", "", &[][..]),
            ("s", "", &["s%26", "s&"]),
            ("", "t", &["%26t", "&t"]),
        ] {
            let mut config = config(["k", consumer], ["", token]);
            config.signature_method = Some(SignatureMethod::Plaintext);
            config.placement = Some(placement);
            let signing = Signing::OAuth1 {
                config: Box::new(config),
                key: None,
            };
            let mut sent = message("POST", "http://h/x", &[("Content-Type", FORM)]);
            sent.form = Some("".into());

            signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
                .await
                .unwrap();

            let mut hidden = exposed(&sent);
            // L'en-tête entier l'est toujours : il porte aussi le jeton.
            hidden.retain(|text| !text.starts_with("OAuth "));
            assert_eq!(hidden, expected, "{placement:?}");
        }
    }
}

/// Une redirection peut rendre l'adresse signée : ses paramètres sont remplacés, pas ajoutés.
#[tokio::test]
async fn a_second_signature_replaces_the_first() {
    for placement in [Placement::Query, Placement::Body] {
        let mut config = config(["k", "s"], ["", ""]);
        config.placement = Some(placement);
        let signing = Signing::OAuth1 {
            config: Box::new(config),
            key: None,
        };
        let mut sent = message("POST", "http://h/x?a=1", &[("Content-Type", FORM)]);
        sent.form = Some("b=2".into());
        signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
            .await
            .unwrap();
        let once = (sent.url.clone(), sent.form.clone());

        signed(&signing, &mut sent, b"", &at("20150830T123600Z"))
            .await
            .unwrap();

        assert_eq!((sent.url.clone(), sent.form.clone()), once);
        let (url, form) = (once.0, once.1.unwrap());
        let is_in_url = placement == Placement::Query;
        assert_eq!(
            url.matches("oauth_signature=").count(),
            usize::from(is_in_url)
        );
        assert_eq!(
            form.matches("oauth_signature=").count(),
            usize::from(!is_in_url)
        );
        assert!(url.starts_with("http://h/x?a=1") && form.starts_with("b=2"));
        assert!(
            sent.headers
                .iter()
                .all(|header| !header.is("Authorization"))
        );
    }
}
