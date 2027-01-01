//! Les exemples de la documentation (`docs/guide/examples`), joués contre un serveur local.

use super::*;
use crate::bench::Shown;
use crate::external::{TOKEN, vault};
use crate::token::requests;
use iamapi_core::convert::curl;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;

const KEY: &str = "demo-key";
/// Adresse écrite dans les exemples.
const WRITTEN: &str = "127.0.0.1:8080";

/// Script, requête qui le porte, et ce que la commande doit montrer ou le serveur recevoir.
const SCRIPTS: [(&str, &str, &str); 19] = [
    ("before-token.js", "GET /echo", "Authorization: Bearer demo"),
    (
        "before-token-kept.js",
        "GET /echo",
        "Authorization: Bearer demo",
    ),
    (
        "before-form.js",
        "GET /echo",
        "grant_type=client_credentials&scope=read+write",
    ),
    (
        "before-run-request.js",
        "GET /echo",
        "X-Customer: Ada Martin",
    ),
    ("before-body.js", "POST /echo", r#""total":12.5"#),
    ("before-sign.js", "GET /echo", "X-Signature: "),
    ("before-jwt.js", "GET /echo", "Authorization: Bearer ey"),
    (
        "before-skip.js",
        "GET /echo",
        "no customer yet, nothing is sent",
    ),
    ("before-module.js", "GET /echo", "X-Price: 12.50 EUR"),
    ("before-cookie.js", "GET /echo", "Cookie: theme=dark"),
    ("before-interpolate.js", "GET /customers", "GET /echo "),
    ("after-wait.js", "GET /jobs/7", "✓ the job ends"),
    ("after-secret.js", "POST /token", "refresh_token"),
    ("after-table.js", "GET /customers", "│ Name | Email"),
    ("after-page.js", "GET /customers", "page"),
    (
        "tests-basic.js",
        "GET /customers/42",
        "✓ the customer is active",
    ),
    (
        "tests-schema.js",
        "GET /customers/42",
        "✓ the customer has the expected shape",
    ),
    (
        "tests-query.js",
        "GET /customers",
        "✓ the list can be searched",
    ),
    ("before-log.js", "GET /echo", "sending to"),
];

/// Authentification, et l'en-tête que le serveur reçoit.
const SIGN_INS: [(&str, &str); 8] = [
    ("bearer", "Authorization: Bearer x"),
    ("basic", "Authorization: Basic YWRhOng="),
    ("api-key", "X-Api-Key: x"),
    ("oauth2-client", "Authorization: Bearer demo"),
    ("aws", "Authorization: AWS4-HMAC-SHA256 Credential=x/"),
    ("oauth1", "Authorization: OAuth "),
    ("wsse", "X-WSSE: UsernameToken "),
    ("edgegrid", "Authorization: EG1-HMAC-SHA256 "),
];

/// Joués chacun par son propre essai.
const OTHERS: [&str; 26] = [
    "auth/negotiate.yml",
    "auth/oauth2-code.yml",
    "ci/Jenkinsfile",
    "ci/azure-pipelines.yml",
    "ci/github.yml",
    "ci/gitlab.yml",
    "curl.sh",
    "dotenv.txt",
    "external-secrets.yml",
    "network/certificates.yml",
    "network/proxy.yml",
    "operators.yml",
    "postman/pre-request.js",
    "postman/tests.js",
    "postman/translated.js",
    "sequential.yml",
    "series/customers.csv",
    "series/look-up.yml",
    "shop/Customers/Create a customer.yml",
    "shop/Customers/List customers.yml",
    "shop/Customers/Read a customer.yml",
    "shop/Customers/folder.yml",
    "shop/environments/Local.yml",
    "shop/environments/Staging.yml",
    "shop/lib/money.js",
    "shop/opencollection.yml",
];

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/guide/examples")
}

fn example(name: &str) -> String {
    fs::read_to_string(folder().join(name)).unwrap()
}

fn every_example() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut folders = vec![folder()];
    while let Some(at) = folders.pop() {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(folder()).unwrap();
                found.insert(name.to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    found
}

#[test]
fn every_example_is_played() {
    let scripts = SCRIPTS.map(|(name, ..)| format!("scripts/{name}"));
    let sign_ins = SIGN_INS.map(|(name, _)| format!("auth/{name}.yml"));
    let played: BTreeSet<_> = scripts
        .into_iter()
        .chain(sign_ins)
        .chain(OTHERS.map(str::to_owned))
        .chain(["uses-dotenv.yml", "scripts/after-id.js"].map(str::to_owned))
        .collect();
    assert_eq!(every_example(), played);
}

fn customer(id: u32, name: &str, city: &str) -> Value {
    let email = format!(
        "{}@example.org",
        name.split(' ').next().unwrap().to_lowercase()
    );
    json!({
        "id": id, "name": name, "email": email, "active": id == 42, "tags": ["vip", "eu"], "manager": null,
        "address": { "city": city }, "notes": [], "score": 7.5,
    })
}

/// L'API des exemples. Une adresse qu'elle ne connaît pas rend ce qu'elle a reçu.
fn shop() -> (u16, Receiver<Vec<u8>>) {
    let asked = AtomicU32::new(0);
    serve(move |request| {
        let request = String::from_utf8_lossy(request);
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let mut words = head.split(' ');
        let (method, target) = (words.next().unwrap(), words.next().unwrap());
        let ada = customer(42, "Ada Martin", "Lyon");
        let bob = customer(43, "Bob Leroy", "Nantes");
        let (status, answer) = match (method, target.split('?').next().unwrap()) {
            ("POST", "/token") => {
                let answer =
                    json!({ "access_token": "demo", "refresh_token": "next", "expires_in": 300 });
                (200, answer)
            }
            ("POST", "/customers") => {
                let mut created: Value = serde_json::from_str(body).unwrap();
                created["id"] = json!(43);
                (201, created)
            }
            ("GET", "/customers") => (200, json!({ "total": 2, "items": [ada, bob] })),
            ("GET", "/customers/42") => (200, ada),
            ("GET", "/customers/43") => (200, bob),
            ("GET", "/jobs/7") => {
                let is_first = asked.fetch_add(1, Ordering::Relaxed) == 0;
                (
                    200,
                    json!({ "state": if is_first { "running" } else { "done" } }),
                )
            }
            _ => (200, json!({ "head": head, "body": body })),
        };
        let answer = answer.to_string();
        let length = answer.len();
        format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{answer}")
            .into_bytes()
    })
}

/// La collection `shop`, tournée vers ce serveur. Sans ses secrets : ouvrir un coffre prend des secondes hors d'un exécutable optimisé.
fn open_bench(port: u16) -> Bench {
    let bench = Bench::new();
    for name in every_example() {
        if let Some(path) = name.strip_prefix("shop/") {
            let text = example(&name).replace(WRITTEN, &format!("127.0.0.1:{port}"));
            let secrets = ["apiKey", "refreshToken"];
            let secrets = secrets.map(|name| format!("  - secret: true\n    name: {name}\n"));
            let text = secrets.iter().fold(text, |text, row| text.replace(row, ""));
            bench.write(path, &text);
        }
    }
    bench
}

/// La même, telle quelle, ses secrets au coffre.
fn bench(port: u16) -> Bench {
    let bench = open_bench(port);
    let environment = example("shop/environments/Local.yml");
    let environment = environment.replace(WRITTEN, &format!("127.0.0.1:{port}"));
    bench.write("environments/Local.yml", &environment);
    bench.secret("environment/Local", "apiKey", KEY);
    bench.secret("environment/Local", "refreshToken", "old");
    bench
}

fn play(bench: &Bench, file: &str, others: &[&str]) -> Shown {
    let args = [file, "--env", "Local", "--scripts", "--script-modules"];
    let args = [&args[..], others].concat();
    match bench.data().is_empty() {
        true => bench.run(&args),
        false => bench.with_passphrase(&args),
    }
}

#[test]
fn the_shop_collection_answers_as_its_pages_say() {
    let (port, received) = shop();
    let bench = bench(port);
    let sent = |file: &str, expected: &[&str], told: &str| {
        let shown = play(&bench, file, &[]);
        assert_eq!(shown.code, 0, "{file} {}", shown.errors);
        assert!(shown.errors.contains(told), "{file} {}", shown.errors);
        let sent = requests(&received).concat();
        for one in expected {
            assert!(sent.contains(one), "{one} : {sent}");
        }
    };
    let list = "GET /customers?status=active&limit=20 ";
    sent(
        "Customers/List customers.yml",
        &[list, "X-Client: docs", "Authorization: Bearer demo-key"],
        "✓ res.body.items[0].name eq",
    );
    sent(
        "Customers/Create a customer.yml",
        &["POST /customers ", r#""currency": "EUR""#],
        "✓ the customer is created",
    );
    sent(
        "Customers/Read a customer.yml",
        &["GET /customers/42 "],
        "200",
    );

    // `extends` : la monnaie et la clé viennent de « Local », l'adresse est la sienne.
    let base = format!("baseUrl=http://127.0.0.1:{port}");
    let file = "Customers/Create a customer.yml";
    let args = [file, "--env", "Staging", "--scripts", "--var", &base];
    let shown = bench.with_passphrase(&args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received).concat();
    assert!(sent.contains(r#""currency": "EUR""#) && sent.contains("Bearer demo-key"));
}

/// Les commandes de la page, dans les deux langues, telles qu'elles s'y lisent.
#[test]
fn every_command_of_its_page_passes() {
    let (port, received) = shop();
    let bench = open_bench(port);
    bench.write("customers.csv", &example("series/customers.csv"));
    for (page, report) in [
        ("help/command-line.md", "report.xml"),
        ("fr/help/command-line.md", "rapport.xml"),
    ] {
        let page = fs::read_to_string(folder().join("..").join(page)).unwrap();
        let commands = page
            .lines()
            .filter_map(|line| line.strip_prefix("iamapi-cli run "));
        // Les autres demandent un vrai serveur, ou un coffre externe.
        let commands: Vec<_> = commands
            .filter(|line| line.contains("--env Local"))
            .collect();
        assert_eq!(commands.len(), 4, "{commands:?}");
        for command in commands {
            // Entre guillemets, une espace ne sépare pas.
            let parts = command.split('"').enumerate();
            let args = parts
                .flat_map(|(rank, part)| match rank % 2 {
                    0 => part.split_whitespace().collect(),
                    _ => vec![part],
                })
                .chain(["--var", "apiKey=demo-key"]);
            // Seule, sans ses données, elle ferait échouer la collection entière.
            let alone = bench.root().join("look-up.yml");
            match command.contains("look-up") {
                true => bench.write("look-up.yml", &example("series/look-up.yml")),
                false => drop(fs::remove_file(alone)),
            }
            let shown = bench.run(&args.collect::<Vec<_>>());
            assert_eq!(shown.code, 0, "{command} : {}", shown.errors);
        }
        assert!(bench.read(report).ends_with("</testsuites>\n"));
        assert!(!requests(&received).is_empty());
    }
}

/// La commande de chaque outil d'intégration continue : aucun coffre, et un secret que l'environnement déclare sans valeur.
#[test]
fn every_integration_example_plays_the_collection() {
    for name in [
        "Jenkinsfile",
        "azure-pipelines.yml",
        "github.yml",
        "gitlab.yml",
    ] {
        let (port, received) = shop();
        let bench = open_bench(port);
        let here = |text: &str| {
            let address = format!("http://127.0.0.1:{port}");
            text.replace("https://staging.shop.example", &address)
        };
        for environment in ["environments/Local.yml", "environments/Staging.yml"] {
            bench.write(environment, &here(&example(&format!("shop/{environment}"))));
        }
        let text = here(&example(&format!("ci/{name}"))).replace("\\\n", " ");
        let command = text.split("iamapi-cli run ").nth(1).unwrap();
        let command = command.lines().next().unwrap();
        let command = command.replace("\"$API_KEY\"", KEY);
        let shown = bench.run(&command.split_whitespace().collect::<Vec<_>>());
        assert_eq!(shown.code, 0, "{name} : {}", shown.errors);
        assert!(bench.read("report.xml").contains("the customer is created"));
        let sent = requests(&received).concat();
        assert!(sent.contains("Authorization: Bearer demo-key"), "{sent}");
    }
}

/// Chaque secret vaut « x ».
fn signed_in(name: &str) -> (Shown, String) {
    let (port, received) = shop();
    let bench = open_bench(port);
    let text = example(&format!("auth/{name}.yml"));
    bench.write("r.yml", &text);
    let secrets = text.split("{{").skip(1);
    let secrets = secrets.map(|rest| rest.split('}').next().unwrap());
    let secrets = secrets.filter(|name| *name != "baseUrl");
    let values: Vec<_> = secrets.map(|name| format!("{name}=x")).collect();
    let values: Vec<_> = values.iter().flat_map(|one| ["--var", one]).collect();
    let shown = play(&bench, "r.yml", &values);
    (shown, requests(&received).concat())
}

#[test]
fn every_authentication_sends_what_its_page_says() {
    for (name, header) in SIGN_INS {
        let (shown, sent) = signed_in(name);
        assert_eq!(shown.code, 0, "{name} {}", shown.errors);
        assert!(sent.contains(header), "{name} : {sent}");
    }
    // L'accord se donne dans le navigateur, ou dans l'application : ici, personne ne le donne et rien ne part.
    for name in ["oauth2-code", "negotiate"] {
        let (shown, sent) = signed_in(name);
        assert_eq!((shown.code, &*sent), (6, ""), "{name} {}", shown.errors);
    }
    let (shown, _) = signed_in("oauth2-code");
    let asked = text(Code::CliNoBrowser, []);
    assert!(shown.errors.contains(&asked), "{}", shown.errors);
}

/// Après la réponse, la requête joue la dernière si la collection le demande, la première sinon.
#[test]
fn scripts_run_in_the_order_their_page_gives() {
    let (port, _) = shop();
    let url = format!("http://127.0.0.1:{port}/echo");
    let scripts = |own: &str| {
        format!("  scripts:\n    - type: after-response\n      code: console.log('{own}')\n")
    };
    for (extra, order) in [
        ("".to_owned(), ["request", "collection"]),
        (example("sequential.yml"), ["collection", "request"]),
    ] {
        let bench = Bench::new();
        let collection = format!("{extra}\nrequest:\n{}", scripts("collection"));
        bench.write("opencollection.yml", &collection);
        let own = format!("runtime:\n{}", scripts("request"));
        bench.request("r.yml", "GET", &url, &own);
        let shown = bench.run(&["r.yml", "--scripts"]);
        let told: Vec<_> = shown
            .errors
            .lines()
            .filter(|one| order.contains(one))
            .collect();
        assert_eq!(told, order, "{}", shown.errors);
    }
}

#[test]
fn a_collection_proxy_is_used_once_accepted() {
    let (port, received) = shop();
    let bench = Bench::new();
    let text = example("network/proxy.yml").replace("proxy.shop.example", "127.0.0.1");
    bench.write(
        "opencollection.yml",
        &text.replace("3128", &port.to_string()),
    );
    bench.request("r.yml", "GET", "http://api.shop.example/echo", "");
    let own = ["r.yml", "--var", "proxyPassword=x"];
    assert_eq!(bench.run(&own).code, 6);
    assert!(requests(&received).is_empty());
    let proxy = format!("127.0.0.1:{port}");
    let shown = bench.run(&[&own[..], &["--allow-proxy", &proxy]].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received).concat();
    assert!(
        sent.starts_with("GET http://api.shop.example/echo ")
            && sent.contains("Proxy-Authorization: Basic YWRhOng="),
        "{sent}"
    );
}

#[test]
fn a_client_certificate_is_shown_to_the_server_of_its_domain() {
    let (certificate, pem) = client("Ada");
    let answer = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
    let port = secure_for(Some(certificate), answer);
    let bench = Bench::new();
    let text = example("network/certificates.yml").replace("*.internal.example", "127.0.0.1");
    bench.write("opencollection.yml", &text);
    bench.write("certs/client.crt", &pem);
    bench.write("certs/client.key", &pem);
    bench.request("r.yml", "GET", &format!("https://127.0.0.1:{port}/"), "");
    let shown = bench.run(&["r.yml", "--insecure", "-v"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("Ada"), "{}", shown.errors);
}

/// Requête qui porte ce script, dans la phase que dit son nom.
fn scripted(bench: &Bench, name: &str, request: &str) {
    let kind = match name.split('-').next().unwrap() {
        "before" => "before-request",
        "after" => "after-response",
        phase => phase,
    };
    let code = example(&format!("scripts/{name}"));
    let code: Vec<_> = code.lines().map(|line| format!("        {line}")).collect();
    let (method, path) = request.split_once(' ').unwrap();
    let mut rest = String::new();
    if method == "POST" {
        rest =
            "  body:\n    type: json\n    data: '{\"items\":[{\"price\":10},{\"price\":2.5}]}'\n"
                .to_owned();
    }
    let code = code.join("\n");
    rest += &format!("runtime:\n  scripts:\n    - type: {kind}\n      code: |\n{code}\n");
    bench.request("r.yml", method, &format!("{{{{baseUrl}}}}{path}"), &rest);
}

#[test]
fn every_script_does_what_its_page_says() {
    for (name, request, expected) in SCRIPTS {
        let (port, received) = shop();
        let code = example(&format!("scripts/{name}"));
        let reads_secret = code.contains("SecretVar") || code.contains("runRequest");
        let bench = if reads_secret {
            bench(port)
        } else {
            open_bench(port)
        };
        scripted(&bench, name, request);
        let shown = play(&bench, "r.yml", &["--allow-secret-write", "refreshToken"]);
        assert_eq!(shown.code, 0, "{name} {}", shown.errors);
        let sent = requests(&received).concat();
        let output = String::from_utf8_lossy(&shown.output);
        let all = [&shown.errors, &*sent, &*output].concat();
        assert!(all.contains(expected), "{name} : {all}");
        assert_eq!(sent.is_empty(), name == "before-skip.js", "{name}");
    }
}

#[test]
fn a_value_kept_by_a_script_is_read_by_the_next_one() {
    let (port, _) = shop();
    let bench = open_bench(port);
    scripted(&bench, "after-id.js", "GET /customers");
    let check = "test('kept', () => expect(bru.getVar('customerId')).to.equal(42))";
    let next = format!("    - type: tests\n      code: {check}\n");
    bench.write("r.yml", &(bench.read("r.yml") + &next));
    let shown = play(&bench, "r.yml", &[]);
    assert!(shown.errors.contains("✓ kept"), "{}", shown.errors);
}

/// Un secret rangé par un script sert à l'envoi suivant.
#[test]
fn a_secret_kept_by_a_script_is_sent_next() {
    let (port, received) = shop();
    let bench = bench(port);
    scripted(&bench, "after-secret.js", "POST /token");
    play(&bench, "r.yml", &["--allow-secret-write", "refreshToken"]);
    let auth = "  auth:\n    type: bearer\n    token: \"{{refreshToken}}\"\n";
    bench.request("next.yml", "GET", "{{baseUrl}}/echo", auth);
    assert_eq!(play(&bench, "next.yml", &[]).code, 0);
    assert!(
        requests(&received)
            .concat()
            .contains("Authorization: Bearer next")
    );
}

#[test]
fn every_operator_has_an_example_that_passes() {
    let (port, _) = shop();
    let bench = open_bench(port);
    let text = example("operators.yml");
    bench.write("operators.yml", &text);
    let shown = play(&bench, "operators.yml", &[]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let rows = text.matches("operator: ").count();
    assert_eq!(shown.errors.matches('✓').count(), rows, "{}", shown.errors);

    let code = include_str!("../../../core/src/run/assertions.js");
    let known = code.split("case '").skip(1);
    for operator in known.map(|rest| rest.split('\'').next().unwrap()) {
        let written = format!("operator: {operator}\n");
        assert!(text.contains(&written), "{operator}");
    }
}

#[test]
fn the_postman_scripts_are_translated_and_run() {
    let event = |listen: &str, name: &str| {
        let code = example(&format!("postman/{name}.js"));
        json!({ "listen": listen, "script": { "exec": code.lines().collect::<Vec<_>>() } })
    };
    let schema = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";
    let collection = json!({
        "info": { "name": "Shop", "schema": schema },
        "item": [{
            "name": "r",
            "event": [event("prerequest", "pre-request"), event("test", "tests")],
            "request": { "method": "GET", "url": "{{baseUrl}}/customers/42" },
        }],
    });
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("shop.json");
    fs::write(&file, collection.to_string()).unwrap();

    let (port, received) = shop();
    let bench = Bench::from_postman(&file);
    let environment = example("shop/environments/Local.yml");
    let environment = environment.replace(WRITTEN, &format!("127.0.0.1:{port}"));
    bench.write("environments/Local.yml", &environment);
    let written = bench.read("r.yml");
    for line in example("postman/translated.js").lines() {
        assert!(written.contains(line), "{line} : {written}");
    }
    let shown = play(&bench, "r.yml", &[]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(
        shown.errors.contains("✓ the customer is active"),
        "{}",
        shown.errors
    );
    assert!(
        requests(&received)
            .concat()
            .contains("Authorization: Bearer demo")
    );
}

#[test]
fn the_curl_command_is_taken_in_full() {
    let read = curl(&example("curl.sh")).unwrap();
    assert!(read.line.reasons.is_empty(), "{:?}", read.line.reasons);
    let request = &read.request;
    let http = &request["http"];
    assert_eq!(http["url"], "https://api.shop.example/customers?notify=yes");
    assert_eq!(
        (&http["method"], &http["body"]["type"]),
        (&json!("POST"), &json!("json"))
    );
    assert_eq!(request["settings"]["timeout"], 10_000);
}

#[test]
fn a_dotenv_key_is_read_once_allowed() {
    let (port, received) = shop();
    let bench = open_bench(port);
    bench.write(".env", &example("dotenv.txt"));
    bench.write("uses-dotenv.yml", &example("uses-dotenv.yml"));
    assert_eq!(play(&bench, "uses-dotenv.yml", &[]).code, 6);
    assert!(requests(&received).is_empty());
    let host = format!("http://127.0.0.1:{port}");
    let allowed = [
        "--allow-dotenv",
        "API_KEY",
        "--allow-dotenv",
        "REGION",
        "--allow-host",
        &host,
    ];
    let shown = play(&bench, "uses-dotenv.yml", &allowed);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received).concat();
    assert!(
        sent.contains("X-Region: eu-west") && sent.contains("Bearer demo-key"),
        "{sent}"
    );
}

#[test]
fn an_external_secret_is_read_from_the_vault_that_is_allowed() {
    let (port, received) = shop();
    let (address, _) = vault();
    let bench = Bench::with_collection();
    // Le faux serveur ne connaît que l'emplacement de son relevé.
    let environment = example("external-secrets.yml").replace("data/shop", "data/boutique");
    bench.write("environments/Production.yml", &environment);
    let url = format!("http://127.0.0.1:{port}/echo/{{{{payment.port}}}}");
    bench.request("r.yml", "GET", &url, "");
    let variables = [("VAULT_ADDR", &*address), ("VAULT_TOKEN", TOKEN)];
    let args = ["r.yml", "--env", "Production", "--allow-vault", &*address];
    let shown = bench.run_with(&args, &variables);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(requests(&received).concat().starts_with("GET /echo/5432 "));
    assert_eq!(bench.run_with(&args[..3], &variables).code, 6);
}

/// L'ordre que donne la page des variables, du plus faible au plus fort, chaque niveau contre son voisin.
#[test]
fn the_closest_variable_wins() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    let level = |indent: &str, own: &str, names: [&str; 2]| {
        let row = |name| format!("{indent}  - name: {name}\n{indent}    value: {own}\n");
        format!("{indent}variables:\n{}", names.map(row).concat())
    };
    let collection = level("  ", "collection", ["a", "b"]);
    bench.write("opencollection.yml", &format!("request:\n{collection}"));
    bench.write("environments/E.yml", &level("", "environment", ["b", "c"]));
    let folder = level("  ", "folder", ["c", "d"]);
    bench.write("f/folder.yml", &format!("request:\n{folder}"));
    let own = level("  ", "request", ["d", "e"]);
    let script = "  scripts:\n    - type: before-request\n      code: bru.setVar('e', 'script')\n";
    let url = format!("http://127.0.0.1:{port}/{{{{a}}}}/{{{{b}}}}/{{{{c}}}}/{{{{d}}}}/{{{{e}}}}");
    bench.request("f/r.yml", "GET", &url, &format!("runtime:\n{own}{script}"));
    let globals = r#"{"a":"global"}"#;
    let args = ["f/r.yml", "--env", "E", "--scripts", "--globals", globals];
    let shown = bench.run(&args);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = requests(&received).concat();
    assert!(
        sent.starts_with("GET /collection/environment/folder/request/script "),
        "{sent}"
    );
}
