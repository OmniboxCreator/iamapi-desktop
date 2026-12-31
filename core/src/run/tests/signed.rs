//! Requêtes signées, comparées à l'octet près à ce que Bruno 4.4.0 a envoyé (`fixtures/octets/releve5.json`) : même hôte, même
//! heure, même nonce, donc même signature.

use super::corpus::{Files, difference, fixtures, sent};
use super::*;
use crate::net::tests::signed_at;
use crate::request::{AllowedProfile, AwsFiles, Signing};
use crate::signatures::Moment;
use crate::signatures::tests::at;
use std::fs;

/// Fichiers du corpus dont l'authentification est une signature.
pub(super) const SIGNED: [&str; 5] = [
    "AWS v4.yml",
    "Akamai EdgeGrid.yml",
    "OAuth 1 par clé RSA.yml",
    "OAuth 1.yml",
    "WSSE.yml",
];

/// Valeur qui suit `mark` dans les octets de Bruno, jusqu'à l'un de ces signes.
fn after<'a>(raw: &'a str, mark: &str, end: &[char]) -> Option<&'a str> {
    raw.split_once(mark)?.1.split(end).next()
}

/// Ce que Bruno a tiré : mis dans la requête pour OAuth 1.0 et EdgeGrid, qui l'acceptent, ou rendu comme instant.
fn drawn(raw: &str, auth: &mut Value) -> Moment {
    let ends = ['"', '&', ';', ' ', '\r'];
    let is_edge_grid = auth["type"] == "akamai-edgegrid";
    let prefix = if is_edge_grid { ";" } else { "oauth_" };
    if is_edge_grid || auth["type"] == "oauth1" {
        for name in ["nonce", "timestamp"] {
            let found = after(raw, &format!("{prefix}{name}="), &ends[1..]);
            let found = found.unwrap().trim_matches(['"', ',']);
            auth[name] = found.into();
        }
    }
    if let Some(date) = after(raw, "\r\nX-Amz-Date: ", &['\r']) {
        return at(date);
    }
    let Some(created) = after(raw, "Created=\"", &['"']) else {
        return at("20150830T123600Z");
    };
    let digits: String = created.chars().filter(|c| c.is_ascii_digit()).collect();
    let nonce = after(raw, "Nonce=\"", &['"']).unwrap();
    let mut moment = at(&format!("{}T{}Z", &digits[..8], &digits[8..14]));
    moment.time = moment
        .time
        .replace_millisecond(digits[14..].parse().unwrap())
        .unwrap();
    for (rank, byte) in moment.random.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&nonce[rank * 2..rank * 2 + 2], 16).unwrap();
    }
    moment
}

/// Écarts avec Bruno. `raw` : ses octets, un caractère chacun.
async fn compare(context: &Context, root: &TempDir, moment: Moment, raw: &str) -> Vec<String> {
    let prepared = context.prepare(&defaults(root.path()));
    let mut resolved = prepared.unwrap_or_else(|error| panic!("{error}")).resolved;
    let host = resolved.url.clone();
    if let Some(Signing::AwsV4 { files, allowed, .. }) = &mut resolved.signing {
        let name = "atelier".to_owned();
        allowed.push(AllowedProfile { name, host });
        *files = AwsFiles {
            credentials: root.path().join("profils"),
            config: root.path().join("absent"),
        };
    }
    let (url, headers, body) = signed_at(&resolved, moment).await.unwrap();
    let target = url.splitn(4, '/').nth(3).unwrap();
    let mut ours = format!("{} /{target} HTTP/1.1\r\n", resolved.method);
    for header in &headers {
        ours += &format!("{}: {}\r\n", header.name, header.value);
    }
    let ours = [ours.as_bytes(), b"\r\n", &body].concat();
    let ours: String = ours.into_iter().map(char::from).collect();
    difference(sent(&ours), sent(raw))
}

/// D-SEC-04 : l'erreur brute de `net`, celle que la coquille reçoit, ne cite sous aucune forme un serveur à accepter qui vient
/// du coffre, que `Host` soit écrit à la main ou non.
#[tokio::test]
async fn a_secret_host_to_accept_is_not_named() {
    let (client, _folder) = client();
    for (secret, url) in [
        ("S3nt.Localhost", "https://{{s}}/x"),
        ("serveur-S3nt.exemple.test", "https://{{s}}/x"),
        ("sécret-S3nt.exemple.test", "https://{{s}}:8443/x"),
        // Joint à ce qui le touche, un accent change tout le nom envoyé : aucune forme du secret n'y est reconnue.
        ("sécret", "https://a{{s}}.exemple.test/x"),
    ] {
        for headers in [json!([]), json!([plain("Host", "iam.amazonaws.com")])] {
            let source = Memory::default()
                .file("opencollection.yml", declaring(&[hidden("s")]))
                .with_secret("collection", "s", secret);
            let mut request = get(url);
            request["http"]["headers"] = headers;
            request["http"]["auth"] =
                json!({"type": "awsv4", "service": "iam", "profileName": "atelier"});
            let mut resolved = prepared(&source.load("r.yml", "", &request)).resolved;
            // Même si le refus venait à manquer, jamais les vrais profils.
            if let Some(Signing::AwsV4 { files, .. }) = &mut resolved.signing {
                (files.credentials, files.config) = ("absent".into(), "absent".into());
            }

            let error = client.send(&resolved, None, &|_| {}).await.err().unwrap();

            let expected = "signatures.aws_unconfirmed host=••• name=atelier";
            assert_eq!(error.to_string(), expected, "{url}");
        }
    }
}

/// Dossier de la collection, avec la clé et le profil qu'avait Bruno.
fn root(key: &str) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("fichiers")).unwrap();
    fs::write(root.path().join("fichiers/cle.pem"), key).unwrap();
    let profile = "[atelier]\naws_access_key_id = AKIAPROFIL\naws_secret_access_key = secret-du-profil\n\
                   aws_session_token = jeton-du-profil\n";
    fs::write(root.path().join("profils"), profile).unwrap();
    root
}

/// Fichier du corpus, ses variables remplies comme pendant le relevé.
fn corpus(name: &str, raw: &str, root: &TempDir, host: &str) -> (Context, Moment) {
    let source = Files(fixtures().join("collections/boutique"));
    let path = rel(&format!("Authentifications/{name}"));
    let mut request = source.document(&path).unwrap().unwrap();
    let moment = drawn(raw, &mut request["http"]["auth"]);
    let target = Target {
        path: Some(&path),
        request: &request,
        environment: None,
    };
    let mut context = Context::load(&source, &target).unwrap();
    let names = context.variables().into_iter().map(|one| one.name);
    let cited = context.prepare(&defaults(root.path())).unwrap();
    let missing = cited.resolved.missing.iter().map(|one| one.name.clone());
    for variable in names.chain(missing).collect::<Vec<_>>() {
        // Écart voulu : Bruno hache le nom de la variable à la place du mot de passe, puis remplace les variables.
        let value = match name == "WSSE.yml" {
            true => format!("{{{{{variable}}}}}"),
            false => format!("v-{variable}"),
        };
        context.define(&variable, &value);
    }
    context.define("host", &format!("http://{host}"));
    (context, moment)
}

#[tokio::test]
async fn signed_requests_are_those_of_bruno() {
    let read = |name: &str| fs::read_to_string(fixtures().join("octets").join(name));
    let recorded: Value = serde_json::from_str(&read("releve5.json").unwrap()).unwrap();
    // La clé et ce qu'elle signe : absents du dépôt public.
    let rsa =
        read("releve5-rsa.json").map_or(Value::Null, |rsa| serde_json::from_str(&rsa).unwrap());
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let host = text(&recorded["hote"]);
    let key = rsa["cle"].as_str();
    let raw_of =
        |kind: &str, name: &str| text(rsa[kind].get(name).unwrap_or(&recorded[kind][name]));
    let root = root(key.unwrap_or_default());
    let mut differences = BTreeMap::new();
    for name in SIGNED {
        if key.is_none() && name == "OAuth 1 par clé RSA.yml" {
            continue;
        }
        let raw = raw_of("corpus", name.trim_end_matches(".yml"));
        let (context, moment) = corpus(name, &raw, &root, &host);
        let found = compare(&context, &root, moment, &raw).await;
        differences.insert(name.to_owned(), found);
    }

    let cases = fs::read_to_string(fixtures().join("octets/cas5.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_str(&cases.replace("HOTE", &host)).unwrap();
    for case in &cases {
        if key.is_none() && case["http"]["auth"].get("privateKey").is_some() {
            continue;
        }
        let raw = raw_of("cas", &text(&case["nom"]));
        let mut request = json!({"info": {"name": "r", "type": "http"}, "http": case["http"]});
        let auth = &mut request["http"]["auth"];
        if auth["privateKey"]["value"] == "CLE" {
            let Some(key) = key else { continue };
            auth["privateKey"]["value"] = key.into();
        }
        let moment = drawn(&raw, auth);
        let context = Memory::default().load("r.yml", "", &request);
        let found = compare(&context, &root, moment, &raw).await;
        differences.insert(text(&case["nom"]), found);
    }

    assert_eq!(
        differences.len(),
        SIGNED.len() + if key.is_some() { 18 } else { 15 }
    );
    differences.retain(|_, lines| !lines.is_empty());
    // Adresse sans réécriture (D-NET-03) : Bruno retire un « ? » sans rien derrière. La signature est la même.
    let kept = ["- PUT /papi/v1 HTTP/1.1", "+ PUT /papi/v1? HTTP/1.1"].map(str::to_owned);
    let expected = BTreeMap::from([("edgegrid base".to_owned(), kept.to_vec())]);
    assert_eq!(differences, expected);
}
