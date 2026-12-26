//! La session ouverte sur ce poste ne va qu'aux adresses acceptées, et l'écran dit ce qui a répondu à un défi.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;

const MANIFEST: &str = "opencollection: 1.0.0\ninfo:\n  name: Essai\n";
const SESSION: &str = "  auth:\n    type: ntlm\n    domain: \"negotiate:\"\n";
const DIGEST: &str = "  auth:\n    type: digest\n    username: ada\n    password: mot\n";

fn opened(url: &str, auth: &str) -> (Bench, Doc) {
    let bench = Bench::new();
    let file = request("GET", url, auth);
    let collection = bench.open_with(&[("opencollection.yml", MANIFEST), ("r.yml", &file)]);
    let doc = bench.doc(&collection, "r.yml");
    (bench, doc)
}

fn questions(bench: &Bench) -> Vec<String> {
    std::mem::take(&mut *bench.desk.questions.lock().unwrap())
}

/// Refusée, rien ne part ; acceptée, la question ne revient plus, même après un redémarrage.
#[test]
fn the_open_session_goes_only_to_an_accepted_address() {
    let server = Server::new(|_| ok("", ""));
    let (bench, doc) = opened(&server.at("/"), SESSION);
    let origin = format!("http://127.0.0.1:{}", server.port);
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(
        (&*refused.code, &*refused.params["origin"]),
        ("ui.session_refused", &*origin)
    );
    assert!(questions(&bench).concat().contains(&origin));
    assert!(server.got_nothing());

    *bench.desk.accepts.lock().unwrap() = true;
    // Sous Linux, l'envoi échoue ensuite faute de ticket Kerberos ; sous Windows, il part. Dans les deux cas l'accord est donné.
    let later = |sent: Result<Exchange, Failure>| {
        let code = sent.err().map(|failure| failure.code).unwrap_or_default();
        assert!(!code.contains("session_"), "{code}");
    };
    later(bench.send(&doc));
    assert_eq!(questions(&bench).len(), 1);
    *bench.desk.accepts.lock().unwrap() = false;
    let bench = bench.restarted();
    let collection = bench.open(&bench.path("essai"));
    later(bench.send(&bench.doc(&collection, "r.yml")));
    assert!(questions(&bench).is_empty());
}

/// Le proxy des réglages se demande comme un serveur : accepté d'office, son origine servirait aussi à une requête de la
/// collection, menée là par le proxy qu'elle impose.
#[test]
fn a_proxy_of_the_settings_is_asked_too() {
    let proxy = Server::new(|_| ok("", ""));
    let (bench, doc) = opened("http://api.test/", "");
    let through = ProxySettings {
        mode: ProxyMode::Manual,
        host: "127.0.0.1".to_owned(),
        port: Some(proxy.port),
        method: ProxyAuth::Negotiate,
        ..ProxySettings::default()
    };
    let settings = Settings {
        proxy: through,
        ..Settings::default()
    };
    bench.shell.settings_save(settings, None).unwrap();
    let refused = bench.send(&doc).unwrap_err();
    let origin = format!("http://127.0.0.1:{}", proxy.port);
    assert_eq!(
        (&*refused.code, &*refused.params["origin"]),
        ("ui.session_refused", &*origin)
    );
    assert!(proxy.got_nothing());
    *bench.desk.accepts.lock().unwrap() = true;
    // Sous Linux sans ticket Kerberos, l'envoi échoue ensuite.
    let code = bench.send(&doc).err().map(|failure| failure.code);
    let code = code.unwrap_or_default();
    assert!(!code.contains("session_"), "{code}");
}

/// L'aperçu annonce la méthode sans rien calculer, et la réponse dit ce qui a répondu au défi.
#[test]
fn an_answered_challenge_is_told() {
    let server = Server::new(|request| match request.contains("uthorization: Digest ") {
        true => ok("", ""),
        false => Reply::Whole(
            "HTTP/1.1 401 X\r\nWWW-Authenticate: Digest realm=\"r\", nonce=\"n\", qop=\"auth\"\r\n\
             Content-Length: 0\r\n\r\n"
                .to_owned(),
        ),
    });
    let (bench, doc) = opened(&server.at("/"), DIGEST);
    let preview = bench.preview(&doc, None).unwrap();
    let mut headers = preview.headers.iter();
    let header = headers.find(|header| header.name == "Authorization");
    assert_eq!(header.unwrap().value, "Digest •••");

    let exchange = bench.send(&doc).unwrap();
    assert_eq!(exchange.status, 200);
    let used = exchange.login.expect("authentification dite");
    assert_eq!((&*used.protocol, used.is_fallback), ("Digest", false));
    assert!(exchange.proxy_login.is_none());
}
