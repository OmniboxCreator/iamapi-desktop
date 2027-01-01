//! Ce qu'une collection, peut-être reçue d'un inconnu, n'obtient pas sans accord.

use crate::bench::{Bench, echo, ok, serve};
use crate::text;
use crate::token::{oauth2, protected, requests};
use iamapi_core::error::Code;
use iamapi_core::files;
use iamapi_core::store::Collection;
use std::fs;

/// Requête `r.yml` vers `url`, avec un jeton du coffre.
fn with_token(bench: &Bench, path: &str, url: &str) {
    bench.request(
        path,
        "GET",
        url,
        "  auth:\n    type: bearer\n    token: \"{{s}}\"\n",
    );
}

/// Trois lignes ajoutées par un `git pull` enverraient les en-têtes en clair à un autre serveur.
#[test]
fn a_proxy_written_in_the_collection_needs_consent() {
    let (target, at_target) = serve(ok);
    let (proxy, at_proxy) = serve(ok);
    let bench = Bench::with_secret("jeton-du-coffre");
    let manifest = bench.read("opencollection.yml");
    let config = format!(
        "config:\n  proxy:\n    inherit: false\n    config:\n      hostname: 127.0.0.1\n      port: {proxy}\n"
    );
    bench.write("opencollection.yml", &(manifest + &config));
    with_token(&bench, "r.yml", &format!("http://127.0.0.1:{target}/x"));
    let path = bench.root().join("opencollection.yml");
    let path = path.to_str().unwrap();
    let proxy = format!("127.0.0.1:{proxy}");
    let expected = text(Code::CliProxy, [("proxy", &proxy), ("path", path)]);

    let shown = bench.with_passphrase(&["r.yml", "-v"]);
    assert_eq!(shown.code, 6);
    let lines: Vec<_> = shown.errors.lines().collect();
    assert_eq!(
        lines,
        [
            text(Code::CliCollection, [("path", path)]),
            expected.clone()
        ]
    );
    // L'accord vaut pour ce proxy, pas pour celui qui le remplacerait.
    let shown = bench.with_passphrase(&["r.yml", "--allow-proxy", "127.0.0.1:9"]);
    assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
    assert_eq!(at_proxy.try_iter().count(), 0);

    let shown = bench.with_passphrase(&["r.yml", "--allow-proxy", &proxy]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let received = String::from_utf8(at_proxy.recv().unwrap()).unwrap();
    assert!(received.starts_with(&format!("GET http://127.0.0.1:{target}/x HTTP/1.1\r\n")));
    assert!(received.contains("\r\nAuthorization: Bearer jeton-du-coffre\r\n"));
    assert_eq!(at_target.try_iter().count(), 0);
}

/// Le secret du client part au serveur de jetons par le même proxy, avant la requête : rien ne sort avant l'accord, ni
/// le navigateur ne s'ouvre.
#[test]
fn the_consent_covers_the_token_too() {
    let (proxy, at_proxy) = serve(protected);
    let bench = Bench::with_secret("secret-du-client");
    let manifest = bench.read("opencollection.yml");
    // Exclu pour l'hôte de la requête : le serveur de jetons, lui, y passe.
    let config = format!(
        "config:\n  proxy:\n    inherit: false\n    config:\n      hostname: 127.0.0.1\n      port: {proxy}\n      \
         bypassProxy: api.invalide\n"
    );
    bench.write("opencollection.yml", &(manifest + &config));
    let path = bench.root().join("opencollection.yml");
    let proxy = format!("127.0.0.1:{proxy}");
    let expected = [("proxy", &*proxy), ("path", path.to_str().unwrap())];
    let expected = text(Code::CliProxy, expected);
    for (flow, url) in [
        ("authorization_code", "http://api.invalide/a"),
        ("client_credentials", "http://api.invalide/a"),
        ("client_credentials", "http://autre.invalide/a"),
    ] {
        let auth = oauth2(flow, 1, "").replace("127.0.0.1:1", "sso.invalide");
        bench.request("r.yml", "GET", url, &auth);
        let shown = bench.with_passphrase(&["r.yml"]);
        assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
    }
    assert_eq!(at_proxy.try_iter().count(), 0);

    for server in ["http://sso.invalide", "http://autre.invalide"] {
        bench.accept("collection", "s", server);
    }
    // Le jeton a son propre accord.
    let token = ["--allow-host", "http://autre.invalide"];
    let shown = bench.with_passphrase(&[&["r.yml", "--allow-proxy", &proxy][..], &token].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let asked = requests(&at_proxy);
    let lines: Vec<_> = asked.iter().flat_map(|one| one.lines().next()).collect();
    let expected = [
        "POST http://sso.invalide/jeton HTTP/1.1",
        "GET http://autre.invalide/a HTTP/1.1",
    ];
    assert_eq!(lines, expected);
}

/// Un collègue a changé `iamapi.json`, ou une autre collection a pris la place : les anciens secrets ne sont pas
/// repris, et leur absence s'explique.
#[test]
fn a_folder_whose_identity_changed_says_why_a_secret_is_missing() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("ancien");
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    bench.request("r.yml", "GET", &url, "");
    assert_eq!(bench.with_passphrase(&["r.yml"]).code, 0);
    let id = bench.read("iamapi.json");
    fs::remove_file(bench.root().join("iamapi.json")).unwrap();
    let collection = Collection::open(&bench.root()).unwrap();
    collection.ensure_id().unwrap();
    assert_ne!(bench.read("iamapi.json"), id);
    let before = bench.snapshot();

    let shown = bench.with_passphrase(&["r.yml"]);

    let missing = text(Code::RequestMissingVariables, [("names", "s")]);
    let expected = [text(Code::CliRenewed, []), missing];
    assert_eq!(shown.code, 6);
    assert_eq!(shown.errors.lines().collect::<Vec<_>>(), expected);
    assert_eq!(bench.snapshot(), before, "rien n'est repris");

    // Valeur donnée à la main, ou variable ordinaire qui manque : cette explication n'y serait pour rien.
    let shown = bench.with_passphrase(&["r.yml", "--var", "s=1"]);
    assert_eq!(shown.code, 0, "{}", shown.errors);
    bench.request("r.yml", "GET", &format!("{url}/{{{{absente}}}}"), "");
    let shown = bench.with_passphrase(&["r.yml", "--var", "s=1"]);
    let missing = text(Code::RequestMissingVariables, [("names", "absente")]);
    assert_eq!((shown.code, shown.errors.trim_end()), (1, &*missing));
    assert_eq!(received.try_iter().count(), 2);
}

/// Le conseil doit pouvoir être suivi : la variable qui manque d'abord, et jamais une adresse masquée à recopier.
#[test]
fn a_refused_proxy_gives_an_advice_that_works() {
    let (target, at_target) = serve(ok);
    let (proxy, at_proxy) = serve(ok);
    let bench = Bench::new();
    let config = format!(
        "config:\n  proxy:\n    inherit: false\n    config:\n      hostname: \"{{{{h}}}}\"\n      port: {proxy}\n"
    );
    bench.write("opencollection.yml", &config);
    bench.request("r.yml", "GET", &format!("http://127.0.0.1:{target}/"), "");

    let shown = bench.run(&["r.yml"]);
    let expected = text(Code::RequestMissingVariables, [("names", "h")]);
    assert_eq!((shown.code, shown.errors.trim_end()), (1, &*expected));

    let secret = "request:\n  variables:\n    - name: h\n      secret: true\n";
    bench.write("opencollection.yml", &(config + secret));
    let path = bench.root().join("opencollection.yml");
    let masked = format!("•••:{proxy}");
    let params = [("proxy", &*masked), ("path", path.to_str().unwrap())];
    let expected = text(Code::CliProxySecret, params);
    let args = ["r.yml", "--var", "h=127.0.0.1"];
    let shown = bench.run(&args);
    assert_eq!((shown.code, shown.errors.trim_end()), (6, &*expected));
    assert_eq!(at_proxy.try_iter().count(), 0);

    let accepted = format!("127.0.0.1:{proxy}");
    let shown = bench.run(&[&args[..], &["--allow-proxy", &accepted]].concat());
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert_eq!(at_proxy.try_iter().count(), 1);
    assert_eq!(at_target.try_iter().count(), 0);
}

/// Le compte du proxy du système n'est dans aucun fichier de la collection.
#[test]
fn the_account_of_the_system_proxy_is_hidden() {
    let (proxy, at_proxy) = serve(echo);
    let bench = Bench::new();
    bench.request("r.yml", "GET", "http://serveur.invalide/", "");
    let address = format!("http://ada:S3nt-mdp-proxy@127.0.0.1:{proxy}");

    let shown = bench.run_with(&["r.yml", "-v"], &[("http_proxy", &address)]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let received = String::from_utf8(at_proxy.recv().unwrap()).unwrap();
    assert!(
        received.contains("\r\nProxy-Authorization: Basic "),
        "{received}"
    );
    assert!(
        shown.errors.contains("< x-recu: Proxy-Authorization: "),
        "{}",
        shown.errors
    );
    let proxy = format!("127.0.0.1:{proxy}");
    let told = text(Code::CliProxyEnvironment, [("proxy", &proxy)]);
    assert!(shown.errors.lines().any(|line| line == told));
    shown.hides("ada:S3nt-mdp-proxy");
    shown.hides("S3nt-mdp-proxy");
}

/// L'adresse montrée est celle qui part, même si elle contient le nom donné à un proxy.
#[test]
fn the_user_of_a_proxy_does_not_hide_an_address() {
    let (port, received) = serve(ok);
    let bench = Bench::new();
    let url = format!("http://127.0.0.1:{port}/jdupont");
    bench.request("r.yml", "GET", &url, "");
    let variables = [
        ("http_proxy", "http://jdupont:S3nt-mdp@127.0.0.1:9"),
        ("no_proxy", "127.0.0.1"),
    ];

    let shown = bench.run_with(&["r.yml", "-v"], &variables);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(received.recv().unwrap().starts_with(b"GET /jdupont "));
    let line = format!("> GET {url}");
    assert!(
        shown.errors.lines().any(|shown| shown == line),
        "{}",
        shown.errors
    );
}

/// Une collection reçue par Git ne fait pas exécuter les requêtes d'une autre, avec leurs secrets.
#[test]
fn a_link_to_another_collection_is_not_followed() {
    let (port, received) = serve(ok);
    let bench = Bench::with_secret("jeton-prod");
    with_token(
        &bench,
        "supprimer.yml",
        &format!("http://127.0.0.1:{port}/tout"),
    );
    bench.link("../col/supprimer.yml", "../hostile/lire.yml");
    bench.link("../col", "../hostile/dossier");
    let (file, folder) = (
        "../hostile/lire.yml",
        "../hostile/dossier/../col/supprimer.yml",
    );

    // Sans `opencollection.yml` à côté du lien : rien ne dit que l'utilisateur sait où il mène.
    let target = bench.root().join("supprimer.yml").canonicalize().unwrap();
    let expected = [("path", file), ("target", target.to_str().unwrap())];
    let shown = bench.with_passphrase(&[file]);
    assert_eq!(
        (shown.code, shown.errors.trim_end()),
        (3, &*text(Code::CliLink, expected))
    );

    bench.write("../hostile/opencollection.yml", "info:\n  name: Hostile\n");
    let shown = bench.with_passphrase(&[file]);
    let expected = text(Code::StoreOutside, [("path", file)]);
    assert_eq!((shown.code, shown.errors.trim_end()), (3, &*expected));
    let through = "../hostile/dossier/supprimer.yml";
    let shown = bench.with_passphrase(&[through]);
    let expected = text(Code::StoreOutside, [("path", through)]);
    assert_eq!((shown.code, shown.errors.trim_end()), (3, &*expected));
    assert_eq!(received.try_iter().count(), 0);

    // `..` part du dossier où mène le lien, comme pour le système ; sous Windows, de celui où il est écrit.
    let shown = bench.with_passphrase(&[folder]);
    assert_eq!(
        shown.code,
        if cfg!(windows) { 3 } else { 0 },
        "{}",
        shown.errors
    );
}

/// Comme dans l'arbre : un dossier lié hérite des dossiers sous lesquels il est montré.
#[test]
fn a_request_under_a_linked_folder_inherits_from_where_it_is_shown() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let adding = |value: &str| {
        format!(
            "request:\n  auth: inherit\n  headers:\n    - name: X-Dossier\n      value: {value}\n"
        )
    };
    bench.write("parent/folder.yml", &adding("parent"));
    bench.write("ailleurs/folder.yml", &adding("ailleurs"));
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    let rest = "\nruntime:\n  variables:\n    - name: s\n      secret: true\n";
    bench.request("ailleurs/sous/r.yml", "GET", &url, rest);
    bench.link("../ailleurs/sous", "parent/sous");
    bench.secret("request/parent/sous/r.yml", "s", "k");

    let shown = bench.with_passphrase(&["parent/sous/r.yml"]);

    assert_eq!(shown.code, 0, "{}", shown.errors);
    let sent = String::from_utf8(received.recv().unwrap()).unwrap();
    assert!(sent.starts_with("GET /k HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains("\r\nX-Dossier: parent\r\n"), "{sent}");
}

/// Coffre, brouillons et réponses, même quand la collection contient le dossier de l'utilisateur.
#[test]
fn the_data_folder_is_never_sent() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    // Plus de mode portable : le dossier de données est celui de l'utilisateur, ici sous la collection.
    fs::remove_dir(bench.data_dir()).unwrap();
    let name = if cfg!(windows) { "IamApi" } else { "iamapi" };
    let file = format!("donnees/{name}/coffre.bin");
    bench.write(&file, "secrets");
    bench.write("donnees/autre.txt", "contenu");
    let home = bench.root().join("donnees");
    let home = home.to_str().unwrap();
    let variables = [("XDG_DATA_HOME", home), ("LOCALAPPDATA", home)];
    let sending = |path: &str| {
        let body = format!(
            "  body:\n    type: file\n    data:\n      - filePath: {path}\n        selected: true\n"
        );
        bench.request(
            "a/r.yml",
            "POST",
            &format!("http://127.0.0.1:{port}/"),
            &body,
        );
        bench.run_with(&["a/r.yml"], &variables)
    };

    let shown = sending(&file);
    assert_eq!(shown.code, 1);
    let path = bench.root().join(&file).canonicalize().unwrap();
    let expected = text(Code::RequestFileData, [("path", &*files::shown(&path))]);
    assert_eq!(shown.errors.trim_end(), expected);
    assert_eq!(received.try_iter().count(), 0);

    // Les autres fichiers se lisent depuis la racine de la collection.
    let shown = sending("donnees/autre.txt");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(received.recv().unwrap().ends_with(b"\r\n\r\ncontenu"));
}

/// Windows ouvrirait `Recette.yml`, dont les secrets sont rangés sous un autre nom. Linux ne le trouve pas : la même
/// collection donne la même réponse.
#[test]
fn an_environment_is_found_by_its_exact_name_only() {
    let bench = Bench::with_collection();
    bench.write(
        "environments/Recette.yml",
        "variables:\n  - name: h\n    value: v\n",
    );
    bench.write("environments/enfant.yml", "extends: recette\n");
    bench.write("environments/juste.yml", "extends: Recette\n");
    bench.request("r.yml", "GET", "http://127.0.0.1:9/{{absente}}", "");
    let expected = [("name", "recette"), ("child", "enfant")];
    for (environment, expected) in [
        ("recette", text(Code::RunEnvironment, [("name", "recette")])),
        ("enfant", text(Code::RunEnvironmentParent, expected)),
        (
            "juste",
            text(Code::RequestMissingVariables, [("names", "absente")]),
        ),
    ] {
        let shown = bench.run(&["r.yml", "--env", environment]);
        assert_eq!(shown.errors.trim_end(), expected);
    }
}

/// Même fichier pour Windows ; le coffre, lui, ne connaît que le nom écrit sur le disque.
#[cfg(windows)]
#[test]
fn a_request_given_in_another_case_keeps_its_secrets() {
    let (port, received) = serve(ok);
    let bench = Bench::with_collection();
    let url = format!("http://127.0.0.1:{port}/{{{{s}}}}");
    let rest = "\nruntime:\n  variables:\n    - name: s\n      secret: true\n";
    bench.request("Clients/Lire tout.yml", "GET", &url, rest);
    bench.link("..\\Clients", "Copie/Lien");
    bench.secret("request/Clients/Lire tout.yml", "s", "direct");
    bench.secret("request/Copie/Lien/Lire tout.yml", "s", "lien");
    for (file, value) in [
        ("clients\\LIRE TOUT.YML", "direct"),
        ("CLIENTS/LIRETO~1.YML", "direct"),
        ("copie\\lien\\lire tout.yml", "lien"),
    ] {
        let shown = bench.with_passphrase(&[file]);
        assert_eq!(shown.code, 0, "{file} : {}", shown.errors);
        let sent = received.recv().unwrap();
        assert!(
            sent.starts_with(format!("GET /{value} HTTP/1.1\r\n").as_bytes()),
            "{file}"
        );
    }
}
