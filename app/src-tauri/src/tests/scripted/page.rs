//! `pm.visualizer` : la page des scripts, servie à sa seule fenêtre, et les fichiers d'ailleurs qu'elle demande.

use super::*;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

const CDN: &str = "http://cdn.test";

/// Le serveur de la requête, et celui des bibliothèques.
fn library(request: &str) -> Reply {
    let is = |path: &str| request.starts_with(&format!("GET {path} "));
    match () {
        () if is("http://cdn.test/graphe.js?v=1") => ok(
            "Content-Type: text/javascript; charset=utf-8\r\n",
            "dessine()",
        ),
        () if is("http://cdn.test/dernier.js") => found(302, "/graphe.js?v=1", ""),
        () if is("http://cdn.test/detour.js") => found(302, "http://127.0.0.1:1/graphe.js", ""),
        () if is("http://cdn.test/page.html") => ok("Content-Type: text/html\r\n", "<p>"),
        () if is("http://cdn.test/absent.js") => Reply::Raw(
            "HTTP/1.1 404 Not Found\r\nContent-Type: text/javascript\r\nContent-Length: 0\r\n\r\n"
                .into(),
        ),
        () => json(r#"{"compte":"ada","jeton":"sentinelle-du-coffre"}"#),
    }
}

fn made(bench: &Bench, response: &ResponseId, webview: &str) -> Option<String> {
    let served = bench
        .shell
        .served(webview, &format!("/page/{}", response.0));
    let (kind, page) = served?;
    assert_eq!(kind, "text/html; charset=utf-8");
    Some(String::from_utf8(page).unwrap())
}

/// Demandé comme le fait la page : à l'adresse qu'elle a reçue, suivie de celle du fichier. Hors de l'exécuteur, comme le schéma : cela
/// attend le serveur.
fn file(bench: &Bench, response: &ResponseId, address: &str) -> Option<(&'static str, Vec<u8>)> {
    let address = utf8_percent_encode(address, NON_ALPHANUMERIC);
    let page = made(bench, response, "page").unwrap();
    let (_, from) = page.split_once("\"from\":\"").unwrap();
    let (from, _) = from.split_once('"').unwrap();
    let (_, place) = from.split_once("localhost").unwrap();
    let path = format!("{place}{address}");
    let shell = Arc::clone(&bench.shell);
    let served = tauri::async_runtime::spawn_blocking(move || shell.served("page", &path));
    tauri::async_runtime::block_on(served).unwrap()
}

/// Une requête dont le script prépare une page, et une qui n'en prépare pas.
fn prepared(proxy: &Server) -> (Bench, Collection) {
    let code = "bru.visualize('html', { template: '<b>{{compte}}</b>', data: res.getBody() })";
    let me = request(
        "GET",
        "http://api.test/me",
        &format!("{BEARER}{}", script("after-response", code)),
    );
    let plain = request("GET", "http://api.test/me", "");
    let (bench, collection) = opened(proxy, &[("me.yml", &*me), ("plain.yml", &*plain)]);
    trust(&bench, &collection);
    (bench, collection)
}

#[test]
fn a_page_shows_masked_data_to_its_own_window_only() {
    let proxy = Server::new(library);
    let (bench, collection) = prepared(&proxy);
    let exchange = play(&bench, &collection, "me.yml").unwrap();
    assert!(exchange.page);
    let response = &exchange.response;
    bench.shell.response_open_page(response.clone()).unwrap();
    assert_eq!(
        *bench.desk.previews.lock().unwrap(),
        std::slice::from_ref(response)
    );
    let page = made(&bench, response, "page").unwrap();
    assert!(page.contains(r#""compte":"ada","jeton":"•••""#));
    assert!(!page.contains(SECRET));
    for webview in ["main", "preview"] {
        assert_eq!(made(&bench, response, webview), None, "{webview}");
    }
    let body = format!("/html/{}", response.0);
    assert_eq!(bench.shell.served("page", &body), None);
    let without = play(&bench, &collection, "plain.yml").unwrap();
    assert!(!without.page);
    let refused = bench
        .shell
        .response_open_page(without.response)
        .unwrap_err();
    assert_eq!(refused.code, "ui.internal");
}

#[test]
fn a_page_asks_before_any_file_from_elsewhere() {
    let proxy = Server::new(library);
    let (bench, collection) = prepared(&proxy);
    let response = &play(&bench, &collection, "me.yml").unwrap().response;
    proxy.next();
    questions(&bench);

    // Refusée une fois, cette page ne demande plus rien, pour aucun serveur, et n'en joint aucun.
    accept(&bench, false);
    for address in [
        "http://cdn.test/graphe.js?v=1",
        "http://cdn.test/graphe.js?v=1",
        "http://autre.test/graphe.js",
    ] {
        assert_eq!(file(&bench, response, address), None, "{address}");
    }
    let asked = questions(&bench);
    assert!(asked.len() == 1 && asked[0].contains(CDN), "{asked:#?}");
    // Repassée devant après la question, et elle seule : un fichier chargé plus tard ne prend pas la place de l'application.
    let raised = || *bench.desk.raised.lock().unwrap();
    assert_eq!(raised(), 1);
    assert!(proxy.got_nothing());

    // Une nouvelle page le redemande. Accepté, il l'est pour les scripts de la collection, comme leurs autres serveurs.
    accept(&bench, true);
    let response = play(&bench, &collection, "me.yml").unwrap().response;
    proxy.next();
    let script = file(&bench, &response, "http://cdn.test/graphe.js?v=1");
    assert_eq!(script, Some(("text/javascript", b"dessine()".to_vec())));
    assert_eq!(questions(&bench).len(), 1);
    let sent = proxy.next();
    assert!(!sent.to_lowercase().contains("authorization"), "{sent}");
    for other in [
        "http://cdn.test/page.html",
        "http://cdn.test/absent.js",
        "file:///etc/hostname",
        // Tiré d'un secret, il ne se montre pas : aucune question, et rien n'est joint.
        "http://sentinelle-du-coffre.test/a.js",
        "pas une adresse",
    ] {
        assert_eq!(file(&bench, &response, other), None, "{other}");
    }
    assert!(questions(&bench).is_empty());
    assert_eq!(raised(), 2);
}

/// Une redirection mène à une adresse comme une autre. L'accord des scripts retiré, leur page ne s'ouvre plus et ne cherche plus rien.
#[test]
fn a_page_is_held_at_each_hop_and_ends_with_its_scripts() {
    let proxy = Server::new(library);
    let (bench, collection) = prepared(&proxy);
    let response = &play(&bench, &collection, "me.yml").unwrap().response;
    let moved = file(&bench, response, "http://cdn.test/dernier.js");
    assert_eq!(moved, Some(("text/javascript", b"dessine()".to_vec())));
    questions(&bench);
    let elsewhere = file(&bench, response, "http://cdn.test/detour.js");
    assert_eq!(elsewhere, None);
    let asked = questions(&bench);
    assert!(
        asked.len() == 1 && asked[0].contains("http://127.0.0.1:1"),
        "{asked:#?}"
    );

    let id = collection.id.clone();
    bench.shell.scripts_forget(id, false).unwrap();
    assert_eq!(
        file(&bench, response, "http://cdn.test/graphe.js?v=1"),
        None
    );
    let refused = bench.shell.response_open_page(response.clone());
    assert_eq!(refused.unwrap_err().code, "ui.scripts.page_forgotten");
    assert!(questions(&bench).is_empty());
}
