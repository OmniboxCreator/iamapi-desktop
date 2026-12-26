//! Cas de la bibliothèque officielle d'Akamai (`fixtures/signatures/edgegrid.json` dit d'où ils viennent).

use super::*;
use crate::model::EdgeGrid;

fn signing(suite: &Value) -> EdgeGrid {
    let text = |name: &str| Some(suite[name].as_str().unwrap().into());
    let names = suite["headers_to_sign"].as_array().unwrap();
    let names: Vec<_> = names.iter().map(|name| name.as_str().unwrap()).collect();
    EdgeGrid {
        access_token: text("access_token"),
        client_token: text("client_token"),
        client_secret: text("client_secret"),
        nonce: text("nonce"),
        timestamp: text("timestamp"),
        base_url: None,
        headers_to_sign: Some(names.join(", ").into()),
        max_body_size: Some(suite["max_body"].as_u64().unwrap().try_into().unwrap()),
    }
}

#[tokio::test]
async fn official_cases_give_the_same_header() {
    let suite = fixture("edgegrid.json");
    let base = suite["base_url"].as_str().unwrap().trim_end_matches('/');
    let cases = suite["cases"].as_array().unwrap();
    for case in cases {
        let text = |name: &str| case[name].as_str().unwrap();
        let headers = case["headers"].as_object().unwrap().iter();
        let headers: Vec<_> = headers.map(|(n, v)| (&**n, v.as_str().unwrap())).collect();
        let expected = text("authorization");
        let direct = (format!("{base}{}", text("path")), None);
        // Même signature si la requête passe par un autre hôte, celui d'Akamai étant donné à part.
        let through = (format!("http://relais.test:81{}", text("path")), Some(base));
        for (url, base) in [direct, through] {
            let mut config = signing(&suite);
            config.base_url = base.map(Into::into);
            let mut sent = message(text("method"), &url, &headers);

            signed(
                &Signing::EdgeGrid(Box::new(config)),
                &mut sent,
                text("data").as_bytes(),
                &at("20150830T123600Z"),
            )
            .await
            .unwrap();

            assert_eq!(value(&sent, "Authorization"), expected, "{}", text("name"));
            let signature = expected.split_once("signature=").unwrap().1;
            let secrets = exposed(&sent);
            assert!(secrets.contains(&signature.to_owned()) && secrets.contains(&expected.into()));
        }
    }
    assert_eq!(cases.len(), 14);
}

/// Ce que Bruno et la bibliothèque d'Akamai tirent eux-mêmes.
#[tokio::test]
async fn time_and_nonce_are_drawn_when_absent() {
    let mut config = signing(&fixture("edgegrid.json"));
    (config.nonce, config.timestamp) = (None, Some(" ".into()));
    let mut sent = message("GET", "https://h/", &[]);

    let signing = Signing::EdgeGrid(Box::new(config));
    signed(&signing, &mut sent, b"", &at("20260102T030405Z"))
        .await
        .unwrap();

    let header = value(&sent, "Authorization");
    let drawn = "timestamp=20260102T03:04:05+0000;nonce=abababab-abab-4bab-abab-abababababab;";
    assert!(header.contains(drawn), "{header}");
}

/// Zéro ou rien : les 128 Kio de la norme.
#[test]
fn the_signed_part_of_the_body_has_a_default_length() {
    for (written, expected) in [(None, 131_072), (Some(0), 131_072), (Some(5), 5)] {
        let config = EdgeGrid {
            max_body_size: written,
            ..EdgeGrid::default()
        };
        assert_eq!(super::super::edge_grid::max_body(&config), expected);
    }
}

#[tokio::test]
async fn unusable_base_address_is_refused() {
    for base in ["http://", "a b", "http://h:99999", "data://"] {
        let config = EdgeGrid {
            base_url: Some(base.into()),
            ..EdgeGrid::default()
        };
        let mut sent = message("GET", "https://h/", &[]);
        let signing = Signing::EdgeGrid(Box::new(config));
        let refused = signed(&signing, &mut sent, b"", &at("20260102T030405Z")).await;
        assert_eq!(refused.unwrap_err().code, Code::SignaturesBaseUrl, "{base}");
    }
}
