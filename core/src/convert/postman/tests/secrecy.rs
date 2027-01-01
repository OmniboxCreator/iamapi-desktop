//! Aucune valeur sensible d'une collection n'atteint un fichier, une ligne du rapport ou une erreur.

use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::collections::BTreeMap;

/// Tout ce que l'application montre ou écrit.
fn shown(plan: &Plan) -> String {
    let mut shown = plan.name.clone();
    for file in &plan.files {
        shown += file.path.as_str();
        shown += &yaml::emit(&file.value).unwrap();
        shown += &file.value.to_string();
    }
    let places: Vec<_> = plan.secrets.iter().map(|(place, _)| place).collect();
    shown + &serde_json::to_string(&(&plan.lines, places)).unwrap()
}

/// Chaque valeur de `secrets.json` commence par `SENT-` et un numéro : on la cherche telle quelle, encodée pour une adresse,
/// échappée, et en base64.
#[test]
fn no_sentinel_leaves_the_vault() {
    let plan = plan("secrets.json");
    let shown = shown(&plan);
    for form in ["SENT", "sent-", "+é/", "%2B%C3%A9%2F"] {
        assert!(
            !shown.contains(form),
            "{form} : {}",
            shown
                .split(form)
                .next()
                .unwrap()
                .chars()
                .rev()
                .take(300)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
    }
    // `SENT-` en base64, à ses trois alignements.
    for start in ["", "x", "xx"] {
        let text = STANDARD.encode(format!("{start}SENT-"));
        assert!(
            !shown.contains(&text[start.len() + usize::from(!start.is_empty())..6]),
            "{text}"
        );
    }
    for file in &plan.files {
        assert_eq!(
            crate::sensitive::in_clear(&file.value),
            Vec::<String>::new(),
            "{}",
            file.path
        );
    }
}

/// Les valeurs sont rendues, chacune une fois, sauf celles d'un élément qui n'est pas repris.
#[test]
fn every_sentinel_is_in_the_vault_or_reported() {
    let source = std::fs::read_to_string(fixtures().join("secrets.json")).unwrap();
    let source = percent_encoding::percent_decode_str(&source)
        .decode_utf8_lossy()
        .into_owned();
    let expected: HashSet<_> = source
        .match_indices("SENT-")
        .map(|(at, _)| source[at + 5..at + 8].to_owned())
        .collect();
    let plan = plan("secrets.json");
    let kept: String = plan
        .secrets
        .iter()
        .map(|(_, secret)| secret.expose())
        .collect::<Vec<_>>()
        .join("\n");
    let lost = expected
        .iter()
        .filter(|number| !kept.contains(&format!("SENT-{number}")));
    let lost: std::collections::BTreeSet<_> = lost.map(String::as_str).collect();
    // Jetons OAuth 2.0 déjà obtenus, signalés : ils se redemandent. Vérificateur ; clé Hawk ; adresses qui ne sont que des noms.
    assert_eq!(lost, ["026", "027", "028", "038", "047", "054"].into());
    assert_eq!(line(&plan, "Hawk").1, ["import.auth type=Hawk"]);
    assert_eq!(
        line(&plan, "OAuth 2").1,
        ["accessToken", "refreshToken", "code_verifier"]
            .map(|name| format!("import.setting name={name}"))
    );
}

/// Chaque secret est déclaré dans le fichier que sa portée désigne, et nulle part ailleurs sous le même nom avec un autre sens.
#[test]
fn a_secret_is_declared_where_its_scope_says() {
    for name in ["secrets.json", "recette.postman_environment.json"] {
        let plan = plan(name);
        let mut seen = HashSet::new();
        for (place, _) in &plan.secrets {
            let (path, variables) = match place.scope.split_once('/') {
                None => ("opencollection.yml".to_owned(), "/request/variables"),
                Some(("folder", path)) => (format!("{path}/folder.yml"), "/request/variables"),
                Some(("environment", stem)) => (format!("environments/{stem}.yml"), "/variables"),
                Some((_, path)) => (path.to_owned(), "/runtime/variables"),
            };
            let declared = file(&plan, &path)
                .pointer(variables)
                .and_then(Value::as_array)
                .unwrap();
            let declared = declared
                .iter()
                .filter(|one| one["name"] == place.name.as_str());
            let declared: Vec<_> = declared.collect();
            assert_eq!(
                declared,
                [&json!({ "secret": true, "name": place.name })],
                "{place:?}"
            );
            assert!(
                seen.insert((place.scope.clone(), place.name.clone())),
                "{place:?} deux fois"
            );
        }
    }
}

/// Un nom donné à un niveau ne masque ni une variable de la source, ni un secret d'un niveau au-dessus : sinon un en-tête
/// hérité partirait avec la valeur d'un autre.
#[test]
fn a_new_name_never_hides_another_variable() {
    let plan = plan("secrets.json");
    let cited = [
        "t",
        "u",
        "p",
        "cle",
        "base",
        "api_key",
        "client_secret",
        "mdp",
        "mixte_token",
    ];
    let mut above: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
    for (place, _) in &plan.secrets {
        let is_request = place.scope.starts_with("request/");
        assert!(
            !is_request || !cited.contains(&place.name.as_str()),
            "{place:?}"
        );
        above
            .entry(if is_request { "request" } else { "above" })
            .or_default()
            .insert(&place.name);
    }
    let both: Vec<_> = above["request"].intersection(&above["above"]).collect();
    assert!(both.is_empty(), "{both:?}");
}

#[test]
fn one_value_gives_one_variable_and_a_reference_stays() {
    let plan = plan("secrets.json");
    let same = file(&plan, "Même valeur.yml");
    assert_eq!(same["http"]["url"], "http://HOTE/a?token={{token_3}}");
    assert_eq!(same["http"]["params"][0]["value"], "{{token_3}}");
    assert_eq!(same["http"]["headers"][0]["value"], "{{token_3}}");
    assert_eq!(same["http"]["headers"][1]["value"], "{{cle}}");
    assert_eq!(same["runtime"]["variables"].as_array().unwrap().len(), 1);

    let only = file(&plan, "Variables seulement.yml");
    assert_eq!(only["http"]["url"], "http://HOTE/a?token={{t}}");
    assert_eq!(
        only["http"]["auth"],
        json!({ "type": "basic", "username": "{{u}}", "password": "{{p}}" })
    );
    assert_eq!(only["http"]["headers"][0]["value"], "Bearer {{t}}");
    assert!(only.get("runtime").is_none());
}

/// Un en-tête a ses règles, dans `sensitive`. Une variable de même nom n'a que son nom.
#[test]
fn the_name_of_a_header_tells_in_an_environment_too() {
    let one = |key: &str, value: &str| json!({ "key": key, "value": value });
    let values = [
        one("Authorization", "Bearer SENT-00001"),
        one("Cookie", "sid=SENT-00002"),
        one("proxy-authorization", "Basic SENT-00003"),
        one("entete", "SENT-00001 SENT-00003"),
        one("Autorisation", "Bearer {{jeton}}"),
        one("X-Authorization", "Bearer {{jeton}}"),
        one("base", "https://ada:SENT-00004@a.test"),
        one("DATABASE_URL", "postgres://app:SENT-00005@db.test/app"),
        one("depot", "ssh://git@forge.test/x.git"),
    ];
    let plan = planned(&json!({ "name": "Prod", "values": values }));

    let shown = shown(&plan);
    assert!(!shown.contains("SENT"), "{shown}");
    let variables = &file(&plan, "environments/Essai.yml")["variables"];
    assert_eq!(
        variables[0],
        json!({ "secret": true, "name": "Authorization" })
    );
    // Rien à cacher : le mot `Bearer` n'est pas le secret.
    assert_eq!(variables[4]["value"], "Bearer {{jeton}}");
    assert_eq!(variables[5]["value"], "Bearer {{jeton}}");
    assert_eq!(
        variables[7]["value"],
        "postgres://app:{{password_2}}@db.test/app"
    );
    assert_eq!(variables[8]["value"], "ssh://git@forge.test/x.git");
}

/// Un même fichier ne montre pas ailleurs une valeur qu'il vient de cacher, même encodée. Ce qui part ne change pas.
#[test]
fn a_value_known_as_secret_is_hidden_in_the_whole_document() {
    let plan = plan("secrets.json");
    let line = plan
        .lines
        .iter()
        .find(|line| line.source.starts_with("Banal "))
        .unwrap();
    let request = file(&plan, line.target.as_deref().unwrap());
    let encoded = request["http"]["params"][0]["value"].as_str().unwrap();
    assert_eq!(
        request["http"]["url"],
        format!("http://HOTE/{encoded}/a?foo={encoded}")
    );
    let token = request["http"]["auth"]["token"].as_str().unwrap();
    assert_ne!(token, encoded, "deux écritures, deux variables");
    assert_eq!(request["http"]["headers"][0]["value"], token);
    assert_eq!(request["docs"], format!("Le jeton {token} expire demain."));
    assert_eq!(
        request["http"]["body"]["data"],
        format!("{{\"echo\": \"{token}\"}}")
    );
}

/// Ce que `sensitive` laisse public d'un en-tête le reste : le nom d'un cookie, le mot `Bearer`.
/// Un corps, ou plusieurs, faits de rien d'autre que de mots de passe : refusé avant d'étouffer la machine, et sans rien rendre.
#[test]
fn an_import_with_too_many_secrets_is_refused_whole() {
    let read = |counts: &[usize]| {
        let raw = |(at, count): (usize, &usize)| {
            let pairs = (0..*count).map(|n| format!("{{\"password\":\"V{at}x{n:07}\"}}"));
            let body = json!({ "mode": "raw", "raw": pairs.collect::<Vec<_>>().join(",") });
            json!({ "name": "x", "request": { "method": "POST", "url": "https://a.test/", "body": body } })
        };
        let items: Vec<_> = counts.iter().enumerate().map(raw).collect();
        Import::read(with_items(items.into()).to_string().as_bytes())
    };
    for counts in [
        &[MAX_SECRETS + 1][..],
        &[MAX_SECRETS / 2, 1, MAX_SECRETS / 2],
    ] {
        let error = read(counts).err().unwrap();
        assert_eq!(
            error.to_string(),
            format!("import.too_many_secrets max={MAX_SECRETS}")
        );
    }
    let plan = read(&[2_000, 1]).unwrap().plan("x", None).unwrap();
    assert_eq!(plan.secrets.len(), 2_001);
}

#[test]
fn a_header_without_a_secret_is_left_alone() {
    let headers = json!([{ "key": "Cookie", "value": "sid={{sid}}" }, { "key": "Authorization", "value": "Bearer" }]);
    let request = json!({ "url": "http://a.test/", "header": headers });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
    let headers = &file(&plan, "r.yml")["http"]["headers"];
    assert_eq!(headers[0]["value"], "sid={{sid}}");
    assert_eq!(headers[1]["value"], "Bearer");
    assert!(plan.secrets.is_empty());
}

/// Texte lu, texte écrit, secrets.
type Hidden = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// Un couple `nom=valeur` vaut partout : sous un autre, au milieu d'une phrase, entre guillemets.
const PAIRS: [Hidden; 26] = [
    (
        "user=ada\npassword=SENT-1\ntoken=SENT-2",
        "user=ada\npassword={{password}}\ntoken={{token}}",
        &[("password", "SENT-1"), ("token", "SENT-2")],
    ),
    (
        "CLIENT_ID=abc\nCLIENT_SECRET=SENT-1\nAPI_KEY=SENT-2",
        "CLIENT_ID=abc\nCLIENT_SECRET={{client_secret}}\nAPI_KEY={{api_key}}",
        &[("client_secret", "SENT-1"), ("api_key", "SENT-2")],
    ),
    (
        "a=1; token=SENT-1",
        "a=1; token={{token}}",
        &[("token", "SENT-1")],
    ),
    (
        "[section]\r\nuser = ada\r\npassword=SENT-1\r\nx=1",
        "[section]\r\nuser = ada\r\npassword={{password}}\r\nx=1",
        &[("password", "SENT-1")],
    ),
    // Seule sur sa ligne, une valeur peut avoir des blancs et un `&`.
    (
        "[section]\npassword =\tSENT & un # deux \nx=1",
        "[section]\npassword =\t{{password}} \nx=1",
        &[("password", "SENT & un # deux")],
    ),
    (
        "user=ada\npassword=SENT&1&x=2",
        "user=ada\npassword={{password}}&x=2",
        &[("password", "SENT&1")],
    ),
    (
        "login ada password=SENT-1",
        "login ada password={{password}}",
        &[("password", "SENT-1")],
    ),
    (
        "Écrire password=SENT#1, puis (token=SENT-2).",
        "Écrire password={{password}}, puis (token={{token}}).",
        &[("password", "SENT#1"), ("token", "SENT-2")],
    ),
    // Chaque ligne a sa forme.
    (
        "x=1\nlogin ada password=SENT-1 puis\ntoken=SENT 2",
        "x=1\nlogin ada password={{password}} puis\ntoken={{token}}",
        &[("password", "SENT-1"), ("token", "SENT 2")],
    ),
    (
        "(user=ada,password=SENT-1)",
        "(user=ada,password={{password}})",
        &[("password", "SENT-1")],
    ),
    (
        "voir http://a.test/?x=1&token=SENT-1#fin",
        "voir http://a.test/?x=1&token={{token}}#fin",
        &[("token", "SENT-1")],
    ),
    (
        "voir Authorization=Bearer SENT-1 ici",
        "voir Authorization=Bearer {{authorization}} ici",
        &[("authorization", "SENT-1")],
    ),
    // Entre guillemets, la valeur va jusqu'à celui qui ferme, et ne les contient pas.
    (
        "export API_KEY=\"SENT 1\" # fin",
        "export API_KEY=\"{{api_key}}\" # fin",
        &[("api_key", "SENT 1")],
    ),
    (
        "x=1\nAPI_KEY='SENT-1234'\nvoir SENT-1234",
        "x=1\nAPI_KEY='{{api_key}}'\nvoir {{api_key}}",
        &[("api_key", "SENT-1234")],
    ),
    (
        "PRIVATE_KEY=\"-----\nSENT-1\n-----\"\nx=1",
        "PRIVATE_KEY=\"{{private_key}}\"\nx=1",
        &[("private_key", "-----\nSENT-1\n-----")],
    ),
    (
        "<a password=\"SENT 1\" b=\"2\"/>",
        "<a password=\"{{password}}\" b=\"2\"/>",
        &[("password", "SENT 1")],
    ),
    (
        r#"{"commande": "login password=\"SENT 1\" token=SENT-2\nfin"}"#,
        r#"{"commande": "login password=\"{{password}}\" token={{token}}\nfin"}"#,
        &[("password", "SENT 1"), ("token", "SENT-2")],
    ),
    // Un JSON écrit dans un texte JSON, dont les signes sont échappés.
    (
        r#"{"a": "{\"password\": \"SENT-1\"}", "b": "x\nauth=SENT-2\n", "c": "http:\/\/a.test\/?x=1\u0026key=SENT-3"}"#,
        r#"{"a": "{\"password\": \"{{password}}\"}", "b": "x\nauth={{auth}}\n", "c": "http:\/\/a.test\/?x=1\u0026key={{key}}"}"#,
        &[
            ("password", "SENT-1"),
            ("auth", "SENT-2"),
            ("key", "SENT-3"),
        ],
    ),
    (
        "{ login(user: \"ada\", password: \"SENT-1\") { id } }",
        "{ login(user: \"ada\", password: \"{{password}}\") { id } }",
        &[("password", "SENT-1")],
    ),
    (
        "curl -H 'Authorization: Bearer SENT-1' -H 'x: y' --password=SENT&é#2 -s",
        "curl -H 'Authorization: Bearer {{authorization}}' -H 'x: y' --password={{password}} -s",
        &[("authorization", "SENT-1"), ("password", "SENT&é#2")],
    ),
    (
        "voir token\u{a0}=\u{a0}\\SENT-é/1 et password=\"SENT-2",
        "voir token\u{a0}=\u{a0}{{token}} et password=\"{{password}}",
        &[("token", "\\SENT-é/1"), ("password", "SENT-2")],
    ),
    // Dans un formulaire, un guillemet fait partie de la valeur.
    (
        "password=\"SENT\"1&x=\"2\"",
        "password={{password}}&x=\"2\"",
        &[("password", "\"SENT\"1")],
    ),
    // Un navigateur encode les crochets d'un nom.
    (
        "user%5Bnom%5D=ada&user%5Bpassword%5D=SENT-1&x=%zz",
        "user%5Bnom%5D=ada&user%5Bpassword%5D={{user_password}}&x=%zz",
        &[("user_password", "SENT-1")],
    ),
    // Le nom d'une variable n'est pas coupé.
    (
        "mettre token={{mon jeton}} et password=SENT-1",
        "mettre token={{mon jeton}} et password={{password}}",
        &[("password", "SENT-1")],
    ),
    // Du code, un morceau de base64, une valeur vide : rien à cacher.
    (
        "if (token===null) { token = \"\" } else url(\"?token=\" + t + \"&x=\", { token: t })",
        "if (token===null) { token = \"\" } else url(\"?token=\" + t + \"&x=\", { token: t })",
        &[],
    ),
    (
        "x: YWJjtoken==\ny=YWJjtoken==\npassword=\ntoken = \n12",
        "x: YWJjtoken==\ny=YWJjtoken==\npassword=\ntoken = \n12",
        &[],
    ),
];

#[test]
fn a_pair_is_hidden_wherever_it_is_written() {
    for (text, written, expected) in PAIRS {
        let body = json!({ "mode": "raw", "raw": text });
        for request in [
            json!({ "method": "POST", "url": "http://a.test/", "body": body }),
            json!({ "url": "http://a.test/", "description": text }),
        ] {
            let is_body = request["description"].is_null();
            let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
            let request = file(&plan, "r.yml");
            let found = match is_body {
                true => &request["http"]["body"]["data"],
                false => &request["docs"],
            };
            assert_eq!(found, written);
            let secrets = plan.secrets.iter();
            let secrets = secrets.map(|(place, secret)| (place.name.as_str(), secret.expose()));
            assert_eq!(secrets.collect::<Vec<_>>(), expected, "{text}");
        }
    }
}

/// Le nom d'une requête devient celui de son fichier, et une ligne du rapport.
#[test]
fn a_pair_in_a_name_reaches_neither_the_file_nor_the_report() {
    for name in ["login password=SENT-1", "a=1\npassword=SENT 1"] {
        let plan = planned(&with_items(
            json!([{ "name": name, "request": "http://a.test/" }]),
        ));
        assert!(!shown(&plan).contains("SENT"), "{}", shown(&plan));
        assert!(plan.lines[0].source.ends_with("password=•••"));
    }
}

/// Un cookie porte surtout des réglages. Répétés ailleurs, ils y restent lisibles ; un jeton, non.
#[test]
fn a_plain_cookie_does_not_blur_the_request() {
    let cookie = "locale=fr-FR; region=europe-west1; tz=Europe%2FParis; ref=abc123def456";
    for (cookie, hidden) in [
        (cookie, "{{cookie_2}}"),
        ("region=europe-west1", "abc123def456"),
    ] {
        let url = "http://a.test/europe-west1/a?region=europe-west1&tz=Europe%2FParis";
        let request = json!({
            "url": format!("{url}&ref=abc123def456"),
            "header": [{ "key": "Cookie", "value": cookie }, { "key": "X-Region", "value": "europe-west1" }],
        });
        let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
        let request = file(&plan, "r.yml");
        assert_eq!(request["http"]["url"], format!("{url}&ref={hidden}"));
        assert_eq!(request["http"]["params"][2]["value"], hidden);
        assert_eq!(request["http"]["headers"][1]["value"], "europe-west1");
    }
}

/// Rien ne dit qu'un long nombre, ou un mot sous un nom qui parle, n'est qu'un réglage.
#[test]
fn a_cookie_that_may_be_a_key_is_hidden_everywhere() {
    for (cookie, value) in [
        ("lang=fr; id=1234567890", "1234567890"),
        ("lang=fr; auth_token=europe-west1", "europe-west1"),
        ("lang=fr; x=AbcdEfgh", "AbcdEfgh"),
    ] {
        let header = json!([{ "key": "Cookie", "value": cookie }]);
        let request = json!({ "url": format!("http://a.test/{value}"), "header": header });
        let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
        let url = &file(&plan, "r.yml")["http"]["url"];
        assert_eq!(url, "http://a.test/{{cookie_2}}", "{cookie}");
    }
}

/// Un nom d'hôte se lit dans l'adresse, quoi qu'on fasse : un mot de passe qui s'écrit pareil ne la rend pas illisible.
#[test]
fn a_password_that_reads_as_the_host_leaves_the_address_alone() {
    let send = |url: &str, password: &str| {
        let basic = json!({ "username": "ada", "password": password });
        let auth = json!({ "type": "basic", "basic": basic });
        let request = json!({ "url": url, "auth": auth });
        let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
        let http = &file(&plan, "r.yml")["http"];
        assert_eq!(http["auth"]["password"], "{{password}}");
        http["url"].as_str().unwrap().to_owned()
    };
    let url = "https://api.example.com:8443/v1/api.example.com";
    assert_eq!(send(url, "api.example.com"), url);
    // Une clé reste cachée, même là.
    assert_eq!(
        send("https://k7x9q2m4.test/", "k7x9q2m4.test"),
        "https://{{password}}/"
    );
}

/// Une valeur que la source a déjà nommée garde ce nom là où elle se répète, sauf s'il peut y valoir autre chose.
#[test]
fn a_declared_secret_is_cited_where_its_value_is_repeated() {
    let one = |key: &str, value: &str| json!({ "key": key, "value": value });
    let written = |variables: Value, items: Value| {
        let mut source = with_items(items);
        source["variable"] = variables;
        let plan = planned(&source);
        let secrets = plan.secrets.iter();
        let secrets = secrets.filter(|(place, _)| place.scope == "collection");
        let names: Vec<_> = secrets.map(|(place, _)| place.name.clone()).collect();
        let variables = &file(&plan, "opencollection.yml")["request"]["variables"];
        (variables[0]["value"].as_str().unwrap().to_owned(), names)
    };
    let repeated = one("salut", "voici SENT-1-abcdef en clair");
    let token = json!({ "key": "token", "value": "SENT-1-abcdef", "type": "secret" });

    let (text, names) = written(json!([repeated, token]), json!([]));
    assert_eq!(
        (text.as_str(), &names[..]),
        ("voici {{token}} en clair", &["token".to_owned()][..])
    );
    let dsn = one("dsn", "postgres://app:hunter2hunter2@db/app");
    let (text, names) = written(json!([dsn, one("password", "hunter2hunter2")]), json!([]));
    assert_eq!(
        (text.as_str(), &names[..]),
        (
            "postgres://app:{{password}}@db/app",
            &["password".to_owned()][..]
        )
    );

    // Deux lignes du même nom : aucune ne se cite elle-même.
    let mut off = token.clone();
    off["enabled"] = false.into();
    let environment = planned(&json!({ "name": "e", "values": [token, off] }));
    let variables = &file(&environment, "environments/Essai.yml")["variables"];
    assert_eq!(variables[1]["value"], "{{token_2}}");

    // Éteinte, elle ne vaut rien. Redéfinie plus bas, elle y vaut autre chose. Le dernier nom ne peut pas être cité.
    let mut off = token.clone();
    off["disabled"] = true.into();
    let folder = json!([{ "name": "d", "item": [], "variable": [one("token", "autre")] }]);
    let mut odd = token.clone();
    odd["key"] = "$token".into();
    for (token, items) in [(off, json!([])), (token, folder), (odd, json!([]))] {
        let (text, names) = written(json!([repeated, token]), items);
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(text, format!("voici {{{{{}}}}} en clair", names[1]));
        assert!(!names[1].starts_with('$') && names[1] != names[0]);
    }
}

/// Un code écrit sans guillemets est caché aussi. `true` et `null` n'en sont pas.
#[test]
fn a_number_under_a_telling_name_is_hidden() {
    let raw =
        r#"{"password": 12345678, "token":-1.5e3,"secret" : null, "n": 12345678, "pwd": true}"#;
    let body = json!({ "mode": "raw", "raw": raw });
    let request = json!({ "method": "POST", "url": "http://a.test/", "body": body });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));

    assert_eq!(
        file(&plan, "r.yml")["http"]["body"]["data"],
        r#"{"password": {{password}}, "token":{{token}},"secret" : null, "n": {{password}}, "pwd": true}"#
    );
}

/// Un mot du format n'est pas un secret, même s'il s'écrit pareil.
#[test]
fn a_banal_password_does_not_rewrite_the_format() {
    let auth = json!({ "type": "oauth2", "oauth2": {
        "grant_type": "password_credentials", "accessTokenUrl": "http://a.test/jeton",
        "username": "ada", "password": "password", "clientId": "x", "clientSecret": "resource_owner_password_credentials",
    } });
    let body = json!({ "mode": "urlencoded", "urlencoded": [{ "key": "grant_type", "value": "password" }] });
    let request =
        json!({ "method": "POST", "url": "http://a.test/password", "auth": auth, "body": body });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));

    let request = file(&plan, "r.yml");
    assert_eq!(request["http"]["url"], "http://a.test/password");
    assert_eq!(request["http"]["body"]["data"][0]["value"], "password");
    assert_eq!(
        request["http"]["auth"]["flow"],
        "resource_owner_password_credentials"
    );
    assert_eq!(
        request["http"]["auth"]["resourceOwner"]["password"],
        "{{password}}"
    );
    assert!(Request::from_value(request).issues.is_empty());
}

const TELLING: [&str; 37] = [
    "password",
    "PASSWORD",
    "mot_de_passe",
    "userPassword",
    "pwd",
    "access_token",
    "accessToken",
    "X-Auth-Token",
    "token2",
    "api_key",
    "apiKey",
    "X-API-Key",
    "apikey",
    "Ocp-Apim-Subscription-Key",
    "client_secret",
    "clientSecret",
    "private-key",
    "sig",
    "X-Amz-Signature",
    "X-Amz-Credential",
    "jwt",
    "JSESSIONID",
    "session_id",
    "PHPSESSID",
    "jeton",
    "cle_api",
    "Set-Cookie",
    "csrfmiddlewaretoken",
    "Authorization",
    "proxy-authorization",
    "X-Authorization",
    "Cookie",
    "auth",
    "X-Auth",
    "bearer",
    "X-Csrf",
    "_xsrf",
];

/// Ils n'en ont que l'air.
const SILENT: [&str; 33] = [
    "token_limit",
    "tokenExpiresOn",
    "token_exp",
    "password_reset_email",
    "token_endpoint",
    "token_expires_at",
    "secret_name",
    "password_min_length",
    "apiKeyHeader",
    "auth_server",
    "sessionTimeout",
    "cookie_domain",
    "page_token_prod",
    "",
    "-",
    "key",
    "token_type",
    "tokenUrl",
    "expires_in",
    "passenger",
    "secretary",
    "keyboard",
    "page_token",
    "nextPageToken",
    "continuation-token",
    "id",
    "author",
    "Accept",
    "X-Client",
    "authority",
    "cookies_enabled",
    "tokens_count",
    "design",
];

#[test]
fn a_name_tells_or_not() {
    for name in TELLING {
        assert!(is_telling(name), "{name}");
    }
    for name in SILENT {
        assert!(!is_telling(name), "{name}");
    }
}

/// Le mot qui parle n'est pas toujours le dernier : `token_prod`, `API_KEY_DEV`. Ni un nom ni un type ne le dit alors : tout finirait en
/// clair dans le dépôt.
#[test]
fn a_telling_word_followed_by_another_still_hides_the_value() {
    let names = [
        "token_prod",
        "API_KEY_DEV",
        "password_admin",
        "client_secret_b2c",
        "accessTokenUser",
        "secretkey",
        "authkey",
        "mdp",
        "mdp_recette",
        "x-functions-key",
        "tokenId",
        "signing_key",
    ];
    let one = |(rank, name): (usize, &&str)| json!({ "key": name, "value": format!("SENT-{rank:05}-abcdef"), "type": "default" });
    let values: Vec<_> = names.iter().enumerate().map(one).collect();
    let shown = shown(&planned(&json!({ "name": "Prod", "values": values })));
    assert!(!shown.contains("SENT"), "{shown}");
}
