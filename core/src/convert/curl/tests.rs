//! Commandes curl : ce qu'on en lit. `proof` compare ce qui part à ce que curl envoie.

mod proof;
mod secrecy;

use super::*;

fn read(text: &str) -> Curl {
    curl(text).unwrap_or_else(|| panic!("aucune commande dans {text:?}"))
}

/// Raisons, sous la forme `import.curl_option option=--netrc`.
fn reasons(text: &str) -> Vec<String> {
    let reasons = read(text).line.reasons;
    reasons.iter().map(ToString::to_string).collect()
}

fn http(text: &str) -> Value {
    read(text).request["http"].take()
}

#[test]
fn a_text_without_a_command_or_an_address_gives_nothing() {
    for text in [
        "",
        "   ",
        "GET http://a.test/",
        "curl",
        "curl -s",
        "curl -H",
        "curl ''",
        "curl -d @",
        "wget http://a.test/ # curl",
        "curly http://a.test/",
        "\u{feff}",
        "$ ",
    ] {
        assert!(curl(text).is_none(), "{text:?}");
    }
}

/// Aucun fichier ne pourrait la garder.
#[test]
fn an_endless_command_is_not_read() {
    let text = format!("curl http://a.test/ -d {}", "x".repeat(yaml::MAX_BYTES));
    assert!(curl(&text).is_none());
}

#[test]
fn a_command_becomes_a_request_that_bruno_would_write() {
    let read = read("curl 'https://a.test/u?x=1&y' -H 'Accept: text/html' -d a=1 -m 2.5 -k");

    assert_eq!(
        crate::yaml::emit(&read.request).unwrap(),
        "info:\n  type: http\n\nhttp:\n  method: POST\n  url: https://a.test/u?x=1&y\n  headers:\n    - name: Accept\n      value: \
         text/html\n  params:\n    - name: x\n      value: \"1\"\n      type: query\n    - name: y\n      value: \"\"\n      \
         type: query\n  body:\n    type: form-urlencoded\n    data:\n      - name: a\n        value: \"1\"\n\nsettings:\n  \
         encodeUrl: false\n  timeout: 2500\n  followRedirects: false\n  forwardAuthorizationHeader: false\n"
    );
    assert!(read.insecure);
    assert_eq!(read.line.status, ImportStatus::Converted);
    assert!(read.line.request && read.line.target.is_none());
}

/// Une option à valeur qu'on ne connaîtrait pas ferait prendre sa valeur pour une adresse.
#[test]
fn an_option_without_equivalent_is_reported_and_its_value_is_not_an_address() {
    let options = [
        ("--cacert ca.pem", "--cacert"),
        ("-o sortie.json", "--output"),
        ("-osortie.json", "--output"),
        ("-E cert.pem:PHRASE", "--cert"),
        ("--pass PHRASE", "--pass"),
        ("--resolve a.test:443:127.0.0.1", "--resolve"),
        ("--netrc", "--netrc"),
        ("-K autre.txt", "--config"),
        ("--retry 3", "--retry"),
        ("--connect-timeout 5", "--connect-timeout"),
        ("-c bocal.txt", "--cookie-jar"),
        ("-b bocal.txt", "--cookie @"),
        ("-H @entetes.txt", "--header @"),
        ("--data-urlencode nom@valeur.txt", "--data-urlencode @"),
        ("--unix-socket /run/x.sock", "--unix-socket"),
        ("--demain", "--demain"),
        ("-é", "-é"),
        ("-F 'a=<PHRASE'", "--form <"),
        ("-F 'a=@b;filename=PHRASE'", "--form ;filename="),
    ];
    for (option, name) in options {
        let text = format!("curl {option} http://a.test/x");
        let read = read(&text);
        let reasons: Vec<_> = read.line.reasons.iter().map(ToString::to_string).collect();
        assert_eq!(read.request["http"]["url"], "http://a.test/x", "{option}");
        assert!(
            reasons.contains(&format!("import.curl_option option={name}")),
            "{option} : {reasons:?}"
        );
        assert!(!format!("{reasons:?}").contains("PHRASE"), "{reasons:?}");
        assert_eq!(read.line.status, ImportStatus::Degraded);
    }
}

#[test]
fn what_only_changes_the_display_is_not_reported() {
    let text =
        "curl -sSvi -f# -N --compressed --fail-with-body --no-progress-meter -L http://a.test/";
    assert_eq!(reasons(text), [""; 0]);
}

/// `curl --help all` de cette machine, si c'est la version relevée.
#[test]
fn the_table_of_options_is_that_of_curl() {
    let curl = |args: &[&str]| {
        let done = std::process::Command::new("curl").args(args).output();
        done.map(|done| String::from_utf8_lossy(&done.stdout).into_owned())
            .unwrap_or_default()
    };
    // Une autre version a d'autres options, et l'aide de la 8.5 oublie la valeur de `--haproxy-clientip`.
    if !curl(&["--version"]).starts_with("curl 8.14.1 ") {
        return eprintln!("SAUTÉ : curl 8.14.1 absent");
    }
    let help = curl(&["--help", "all"]);
    let mut count = 0;
    for line in help.lines() {
        let Some((letters, rest)) = line.split_once("--") else {
            continue;
        };
        let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let Some(known) = options::long(name).filter(|known| known.name == name) else {
            panic!("{name} : inconnue de la table");
        };
        assert_eq!(known.has_value, rest.starts_with('<'), "{name}");
        if let Some(letter) = letters.trim().strip_prefix('-') {
            let letter = letter.trim_end_matches(',');
            let value = if known.has_value { "-Lvaleur" } else { "" };
            let args = options::read(vec![format!("-{letter}{value}")]);
            let [Arg::Option { known: found, .. }] = args.as_slice() else {
                panic!("-{letter}");
            };
            assert_eq!(found.name, name);
        }
        count += 1;
    }
    assert!(count > 200, "{count} options lues");
}

#[test]
fn long_options_may_be_shortened_or_glued_to_their_value() {
    assert_eq!(
        http("curl --heade 'X: 1' http://a.test/")["headers"][0]["name"],
        "X"
    );
    assert_eq!(http("curl --request=PUT http://a.test/")["method"], "PUT");
    assert!(read("curl --insec http://a.test/").insecure);
    // Plusieurs options commencent ainsi : curl refusait aussi.
    assert_eq!(reasons("curl --data-u x=1 http://a.test/"), [""; 0]);
    assert_eq!(
        reasons("curl --dat x http://a.test/"),
        ["import.curl_option option=--dat"]
    );
}

/// Rien ne dit si le mot qui suit une option inconnue est sa valeur : une autre adresse passe devant.
#[test]
fn the_value_of_an_unknown_option_is_not_the_address() {
    for (text, option) in [
        ("curl --Header 'Authorization: Bearer x' a.test", "--Header"),
        (
            "curl --expand-header 'Authorization: Bearer x' a.test",
            "--expand-header",
        ),
        ("curl a.test --expand-data http://b.test/", "--expand-data"),
        ("curl --demain a.test", "--demain"),
        // Une adresse, à coup sûr : leur valeur est déjà lue.
        ("curl --demain=x a.test", "--demain"),
    ] {
        assert_eq!(http(text)["url"], "a.test", "{text}");
        assert_eq!(
            reasons(text),
            [format!("import.curl_option option={option}")],
            "{text}"
        );
    }
    assert!(curl("curl --Header 'Authorization: Bearer x'").is_none());
    // Seule, elle est prise : curl y remplacerait ses propres variables, que nous ne lisons pas.
    assert_eq!(
        http("curl --expand-url 'http://a.test/{{x}}'")["url"],
        "http://a.test/{{x}}"
    );
    for option in ["--expand-header 'X-A: 1'", "--demain=x"] {
        let text = format!("curl {option} a.test b.test");
        assert_eq!(http(&text)["url"], "a.test", "{text}");
        assert_eq!(reasons(&text)[1], "import.curl_addresses", "{text}");
    }
}

#[test]
fn the_shell_replaces_nothing_and_what_it_would_have_is_reported() {
    let text = "curl \"http://a.test/$ID\" -H \"X-Un: $(cat jeton.txt | tr 'a' \"b\")\" -H 'X-Deux: $NON' -d ${CORPS} -H \"X-Trois: `date`\" -d 5$";
    let read = read(text);

    assert_eq!(read.request["http"]["url"], "http://a.test/$ID");
    let headers = &read.request["http"]["headers"];
    assert_eq!(headers[0]["value"], "$(cat jeton.txt | tr 'a' \"b\")");
    assert_eq!(headers[1]["value"], "$NON");
    assert_eq!(headers[2]["value"], "`date`");
    assert_eq!(read.request["http"]["body"]["data"], "${CORPS}&5$");
    let names = ["$ID", "$(…)", "${…}", "`…`"];
    let expected = names.map(|name| format!("import.curl_shell name={name}"));
    assert_eq!(
        read.line
            .reasons
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        expected
    );

    let cmd = "curl.exe \"http://a.test/%20a%20?u=%USERNAME%\"";
    assert_eq!(http(cmd)["url"], "http://a.test/%20a%20?u=%USERNAME%");
    assert_eq!(reasons(cmd), ["import.curl_shell name=%USERNAME%"]);
}

#[test]
fn only_the_first_command_and_the_first_address_are_taken() {
    for text in [
        "curl http://a.test/ ; curl http://b.test/",
        "curl http://a.test/ && rm -rf /",
        "curl http://a.test/ | jq .",
        "curl http://a.test/ > sortie.json",
        "curl http://a.test/ &\ncurl http://b.test/",
        "curl http://a.test/\ncurl http://b.test/",
        "export X=1\ncurl http://a.test/",
        "curl ^\"http://a.test/^\" ^\n  -s &\r\ncurl ^\"http://b.test/^\"",
    ] {
        assert_eq!(http(text)["url"], "http://a.test/", "{text}");
        assert_eq!(reasons(text), ["import.curl_rest"], "{text}");
    }
    assert_eq!(
        reasons("curl http://a.test/ 2>/dev/null"),
        ["import.curl_rest"]
    );
    assert_eq!(
        reasons("curl http://a.test/ # un commentaire ; curl x"),
        [""; 0]
    );
    assert_eq!(
        reasons("curl http://a.test/ http://b.test/"),
        ["import.curl_addresses"]
    );
    assert_eq!(
        reasons("curl http://a.test/ --next -d 1 http://b.test/"),
        ["import.curl_option option=--next"]
    );
    assert_eq!(
        http("curl http://a.test/ --next -d 1 http://b.test/")["method"],
        "GET"
    );
}

#[test]
fn a_prompt_a_path_and_odd_blanks_are_accepted_before_the_command() {
    for text in [
        "$ curl http://a.test/",
        "> curl http://a.test/",
        "\u{feff}\u{a0}curl\u{a0}http://a.test/",
        "/usr/local/bin/curl http://a.test/",
        "C:\\Windows\\System32\\curl.exe http://a.test/",
        "\"C:\\Program Files\\curl\\curl.exe\" http://a.test/",
        "CURL.EXE http://a.test/",
        "sudo curl http://a.test/",
        "\n\n  curl http://a.test/\n",
    ] {
        assert_eq!(http(text)["url"], "http://a.test/", "{text}");
        assert_eq!(reasons(text), [""; 0], "{text}");
    }
}

/// `{{nom}}` dans l'adresse : curl la refuserait. La commande vient d'un outil qui laisse ses variables.
#[test]
fn variables_of_a_template_stay_variables() {
    let read = read(
        "curl '{{base}}/a?t={{t}}' -H 'Authorization: Bearer {{jeton}}' -d '{\"token\":\"{{x}}\"}'",
    );

    assert_eq!(read.request["http"]["url"], "{{base}}/a?t={{t}}");
    assert_eq!(
        read.request["http"]["headers"][0]["value"],
        "Bearer {{jeton}}"
    );
    assert_eq!(
        read.request["http"]["body"]["data"],
        "{\"token\":\"{{x}}\"}"
    );
    assert!(read.request["runtime"].is_null() && read.secrets.is_empty());
    // Écrite par n'importe qui, cette commande peut citer un secret de la collection où elle est collée.
    let names = ["base", "t", "jeton", "x"];
    let expected = names.map(|name| format!("import.variable name={{{{{name}}}}}"));
    let reasons: Vec<_> = read.line.reasons.iter().map(ToString::to_string).collect();
    assert_eq!(reasons, expected);
}

#[test]
fn a_dynamic_variable_of_a_template_is_reported() {
    assert_eq!(
        reasons("curl '{{base}}/{{$guid}}/{{$randomCity}}'"),
        [
            "import.variable name={{base}}",
            "import.dynamic name={{$randomCity}}"
        ]
    );
}

/// Un nom déjà cité par le modèle n'est pas repris : la variable de l'utilisateur prendrait la valeur du secret.
#[test]
fn a_secret_never_takes_a_name_the_command_uses() {
    let read = read(
        "curl '{{base}}/a?u={{token}}' -H 'Authorization: Bearer abcdef' -b 'cookie={{cookie}}; s=1'",
    );

    let headers = &read.request["http"]["headers"];
    assert_eq!(headers[0]["value"], "Bearer {{token_2}}");
    assert_eq!(headers[1]["value"], "{{cookie_2}}{{cookie}}{{cookie_3}}");
    let names: Vec<_> = read
        .secrets
        .iter()
        .map(|(name, secret)| (name.as_str(), secret.expose()))
        .collect();
    assert_eq!(
        names,
        [
            ("token_2", "abcdef"),
            ("cookie_2", "cookie="),
            ("cookie_3", "; s=1")
        ]
    );
}

const SENTINEL: &str = "S3nt!ne lle+é";
/// La même, dans une adresse ou un formulaire.
const ENCODED: &str = "S3nt%21ne%20lle%2B%C3%A9";

const SECRET_COMMANDS: [&str; 42] = [
    r#"-H 'Authorization: Bearer SENTINELLE'"#,
    r#"-H 'authorization: SENTINELLE'"#,
    r#"-H 'Proxy-Authorization: Basic SENTINELLE'"#,
    r#"-H 'Cookie: a=SENTINELLE'"#,
    r#"-b 'a=SENTINELLE; b=2'"#,
    r#"-u 'ada:SENTINELLE'"#,
    r#"-u 'SENTINELLE:'"#,
    r#"--digest -u 'ada:SENTINELLE'"#,
    r#"--ntlm -u 'D\ada:SENTINELLE'"#,
    r#"--aws-sigv4 aws:amz:eu-west-3:s3 -u 'id:SENTINELLE'"#,
    r#"--oauth2-bearer 'SENTINELLE'"#,
    r#"-H 'X-Api-Key: SENTINELLE'"#,
    r#"-H 'Ocp-Apim-Subscription-Key: SENTINELLE'"#,
    r#"-H 'X-Auth-Token: SENTINELLE'"#,
    r#"-d 'grant=x&client_secret=ENCODEE'"#,
    r#"-d 'password=SENTINELLE&x=non canonique'"#,
    r#"--json '{"a":{"accessToken" : "SENTINELLE"}}'"#,
    r#"-F 'password=SENTINELLE'"#,
    r#"-F 'password=SENTINELLE;type=text/plain'"#,
    r#"--data-urlencode 'api_key=SENTINELLE'"#,
    r#"-G --data-urlencode 'api_key=SENTINELLE'"#,
    r#"--url-query 'sig=SENTINELLE'"#,
    r#"-x 'http://ada:ENCODEE@proxy.test:3128'"#,
    r#"-x proxy.test -U 'ada:SENTINELLE'"#,
    r#"-e 'http://ada:ENCODEE@b.test/'"#,
    r#"-d '{"rappel":"https://ada:ENCODEE@b.test/"}'"#,
    r#"-E 'cert.pem:SENTINELLE'"#,
    r#"--proxy-pass 'SENTINELLE'"#,
    r#"-H 'Authorization: Bearer x' -u 'ada:SENTINELLE'"#,
    r#"--negotiate -u 'ada:SENTINELLE'"#,
    r#"http://b.test/?token=ENCODEE"#,
    r#"-H 'Authorization:' -u 'ada:SENTINELLE'"#,
    r#"-F 'authorization=Bearer SENTINELLE'"#,
    r#"-F 'cookie=sid=SENTINELLE'"#,
    r#"-H 'X-Authorization: Bearer SENTINELLE'"#,
    r#"-H 'X-Auth: SENTINELLE'"#,
    r#"-d 'dsn=postgres://app:ENCODEE@db.test/app'"#,
    r#"-H 'Authorization: Bearer SENTINELLE' -H 'X-Debug: SENTINELLE' -d '{"echo":"ENCODEE"}'"#,
    r#"-b 'a=SENTINELLE' -H 'X-Debug: SENTINELLE'"#,
    r#"-x 'http://ada:SENTINELLE/x@proxy.test:3128'"#,
    r#"--Header 'Authorization: Bearer SENTINELLE'"#,
    r#"--expand-header 'Authorization: Bearer SENTINELLE'"#,
];

/// Chaque endroit d'une commande où un secret peut se trouver, et ce qui en sort.
#[test]
fn no_secret_reaches_the_request_or_the_report() {
    for command in SECRET_COMMANDS {
        let command = command
            .replace("SENTINELLE", SENTINEL)
            .replace("ENCODEE", ENCODED);
        let read = read(&format!("curl http://a.test/ {command}"));
        let mut shown = read.request.to_string() + &serde_json::to_string(&read.line).unwrap();
        if let Some(proxy) = &read.proxy {
            shown += &proxy.value.to_string();
        }
        for form in [SENTINEL, ENCODED, "S3nt", "s3nt", "lle+"] {
            assert!(!shown.contains(form), "{command} : {shown}");
        }
        assert_eq!(
            crate::sensitive::in_clear(&read.request),
            [""; 0],
            "{command}"
        );
    }
}

#[test]
fn no_secret_stays_in_the_address() {
    for (address, secret) in [
        ("http://ada:ENCODEE@a.test/", SENTINEL),
        ("http://ENCODEE@a.test/", SENTINEL),
        ("http://a.test/?x=1&access_token=ENCODEE#f", ENCODED),
        ("http://a.test/?key=ENCODEE", ENCODED),
        // Sans schéma, le `://` d'un paramètre n'en annonce pas un.
        ("a.test/?access_token=ENCODEE&next=https://b.test/", ENCODED),
        ("ada:ENCODEE@a.test/?next=http://b.test/", SENTINEL),
        ("a.test/?cb=https://ada:ENCODEE@b.test/", ENCODED),
    ] {
        let read = read(&format!("curl '{}'", address.replace("ENCODEE", ENCODED)));
        let shown = format!("{} {:?}", read.request, read.line);
        assert!(!shown.contains("S3nt"), "{shown}");
        assert!(read.line.reasons.is_empty(), "{shown}");
        assert_eq!(read.secrets[0].1.expose(), secret);
        assert_eq!(
            read.secrets.len(),
            1,
            "une seule variable, dans l'adresse et le tableau"
        );
    }
}

/// Dans un paramètre, `&nom=` ferme l'adresse. Un `&` seul peut être dans le mot de passe.
#[test]
fn a_password_keeps_its_ampersand() {
    let read = read("curl http://a.test/ -d 'dsn=mysql://app:m&t@db.test/app&mail=ada@b.test'");
    assert_eq!(
        read.request["http"]["body"]["data"],
        "dsn=mysql://app:{{password}}@db.test/app&mail=ada@b.test"
    );
    assert_eq!(read.secrets[0].1.expose(), "m&t");
}

/// curl demanderait le mot de passe : ici aussi, la variable est déclarée et sans valeur.
#[test]
fn a_password_left_out_stays_to_be_asked() {
    let read = read("curl -u ada http://a.test/");

    assert_eq!(
        read.request["http"]["auth"],
        json!({ "type": "basic", "username": "ada", "password": "{{password}}" })
    );
    assert_eq!(
        read.request["runtime"]["variables"],
        json!([{ "secret": true, "name": "password" }])
    );
    assert!(read.secrets.is_empty());
}

#[test]
fn other_authentications_are_written_and_need_no_note() {
    let ntlm = read("curl --ntlm -u 'ATELIER\\ada:x' http://a.test/");
    assert_eq!(
        ntlm.request["http"]["auth"],
        json!({ "type": "ntlm", "username": "ada", "password": "{{password}}", "domain": "ATELIER" })
    );
    assert!(ntlm.line.reasons.is_empty());
    let aws = http("curl --aws-sigv4 aws:amz:eu-west-3:execute-api -u ID:x http://a.test/");
    assert_eq!(
        aws["auth"],
        json!({ "type": "awsv4", "accessKeyId": "ID", "secretAccessKey": "{{secret_access_key}}", "service": "execute-api", "region": "eu-west-3" })
    );
    // Sans nom : la session ouverte.
    let session = http("curl --negotiate -u : http://a.test/");
    let expected = json!({ "type": "ntlm", "domain": "negotiate:" });
    assert_eq!(session["auth"], expected);
    let typed = http("curl --negotiate -u ada@A.TEST:x http://a.test/");
    let expected = json!({ "type": "ntlm", "username": "ada@A.TEST", "password": "{{password}}", "domain": "negotiate:" });
    assert_eq!(typed["auth"], expected);
}

#[test]
fn a_file_is_named_and_never_read() {
    // Il existe : le lire serait possible.
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), "CONTENU").unwrap();
    let path = file.path().to_str().unwrap().replace('\\', "/");
    for option in [
        "-d @",
        "--data-binary @",
        "--json @",
        "-T ",
        "-F f=@",
        "-b ",
        "-H @",
        "-K ",
        "--data-urlencode @",
    ] {
        let read = read(&format!("curl {option}{path} http://a.test/"));
        let shown = format!("{} {:?}", read.request, read.line);
        assert!(!shown.contains("CONTENU"), "{option}");
        assert_eq!(read.line.status, ImportStatus::Degraded, "{option}");
    }
    let body = &http("curl -d @corps.txt http://a.test/")["body"];
    assert_eq!(
        *body,
        json!({ "type": "file", "data": [{ "filePath": "corps.txt", "contentType": FORM, "selected": true }] })
    );
    assert_eq!(
        reasons("curl -d @corps.txt http://a.test/"),
        [
            "import.file path=corps.txt",
            "import.curl_lines path=corps.txt"
        ]
    );
}

const FORM: &str = "application/x-www-form-urlencoded";

#[test]
fn a_proxy_is_given_apart_and_announced() {
    let read =
        read("curl -x socks5h://ada:mot@proxy.test --noproxy interne.test,::1 http://a.test/");
    let proxy = read.proxy.unwrap();

    assert_eq!(
        proxy.value,
        json!({ "inherit": false, "config": { "protocol": "socks5", "hostname": "proxy.test", "port": "1080",
            "auth": { "username": "ada", "password": "{{proxy_password}}" }, "bypassProxy": "interne.test,::1" } })
    );
    assert_eq!(proxy.password.unwrap().1.expose(), "mot");
    assert_eq!(
        read.line.reasons[0].to_string(),
        "import.curl_proxy proxy=proxy.test:1080"
    );
    assert!(!read.request.to_string().contains("proxy"));
    assert!(self::read("curl -x '' http://a.test/").proxy.is_none());
}

/// Un `/` non encodé dans le mot de passe coupe l'adresse : ce qui reste n'est ni un hôte ni un port.
#[test]
fn a_malformed_proxy_is_neither_written_nor_quoted() {
    for proxy in [
        "http://ada:mot/x@proxy.test:3128",
        "http://ada:12/x@proxy.test:3128",
        "http://mot/x@proxy.test",
        "proxy.test:mot",
        // Pour curl, ce n'est pas une variable. Ici, c'en serait une.
        "http://{{cle}}.test:3128",
        "http://{{cle}}@proxy.test:3128",
    ] {
        let read = read(&format!("curl -x '{proxy}' http://a.test/"));
        assert!(read.proxy.is_none(), "{proxy}");
        let reasons: Vec<_> = read.line.reasons.iter().map(ToString::to_string).collect();
        assert_eq!(reasons, ["import.curl_option option=--proxy"], "{proxy}");
    }
}

/// curl garde la méthode écrite et retire le corps ; un navigateur, et `net`, font autrement.
#[test]
fn a_written_method_that_a_redirection_would_change_is_reported() {
    for text in [
        "curl -L -X POST http://a.test/",
        "curl -L -X PUT http://a.test/ -d a=1",
        "curl -L -X GET http://a.test/ -d a=1",
        "curl -L -X DELETE http://a.test/",
    ] {
        assert_eq!(reasons(text), ["import.curl_redirect"], "{text}");
    }
    for text in [
        "curl -X POST http://a.test/ -d a=1",
        "curl -L http://a.test/ -d a=1",
        "curl -L -X GET http://a.test/",
        "curl -L -X HEAD http://a.test/",
    ] {
        assert_eq!(reasons(text), [""; 0], "{text}");
    }
}

/// Une ligne de PowerShell se reconnaît à ses guillemets échappés. Un accent grave du SQL, dans cmd, reste ce qu'il est.
#[test]
fn a_single_line_of_powershell_is_not_read_as_cmd() {
    let data = |text: &str| http(text)["body"]["data"].clone();
    assert_eq!(
        data("curl.exe \"http://a.test/\" -d \"{`\"a`\": [`\"b`\"]}\""),
        "{\"a\": [\"b\"]}"
    );
    assert_eq!(
        data("curl.exe \"http://a.test/\" -d \"{\\`\"a\\`\": 1}\""),
        "{\"a\": 1}"
    );
    assert_eq!(
        data("curl.exe \"http://a.test/\" -d \"select `a` from `b`\" -s"),
        "select `a` from `b`"
    );
}

/// `$env:NOM` n'existe que dans PowerShell. Dans cmd, `$NOM` est du texte.
#[test]
fn a_variable_of_powershell_is_reported_on_a_single_line() {
    for (name, expected) in [
        ("$env:TOKEN", "$env:TOKEN"),
        ("$Env:X_1", "$Env:X_1"),
        ("${env:TOKEN}", "${…}"),
    ] {
        let text = format!("curl.exe -H \"X-A: 1 {name}/é\" http://a.test/");
        assert_eq!(http(&text)["headers"][0]["value"], format!("1 {name}/é"));
        assert_eq!(
            reasons(&text),
            [format!("import.curl_shell name={expected}")]
        );
    }
    assert_eq!(
        reasons("curl.exe -H \"X-A: $HOME\" http://a.test/"),
        [""; 0]
    );
    let read = read("curl.exe -H \"Authorization: Bearer $env:TOKEN\" http://a.test/");
    assert_eq!(read.secrets[0].1.expose(), "$env:TOKEN");
    assert_eq!(read.line.status, ImportStatus::Degraded);
}

/// Un corps n'est pas toujours d'une seule ligne.
#[test]
fn a_secret_on_a_later_line_of_the_body_is_hidden() {
    let read =
        read("curl http://a.test/ --data-binary $'user=ada\\npassword=S3nt-1\\ntoken=S3nt-2'");
    assert_eq!(
        read.request["http"]["body"]["data"],
        "user=ada\npassword={{password}}\ntoken={{token}}"
    );
    assert_eq!(read.secrets.len(), 2);
}

/// Copie d'un navigateur, dont un cookie répète la région et le fuseau de l'adresse.
#[test]
fn a_browser_copy_keeps_a_readable_address() {
    let url = "http://a.test/fr-FR/products?region=eu-west-3&tz=Europe/Paris";
    let read = read(&format!(
        "curl '{url}' -b 'locale=fr-FR; region=eu-west-3; tz=Europe/Paris; sid=abc123def456'"
    ));
    assert_eq!(read.request["http"]["url"], url);
    assert_eq!(read.request["http"]["params"][1]["value"], "Europe/Paris");
    assert_eq!(read.secrets.len(), 1);
}

#[test]
fn patterns_versions_and_lost_methods_are_reported() {
    assert_eq!(
        reasons("curl 'http://a.test/{un,deux}'"),
        ["import.curl_pattern"]
    );
    assert_eq!(
        reasons("curl 'http://a.test/[1-3]'"),
        ["import.curl_pattern"]
    );
    assert_eq!(reasons("curl 'http://[::1]:80/a'"), [""; 0]);
    assert_eq!(reasons("curl -g 'http://a.test/{un}'"), [""; 0]);
    assert_eq!(
        reasons("curl --http1.1 http://a.test/"),
        ["import.curl_version option=--http1.1"]
    );
    assert_eq!(
        reasons("curl -X purge http://a.test/"),
        ["import.curl_option option=--request purge"]
    );
    assert_eq!(reasons("curl ftp://a.test/"), ["import.protocol type=ftp"]);
    assert_eq!(
        reasons("curl http://a.test/ -d $'\\xff'"),
        ["import.curl_bytes"]
    );
}

/// Quel que soit le texte collé : ni panique, ni attente.
mod chance {
    use super::*;
    use proptest::prelude::*;

    fn word() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => "[ -~\n\r\té'\"\\\\^$`{}\\[\\]%&;|<>@=:]{0,12}",
            2 => proptest::sample::select(vec![
                "curl", "curl.exe", "-H", "-d", "-F", "-u", "-x", "-b", "-T", "-G", "--json", "--data-urlencode",
                "--url-query", "http://a.test/", "http://u:p@h/", "{{a}}", "$'\\ud83d", "$(", "${", "^\"", "@f", ";type=",
                "--aws-sigv4", "--ntlm", "\\\n", "^\n", "`\n",
            ]).prop_map(str::to_owned),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_000))]

        #[test]
        fn any_text_is_read(words in prop::collection::vec(word(), 0..12), separator in "[ \n]") {
            let text = format!("curl {}", words.join(&separator));
            if let Some(read) = curl(&text) {
                prop_assert!(crate::yaml::emit(&read.request).is_ok());
                prop_assert_eq!(crate::sensitive::in_clear(&read.request), Vec::<String>::new());
                let parsed = Request::from_value(&read.request);
                prop_assert!(parsed.issues.is_empty(), "{:?}", parsed.issues);
            }
        }
    }

    #[test]
    fn a_long_command_is_read_in_a_linear_time() {
        for part in [
            "$'",
            "\"",
            "$(",
            "\\",
            "'",
            "^",
            "{{",
            "-H a:b ",
            "://@",
            "token=x&",
            "\"token\":\"",
            "a=1&",
            "?token=a",
            "password=a;",
            "a://b:c@",
            "=http://a&b",
            " token=\"",
            "\ntoken=a&",
            "token=\\\"' ",
            "=a token = ",
        ] {
            let text = format!(
                "curl http://a.test/ -d {}",
                part.repeat(400_000 / part.len())
            );
            let start = std::time::Instant::now();
            curl(&text);
            curl(&text.replace("curl", "curl.exe"));
            // Quelques dixièmes de seconde ; au carré de la longueur, des heures.
            assert!(start.elapsed().as_secs() < 60, "{part}");
        }
    }
}
