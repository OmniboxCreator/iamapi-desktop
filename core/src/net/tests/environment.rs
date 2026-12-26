//! Proxy du système : variables d'environnement, réglages de Windows, exclusions.

use super::*;
use crate::request::{ManualProxy, ProxyKind};
use crate::vault::Secret;
use proxy::{WindowsSettings, from_environment, from_script, from_windows, is_bypassed, sources};
use servers::{OK, http_proxy, next, replying};

/// `genre hôte:port compte`, sans jamais afficher de mot de passe hors des tests.
fn describe(proxy: Option<ManualProxy>) -> String {
    let Some(proxy) = proxy else {
        return "direct".to_owned();
    };
    let account = proxy.credentials.as_ref();
    let account = account.map(|(user, word)| format!(" {user}:{}", word.expose()));
    let account = account.unwrap_or_default();
    format!("{:?} {}:{}{account}", proxy.kind, proxy.host, proxy.port)
}

fn from_variables(variables: &[(&str, &str)], tls: bool) -> Result<Option<ManualProxy>> {
    let read = |name: &str| {
        let found = variables.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| (*value).to_owned())
    };
    from_environment(&read, tls)
}

#[test]
fn variables_are_read_in_both_cases_and_in_order() {
    let http = ("HTTP_PROXY", "http://grand:1");
    let https = ("https_proxy", "http://petit:2");
    let all = ("ALL_PROXY", "socks5://tout:3");
    for (variables, plain, secure) in [
        (vec![], "direct", "direct"),
        (vec![http], "Http grand:1", "direct"),
        (vec![https], "direct", "Http petit:2"),
        (vec![http, https, all], "Http grand:1", "Http petit:2"),
        (vec![all], "Socks5 tout:3", "Socks5 tout:3"),
        (vec![("http_proxy", "h:9"), http], "Http h:9", "direct"),
        (vec![("http_proxy", " "), http], "Http grand:1", "direct"),
        (vec![("all_proxy", "h")], "Http h:80", "Http h:80"),
    ] {
        let found = |tls| describe(from_variables(&variables, tls).unwrap());
        assert_eq!(found(false), plain, "{variables:?}");
        assert_eq!(found(true), secure, "{variables:?}");
    }
}

/// Un serveur ou un proxy peut les renvoyer, et une redirection peut passer de l'un à l'autre. Un nom sans mot de passe
/// est un jeton.
#[test]
fn the_accounts_of_both_proxies_are_to_be_hidden() {
    let read = |name: &str| match name {
        "http_proxy" => Some("http://ada:p%40ss@a:1".to_owned()),
        "HTTPS_PROXY" => Some("jeton-b@b:2".to_owned()),
        _ => None,
    };
    let secrets = proxy::accounts(&read);
    let secrets: Vec<_> = secrets.iter().map(Secret::expose).collect();
    assert_eq!(secrets, ["p@ss", "ada:p@ss", "jeton-b"]);
    assert!(proxy::accounts(&|_| None).is_empty());
}

#[test]
fn proxy_address_forms_are_understood() {
    for (value, expected) in [
        ("hote", "Http hote:80"),
        ("hote:3128", "Http hote:3128"),
        ("http://hote/", "Http hote:80"),
        ("https://hote", "Https hote:443"),
        ("socks4://hote", "Socks4 hote:1080"),
        ("socks4a://hote:9", "Socks4 hote:9"),
        ("socks5h://hote:9", "Socks5 hote:9"),
        ("http://[::1]:8080", "Http [::1]:8080"),
        ("http://moi:p%40s%3As@hote:1", "Http hote:1 moi:p@s:s"),
        ("socks5://moi@hote:1", "Socks5 hote:1 moi:"),
    ] {
        let found = from_variables(&[("all_proxy", value)], false).unwrap();
        assert_eq!(describe(found), expected, "{value}");
    }
}

/// L'erreur nomme la variable, jamais sa valeur : elle peut contenir un mot de passe.
#[test]
fn unreadable_variable_is_named_but_not_cited() {
    for value in [
        "ftp://hote",
        "http://moi:s3cr3t@",
        "http://moi:s3cr3t@h:port",
    ] {
        let error = from_variables(&[("HTTPS_PROXY", value)], true)
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "net.proxy_variable name=HTTPS_PROXY");
    }
}

#[test]
fn windows_settings_are_understood() {
    let choose = |server: &str, script: &str, url: &str| {
        let settings = WindowsSettings {
            detects: true,
            server: server.to_owned(),
            bypass: "*.interne.test;<local>".to_owned(),
            script: script.to_owned(),
        };
        from_windows(&settings, &Endpoint::parse(url).unwrap().0)
    };
    let shown = |found: Result<proxy::Sources>| match found {
        Ok(found) => describe(found.fixed.map(|(proxy, _)| proxy)),
        Err(error) => error.to_string(),
    };
    let (plain, secure) = ("http://a.test/", "https://a.test/");
    let several = "http=un:1;https=deux:2;socks=trois:3";
    for (server, url, expected) in [
        ("hote:8080", plain, "Http hote:8080"),
        ("hote:8080", secure, "Http hote:8080"),
        ("", plain, "direct"),
        (several, plain, "Http un:1"),
        (several, secure, "Http deux:2"),
        ("socks=trois:3", secure, "Socks4 trois:3"),
        ("ftp=quatre:4", secure, "direct"),
        ("a b:1", plain, "net.proxy_settings"),
    ] {
        let found = shown(choose(server, "", url));
        assert_eq!(found, expected, "{server} pour {url}");
    }
    // Tout se garde : un script passe avant le proxy fixe, qui le remplace s'il ne répond pas.
    let found = choose("hote:1", " http://pac.test/proxy.pac ", plain).unwrap();
    assert!(found.detects);
    assert_eq!(found.script.as_deref(), Some("http://pac.test/proxy.pac"));
    let (proxy, source) = found.fixed.unwrap();
    assert_eq!(proxy.bypass, ["*.interne.test", "<local>"]);
    assert_eq!(source, ProxySource::System);
    // Illisible, il n'empêche pas le script de servir.
    let found = choose("a b:1", "http://pac.test/proxy.pac", plain).unwrap();
    assert!(found.script.is_some() && found.fixed.is_none());
}

/// `PROXY` sans port vaut 80, `SOCKS` la version 4, comme dans les navigateurs.
#[test]
fn the_answer_of_a_script_is_a_list_of_proxies() {
    for (answer, expected) in [
        ("", "direct"),
        (" \n", "direct"),
        ("DIRECT", "direct"),
        ("direct ;", "direct"),
        ("PROXY un:8080", "Http un:8080"),
        ("proxy un", "Http un:80"),
        ("PROXY\tun:1; ", "Http un:1"),
        (
            "PROXY un:1; HTTPS deux; SOCKS trois ;SOCKS4 quatre:4;SOCKS5 cinq;DIRECT",
            "Http un:1, Https deux:443, Socks4 trois:1080, Socks4 quatre:4, Socks5 cinq:1080, direct",
        ),
        ("PROXY [2001:db8::1]:3128", "Http [2001:db8::1]:3128"),
        ("PROXY 10.0.0.1:3128", "Http 10.0.0.1:3128"),
        // Comme Windows : une virgule, une barre finale.
        (
            "PROXY un:1, PROXY deux:2/;PROXY trois/",
            "Http un:1, Http deux:2, Http trois:80",
        ),
        // Une entrée illisible est sautée.
        ("PROXY un:1/chemin; PROXY deux:2", "Http deux:2"),
        ("QUIC un:1; PROXY ; PROXY deux:2", "Http deux:2"),
        ("PROXY http://un:1; PROXY moi:mdp@un:1; DIRECT", "direct"),
        // Plus rien de lisible : ce n'est pas une réponse.
        ("un:8080", "illisible"),
        ("PROXY un:port", "illisible"),
        ("PROXY a b:1", "illisible"),
        ("null", "illisible"),
        (";", "illisible"),
    ] {
        let read = from_script(answer);
        let read = read.map(|list| {
            list.into_iter()
                .map(describe)
                .collect::<Vec<_>>()
                .join(", ")
        });
        let read = read.unwrap_or_else(|| "illisible".to_owned());
        assert_eq!(read, expected, "{answer:?}");
    }
    let many = "PROXY un:1;".repeat(100_000);
    assert_eq!(from_script(&many).unwrap().len(), 16);
}

/// Comme les navigateurs : un proxy chercherait ces adresses sur son propre poste.
#[test]
fn this_computer_is_never_reached_through_a_proxy() {
    let manual = proxies::manual(ProxyKind::Http, 1);
    for (url, expected) in [
        ("http://localhost:3000/", "direct"),
        ("https://app.localhost/", "direct"),
        ("http://127.0.0.2/", "direct"),
        ("http://[::1]/", "direct"),
        ("http://localhost.a.test/", "Http proxy.test:1"),
        ("http://192.168.1.1/", "Http proxy.test:1"),
    ] {
        let endpoint = Endpoint::parse(url).unwrap().0;
        let found = sources(&Proxy::Manual(manual.clone()), &endpoint).unwrap();
        let found = found.fixed.map(|(proxy, _)| proxy);
        assert_eq!(describe(found), expected, "{url}");
        // Ni enfant, ni téléchargement : un script n'est pas consulté non plus.
        let script = Proxy::Script("http://pac.test/".to_owned());
        let found = sources(&script, &endpoint).unwrap();
        assert_eq!(found.script.is_none(), expected == "direct", "{url}");
    }
}

#[test]
fn bypass_list_covers_names_domains_addresses_and_ports() {
    for (pattern, url, expected) in [
        ("*", "http://a.test/", true),
        ("a.test", "http://a.test/", true),
        ("A.Test", "http://a.test/", true),
        ("a.test", "http://sous.a.test/", true),
        ("a.test", "http://aa.test/", false),
        (".a.test", "http://sous.a.test/", true),
        (".a.test", "http://a.test/", true),
        ("*.a.test", "http://sous.a.test/", true),
        ("*.a.test", "http://a.test/", false),
        ("a.*.test", "http://a.b.test/", true),
        ("a.*.test", "http://a.test/", false),
        ("*.b.*", "http://a.b.test/", true),
        ("*b*a*", "http://a.b.test/", false),
        ("bücher.test", "http://xn--bcher-kva.test/", true),
        ("a.test:81", "http://a.test:81/", true),
        ("a.test:81", "http://a.test/", false),
        ("a.test:443", "https://a.test/", true),
        ("10.0.0.7", "http://10.0.0.7/", true),
        ("0.0.7", "http://10.0.0.7/", false),
        ("10.0.*", "http://10.0.0.7/", true),
        ("::1", "http://[::1]:9/", true),
        ("[0:0::1]:9", "http://[::1]:9/", true),
        ("[::1]:8", "http://[::1]:9/", false),
        ("<local>", "http://serveur/", true),
        ("<local>", "http://a.test/", false),
        ("", "http://a.test/", false),
    ] {
        let endpoint = Endpoint::parse(url).unwrap().0;
        let found = is_bypassed(&[pattern.to_owned()], &endpoint);
        assert_eq!(found, expected, "{pattern} pour {url}");
    }
}

/// Une liste d'exclusions hostile, venue d'une collection partagée, ne bloque pas l'envoi.
#[test]
fn many_wildcards_are_compared_quickly() {
    let pattern = format!("{}*b*", "*a".repeat(60));
    let url = format!("http://{0}.{0}.{0}/", "a".repeat(60));
    let endpoint = Endpoint::parse(&url).unwrap().0;
    assert!(!is_bypassed(&[pattern], &endpoint));
}

/// Modifier l'environnement du processus est `unsafe` : le test se relance lui-même avec les bonnes
/// variables, et c'est ce second passage qui envoie.
#[tokio::test]
async fn system_proxy_comes_from_the_environment() {
    const PORT: &str = "IAMAPI_TEST_SERVEUR";
    let system = |url| Resolved {
        proxy: Proxy::System,
        ..get(url)
    };
    if let Ok(port) = std::env::var(PORT) {
        let bench = Bench::new();
        bench
            .send(&system("http://interne.test/".to_owned()))
            .await
            .unwrap();
        let direct = system(format!("http://exclu.test:{port}/"));
        let exchange = bench.send(&direct).await.unwrap();
        assert_eq!(exchange.hops[0].proxy, None);
        return;
    }
    let (server, _received) = replying(OK).await;
    let (proxy, mut asked) = http_proxy(server, None).await;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "net::tests::environment::system_proxy_comes_from_the_environment",
        ])
        .env(PORT, server.to_string())
        .env("http_proxy", format!("http://moi:mot@proxy.test:{proxy}"))
        .env("no_proxy", "autre.test, exclu.test");
    // Dans un autre fil : les serveurs vivent dans celui-ci.
    let child = tokio::task::spawn_blocking(move || child.output());
    let child = child.await.unwrap().unwrap();

    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
    let seen = next(&mut asked).await;
    let expected =
        "GET http://interne.test/ HTTP/1.1\r\nProxy-Authorization: Basic bW9pOm1vdA==\r\n\r\n";
    assert_eq!(seen, expected);
    assert!(
        asked.try_recv().is_err(),
        "l'hôte exclu est passé par le proxy"
    );
}
