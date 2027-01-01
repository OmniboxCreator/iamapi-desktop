//! Ce que l'écran montre avant d'envoyer : aperçu, variables, réglages hérités, secrets révélés, cookies.

use super::bench::*;
use super::shots::*;
use crate::api::*;
use serde_json::json;
use std::fs;
use std::sync::Arc;
use std::time::Instant;

const LOCAL: &str = "environments/local.yml";

const MANIFEST: &str = "opencollection: 1.0.0
info:
  name: Essai
request:
  headers:
    - name: X-Version
      value: \"2\"
  auth:
    type: bearer
    token: \"{{jeton}}\"
  variables:
    - name: jeton
      secret: true
    - name: chemin
      value: \"/v{{version}}\"
    - name: version
      value: \"2\"
  settings:
    http:
      timeout: 5000
      omitHeaders:
        - Accept
";

const FOLDER: &str = "info:
  name: Clients
  type: folder
request:
  auth: inherit
  variables:
    - name: version
      value: \"3\"
    - name: page
      value: \"50\"
    - name: page
      value: \"999\"
      disabled: true
  settings:
    http:
      followRedirects: false
      omitHeaders:
        - User-Agent
";

const ENVIRONMENT: &str = "name: local
extends: commun
variables:
  - name: hote
    value: \"http://127.0.0.1:9\"
  - name: page
    value: \"10\"
";

const PARENT: &str = "name: commun
variables:
  - name: langue
    value: fr
";

fn opened() -> (Bench, Collection, Doc) {
    let bench = Bench::new();
    let text = request(
        "post",
        "{{hote}}{{chemin}}/clients?n={{page}}",
        "  headers:\n    - name: X-Langue\n      value: \"{{langue}}\"\n  auth: inherit\n  body:\n    type: json\n    data: '{\"n\": {{page}}}'\n",
    );
    let collection = bench.open_with(&[
        ("opencollection.yml", MANIFEST),
        ("Clients/folder.yml", FOLDER),
        ("Clients/r.yml", &text),
        (LOCAL, ENVIRONMENT),
        ("environments/commun.yml", PARENT),
    ]);
    bench.choose(&collection, LOCAL);
    let doc = bench.doc(&collection, "Clients/r.yml");
    (bench, collection, doc)
}

fn origin(level: Level, name: &str, at: Option<&str>) -> Origin {
    Origin {
        level,
        name: name.to_owned(),
        path: at.map(path),
    }
}

#[test]
fn a_preview_says_what_would_leave_and_where_it_comes_from() {
    let (bench, _, doc) = opened();
    let missing = bench.preview(&doc, Some(LOCAL)).unwrap().missing;
    let expected = Missing {
        name: "jeton".to_owned(),
        secret: true,
        origin: Some(origin(Level::Collection, "", Some(""))),
        elsewhere: Vec::new(),
        used_in: vec![Place::Auth],
    };
    assert_eq!(missing, [expected]);
    // Regarder ne donne pas d'identité à la collection : ce serait un fichier de plus dans son dépôt.
    assert!(!bench.path("essai/iamapi.json").exists());
    bench.fill(&doc, "", "jeton", "sentinelle-jeton");

    let shown = bench.preview(&doc, Some(LOCAL)).unwrap();
    assert_eq!(shown.missing, []);
    assert_eq!(
        (&*shown.method, &*shown.address),
        ("POST", "http://127.0.0.1:9/v3/clients?n=50")
    );
    assert_eq!((shown.body_size, &shown.body_failure), (9, &None));
    let headers = shown.headers.iter().map(|header| {
        let level = header.origin.as_ref().map(|origin| origin.level);
        (&*header.name, &*header.value, header.masked, level)
    });
    let agreed = |name| shown.headers.iter().any(|header| header.name == name);
    let written = headers.filter(|(.., level)| level.is_some());
    assert_eq!(
        written.collect::<Vec<_>>(),
        [
            ("X-Version", "2", false, Some(Level::Collection)),
            ("X-Langue", "fr", false, Some(Level::Request)),
        ]
    );
    assert!(agreed("Content-Type") && agreed("Host") && !agreed("Accept") && !agreed("User-Agent"));
    let auth = shown
        .headers
        .iter()
        .find(|header| header.name == "Authorization");
    assert_eq!(
        auth.map(|header| (&*header.value, header.masked)),
        Some(("•••", true))
    );
    let auth = shown.auth.unwrap();
    assert_eq!((&*auth.kind, auth.origin.path), ("bearer", Some(path(""))));
    assert_eq!(shown.proxy, None);
}

/// La position est celle du texte écrit, et une variable qui vaut un nombre est un nombre.
/// Une signature se calcule à l'envoi : l'aperçu l'annonce, sans en-tête vide ni clé.
#[test]
fn a_signature_is_announced_without_its_value() {
    let (bench, _, doc) = opened();
    bench.edit(&doc, |value| {
        value["http"]["auth"] = json!({
            "type": "awsv4", "accessKeyId": "IDENTIFIANT", "secretAccessKey": "sentinelle-cle",
            "service": "execute-api", "region": "eu-west-3",
        });
    });
    let shown = bench.preview(&doc, Some(LOCAL)).unwrap();
    let value = |name: &str| {
        let mut headers = shown.headers.iter();
        let found = headers.find(|header| header.name.eq_ignore_ascii_case(name));
        found.map(|header| (&*header.value, header.masked))
    };
    assert_eq!(value("authorization"), Some(("AWS4-HMAC-SHA256 •••", true)));
    assert_eq!(value("x-amz-date"), Some(("•••", true)));
    assert!(!format!("{shown:?}").contains("sentinelle-cle"));
}

#[test]
fn a_faulty_body_is_shown_where_it_is_written() {
    let (bench, _, doc) = opened();
    let read = |body: &str| {
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        bench.edit(&now, |value| value["http"]["body"]["data"] = body.into());
        bench.preview(&doc, Some(LOCAL)).unwrap().body_failure
    };
    assert_eq!(read("{\"n\": {{page}}}"), None);
    assert_eq!(read(" \n"), None);
    let fault = read("{\"n\": {{page}},\n \"m\" 1}").unwrap();
    assert_eq!(fault.code, "convert.syntax");
    assert_eq!(
        (&*fault.params["line"], &*fault.params["expected"]),
        ("2", "colon")
    );
}

#[test]
fn an_unusable_request_says_why_at_its_field() {
    let (bench, _, doc) = opened();
    let refused = |change: fn(&mut serde_json::Value)| {
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        bench.edit(&now, change);
        let refused = bench.preview(&doc, Some(LOCAL)).unwrap_err();
        (refused.code, refused.field.unwrap_or_default())
    };
    let known = |code: &str, field: &str| (code.to_owned(), field.to_owned());
    assert_eq!(
        refused(|value| value["http"]["url"] = "ftp://h".into()),
        known("request.url_scheme", "/http/url")
    );
    assert_eq!(
        refused(|value| {
            value["http"]["url"] = "h".into();
            value["http"]["body"] = json!({ "type": "multipart-form", "data": [
                { "name": "t", "value": "x" },
                { "name": "f", "type": "file", "value": ["absent.txt"] },
            ] });
        }),
        known("request.file_missing", "/http/body/data/1/value/0")
    );
    // Une adresse vide n'empêche pas de montrer le reste.
    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    bench.edit(&now, |value| {
        value["http"]["url"] = "".into();
        value["http"].as_object_mut().unwrap().shift_remove("body");
    });
    assert_eq!(bench.preview(&doc, Some(LOCAL)).unwrap().address, "");
}

/// Chaque sorte de document montre ses variables et celles dont il hérite, telles qu'écrites, une ligne décochée exceptée.
#[test]
fn variables_are_listed_from_any_document() {
    let (bench, collection, doc) = opened();
    let list = |id: &DocId| {
        let listed = bench.shell.variables_list(id.clone()).unwrap();
        let rows = listed.into_iter().map(|one| {
            let written = one.written.unwrap_or_else(|| "secrète".to_owned());
            (one.name, written, one.origin.path.map(|path| path.0))
        });
        rows.collect::<Vec<_>>()
    };
    let row = |name: &str, written: &str, at: Option<&str>| {
        (name.to_owned(), written.to_owned(), at.map(str::to_owned))
    };
    let (common, local) = (Some("environments/commun.yml"), Some(LOCAL));
    let common_rows = |page, version| {
        vec![
            row("chemin", "/v{{version}}", Some("")),
            row("hote", "http://127.0.0.1:9", local),
            row("jeton", "secrète", Some("")),
            row("langue", "fr", common),
            page,
            version,
        ]
    };
    let folder = Some("Clients");
    let of_request = common_rows(row("page", "50", folder), row("version", "3", folder));
    assert_eq!(list(&doc.id), of_request);
    // Sur le dossier lui-même, les siennes n'ont pas de chemin.
    let own = bench.doc(&collection, "Clients");
    let of_folder = common_rows(row("page", "50", None), row("version", "3", None));
    assert_eq!(list(&own.id), of_folder);
    // La collection passe après l'environnement actif.
    let root = bench.doc(&collection, "");
    let mut of_root = common_rows(row("page", "10", local), row("version", "2", None));
    for row in &mut of_root {
        row.2 = row.2.take().filter(|path| !path.is_empty());
    }
    assert_eq!(list(&root.id), of_root);
    // Un environnement qui n'est pas l'actif montre les siennes et celles de la collection.
    let parent = bench.doc(&collection, "environments/commun.yml");
    let of_parent = [
        row("chemin", "/v{{version}}", Some("")),
        row("jeton", "secrète", Some("")),
        row("langue", "fr", None),
        row("version", "2", Some("")),
    ];
    assert_eq!(list(&parent.id), of_parent);

    let listed = bench.shell.variables_list(doc.id.clone()).unwrap();
    let page = listed.iter().find(|one| one.name == "page").unwrap();
    assert_eq!(page.shadows, [origin(Level::Environment, "local", local)]);
    let path = listed.iter().find(|one| one.name == "chemin").unwrap();
    assert_eq!(path.value.as_deref(), Some("/v3"));
}

/// Un parent qu'aucun onglet ne montre se lit une fois, pas à chaque frappe ; changé par un autre programme, il est relu, et l'écran
/// l'apprend.
#[test]
fn a_parent_is_read_once_until_someone_changes_it() {
    let (bench, collection, doc) = opened();
    let address = || bench.preview(&doc, Some(LOCAL)).unwrap().address;
    assert_eq!(address(), "http://127.0.0.1:9/v3/clients?n=50");
    let space = bench.shell.space(&collection.id).unwrap();
    let kept = |file: &str| {
        let inside = space.lock();
        inside.parents.get(file).map(|read| read.clone().unwrap())
    };
    let first = ["opencollection.yml", "Clients/folder.yml", LOCAL].map(|file| {
        let read = kept(file).unwrap_or_else(|| panic!("{file} pas gardé"));
        (file, read.unwrap())
    });
    bench.edit(&doc, |value| {
        value["http"]["url"] = "{{hote}}/{{version}}".into()
    });
    assert_eq!(address(), "http://127.0.0.1:9/3");
    bench.shell.variables_list(doc.id.clone()).unwrap();
    for (file, read) in &first {
        assert!(
            Arc::ptr_eq(read, &kept(file).unwrap().unwrap()),
            "{file} relu"
        );
    }

    // `git pull` : ni l'arbre, ni les onglets ne changent.
    bench.forget_events();
    let file = bench.path("essai/Clients/folder.yml");
    fs::write(&file, FOLDER.replace("\"3\"", "\"4\"")).unwrap();
    let wait =
        || bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    wait();
    assert_eq!(address(), "http://127.0.0.1:9/4");
    // Avec un document ouvert, qui suffit à le dire : le parent est oublié quand même.
    let shown = bench.doc(&collection, "environments/commun.yml");
    bench.forget_events();
    fs::write(&file, FOLDER.replace("\"3\"", "\"6\"")).unwrap();
    fs::write(
        bench.path("essai/environments/commun.yml"),
        PARENT.replace("fr", "en"),
    )
    .unwrap();
    bench.wait_doc(&shown.id);
    wait();
    assert_eq!(address(), "http://127.0.0.1:9/6");
}

/// Sur un partage réseau, personne n'annonce ce que fait un autre poste : l'aperçu garde ce qu'il a lu, l'envoi relit, ne part pas,
/// et l'écran apprend alors qu'il montrait autre chose.
#[test]
fn a_send_reads_again_the_parents_nobody_watches() {
    let (bench, collection, doc) = opened();
    bench.fill(&doc, "", "jeton", "sentinelle-jeton");
    bench.unwatch(&collection);
    let address = || bench.preview(&doc, Some(LOCAL)).unwrap().address;
    assert_eq!(address(), "http://127.0.0.1:9/v3/clients?n=50");
    let file = bench.path("essai/Clients/folder.yml");
    let changed = FOLDER.replace("\"3\"", "\"5\"");
    let steps = [
        (Some(&*changed), "http://127.0.0.1:9/v5/clients?n=50"),
        // Parti, puis revenu : son absence aussi se relit.
        (None, "http://127.0.0.1:9/v2/clients?n=10"),
        (Some(FOLDER), "http://127.0.0.1:9/v3/clients?n=50"),
    ];
    let mut shown = "http://127.0.0.1:9/v3/clients?n=50";
    for (content, sent) in steps {
        match content {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        assert_eq!(address(), shown);
        bench.forget_events();
        let send = || bench.send_in(&doc, LOCAL).unwrap_err().code;
        assert_eq!(send(), "ui.doc_stale");
        bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
        assert_eq!(address(), sent);
        // Vue, elle part : personne n'écoute à ce port.
        assert_eq!(send(), "net.refused");
        shown = sent;
    }
}

/// Personne ne surveille : un geste, ou une valeur enregistrée dans un parent, fait oublier de lui-même ce qui en était gardé.
#[test]
fn what_is_changed_here_is_read_again_without_being_told() {
    let (bench, collection, doc) = opened();
    bench.unwatch(&collection);
    let address = || {
        bench
            .preview(&doc, Some(LOCAL))
            .map(|shown| shown.address)
            .map_err(|failure| failure.code)
    };
    let expected = |port: u8| Ok(format!("http://127.0.0.1:{port}/v3/clients?n=50"));
    assert_eq!(address(), expected(9));
    // `local` en hérite : le geste y récrit `extends`.
    let parent = path("environments/commun.yml");
    let renamed = bench
        .shell
        .item_rename(collection.id.clone(), parent, "socle".to_owned());
    assert_eq!(renamed.unwrap(), path("environments/socle.yml"));
    assert_eq!(address(), expected(9));

    let to = VariableTarget(Some(path(LOCAL)));
    let (name, value) = ("hote".to_owned(), "http://127.0.0.1:10".to_owned());
    let saved = bench
        .shell
        .variable_save(doc.id.clone(), to, name, value, false, None);
    saved.unwrap();
    assert_eq!(address(), expected(10));
}

/// `folder.yml`, parmi les environnements, en est un : son brouillon compte comme celui de tout autre.
#[test]
fn an_environment_named_folder_is_not_taken_for_a_folder() {
    let at = "environments/folder.yml";
    let bench = Bench::new();
    let environment =
        "name: folder\nvariables:\n  - name: hote\n    value: \"http://127.0.0.1:9\"\n";
    let text = request("GET", "{{hote}}/x", "");
    let collection = bench.open_with(&[("r.yml", &text), (at, environment)]);
    bench.choose(&collection, at);
    let [doc, own] = ["r.yml", at].map(|name| bench.doc(&collection, name));
    bench.edit(&own, |value| {
        value["variables"][0]["value"] = "http://127.0.0.1:10".into();
    });
    let shown = bench.preview(&doc, Some(at)).unwrap();
    assert_eq!(shown.address, "http://127.0.0.1:10/x");
    let listed = bench.shell.variables_list(own.id).unwrap();
    assert_eq!(listed[0].value.as_deref(), Some("http://127.0.0.1:10"));
}

/// Enregistrer un parent, puis fermer son onglet : la version d'avant, lue une première fois, ne revient pas.
#[test]
fn a_parent_saved_here_is_not_the_one_read_before() {
    let (bench, collection, doc) = opened();
    let address = || bench.preview(&doc, Some(LOCAL)).unwrap().address;
    assert_eq!(address(), "http://127.0.0.1:9/v3/clients?n=50");
    let folder = bench.doc(&collection, "Clients");
    let (revision, _) = bench.edit(&folder, |value| {
        value["request"]["variables"][0]["value"] = "5".into();
    });
    // Le brouillon compte déjà.
    assert_eq!(address(), "http://127.0.0.1:9/v5/clients?n=50");
    bench.save(&folder, revision).unwrap();
    bench.shell.doc_close(folder.id).unwrap();
    assert_eq!(address(), "http://127.0.0.1:9/v5/clients?n=50");
    // Un brouillon abandonné ne compte plus, et les autres onglets l'apprennent.
    let folder = bench.doc(&collection, "Clients");
    bench.edit(&folder, |value| {
        value["request"]["variables"][0]["value"] = "7".into();
    });
    assert_eq!(address(), "http://127.0.0.1:9/v7/clients?n=50");
    bench.forget_events();
    bench.shell.doc_close(folder.id).unwrap();
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    assert_eq!(address(), "http://127.0.0.1:9/v5/clients?n=50");
}

#[test]
fn inherited_settings_name_the_level_that_sets_them() {
    let (bench, collection, doc) = opened();
    let read = |id: &DocId| bench.shell.settings_inherited(id.clone()).unwrap();
    let folder = origin(Level::Folder, "Clients", Some("Clients"));
    let root = origin(Level::Collection, "", Some(""));
    let of_request = read(&doc.id);
    let timeout = (of_request.timeout.value, of_request.timeout.origin);
    assert_eq!(timeout, (5000, Some(root.clone())));
    let follow = of_request.follow_redirects;
    assert_eq!((follow.value, follow.origin), (false, Some(folder.clone())));
    let max = of_request.max_redirects;
    assert_eq!((max.value, max.origin), (5, None));
    let omitted = of_request.omit_headers.iter();
    let omitted: Vec<_> = omitted.map(|one| (&*one.name, &one.origin)).collect();
    assert_eq!(omitted, [("User-Agent", &folder), ("Accept", &root)]);
    // Ce que le dossier écrit lui-même n'est pas hérité.
    let of_folder = read(&bench.doc(&collection, "Clients").id);
    let follow = of_folder.follow_redirects;
    assert_eq!((follow.value, follow.origin), (true, None));
    assert_eq!(of_folder.omit_headers.len(), 1);
    let of_root = read(&bench.doc(&collection, "").id);
    let timeout = (of_root.timeout.value, &of_root.timeout.origin);
    assert_eq!(timeout, (30_000, &None));
    let alone = read(&bench.shell.doc_new(None).unwrap().id);
    assert_eq!(alone, of_root);
}

/// Disque plein : rien de neuf n'entre au coffre, mais les requêtes partent avec ce qu'il a déjà.
#[test]
fn a_secret_is_still_employed_while_the_base_cannot_write() {
    let (bench, _, doc) = opened();
    bench.fill(&doc, "", "jeton", "sentinelle-jeton");
    refuse(&bench.sqlite(), &TABLES);
    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    bench.edit(&now, |value| value["info"]["name"] = json!("Autre"));
    assert_eq!(bench.shell.settle().unwrap_err().code, "ui.draft_storage");
    let reveal = bench.shell.secret_reveal(doc.id, "jeton".to_owned());
    assert_eq!(reveal.unwrap(), "sentinelle-jeton");
}

/// Un geste montre la valeur, l'autre la copie sans la montrer. Un repère désigne ce que l'écran a reçu, même si sa ligne a bougé.
#[test]
fn a_secret_is_shown_only_when_asked() {
    let (bench, _, doc) = opened();
    bench.fill(&doc, "", "jeton", "sentinelle-jeton");
    let reveal = |name: &str| bench.shell.secret_reveal(doc.id.clone(), name.to_owned());
    assert_eq!(reveal("jeton").unwrap(), "sentinelle-jeton");
    bench
        .shell
        .secret_copy(doc.id.clone(), "jeton".to_owned())
        .unwrap();
    let copied = bench.desk.copied.lock().unwrap().pop();
    assert_eq!(copied, Some(("sentinelle-jeton".to_owned(), true)));
    assert_eq!(
        reveal("absente").unwrap_err().code,
        "request.missing_variables"
    );

    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    bench.edit(&now, |value| {
        value["http"]["auth"] =
            json!({ "type": "basic", "username": "ada", "password": "en-clair" });
    });
    let shown = bench.shell.doc_read(doc.id.clone()).unwrap();
    assert_eq!(reveal("$masked:/http/auth/password").unwrap(), "en-clair");
    bench.edit(&shown, |value| {
        let auth = value["http"]["auth"].take();
        value["http"]["auth"] = json!({ "type": "bearer", "token": auth["password"] });
    });
    assert_eq!(reveal("$masked:/http/auth/password").unwrap(), "en-clair");
    assert_eq!(
        reveal("$masked:/http/url/rien").unwrap_err().code,
        "ui.secret_lost"
    );
}

/// Une autre valeur du même secret ailleurs se propose ; un environnement qui ne fait que le déclarer, non.
#[test]
fn a_missing_variable_names_the_environments_that_have_it() {
    let bench = Bench::new();
    let named = |name: &str, line: &str| format!("name: {name}\nvariables:\n{line}");
    let secret = "  - name: cle\n    secret: true\n";
    let files = [
        ("r.yml", &*request("GET", "http://127.0.0.1:9/{{cle}}", "")),
        ("environments/a.yml", &named("a", secret)),
        ("environments/b.yml", &named("b", secret)),
        (
            "environments/c.yml",
            &named("c", "  - name: cle\n    value: ouverte\n"),
        ),
        (
            "environments/d.yml",
            &named(
                "d",
                "  - name: cle\n    value: ouverte\n    disabled: true\n",
            ),
        ),
    ];
    let collection = bench.open_with(&files);
    let doc = bench.doc(&collection, "r.yml");
    bench.choose(&collection, "environments/b.yml");
    bench.fill(&doc, "environments/b.yml", "cle", "sentinelle-b");
    bench.choose(&collection, "environments/a.yml");
    let shown = bench.preview(&doc, Some("environments/a.yml")).unwrap();
    assert_eq!(shown.missing[0].elsewhere, ["b", "c"]);
}

#[test]
fn cookies_are_edited_without_showing_their_value() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let key = |name: &str| CookieKey {
        domain: "h.test".to_owned(),
        path: "/".to_owned(),
        name: name.to_owned(),
    };
    let cookie = |name: &str, value: Option<&str>| Cookie {
        key: key(name),
        value: value.map(str::to_owned),
        expires_at: Some(4_102_444_800_000),
        host_only: true,
        secure: false,
        http_only: true,
        same_site: Some(SameSite::Lax),
    };
    shell
        .cookie_save(None, cookie("a", Some("sentinelle-a")), None)
        .unwrap();
    let kept = cookie("a", None);
    assert_eq!(shell.cookies_list(None).unwrap(), [kept]);
    // Renommé sans retaper sa valeur.
    shell
        .cookie_save(None, cookie("b", None), Some(key("a")))
        .unwrap();
    assert_eq!(shell.cookie_reveal(None, key("b")).unwrap(), "sentinelle-a");
    let refused = shell.cookie_reveal(None, key("a")).unwrap_err();
    assert_eq!(refused.code, "cookies.missing");
    // Expiré depuis longtemps, ou bien plus tard que le système ne sait dater.
    let past = Cookie {
        expires_at: Some(-1),
        ..cookie("c", Some("x"))
    };
    shell.cookie_save(None, past, None).unwrap();
    let far = Cookie {
        expires_at: Some(i64::MAX),
        ..cookie("d", Some("x"))
    };
    shell.cookie_save(None, far, None).unwrap();
    let names = |shell: &crate::shell::Shell| {
        let kept = shell.cookies_list(None).unwrap().into_iter();
        kept.map(|cookie| cookie.key.name).collect::<Vec<_>>()
    };
    assert_eq!(names(shell), ["b", "d"]);
    shell
        .cookies_delete(None, vec![key("b"), key("d")])
        .unwrap();
    assert!(names(shell).is_empty());
}

/// Environnements de 1 000 lignes où les 20 variables que cite `manque.yml` ont une valeur au coffre.
const OTHERS: usize = 10;

/// 5 000 requêtes, 1 000 variables, 400 secrets au coffre dont 20 dans l'environnement actif. Rend une requête où rien ne manque, et
/// une où il manque 20 variables.
fn large() -> (Bench, [Doc; 2]) {
    let bench = Bench::new();
    let text = request("GET", "{{v7}}/{{v8}}", "  auth: inherit\n");
    let secrets: String = (0..20)
        .map(|n| format!("  - name: o{n}\n    secret: true\n"))
        .collect();
    let values: String = (0..1_000)
        .map(|n| format!("  - name: v{n}\n    value: http://127.0.0.1:9/{n}\n"))
        .collect();
    let own = secrets.replace("name: o", "name: s");
    let environment = format!("name: local\nvariables:\n{values}{own}");
    let missing: String = (0..20).map(|n| format!("/{{{{o{n}}}}}")).collect();
    let missing = request("GET", &format!("http://127.0.0.1:9{missing}"), "");
    let named = |n| format!("environments/e{n}.yml");
    let names = (0..5_000).map(|n| format!("d{}/r{n}.yml", n % 100));
    let mut files: Vec<_> = names.map(|name| (name, text.clone())).collect();
    files.extend([
        (LOCAL.to_owned(), environment),
        ("manque.yml".to_owned(), missing),
    ]);
    let other = |n| format!("name: e{n}\nvariables:\n{values}{secrets}");
    files.extend((0..OTHERS).map(|n| (named(n), other(n))));
    let files = files.iter().map(|(name, text)| (&**name, &**text));
    let collection = bench.open_with(&files.collect::<Vec<_>>());
    bench.choose(&collection, LOCAL);
    let docs = ["d7/r7.yml", "manque.yml"].map(|name| bench.doc(&collection, name));
    let space = bench.shell.space(&collection.id).unwrap();
    let owner = bench.shell.owner(&space).unwrap();
    let kept = |scope: &str, name: String| {
        let value = iamapi_core::vault::Secret::new("x".repeat(40));
        let set = |vault: &mut iamapi_core::vault::Vault| vault.set(&owner, scope, &name, value);
        bench.shell.vault(set).unwrap();
    };
    for n in 0..200 {
        let scope = if n < 20 {
            "environment/local"
        } else {
            "collection"
        };
        kept(scope, format!("s{n}"));
        kept(
            &format!("environment/e{}", n % OTHERS),
            format!("o{}", n / OTHERS),
        );
    }
    (bench, docs)
}

/// Ce que coûte une frappe dans une grande collection.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn measures_a_keystroke_in_a_large_collection() {
    let (bench, [doc, unfilled]) = large();
    let timed = |what: &str, work: &dyn Fn() -> usize| {
        let spans = (0..50).map(|_| {
            let start = Instant::now();
            assert!(work() < usize::MAX);
            start.elapsed()
        });
        let mut spans: Vec<_> = spans.collect();
        let first = spans[0];
        spans.sort();
        println!(
            "{what} : première {first:?}, médiane {:?}, pire {:?}",
            spans[25], spans[49]
        );
    };
    let variables = || bench.shell.variables_list(doc.id.clone()).unwrap();
    timed("aperçu", &|| {
        bench.preview(&doc, Some(LOCAL)).unwrap().headers.len()
    });
    timed("aperçu, 20 variables manquantes", &|| {
        let shown = bench.preview(&unfilled, Some(LOCAL)).unwrap();
        assert_eq!(shown.missing.len(), 20);
        assert_eq!(shown.missing[19].elsewhere.len(), OTHERS);
        shown.missing.len()
    });
    timed("variables", &|| variables().len());
    timed("jeton", &|| {
        usize::from(bench.token(&doc).expires_at.is_some())
    });
    let start = Instant::now();
    iamapi_core::net::Client::new(iamapi_core::net::ClientOptions::new(bench.data())).unwrap();
    println!("magasin de certificats : {:?}", start.elapsed());
}

#[test]
fn globals_apply_to_all_collections_below_their_own_variables() {
    let bench = Bench::new();
    let settings = Settings {
        global_variables: r#"{"version":1,"account":{"id":42},"flag":false}"#.into(),
        ..Settings::default()
    };
    bench.shell.settings_save(settings.clone(), None).unwrap();
    let mut invalid = settings.clone();
    invalid.global_variables = "[]".into();
    let refused = bench.shell.settings_save(invalid, None).unwrap_err();
    assert_eq!(refused.code, "ui.settings.globals_invalid");
    assert_eq!(
        bench.shell.settings().global_variables,
        settings.global_variables
    );

    let text = request(
        "GET",
        "https://api.test/{{version}}/{{account.id}}/{{flag}}",
        "",
    );
    let collection = bench.open_with(&[("r.yml", &text), ("opencollection.yml", MANIFEST)]);
    let doc = bench.doc(&collection, "r.yml");
    assert_eq!(
        bench.preview(&doc, None).unwrap().address,
        "https://api.test/2/42/false"
    );
    let variables = bench.shell.variables_list(doc.id.clone()).unwrap();
    let entry = |name| variables.iter().find(|var| var.name == name).unwrap();
    assert_eq!(entry("flag").origin.level, Level::Global);
    assert!(entry("flag").origin.path.is_none());
    assert_eq!(entry("version").shadows[0].level, Level::Global);

    bench.write("autre", &[("r.yml", &text)]);
    let other = bench.open(&bench.path("autre"));
    let doc = bench.doc(&other, "r.yml");
    assert_eq!(
        bench.preview(&doc, None).unwrap().address,
        "https://api.test/1/42/false"
    );
}

/// Un parent choisi à l'écran sert avant d'être enregistré, seul ou en liste ; une boucle se dit sans rien envoyer.
#[test]
fn a_parent_just_chosen_gives_its_variables() {
    let environment = |name: &str, host: &str| {
        format!("name: {name}\nvariables:\n  - name: {host}\n    value: {name}.test\n")
    };
    let [own, first, last] = [
        "environments/r.yml",
        "environments/a.yml",
        "environments/b.yml",
    ];
    let bench = Bench::new();
    let collection = bench.open_with(&[
        ("opencollection.yml", "info:\n  name: Essai\n"),
        ("r.yml", &request("GET", "http://{{hote}}/", "")),
        (own, &environment("r", "autre")),
        (first, &environment("a", "hote")),
        (last, &environment("b", "hote")),
    ]);
    bench.choose(&collection, own);
    let doc = bench.doc(&collection, "r.yml");
    let set = |path: &str, parents: serde_json::Value| {
        let now = bench.doc(&collection, path);
        bench.edit(&now, |value| value["extends"] = parents.clone());
    };
    let preview = || bench.preview(&doc, Some(own));
    assert_eq!(preview().unwrap().missing.len(), 1);
    set(own, "a".into());
    assert_eq!(preview().unwrap().address, "http://a.test/");
    set(own, serde_json::json!(["a", "b"]));
    assert_eq!(preview().unwrap().address, "http://b.test/");
    set(first, "r".into());
    assert_eq!(preview().unwrap_err().code, "run.environment_cycle");
}
