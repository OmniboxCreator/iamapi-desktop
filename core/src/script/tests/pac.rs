//! Fonctions offertes à un script de configuration du proxy, et ce qu'il ne peut pas atteindre. Les réponses de scripts entiers, comparées à
//! celles de Windows, sont dans `net/tests/pac.rs`.

use super::super::chooser::{self, Chooser, Visit};
use super::super::wire::{FROM_CHILD, FromChild, Question, encode};
use super::*;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

/// Adresses de ce poste, telles que l'application les relève.
const OWN: [&str; 3] = ["192.0.2.7", "10.8.0.3", "2001:db8::7"];

async fn lookup(name: String) -> Vec<IpAddr> {
    let found: &[&str] = match &*name {
        "deux.test" => &["2001:db8::1", "10.0.0.1", "10.0.0.2"],
        "six.test" => &["2001:db8::6"],
        "muet.test" => std::future::pending().await,
        _ => &[],
    };
    found.iter().map(|one| one.parse().unwrap()).collect()
}

/// Joue ce script pour cette adresse, dans un enfant neuf.
async fn ask(script: &str) -> Result<String> {
    let script = Arc::from(script);
    let own = OWN.map(|one| one.parse().unwrap());
    let visit = Visit {
        url: "http://a.exemple.org/",
        host: "a.exemple.org",
        own: &own,
    };
    Chooser::new()?.choose(&script, &visit, lookup).await
}

/// Valeur de chaque expression, une par ligne. `before` : code joué une fois, au chargement.
async fn values(before: &str, expressions: &[&str]) -> Vec<String> {
    let list = expressions.join(",\n");
    let script = format!(
        "{before}\nfunction FindProxyForURL() {{ return [{list}].map((one) => typeof one + ' ' + one).join('\\n') }}"
    );
    let answer = ask(&script).await.unwrap();
    answer.split('\n').map(str::to_owned).collect()
}

async fn check(before: &str, cases: &[(&str, &str)]) {
    let expressions: Vec<_> = cases.iter().map(|(expression, _)| *expression).collect();
    let found = values(before, &expressions).await;
    for ((expression, expected), found) in cases.iter().zip(found) {
        assert_eq!(found, *expected, "{expression}");
    }
}

const NAMES: &[(&str, &str)] = &[
    ("isPlainHostName('www')", "boolean true"),
    ("isPlainHostName('www.exemple.org')", "boolean false"),
    ("isPlainHostName('::1')", "boolean false"),
    (
        "dnsDomainIs('www.exemple.org', '.exemple.org')",
        "boolean true",
    ),
    ("dnsDomainIs('www', '.exemple.org')", "boolean false"),
    (
        "localHostOrDomainIs('www.exemple.org', 'www.exemple.org')",
        "boolean true",
    ),
    (
        "localHostOrDomainIs('www', 'www.exemple.org')",
        "boolean true",
    ),
    (
        "localHostOrDomainIs('ww', 'www.exemple.org')",
        "boolean false",
    ),
    (
        "localHostOrDomainIs('www.autre.org', 'www.exemple.org')",
        "boolean false",
    ),
    ("dnsDomainLevels('www')", "number 0"),
    ("dnsDomainLevels('www.exemple.org')", "number 2"),
    // Les noms : IPv4 seulement, sauf pour les fonctions « Ex ».
    ("isResolvable('deux.test')", "boolean true"),
    ("isResolvable('six.test')", "boolean false"),
    ("isResolvable('absent.test')", "boolean false"),
    ("isResolvableEx('six.test')", "boolean true"),
    ("dnsResolve('deux.test')", "string 10.0.0.1"),
    ("dnsResolve('192.168.1.2')", "string 192.168.1.2"),
    ("dnsResolve('six.test')", "object null"),
    ("dnsResolve('absent.test')", "object null"),
    ("dnsResolve()", "object null"),
    (
        "dnsResolveEx('deux.test')",
        "string 2001:db8::1;10.0.0.1;10.0.0.2",
    ),
    ("dnsResolveEx('absent.test')", "string "),
    ("myIpAddress()", "string 192.0.2.7"),
    ("myIpAddressEx()", "string 192.0.2.7;10.8.0.3;2001:db8::7"),
    (
        "isInNet('198.95.249.79', '198.95.249.79', '255.255.255.255')",
        "boolean true",
    ),
    (
        "isInNet('198.95.6.8', '198.95.0.0', '255.255.0.0')",
        "boolean true",
    ),
    (
        "isInNet('198.96.6.8', '198.95.0.0', '255.255.0.0')",
        "boolean false",
    ),
    (
        "isInNet('deux.test', '10.0.0.0', '255.0.0.0')",
        "boolean true",
    ),
    (
        "isInNet('absent.test', '10.0.0.0', '255.0.0.0')",
        "boolean false",
    ),
    (
        "isInNet('10.0.0.1', '10.0.0.0', 'illisible')",
        "boolean false",
    ),
    ("isInNet(null, '0.0.0.0', '0.0.0.0')", "boolean false"),
    ("isInNetEx('198.95.6.8', '198.95.0.0/16')", "boolean true"),
    ("isInNetEx('198.96.6.8', '198.95.0.0/16')", "boolean false"),
    (
        "isInNetEx('3ffe:8311:ffff::9', '3ffe:8311:ffff::/48')",
        "boolean true",
    ),
    (
        "isInNetEx('3ffe:8312:ffff::9', '3ffe:8311:ffff::/48')",
        "boolean false",
    ),
    ("isInNetEx('::1', '0.0.0.0/0')", "boolean false"),
    ("isInNetEx('1.2.3.4', '0.0.0.0/0')", "boolean true"),
    ("isInNetEx('::1', '::/0')", "boolean true"),
    ("isInNetEx('1.2.3.4', '1.2.3.4/33')", "boolean false"),
    ("isInNetEx('1.2.3.4', '1.2.3.4')", "boolean false"),
    (
        "sortIpAddressList('10.2.3.9;::9;127.0.0.1;::1')",
        "string ::1;::9;10.2.3.9;127.0.0.1",
    ),
    ("sortIpAddressList('10.2.3.9;a')", "boolean false"),
    // Un zéro en tête annonce de l'octal, et le dernier nombre remplit la fin : la lecture de Windows.
    (
        "isInNet('192.168.1.5', '192.168.1.0', '255.255.255.000')",
        "boolean true",
    ),
    ("isInNet('10.1.2.3', '10.0.0.0', '255.0.0')", "boolean true"),
    ("isInNet('8.1.2.3', '010.0.0.0', '255.0.0')", "boolean true"),
    (
        "isInNet('10.1.2.3', '10.0.0.0.', '255.0.0.0')",
        "boolean false",
    ),
    // Signé, comme dans les navigateurs : les scripts le comparent au résultat de `&`.
    ("convert_addr('104.16.41.2')", "number 1745889538"),
    ("convert_addr('192.168.0.1')", "number -1062731775"),
    ("convert_addr('255.255.000')", "number -65536"),
    ("convert_addr('illisible')", "number 0"),
    ("getClientVersion()", "string 1.0"),
    ("alert('vu')", "undefined undefined"),
];

#[tokio::test]
async fn names_and_networks() {
    check("", NAMES).await;
}

/// Chromium 159 a donné ces mêmes réponses le 26 décembre 2026, et Edge 159 celles des cinq sortes de motifs qu'il a reçues.
#[tokio::test]
async fn glob_patterns() {
    let cases = [
        (
            "http://home.exemple.org/people/ari/index.html",
            "*/ari/*",
            true,
        ),
        (
            "http://home.exemple.org/people/yahoo/index.html",
            "*/ari/*",
            false,
        ),
        ("a.exemple.org", "*.exemple.org", true),
        ("aXexemple.org", "a.exemple.org", false),
        ("exemple.org", "*.exemple.org", false),
        ("abc", "a?c", true),
        ("ac", "a?c", false),
        ("", "", true),
        ("", "*", true),
        ("a", "", false),
        ("aab", "*ab", true),
        ("Exemple.org", "exemple.org", false),
        ("www.exemple.org", "(*.exemple.org|exemple.org)", true),
        ("exemple.org", "(*.exemple.org|exemple.org)", true),
        ("www.exemple.com", "*.exemple.org|*.exemple.com", true),
        ("app.site.exemple", "intra*|*.site.exemple", true),
        ("10.1.2.3", "10.[0-9].*", true),
        ("10.x.2.3", "10.[0-9].*", false),
        ("a+b(c)", "a+b(*)", false),
        ("aab", "a+b", true),
        ("a|b", "a|c", true),
        ("xx", "x{2}", true),
        ("a", "^a", true),
        ("a$", "a$", false),
        ("a.b.exemple.org", "*.(b|c).exemple.org", true),
        ("aXbXexempleXorg", "*.(b|c).exemple.org", false),
    ];
    let expressions: Vec<_> = cases
        .iter()
        .map(|(text, pattern, _)| format!("shExpMatch('{text}', '{pattern}')"))
        .collect();
    let expressions: Vec<_> = expressions.iter().map(String::as_str).collect();
    for ((text, pattern, expected), found) in cases.iter().zip(values("", &expressions).await) {
        assert_eq!(found, format!("boolean {expected}"), "{text} {pattern}");
    }
    // Un moteur d'expressions régulières y passerait la nuit.
    let hostile = "shExpMatch('a'.repeat(5000), '*a'.repeat(60) + 'b')";
    assert_eq!(values("", &[hostile]).await, ["boolean false"]);
}

/// Le script remplace `Date` : jeudi 24 décembre 2026, 17 h 30 min 15 s ici, 18 h 30 en temps universel.
const EVE: &str = "globalThis.Date = class { getDay() { return 4 } getUTCDay() { return 5 } getFullYear() { return 2026 } getUTCFullYear() { return 2027 }
  getMonth() { return 11 } getUTCMonth() { return 0 } getDate() { return 24 } getUTCDate() { return 1 } getHours() { return 17 }
  getUTCHours() { return 18 } getMinutes() { return 30 } getUTCMinutes() { return 0 } getSeconds() { return 15 } getUTCSeconds() { return 0 } }";

const DATES: &[(&str, &str)] = &[
    ("weekdayRange('THU')", "boolean true"),
    ("weekdayRange('FRI')", "boolean false"),
    ("weekdayRange('FRI', 'GMT')", "boolean true"),
    ("weekdayRange('MON', 'FRI')", "boolean true"),
    ("weekdayRange('MON', 'WED')", "boolean false"),
    // Passe par la fin de la semaine.
    ("weekdayRange('WED', 'MON')", "boolean true"),
    ("weekdayRange('SAT', 'TUE')", "boolean false"),
    ("weekdayRange('jeudi')", "boolean false"),
    ("weekdayRange()", "boolean false"),
    ("dateRange(24)", "boolean true"),
    ("dateRange(1, 'GMT')", "boolean true"),
    ("dateRange(1, 23)", "boolean false"),
    ("dateRange(20, 24)", "boolean true"),
    ("dateRange(24, 'DEC')", "boolean true"),
    ("dateRange(24, 'DEC', 2025)", "boolean false"),
    ("dateRange('DEC')", "boolean true"),
    ("dateRange('JAN', 'NOV')", "boolean false"),
    ("dateRange('NOV', 'FEB')", "boolean true"),
    ("dateRange(1, 'JUN', 15, 'AUG')", "boolean false"),
    ("dateRange(15, 'DEC', 5, 'JAN')", "boolean true"),
    ("dateRange(1, 'JUN', 1995, 24, 'DEC', 2026)", "boolean true"),
    (
        "dateRange(1, 'JUN', 1995, 23, 'DEC', 2026)",
        "boolean false",
    ),
    ("dateRange('OCT', 1995, 'MAR', 2027)", "boolean true"),
    ("dateRange('JAN', 2027, 'MAR', 2027)", "boolean false"),
    ("dateRange(2026)", "boolean true"),
    ("dateRange(2027, 'GMT')", "boolean true"),
    ("dateRange(2020, 2025)", "boolean false"),
    ("dateRange('Noël')", "boolean false"),
    ("dateRange()", "boolean false"),
    ("timeRange(17)", "boolean true"),
    ("timeRange(18)", "boolean false"),
    ("timeRange(18, 'GMT')", "boolean true"),
    ("timeRange(8, 17)", "boolean true"),
    ("timeRange(8, 16)", "boolean false"),
    ("timeRange(8, 30, 17, 30)", "boolean true"),
    ("timeRange(8, 30, 17, 29)", "boolean false"),
    ("timeRange(17, 30, 16, 17, 31, 0)", "boolean false"),
    ("timeRange(17, 30, 15, 17, 30, 15)", "boolean true"),
    // Passe minuit, sauf sans les minutes, comme dans les navigateurs.
    ("timeRange(22, 0, 6, 0)", "boolean false"),
    ("timeRange(16, 0, 6, 0)", "boolean true"),
    ("timeRange(16, 6)", "boolean false"),
    ("timeRange()", "boolean false"),
];

#[tokio::test]
async fn days_dates_and_times() {
    check(EVE, DATES).await;
}

/// Ni `bru`, ni requête, ni module, ni envoi : seulement ses fonctions. Les mêmes portes fermées que pour les autres scripts.
#[tokio::test]
async fn a_proxy_script_reaches_nothing_else() {
    let names = [
        "bru",
        "req",
        "res",
        "test",
        "expect",
        "require",
        "console",
        "setTimeout",
        "fetch",
        "native",
        "std",
        "os",
        "process",
        "print",
        "XMLHttpRequest",
        "WebSocket",
        "ActiveXObject",
    ];
    let expressions = names.map(|name| format!("typeof globalThis['{name}']"));
    let expressions: Vec<_> = expressions.iter().map(String::as_str).collect();
    assert_eq!(
        values("", &expressions).await,
        names.map(|_| "string undefined")
    );
    let offered = "isPlainHostName,dnsDomainIs,localHostOrDomainIs,isResolvable,isInNet,dnsResolve,myIpAddress,dnsDomainLevels,shExpMatch,\
        weekdayRange,dateRange,timeRange,convert_addr,alert,isResolvableEx,isInNetEx,dnsResolveEx,myIpAddressEx,sortIpAddressList,\
        getClientVersion,FindProxyForURL";
    let offered = format!("string {offered}");
    check(
        "",
        &[
            ("Function('return typeof native')()", "string undefined"),
            ("Object.keys(globalThis).join()", &offered),
        ],
    )
    .await;
}

/// `const` ne crée pas de propriété globale : la fonction se trouve quand même.
#[tokio::test]
async fn the_function_is_found_however_it_is_declared() {
    for (script, expected) in [
        ("const FindProxyForURL = () => 'a'", "a"),
        ("globalThis.FindProxyForURL = () => 'b'", "b"),
        (
            "function FindProxyForURL() { return 'c' } var FindProxyForURLEx = 3",
            "c",
        ),
        (
            "function FindProxyForURL() { return 'd' }\nfunction FindProxyForURLEx() { return 'e' }",
            "e",
        ),
        (
            "FindProxyForURL = (url, host) => url + ' ' + host",
            "http://a.exemple.org/ a.exemple.org",
        ),
    ] {
        assert_eq!(ask(script).await.unwrap(), expected, "{script}");
    }
}

#[tokio::test]
async fn a_faulty_script_is_told_with_its_cause() {
    for (script, cause) in [
        ("function (", "SyntaxError"),
        ("", "ReferenceError"),
        ("throw new Error('au chargement')", "au chargement"),
        ("function FindProxyForURL() { throw 'nu' }", "nu"),
        (
            "function FindProxyForURL() { return FindProxyForURL() }",
            "Stack",
        ),
        (
            "function FindProxyForURL() { return 'x'.repeat(17 << 10) }",
            "TooLarge",
        ),
        (
            "function FindProxyForURL() { for (var i = 0; i < 257; i++) isResolvable('n' + i + '.test') }",
            "trop de noms",
        ),
        // Un navigateur le refuse aussi.
        (
            "function FindProxyForURL(url, host) { return shExpMatch(host, '(*') }",
            "SyntaxError",
        ),
    ] {
        let error = ask(script).await.unwrap_err();
        assert_eq!(error.to_string(), "net.proxy_script_failed", "{script}");
        let told = std::error::Error::source(&error).unwrap().to_string();
        assert!(told.contains(cause), "{told}");
    }
}

/// L'enfant ne demande pas ce que personne ne peut résoudre, et rend une réponse entière jusqu'à la limite.
#[tokio::test]
async fn long_names_and_answers() {
    let script = "function FindProxyForURL() { return isResolvable('x'.repeat(249) + '.test') + ' '.repeat((16 << 10) - 5) }";
    assert_eq!(ask(script).await.unwrap().len(), 16 << 10);
}

/// Le parent ne croit pas l'enfant : ces deux messages, le nôtre ne les envoie jamais.
#[tokio::test]
async fn a_child_that_says_too_much_is_not_believed() {
    let name = "x".repeat(254);
    let answer = "x".repeat((16 << 10) + 1);
    for lie in [
        FromChild::Lookup { id: 1, name },
        FromChild::Chosen {
            answer: Ok(answer),
            is_loaded: true,
        },
    ] {
        let (near, mut far) = connection().await;
        far.write_all(&encode(1, &lie, FROM_CHILD).unwrap())
            .unwrap();
        let (output, input) = near.into_split();
        let mut process = Process {
            child: None,
            link: Link::new(Box::new(input), Box::new(output)),
        };
        let question = Question {
            script: None,
            url: String::new(),
            host: String::new(),
            own: Vec::new(),
        };
        let never = async |name: String| -> Vec<IpAddr> { panic!("nom demandé : {name}") };
        let error = chooser::ask(&mut process, 1, question, never).await;
        let error = error.err().unwrap();
        assert_eq!(error.to_string(), "net.proxy_script_failed");
    }
}

/// Un DNS qui se tait ne fait pas taire le script : ce nom compte comme inconnu. Chacun n'est demandé qu'une fois par réponse.
#[tokio::test]
async fn a_silent_name_counts_as_unknown() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let script: Arc<str> = "var avant = isResolvable('absent.test');
        function FindProxyForURL() { return [avant, isResolvable('muet.test'), dnsResolve('muet.test'), dnsResolve('deux.test')].join() }"
        .into();
    let visit = Visit {
        url: "",
        host: "",
        own: &[],
    };
    let mut chooser = Chooser::new().unwrap();
    for expected in [
        vec!["absent.test", "muet.test", "deux.test"],
        vec!["muet.test", "deux.test"],
    ] {
        let noting = |name: String| {
            asked.lock().unwrap().push(name.clone());
            lookup(name)
        };
        let answer = chooser.choose(&script, &visit, noting).await.unwrap();
        assert_eq!(answer, "false,false,,10.0.0.1");
        // La seconde fois, le script est resté chargé.
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), expected);
    }
}

/// Une erreur pour un serveur laisse le script chargé pour les autres : `rang` compte les questions reçues. À court de mémoire, dont `null`
/// est le signe, il repart de rien.
#[tokio::test]
async fn an_error_leaves_the_script_loaded() {
    let script: Arc<str> = "var rang = 0
        function FindProxyForURL(url, host) {
          rang++
          if (host == 'exception') throw new Error('non')
          if (host == 'pile') (function again() { again() })()
          if (host == 'longue') return 'x'.repeat(17 << 10)
          if (host == 'null') throw null
          return String(rang)
        }"
    .into();
    let mut chooser = Chooser::new().unwrap();
    let mut answers = Vec::new();
    for host in [
        "a",
        "exception",
        "a",
        "pile",
        "a",
        "longue",
        "a",
        "null",
        "a",
    ] {
        let visit = Visit {
            url: "",
            host,
            own: &[],
        };
        let answer = chooser.choose(&script, &visit, lookup).await;
        answers.push(answer.unwrap_or_else(|error| error.to_string()));
    }
    let failed = "net.proxy_script_failed";
    assert_eq!(
        answers,
        ["1", failed, "3", failed, "5", failed, "7", failed, "1"]
    );
}

/// Un script qui n'a pas pu se charger se charge à la question suivante, et dit encore pourquoi s'il échoue de nouveau.
#[tokio::test]
async fn a_script_that_did_not_load_is_loaded_again() {
    let script: Arc<str> = "if (!isResolvable('tard.test')) throw new Error('trop tôt')
        function FindProxyForURL() { return 'prêt' }"
        .into();
    let visit = Visit {
        url: "",
        host: "",
        own: &[],
    };
    let mut chooser = Chooser::new().unwrap();
    for address in [None, None, Some([10, 0, 0, 1].into())] {
        let found = async |_: String| -> Vec<IpAddr> { address.into_iter().collect() };
        let answer = chooser.choose(&script, &visit, found).await;
        match address {
            Some(_) => assert_eq!(answer.unwrap(), "prêt"),
            None => {
                let error = answer.unwrap_err();
                let told = std::error::Error::source(&error).unwrap().to_string();
                assert!(told.contains("trop tôt"), "{told}");
            }
        }
    }
}

/// Un autre script remplace le premier, avec un moteur neuf.
#[tokio::test]
async fn one_child_serves_several_scripts() {
    let scripts: [Arc<str>; 2] = [
        "var rang = 0; function FindProxyForURL() { return 'a' + rang++ }".into(),
        "function FindProxyForURL() { return 'b' + typeof rang }".into(),
    ];
    let visit = Visit {
        url: "",
        host: "",
        own: &[],
    };
    let mut chooser = Chooser::new().unwrap();
    let mut answers = Vec::new();
    for rank in [0, 0, 1, 0] {
        answers.push(
            chooser
                .choose(&scripts[rank], &visit, lookup)
                .await
                .unwrap(),
        );
    }
    assert_eq!(answers, ["a0", "a1", "bundefined", "a0"]);
}
