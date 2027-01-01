//! Fichiers et proxys : ce qu'une collection n'obtient pas sans accord, et ce que l'accord ne couvre pas.

use super::bench::*;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use std::fs;

/// Requête qui joint ces fichiers.
fn joining(url: &str, files: &[&str]) -> String {
    let values: String = files
        .iter()
        .map(|file| format!("          - \"{file}\"\n"))
        .collect();
    let body = format!(
        "  body:\n    type: multipart-form\n    data:\n      - name: f\n        type: file\n        value:\n{values}"
    );
    request("POST", url, &body)
}

fn allowed(bench: &Bench, collection: &Collection) -> Vec<String> {
    let space = bench.shell.space(&collection.id).unwrap();
    let described = space.describe(&space.lock());
    let files = described.allowed_files.into_iter();
    files
        .map(|file| file.rsplit(['/', '\\']).next().unwrap().to_owned())
        .collect()
}

fn agree(bench: &Bench, doc: &Doc) -> Result<bool, Failure> {
    bench.shell.files_allow(doc.id.clone(), doc.revision)
}

/// Le refus désigne sa ligne, l'accord vaut pour ce fichier seul, et se retire.
#[test]
fn a_file_from_elsewhere_leaves_after_a_question() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    for name in ["dehors.txt", "voisin.txt"] {
        fs::write(bench.path(name), format!("contenu de {name}")).unwrap();
    }
    let files = [
        (
            "r.yml",
            &*joining(&server.at("/"), &["dedans.txt", "../dehors.txt"]),
        ),
        ("voisin.yml", &joining(&server.at("/"), &["../voisin.txt"])),
        ("dedans.txt", "ici"),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(refused.code, "request.file_outside");
    assert_eq!(refused.field.as_deref(), Some("/http/body/data/0/value/1"));

    assert!(!agree(&bench, &doc).unwrap(), "refusé par l'utilisateur");
    assert!(allowed(&bench, &collection).is_empty());
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    let question = bench.desk.questions.lock().unwrap().pop().unwrap();
    // Sous Windows, le chemin réel commence par `\\?\` : ce n'est pas ce que l'utilisateur connaît.
    let is_plain = !question.contains(r"\\?\");
    assert!(
        is_plain && question.contains("Essai") && question.contains("dehors.txt"),
        "{question}"
    );
    assert_eq!(allowed(&bench, &collection), ["dehors.txt"]);
    bench.send(&doc).unwrap();
    assert!(server.next().contains("contenu de dehors.txt"));
    // Un second clic n'a plus rien à demander.
    assert!(agree(&bench, &doc).unwrap());
    assert_eq!(bench.desk.questions.lock().unwrap().len(), 1);

    let neighbour = bench.doc(&collection, "voisin.yml");
    assert_eq!(
        bench.send(&neighbour).unwrap_err().code,
        "request.file_outside"
    );
    let bench = bench.restarted();
    let collection = bench.wait_collection(|found| found.state == CollectionState::Ready);
    let doc = bench.doc(&collection, "r.yml");
    bench.send(&doc).unwrap();
    bench
        .shell
        .files_forget(collection.id.clone(), 0, false)
        .unwrap();
    assert_eq!(bench.send(&doc).unwrap_err().code, "request.file_outside");
}

/// Une clé permise pour signer ne part dans aucun corps, et son accord se retire à part.
#[test]
fn a_key_from_elsewhere_is_agreed_to_sign_never_to_be_attached() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    fs::write(bench.path("cle.pem"), "pas une clé").unwrap();
    let auth = "  auth:\n    type: oauth1\n    consumerKey: k\n    signatureMethod: RSA-SHA1\n    privateKey:\n      type: file\n      value: \"../cle.pem\"\n";
    let files = [
        ("s.yml", &*request("GET", &server.at("/"), auth)),
        ("j.yml", &*joining(&server.at("/"), &["../cle.pem"])),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "s.yml");
    let refused = |bench: &Bench, doc: &Doc| bench.send(doc).unwrap_err().code;
    assert_eq!(refused(&bench, &doc), "request.certificate_outside");

    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    // La clé est lue : ce qui manque n'est plus l'accord.
    assert_ne!(refused(&bench, &doc), "request.certificate_outside");
    let space = bench.shell.space(&collection.id).unwrap();
    let described = space.describe(&space.lock());
    assert_eq!(described.allowed_certificates.len(), 1);
    assert!(described.allowed_files.is_empty());
    let joined = bench.doc(&collection, "j.yml");
    assert_eq!(refused(&bench, &joined), "request.file_outside");

    let id = collection.id.clone();
    bench.shell.files_forget(id, 0, true).unwrap();
    assert_eq!(refused(&bench, &doc), "request.certificate_outside");
}

/// Un `git pull` met un lien à la place d'un fichier permis : ce qu'il désigne n'est permis à personne, ni avant ni après un geste
/// qui emporte l'accord.
#[cfg(unix)]
#[test]
fn an_agreement_never_covers_what_a_link_put_there_since_leads_to() {
    use std::os::unix::fs::symlink;
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    fs::write(bench.path("prive.txt"), "privé").unwrap();
    let files = [
        (
            "r.yml",
            &*joining(&server.at("/"), &["Clients/.pieces/cle.txt"]),
        ),
        ("Clients/a.yml", &request("GET", "h", "")),
        ("Clients/.pieces/cle.txt", "permis"),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    bench.send(&doc).unwrap();
    assert!(server.next().contains("permis"));

    let place = bench.path("essai/Clients/.pieces/cle.txt");
    fs::remove_file(&place).unwrap();
    symlink(bench.path("prive.txt"), &place).unwrap();
    let refused = |bench: &Bench, doc: &Doc| bench.send(doc).unwrap_err().code;
    assert_eq!(refused(&bench, &doc), "request.file_outside");
    let (id, name) = (collection.id.clone(), "Acheteurs".to_owned());
    bench
        .shell
        .item_rename(id, path("Clients"), name.clone())
        .unwrap();
    bench.edit(&doc, |value| {
        let field = &mut value["http"]["body"]["data"][0]["value"][0];
        *field = format!("{name}/.pieces/cle.txt").into();
    });
    assert_eq!(refused(&bench, &doc), "request.file_outside");
    // Le dossier de la collection change de nom, application fermée.
    let (from, to) = (bench.path("essai"), bench.path("ailleurs"));
    let bench = bench.restarted_after(|| rename(&from, &to));
    let collection = bench.open(&bench.path("ailleurs"));
    let doc = bench.doc(&collection, "r.yml");
    assert_eq!(refused(&bench, &doc), "request.file_outside");
    assert_eq!(allowed(&bench, &collection), ["cle.txt"]);
    assert!(server.got_nothing());
    // Choisi dans le dialogue, un lien vaut pour le fichier où il mène à cet instant.
    let link = bench.path("raccourci.txt");
    symlink(bench.path("prive.txt"), &link).unwrap();
    *bench.desk.files.lock().unwrap() = vec![link];
    bench
        .shell
        .files_pick(doc.id.clone(), false, false)
        .unwrap();
    assert_eq!(allowed(&bench, &collection), ["cle.txt", "prive.txt"]);
}

/// Un lien prend la place du fichier pendant la question : l'accord va à ce qu'elle citait, pas à ce que le lien désigne.
#[cfg(unix)]
#[test]
fn an_agreement_is_for_the_file_the_question_named() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let (place, private) = (bench.path("essai/.cle"), bench.path("prive.txt"));
    fs::write(&private, "privé").unwrap();
    let text = joining(&server.at("/"), &[".cle"]);
    let collection = bench.open_with(&[("r.yml", &text), (".cle", "permis")]);
    let doc = bench.doc(&collection, "r.yml");
    *bench.desk.accepts.lock().unwrap() = true;
    *bench.desk.meanwhile.lock().unwrap() = Some(Box::new(move || {
        fs::remove_file(&place).unwrap();
        std::os::unix::fs::symlink(private, place).unwrap();
    }));
    assert!(agree(&bench, &doc).unwrap());
    assert_eq!(allowed(&bench, &collection), [".cle"]);
    assert_eq!(bench.send(&doc).unwrap_err().code, "request.file_outside");
    assert!(server.got_nothing());
}

/// Tiré d'un secret, un chemin ne se lit pas : aucune question ne le citerait, aucun accord ne le garde.
#[test]
fn a_file_named_by_a_secret_is_never_asked_about() {
    let bench = Bench::new();
    fs::write(bench.path("dehors.txt"), "c").unwrap();
    let files = [
        ("opencollection.yml", &*through("localhost", 9)),
        ("r.yml", &joining("http://127.0.0.1:9/", &["{{hote}}"])),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    let outside = bench.path("dehors.txt");
    bench.fill(&doc, "", "hote", outside.to_str().unwrap());
    *bench.desk.accepts.lock().unwrap() = true;
    let refused = agree(&bench, &doc).unwrap_err();
    assert_eq!(
        (&*refused.code, &*refused.params["path"]),
        ("request.file_outside", "{{hote}}")
    );
    assert!(bench.desk.questions.lock().unwrap().is_empty());
    assert!(allowed(&bench, &collection).is_empty());
}

/// Choisi dans le dialogue du système, un fichier est permis. Le chemin écrit vaut chez un collègue s'il est dans la collection.
/// Le dossier de données, lui, ne se joint jamais.
#[test]
fn a_picked_file_is_allowed_unless_it_is_ours() {
    let bench = Bench::new();
    let files = [
        ("r.yml", &*request("POST", "http://127.0.0.1:9/", "")),
        ("pieces/a.txt", "a"),
        (".cle", "b"),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    fs::write(bench.path("dehors.txt"), "c").unwrap();
    let pick = |files: Vec<std::path::PathBuf>| {
        *bench.desk.files.lock().unwrap() = files;
        bench.shell.files_pick(doc.id.clone(), true, false)
    };
    let outside = bench.path("dehors.txt");
    let written = pick(vec![
        bench.path("essai/pieces/a.txt"),
        bench.path("essai/.cle"),
        outside.clone(),
    ]);
    let expected = ["pieces/a.txt", ".cle", outside.to_str().unwrap()];
    assert_eq!(written.unwrap(), expected);
    assert_eq!(allowed(&bench, &collection), [".cle", "dehors.txt"]);
    assert_eq!(pick(Vec::new()).unwrap(), Vec::<String>::new());
    let shared = bench.path("iamapi-data");
    fs::create_dir(&shared).unwrap();
    fs::write(shared.join("coffre.bin"), "x").unwrap();
    let refused = pick(vec![shared.join("coffre.bin")]).unwrap_err();
    assert_eq!(refused.code, "request.file_data");
    assert_eq!(allowed(&bench, &collection).len(), 2);
}

/// Sans collection, l'accord reste avec le document ; rangé dans une collection, il l'y suit.
#[test]
fn the_files_of_a_request_never_saved_follow_it_into_its_collection() {
    let server = Server::new(|_| ok("", ""));
    let bench = Bench::new();
    let collection = bench.open_with(&[]);
    fs::write(bench.path("dehors.txt"), "contenu").unwrap();
    let doc = bench.shell.doc_new(None).unwrap();
    *bench.desk.files.lock().unwrap() = vec![bench.path("dehors.txt")];
    let picked = bench
        .shell
        .files_pick(doc.id.clone(), false, false)
        .unwrap();
    let url = server.at("/");
    let (revision, _) = bench.edit(&doc, |value| {
        value["http"]["url"] = url.into();
        value["http"]["body"] = serde_json::json!({ "type": "file", "data": [{ "filePath": picked[0], "selected": true }] });
    });
    bench.send(&doc).unwrap();
    assert!(server.next().ends_with("contenu"));
    // Un autre document sans collection n'en profite pas.
    let other = bench.shell.doc_new(None).unwrap();
    let Content::Value { value } = bench.shell.doc_read(doc.id.clone()).unwrap().content else {
        panic!()
    };
    bench.confide(&other, Content::Value { value });
    assert_eq!(bench.send(&other).unwrap_err().code, "request.file_outside");

    let to = (collection.id.clone(), path(""), "r".to_owned());
    bench
        .shell
        .doc_save_as(doc.id.clone(), revision, to.0, to.1, to.2)
        .unwrap();
    assert_eq!(allowed(&bench, &collection), ["dehors.txt"]);
    bench.send(&doc).unwrap();
}

/// Un fichier caché permis change de chemin avec son dossier ; jeté, l'accord part avec lui : un autre peut prendre sa place.
#[test]
fn an_agreement_follows_a_folder_renamed_moved_or_trashed() {
    let bench = Bench::new();
    let text = joining("http://127.0.0.1:9/", &[".cle"]).replace(".cle", "Clients/.cle");
    let collection = bench.open_with(&[
        ("Clients/r.yml", &request("GET", "h", "")),
        ("Clients/.cle", "a"),
        ("Archives/r.yml", &request("GET", "h", "")),
        ("r.yml", &text),
    ]);
    let doc = bench.doc(&collection, "r.yml");
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    let joins = |file: &str| {
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        bench.edit(&now, |value| {
            value["http"]["body"]["data"][0]["value"][0] = file.into()
        });
        bench
            .preview(&doc, None)
            .map(drop)
            .map_err(|failure| failure.code)
    };
    assert_eq!(joins("Clients/.cle"), Ok(()));
    let id = || collection.id.clone();
    let shell = &bench.shell;
    let renamed = shell
        .item_rename(id(), path("Clients"), "Acheteurs".to_owned())
        .unwrap();
    assert_eq!(joins("Acheteurs/.cle"), Ok(()));
    let moved = shell
        .item_move(id(), renamed, path("Archives"), None)
        .unwrap();
    assert_eq!(joins("Archives/Acheteurs/.cle"), Ok(()));
    shell.item_trash(id(), moved, false).unwrap();
    bench.write("essai", &[("Archives/Acheteurs/.cle", "un autre")]);
    assert_eq!(
        joins("Archives/Acheteurs/.cle"),
        Err("request.file_outside".to_owned())
    );
}

/// Le dossier de la collection change de nom, application fermée : ses fichiers cachés permis le restent.
#[test]
fn an_agreement_follows_the_folder_of_the_collection() {
    let bench = Bench::new();
    let collection = bench.open_with(&[
        ("r.yml", &joining("http://127.0.0.1:9/", &[".cle"])),
        (".cle", "a"),
    ]);
    let doc = bench.doc(&collection, "r.yml");
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    let (from, to) = (bench.path("essai"), bench.path("ailleurs"));
    let bench = bench.restarted_after(|| rename(&from, &to));
    let collection = bench.open(&bench.path("ailleurs"));
    let doc = bench.doc(&collection, "r.yml");
    bench.preview(&doc, None).unwrap();
}

/// Ouverte par un lien, ou par un lecteur réseau : les fichiers permis sont gardés sous leur chemin réel. Ils suivent la collection
/// renommée, comme celle que seul le lien fait changer de chemin.
#[test]
fn an_agreement_follows_a_collection_opened_by_another_path() {
    let bench = Bench::new();
    let files = [
        ("r.yml", &*joining("http://127.0.0.1:9/", &[".cle"])),
        (".cle", "a"),
    ];
    bench.write("reel/essai", &files);
    let link = bench.path("lien");
    alias(&bench.path("reel"), &link);
    let doc = bench.doc(&bench.open(&link.join("essai")), "r.yml");
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(agree(&bench, &doc).unwrap());
    let still_joins = |bench: &Bench, folder: &str, real: &str| {
        let collection = bench.open(&link.join(folder));
        let doc = bench.doc(&collection, "r.yml");
        // Gardée ouverte, un autre fil la reconnaît, puis l'annonce.
        bench.until(|| bench.preview(&doc, None).is_ok());
        let space = bench.shell.space(&collection.id).unwrap();
        let allowed = space.lock().choices.allowed_files.clone();
        assert_eq!(allowed, [fs::canonicalize(bench.path(real)).unwrap()]);
    };
    let (from, to) = (bench.path("reel/essai"), bench.path("reel/ailleurs"));
    let bench = bench.restarted_after(|| rename(&from, &to));
    still_joins(&bench, "ailleurs", "reel/ailleurs/.cle");

    let (from, to) = (bench.path("reel"), bench.path("autre"));
    let bench = bench.restarted_after(|| {
        rename(&from, &to);
        // Une jonction est un dossier, un lien n'en est pas un.
        fs::remove_file(&link)
            .or_else(|_| fs::remove_dir(&link))
            .unwrap();
        alias(&to, &link);
    });
    still_joins(&bench, "ailleurs", "autre/ailleurs/.cle");
}

fn through(host: &str, port: u16) -> String {
    format!(
        "opencollection: 1.0.0\ninfo:\n  name: Essai\nconfig:\n  proxy:\n    inherit: false\n    config:\n      hostname: \"{host}\"\n      port: {port}\nrequest:\n  variables:\n    - name: hote\n      secret: true\n"
    )
}

/// Un `git pull` ne peut pas détourner les requêtes : l'accord nomme l'hôte qui sera joint, et ne vaut que pour lui et ce port.
#[test]
fn a_proxy_of_the_collection_needs_an_agreement_for_its_host_and_port() {
    let (proxy, other) = (Server::new(|_| ok("", "")), Server::new(|_| ok("", "")));
    let bench = Bench::new();
    let files = [
        ("opencollection.yml", &*through("LOCALHOST", proxy.port)),
        ("r.yml", &request("GET", "http://exemple.test/", "")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    let name = format!("localhost:{}", proxy.port);
    let shown = bench.preview(&doc, None).unwrap().proxy.unwrap();
    let expected = ProxyUse {
        address: name.clone(),
        from_collection: true,
        allowed: false,
    };
    assert_eq!(shown, expected);
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(
        (&*refused.code, &refused.params["proxy"]),
        ("ui.proxy_unconfirmed", &name)
    );
    let allow = || bench.shell.proxy_allow(doc.id.clone(), doc.revision);
    assert!(!allow().unwrap());
    assert!(proxy.got_nothing());
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(allow().unwrap());
    assert!(bench.desk.questions.lock().unwrap()[1].contains(&name));
    assert!(bench.preview(&doc, None).unwrap().proxy.unwrap().allowed);
    bench.send(&doc).unwrap();
    assert!(proxy.next().starts_with("GET http://exemple.test/ "));

    bench.forget_events();
    bench.write(
        "essai",
        &[("opencollection.yml", &through("localhost", other.port))],
    );
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    let refused = bench.send(&doc).unwrap_err();
    assert_eq!(refused.params["proxy"], format!("localhost:{}", other.port));
    assert!(other.got_nothing());
}

/// « Envoyer quand même » a une issue : une variable qui manque ailleurs que dans le nom du proxy n'empêche pas de l'accepter.
#[test]
fn a_variable_missing_elsewhere_does_not_hold_the_agreement_back() {
    let target = "http://exemple.test/";
    let auth = "  auth:\n    type: bearer\n    token: \"{{rien}}\"\n";
    for text in [
        request("GET", &format!("{target}{{{{rien}}}}"), ""),
        request("GET", target, auth),
    ] {
        let proxy = Server::new(|_| ok("", ""));
        let bench = Bench::new();
        let files = [
            ("opencollection.yml", &*through("localhost", proxy.port)),
            ("r.yml", &text),
        ];
        let collection = bench.open_with(&files);
        let doc = bench.doc(&collection, "r.yml");
        let anyway = || {
            let shot = Shot {
                allow_missing: true,
                ..Shot::default()
            };
            bench.shoot(&doc, shot)
        };
        assert_eq!(anyway().unwrap_err().code, "ui.proxy_unconfirmed");
        *bench.desk.accepts.lock().unwrap() = true;
        let allowed = bench.shell.proxy_allow(doc.id.clone(), doc.revision);
        assert!(allowed.unwrap(), "{text}");
        let question = bench.desk.questions.lock().unwrap().pop().unwrap();
        assert!(question.contains(&format!("localhost:{}", proxy.port)));
        assert!(proxy.got_nothing());
        anyway().unwrap();
        assert!(proxy.next().starts_with(&format!("GET {target}")));
    }
}

/// Une demande de jeton porte le secret du client : elle attend le même accord. Le corps de la requête n'y est pour rien.
#[test]
fn asking_for_a_token_needs_the_same_agreement() {
    let proxy = Server::new(|_| json("{\"access_token\":\"a\",\"token_type\":\"Bearer\"}"));
    let bench = Bench::new();
    let more = "  auth:
    type: oauth2
    flow: client_credentials
    accessTokenUrl: http://sso.test/jeton
    credentials:
      clientId: a
      clientSecret: b
  body:
    type: file
    data:
      - filePath: absent.bin
        selected: true
";
    let files = [
        ("opencollection.yml", &*through("localhost", proxy.port)),
        ("r.yml", &request("POST", "http://exemple.test/", more)),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    let ask = || bench.fetch_token(&doc, None, id());
    assert_eq!(ask().unwrap_err().code, "ui.proxy_unconfirmed");
    assert!(proxy.got_nothing());
    *bench.desk.accepts.lock().unwrap() = true;
    let allowed = bench.shell.proxy_allow(doc.id.clone(), doc.revision);
    assert!(allowed.unwrap());
    assert_eq!(ask().unwrap().state, TokenState::Valid);
    assert!(proxy.next().starts_with("POST http://sso.test/jeton "));
}

/// Une lettre cyrillique se voit, un hôte illisible est refusé avant toute question, et un hôte tiré d'un secret ne s'accepte pas.
#[test]
fn a_misleading_proxy_never_reaches_the_question() {
    let bench = Bench::new();
    let files = [
        ("opencollection.yml", &*through("pr\u{43e}xy.test", 8080)),
        ("r.yml", &request("GET", "http://exemple.test/", "")),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    let shown = |bench: &Bench| {
        bench
            .preview(&doc, None)
            .map(|shown| shown.proxy.unwrap().address)
    };
    assert_eq!(shown(&bench).unwrap(), "xn--prxy-65d.test:8080");
    let allow = || bench.shell.proxy_allow(doc.id.clone(), doc.revision);
    *bench.desk.accepts.lock().unwrap() = true;
    let change = |host: &str| {
        bench.forget_events();
        bench.write("essai", &[("opencollection.yml", &through(host, 8080))]);
        bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    };
    change("proxy\u{202e}.test");
    assert_eq!(shown(&bench).unwrap_err().code, "request.proxy_host");
    assert_eq!(allow().unwrap_err().code, "request.proxy_host");
    change("{{hote}}.test");
    assert_eq!(shown(&bench).unwrap(), "{{hote}}.test:8080");
    assert_eq!(allow().unwrap_err().code, "request.missing_variables");
    bench.fill(&doc, "", "hote", "sentinelle-hote");
    let masked = shown(&bench).unwrap();
    assert!(
        !masked.contains("sentinelle") && masked.contains("•••"),
        "{masked}"
    );
    let refused = allow().unwrap_err();
    assert_eq!(
        (&*refused.code, &refused.params["proxy"]),
        ("ui.proxy_unconfirmed", &masked)
    );
    assert!(bench.desk.questions.lock().unwrap().is_empty());
}

/// Ce que l'écran des réglages écrit, pas encore enregistré : le proxy sert avec son compte, puis plus du tout une fois coupé.
#[test]
fn the_proxy_typed_in_the_settings_of_the_collection_is_followed() {
    let (proxy, direct) = (Server::new(|_| ok("", "")), Server::new(|_| ok("", "")));
    let bench = Bench::new();
    let url = format!("http://exemple.localhost:{}/", direct.port);
    let collection = bench.open_with(&[
        (
            "opencollection.yml",
            "opencollection: 1.0.0\ninfo:\n  name: Essai\n",
        ),
        ("r.yml", &request("GET", &url, "")),
    ]);
    let doc = bench.doc(&collection, "r.yml");
    bench.save_secret(&doc, "proxy_password", "mot").unwrap();
    let parent = bench.doc(&collection, "");
    let typed = serde_json::json!({
        "inherit": false,
        "config": {
            "protocol": "http",
            "hostname": "127.0.0.1",
            "port": proxy.port,
            "auth": { "username": "ada", "password": "{{proxy_password}}" },
        },
    });
    bench.edit(&parent, |value| value["config"]["proxy"] = typed.clone());
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(
        bench
            .shell
            .proxy_allow(doc.id.clone(), doc.revision)
            .unwrap()
    );
    bench.send(&doc).unwrap();
    // `ada:mot`, en base64.
    let received = proxy.next().to_lowercase();
    assert!(
        received.contains("proxy-authorization: basic ywrhom1vda=="),
        "{received}"
    );
    assert!(direct.got_nothing());

    let parent = bench.shell.doc_read(parent.id).unwrap();
    bench.edit(&parent, |value| {
        value["config"]["proxy"]["disabled"] = true.into()
    });
    bench.send(&doc).unwrap();
    direct.next();
    assert!(proxy.got_nothing());
}

/// Choisi pour un certificat, un fichier s'écrit depuis la collection s'il y est. D'ailleurs, il est permis comme certificat, et ne se
/// joint pas pour autant.
#[test]
fn a_picked_certificate_is_allowed_as_such_only() {
    let bench = Bench::new();
    let collection = bench.open_with(&[
        ("opencollection.yml", "info:\n  name: Essai\n"),
        ("certs/client.crt", "x"),
    ]);
    let parent = bench.doc(&collection, "");
    let outside = bench.path("client.key");
    fs::write(&outside, "x").unwrap();
    let pick = |file: &std::path::Path| {
        bench.desk.files.lock().unwrap().push(file.to_owned());
        let id = parent.id.clone();
        bench.shell.files_pick(id, false, true).unwrap().remove(0)
    };
    assert_eq!(
        pick(&bench.path("essai/certs/client.crt")),
        "certs/client.crt"
    );
    assert_eq!(pick(&outside), outside.to_string_lossy());
    let now = bench.collection(&collection.id);
    assert_eq!(now.allowed_certificates.len(), 1);
    assert!(now.allowed_files.is_empty());
}
