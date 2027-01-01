//! Réponses gardées, leurs vues et leurs fichiers. Chacune vient d'un serveur local, par le vrai `net::Client`.

use super::bench::*;
use super::servers::{Reply, Server};
use crate::api::*;
use crate::data::DataDir;
use crate::kept::Kept;
use crate::sandbox;
use crate::shell::Shell;
use iamapi_core::error::Result as CoreResult;
use iamapi_core::net::{Client, ClientOptions, Exchange as Received};
use iamapi_core::request::{Defaults, Proxy};
use iamapi_core::run::{Context, Source, Target};
use iamapi_core::store;
use iamapi_core::vault::{Redactor, Secret};
use iamapi_core::view;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;
use tauri::async_runtime::block_on;

const SECRET: &str = "sentinelle-é-51";
const ROLE: &str = "IAMAPI_TEST_BUILDER";

fn answer(headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{headers}\r\n",
        body.len()
    );
    // Un octet par caractère : ISO-8859-1, comme bien des serveurs.
    let head = head.chars().map(|c| u8::try_from(c).unwrap());
    head.chain(body.iter().copied()).collect()
}

pub(super) fn doc(name: &str) -> DocId {
    DocId(name.to_owned())
}

/// Ni parent, ni coffre.
struct Nothing;

impl Source for Nothing {
    fn document(&self, _: &store::RelPath) -> CoreResult<Option<Value>> {
        Ok(None)
    }
    fn secret(&self, _: &str, _: &str) -> CoreResult<Option<Secret>> {
        Ok(None)
    }
}

/// Un simple `GET`, sans passer par l'envoi : ces essais choisissent eux-mêmes le document et les secrets de la réponse.
fn get(client: &Client, url: &str) -> CoreResult<Received> {
    let request = json!({ "info": { "type": "http" }, "http": { "method": "GET", "url": url } });
    let target = Target {
        path: None,
        request: &request,
        environment: None,
    };
    let defaults = Defaults {
        root: PathBuf::new(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: Some(Duration::from_secs(120)),
        follow_redirects: true,
        max_redirects: 5,
        verify_tls: true,
        proxy: Proxy::Off,
    };
    let prepared = Context::load(&Nothing, &target)?.prepare(&defaults)?;
    block_on(prepared.send(client, None, &|_| {}))
}

/// Reçoit une réponse, pour le document `d`, avec [`SECRET`] pour seul secret de l'envoi.
pub(super) fn received(shell: &Shell, path: &str, headers: &str, body: &[u8]) -> Kept {
    let client = Client::new(ClientOptions::new(shell.responses())).unwrap();
    let answer = answer(headers, body);
    let server = Server::new(move |_| Reply::Raw(answer.clone()));
    let exchange = get(&client, &server.at(path)).ok().unwrap();
    let stored = &exchange.response.body;
    let kind = view::body_kind(&stored.path, stored.content_type.as_deref()).unwrap();
    let mut secrets = vec![Secret::new(SECRET)];
    secrets.extend(exchange.cookies());
    let redactor = Redactor::new(&secrets);
    Kept {
        doc: doc("d"),
        exchange,
        redactor,
        kind,
        page: OnceLock::new(),
    }
}

/// La garde comme le fait un envoi que personne n'arrête.
pub(super) fn arrived(shell: &Shell, kept: Kept) -> ResponseId {
    let id = ResponseId(uuid::Uuid::new_v4().to_string());
    assert!(shell.keep_response(&id, kept, || false));
    id
}

pub(super) fn receive(shell: &Shell, path: &str, headers: &str, body: &[u8]) -> ResponseId {
    arrived(shell, received(shell, path, headers, body))
}

pub(super) fn json(shell: &Shell, body: &str) -> ResponseId {
    receive(
        shell,
        "/",
        "Content-Type: application/json\r\n",
        body.as_bytes(),
    )
}

/// Assez pour que sa vue prenne plus d'une seconde sans optimisation.
pub(super) fn large() -> String {
    let record = format!(r#"{{"id":1,"nom":"molette","jeton":"{SECRET}","lignes":[1,2,3]}},"#);
    format!("[{}0]", record.repeat(12_000_000 / record.len()))
}

pub(super) fn pretty(shell: &Shell, response: &ResponseId) -> Result<ResponseView, Failure> {
    shell.response_view(response.clone(), ResponseFormat::Pretty, false, 80)
}

pub(super) fn raw(shell: &Shell, response: &ResponseId) -> Result<ResponseView, Failure> {
    shell.response_view(response.clone(), ResponseFormat::Raw, false, 80)
}

pub(super) fn texts(shell: &Shell, view: &ResponseView) -> Vec<String> {
    let rows = shell.response_rows(view.id.clone(), 0, 1000).unwrap();
    rows.into_iter().map(|row| row.text).collect()
}

pub(super) fn stored(bench: &Bench) -> Vec<PathBuf> {
    files(&bench.shell.responses())
}

pub(super) fn code<T>(result: Result<T, Failure>) -> String {
    result
        .err()
        .map_or("aucune erreur".to_owned(), |failure| failure.code)
}

/// Construit une vue sur un autre fil, et attend que son fichier existe.
pub(super) fn building(bench: &Bench, response: &ResponseId) -> thread::JoinHandle<String> {
    let before = stored(bench).len();
    let (shell, response) = (Arc::clone(&bench.shell), response.clone());
    let building = thread::spawn(move || code(pretty(&shell, &response)));
    bench.until(|| stored(bench).len() > before);
    building
}

// ---- Vues

#[test]
fn both_formats_of_a_response_live_as_long_as_it_does() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = json(shell, r#"{"a":[1,2],"b":3}"#);
    let laid_out = pretty(shell, &response).unwrap();
    assert_eq!(
        texts(shell, &laid_out),
        [
            "{",
            "  \"a\": [",
            "    1,",
            "    2",
            "  ],",
            "  \"b\": 3",
            "}"
        ]
    );
    assert_eq!(
        (laid_out.rows, laid_out.whole, laid_out.masked),
        (7, true, false)
    );
    let received = raw(shell, &response).unwrap();
    assert_eq!(texts(shell, &received), [r#"{"a":[1,2],"b":3}"#]);

    // Revenir dessus rend la même, pli compris, même si le volet a changé de largeur.
    assert_eq!(shell.response_fold(laid_out.id.clone(), 1).unwrap(), 5);
    let wider = shell
        .response_view(response.clone(), ResponseFormat::Pretty, false, 200)
        .unwrap();
    assert_eq!((&wider.id, wider.rows), (&laid_out.id, 5));
    assert_eq!(stored(&bench).len(), 3);

    shell.response_clear(response.clone()).unwrap();
    assert_eq!(stored(&bench), [] as [PathBuf; 0]);
    for view in [wider.id, received.id] {
        assert_eq!(code(shell.response_rows(view, 0, 1)), "ui.view_invalid");
    }
    assert_eq!(code(pretty(shell, &response)), "ui.view_invalid");
}

/// Sans rien à mettre en forme, les deux formes sont une seule vue : l'écran garde l'identifiant reçu pour chacune.
#[test]
fn a_view_asked_at_another_width_stays_the_same() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let long = format!("<svg>{}</svg>", "a".repeat(200_000));
    for kind in ["text/plain", "text/html"] {
        let response = page(shell, kind, &long);
        let first = pretty(shell, &response).unwrap();
        let narrower = shell.response_view(response, ResponseFormat::Raw, false, 60);
        assert_eq!(narrower.unwrap().id, first.id, "{kind}");
        assert_eq!(texts(shell, &first)[0].len(), 80);
    }
    // Celle de l'aperçu n'a été faite pour aucun volet.
    let drawing = page(shell, "image/svg+xml", &long);
    shell.response_open_html(drawing.clone()).unwrap();
    let received = raw(shell, &drawing).unwrap();
    assert_eq!(texts(shell, &received)[0].len(), 80);
}

#[test]
fn a_refused_layout_says_why_and_a_missing_body_too() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let broken = pretty(shell, &json(shell, "{\"a\":1,\n}")).unwrap();
    assert_eq!(broken.format, ResponseFormat::Raw);
    let failure = broken.failure.unwrap();
    assert_eq!(
        (&*failure.code, &*failure.params["line"]),
        ("convert.syntax", "1")
    );

    let gone = json(shell, "[]");
    fs::remove_file(shell.kept(&gone).unwrap().body()).unwrap();
    for _ in 0..2 {
        // Redemandée, la vue se refait : l'échec n'est pas gardé.
        assert_eq!(code(pretty(shell, &gone)), "view.file");
    }
}

#[test]
fn a_body_is_laid_out_like_a_response() {
    let bench = Bench::new();
    let format = |text: &str, kind: &str| {
        let kind = serde_json::from_value(kind.into()).unwrap();
        bench.shell.body_format(text.to_owned(), kind)
    };
    assert_eq!(
        format("{\"a\":{{n}}}", "json").unwrap(),
        "{\n  \"a\": {{n}}\n}"
    );
    assert_eq!(format("<a><b/></a>", "xml").unwrap(), "<a>\n  <b/>\n</a>");
    let failure = format("<a>\n<b></a>", "xml").unwrap_err();
    assert_eq!(
        (&*failure.code, &*failure.params["expected"]),
        ("convert.syntax", "tag")
    );
}

/// Une réponse qui répète partout le secret de l'envoi et son propre cookie.
fn indiscreet(shell: &Shell) -> ResponseId {
    let body = format!(r#"{{"a":"{SECRET}","b":"x-cookie-77"}}"#);
    let headers = format!(
        "Content-Type: application/json\r\nX-Rappel: {SECRET}\r\nSet-Cookie: s=x-cookie-77\r\n"
    );
    receive(shell, "/", &headers, body.as_bytes())
}

fn is_told(text: &str) -> bool {
    text.contains("entinelle") || text.contains("cookie-77")
}

/// Rien de ce que la webview reçoit, ni aucun fichier hors du corps, ne porte un secret de l'envoi.
#[test]
fn no_masked_view_tells_a_secret() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = indiscreet(shell);
    for format in [ResponseFormat::Pretty, ResponseFormat::Raw] {
        let view = shell
            .response_view(response.clone(), format, false, 80)
            .unwrap();
        assert!(view.masked);
        let rows = shell.response_rows(view.id.clone(), 0, 100).unwrap();
        assert!(!is_told(&serde_json::to_string(&rows).unwrap()), "{rows:?}");
        for query in ["sentinelle", "cookie-77"] {
            let found = shell.response_search(view.id.clone(), query.to_owned(), 0);
            assert_eq!(found.unwrap(), None);
        }
        shell.response_copy(view.id, None).unwrap();
        let (text, is_sensitive) = bench.desk.copied.lock().unwrap().pop().unwrap();
        assert!(
            text.contains("•••") && !is_told(&text) && !is_sensitive,
            "{text}"
        );
    }
    let body = shell.kept(&response).unwrap().body().to_owned();
    assert_eq!(bench.holding("entinelle"), [body]);
}

#[test]
fn only_an_explicit_gesture_shows_a_secret() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = indiscreet(shell);
    // Décodé comme il a été masqué : l'accent d'un octet ne devient pas `U+FFFD`.
    let headers = shell.response_reveal_headers(response.clone()).unwrap();
    let value = |name: &str| headers.iter().find(|header| header.name == name).unwrap();
    assert_eq!(value("x-rappel").value, SECRET);
    assert!(!value("set-cookie").masked && value("set-cookie").value == "s=x-cookie-77");

    // Démasquée, la vue se copie hors de l'historique, et disparaît dès qu'une autre est demandée : la même remasquée, ou
    // celle d'une autre réponse.
    let other = json(shell, "[]");
    for next in [&response, &other] {
        let revealed = shell.response_view(response.clone(), ResponseFormat::Raw, true, 80);
        let revealed = revealed.unwrap();
        assert!(!revealed.masked && is_told(&texts(shell, &revealed)[0]));
        shell.response_copy(revealed.id.clone(), None).unwrap();
        let (text, is_sensitive) = bench.desk.copied.lock().unwrap().pop().unwrap();
        assert!(is_told(&text) && is_sensitive);
        assert_eq!(bench.holding("entinelle").len(), 2);
        raw(shell, next).unwrap();
        assert_eq!(
            code(shell.response_rows(revealed.id, 0, 1)),
            "ui.view_invalid"
        );
        assert_eq!(bench.holding("entinelle").len(), 1);
    }
}

#[test]
fn a_view_folds_searches_and_copies_a_passage() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let view = pretty(shell, &json(shell, r#"{"a":[1,2],"b":"É"}"#))
        .unwrap()
        .id;
    assert_eq!(shell.response_fold(view.clone(), 1).unwrap(), 5);
    let rows = shell.response_rows(view.clone(), 1, 2).unwrap();
    assert_eq!(
        rows[0],
        Row {
            text: "  \"a\": [".to_owned(),
            line: 2,
            fold: Some(Fold::Closed { lines: 2 })
        }
    );
    // Le passage replié se copie en entier.
    let place = |row, start| RowPlace { row, start };
    let range = Passage {
        from: place(1, 2),
        to: place(2, 3),
    };
    shell.response_copy(view.clone(), Some(range)).unwrap();
    assert_eq!(
        bench.desk.copied.lock().unwrap()[0].0,
        "\"a\": [\n    1,\n    2\n  ]"
    );
    let search = |query: &str, index| {
        shell
            .response_search(view.clone(), query.to_owned(), index)
            .unwrap()
    };
    let found = search("é", -1).unwrap();
    assert_eq!(
        (found.index, found.total, found.row, found.start, found.rows),
        (0, 1, 3, 8, 5)
    );
    // Trouvé dans un passage replié, il le rouvre.
    let found = search("2", 0).unwrap();
    assert_eq!((found.row, found.rows), (3, 7));
    assert_eq!(search("absent", 0), None);
}

// ---- Interruptions

#[test]
fn a_construction_stops_as_soon_as_nobody_waits_for_it() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let body = large();
    let stops: [&dyn Fn(&ResponseId); 4] = [
        &|response| shell.response_clear(response.clone()).unwrap(),
        &|_| shell.drop_kept(&doc("d")),
        &|_| shell.drop_views(&doc("d")),
        &|response| drop(raw(shell, response).unwrap()),
    ];
    for (case, stop) in stops.into_iter().enumerate() {
        let response = json(shell, &body);
        let building = building(&bench, &response);
        stop(&response);
        assert_eq!(building.join().unwrap(), "ui.cancelled", "cas {case}");
        // Restent le corps, sauf dans les deux premiers cas, et la vue brute demandée entre-temps.
        bench.until(|| stored(&bench).len() == [0, 0, 1, 2][case]);
        shell.response_clear(response).unwrap();
    }
}

/// Un aller-retour rapide entre deux onglets redemande la même vue : elle se construit une fois.
#[test]
fn asking_again_for_a_view_under_construction_joins_it() {
    let bench = Bench::new();
    let response = json(&bench.shell, &large());
    let first = building(&bench, &response);
    let view = pretty(&bench.shell, &response).unwrap();
    assert_eq!(first.join().unwrap(), "aucune erreur");
    assert_eq!(stored(&bench).len(), 2);
    assert!(view.masked && view.rows > 300_000);
}

#[test]
fn a_long_search_neither_holds_the_rows_nor_outlives_the_next_one() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let view = raw(shell, &json(shell, &large())).unwrap().id;
    let former = shell.view(&view).unwrap().new_search();
    let searching = {
        let (shell, view) = (Arc::clone(shell), view.clone());
        thread::spawn(move || shell.response_search(view, "introuvable".to_owned(), 0))
    };
    // Elle a commencé.
    bench.until(|| former.load(Relaxed));
    let mut read = 0;
    while !searching.is_finished() {
        let rows = shell
            .response_rows(view.clone(), read % 1000 * 100, 80)
            .unwrap();
        assert_eq!(rows.len(), 80);
        read += 1;
    }
    // Avec un seul verrou, deux ou trois passeraient avant elle, puis plus aucune.
    assert!(read > 100, "{read} lectures pendant la recherche");
    assert_eq!(searching.join().unwrap().unwrap(), None);

    // La frappe suivante arrête la recherche de la précédente.
    let former = shell.view(&view).unwrap().new_search();
    let found = shell
        .response_search(view, "molette".to_owned(), 0)
        .unwrap();
    assert_eq!(found.unwrap().index, 0);
    assert!(former.load(Relaxed));
}

// ---- Fichiers

#[test]
fn closing_leaves_no_response_on_the_disk() {
    let bench = Bench::new();
    let response = json(&bench.shell, &large());
    let small = json(&bench.shell, "[1]");
    pretty(&bench.shell, &small).unwrap();
    let building = building(&bench, &response);
    assert!(stored(&bench).len() >= 4);
    assert!(bench.shell.may_quit(true));
    assert_eq!(stored(&bench), [] as [PathBuf; 0]);
    assert_ne!(building.join().unwrap(), "aucune erreur");
}

/// Un antivirus qui lit la réponse, ou un de nos fils qui l'efface au même instant.
#[cfg(windows)]
#[test]
fn closing_waits_for_a_response_that_is_held() {
    use std::os::windows::fs::OpenOptionsExt;
    let bench = Bench::new();
    json(&bench.shell, "[1]");
    let [body] = &stored(&bench)[..] else {
        panic!("un seul fichier attendu");
    };
    let held = fs::OpenOptions::new().read(true).share_mode(0).open(body);
    let held = held.unwrap();
    let reading = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        drop(held);
    });
    assert!(bench.shell.may_quit(true));
    assert_eq!(stored(&bench), [] as [PathBuf; 0]);
    reading.join().unwrap();
}

/// Rôle de l'enfant : construit une vue, et dit quand son fichier existe.
#[test]
fn builder() {
    let Some(dir) = std::env::var_os(ROLE).map(PathBuf::from) else {
        return;
    };
    let bench = Bench::on(Home::at(dir), Ring::new());
    let response = json(&bench.shell, &large());
    let building = building(&bench, &response);
    println!("construit");
    building.join().unwrap();
    panic!("personne ne l'a tué à temps");
}

#[test]
fn a_kill_during_a_construction_leaves_nothing_after_the_next_start() {
    let home = Home::new();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::responses::builder", "--nocapture"])
        .env(ROLE, &home.0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("construit")));
    let folder = home.0.join("données/reponses");
    // Une seconde fenêtre est refusée avant tout nettoyage.
    assert!(DataDir::open(&home.0.join("données")).is_err());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(files(&folder).len(), 2, "le corps et la vue");
    // Ni un fichier d'un autre nom, ni un dossier, ne sont à nous.
    fs::write(folder.join("à moi.txt"), "x").unwrap();
    fs::create_dir(folder.join("a".repeat(24))).unwrap();
    // Celui de la webview d'aperçu, elle aussi tuée.
    let preview = home.0.join("données").join(sandbox::FOLDER);
    fs::create_dir_all(preview.join("EBWebView")).unwrap();

    let bench = Bench::on(home, Ring::new());
    let response = json(&bench.shell, "[1]");
    bench.until(|| stored(&bench).len() == 2 && !preview.exists());
    assert!(folder.join("à moi.txt").exists() && folder.join("a".repeat(24)).exists());
    assert_eq!(
        texts(&bench.shell, &raw(&bench.shell, &response).unwrap()),
        ["[1]"]
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed_to_clean_up() {
    let home = Home::new();
    let (data, elsewhere) = (home.0.join("données"), home.0.join("ailleurs"));
    fs::create_dir_all(&data).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    let precious = elsewhere.join("b".repeat(24));
    fs::write(&precious, "x").unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("reponses")).unwrap();
    let bench = Bench::on(home, Ring::new());
    assert!(bench.shell.may_quit(true));
    let home = bench.restarted_after(|| {
        fs::remove_file(data.join("reponses")).unwrap();
        fs::create_dir(data.join("reponses")).unwrap();
        std::os::unix::fs::symlink(&precious, data.join("reponses").join("c".repeat(24))).unwrap();
    });
    assert!(home.shell.may_quit(true));
    assert_eq!(fs::read(&precious).unwrap(), b"x");
    assert!(data.join("reponses").join("c".repeat(24)).is_symlink());
}

// ---- Enregistrer

pub(super) fn save_to(bench: &Bench, response: &ResponseId, path: &Path) -> Result<bool, Failure> {
    bench.desk.saves.lock().unwrap().push_back(path.to_owned());
    bench.shell.response_save(response.clone())
}

#[test]
fn saving_writes_the_bytes_of_the_server_or_nothing() {
    let bench = Bench::new();
    let body: Vec<u8> = [SECRET.as_bytes(), &[0, 0xff, b'\r', b'\n'], &[7; 200_000]].concat();
    let response = receive(&bench.shell, "/", "", &body);
    let path = bench.path("reçu.bin");
    assert!(!bench.shell.response_save(response.clone()).unwrap());
    assert!(save_to(&bench, &response, &path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), body);

    fs::write(&path, "ancien").unwrap();
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    assert_eq!(
        code(save_to(&bench, &response, &path)),
        "ui.response_unsaved"
    );
    assert_eq!(fs::read(&path).unwrap(), b"ancien");
    fs::set_permissions(&path, writable).unwrap();
    assert_eq!(
        code(save_to(&bench, &response, &bench.path("absent/reçu"))),
        "ui.response_unsaved"
    );
    // Le corps disparu, l'ancien fichier reste.
    fs::remove_file(bench.shell.kept(&response).unwrap().body()).unwrap();
    assert_eq!(
        code(save_to(&bench, &response, &path)),
        "ui.response_unsaved"
    );
    assert_eq!(fs::read(&path).unwrap(), b"ancien");
}

#[test]
fn the_proposed_name_is_safe_and_tells_what_was_received() {
    let bench = Bench::new();
    let html = "Content-Type: text/html\r\n";
    for (path, headers, body, expected) in [
        ("/clients?page=2", "", &b"[1]"[..], "clients.json"),
        ("/export.CSV", "", b"a;b", "export.csv"),
        ("/a/b/", html, b"<p>", "b.html"),
        ("/", "", b"abc", "Réponse.txt"),
        ("/v1.2", "", b"{}", "v1.2.json"),
        ("/facture.pdf.exe", "", b"%PDF-1\0", "facture.pdf.pdf"),
        ("/outil.exe", "", b"MZ\0", "outil.bin"),
        ("/page.hta", html, b"<p>", "page.html"),
        ("/photo.svg", "", b"\x89PNG\r\n\x1a\n\0", "photo.png"),
        ("/classeur.xlsx", "", b"PK\x03\x04\0", "classeur.xlsx"),
        ("/con", "", b"abc", "_con.txt"),
        ("/..%2F..%5Cx%00%0A", "", b"abc", "x--.txt"),
        ("/a%E2%80%AEfdp", "", b"abc", "a-fdp.txt"),
        ("/sentinelle-%C3%A9-51", "", b"abc", "Réponse.txt"),
        (
            &format!("/{}", "é".repeat(300)),
            "",
            b"abc",
            &format!("{}.txt", "é".repeat(50)),
        ),
    ] {
        let response = receive(&bench.shell, path, headers, body);
        // Selon la langue du poste.
        let expected = expected.replace("Réponse", &bench.shell.say("ui.response.label"));
        assert!(!bench.shell.response_save(response.clone()).unwrap());
        assert_eq!(
            bench.desk.names.lock().unwrap().pop().unwrap(),
            expected,
            "{path}"
        );
        bench.shell.response_clear(response).unwrap();
    }
}

// ---- Schéma `response:`

fn page(shell: &Shell, kind: &str, page: &str) -> ResponseId {
    let headers = format!("Content-Type: {kind}\r\n");
    receive(shell, "/", &headers, page.as_bytes())
}

fn at(what: &str, response: &ResponseId) -> String {
    format!("/{what}/{}", response.0)
}

#[test]
fn an_image_is_served_by_what_it_is_and_a_page_once_masked() {
    let bench = Bench::new();
    let shell = &bench.shell;
    // Un point, annoncé comme une page.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0".to_vec();
    png.extend([0; 40]);
    let image = receive(shell, "/", "Content-Type: text/html\r\n", &png);
    // `convertFileSrc` encode aussi la barre.
    for path in [at("image", &image), format!("/image%2F{}", image.0)] {
        let served = shell.served("main", &path);
        assert_eq!(served, Some(("image/png", png.clone())), "{path}");
    }
    let html = "text/html; charset=utf-8";
    let told = format!("<meta charset=iso-8859-15><p>é {SECRET}");
    let told = page(shell, "text/html; charset=utf-8", &told);
    let masked = "<meta charset=iso-8859-15><p>é •••".as_bytes().to_vec();
    assert_eq!(
        shell.served("preview", &at("html", &told)),
        Some((html, masked))
    );
    let drawing = "<svg><script/></svg>";
    let svg = page(shell, "image/svg+xml", drawing);
    let served = shell.served("preview", &at("html", &svg));
    assert_eq!(served, Some((html, drawing.into())));

    // Trop de points : un fichier à enregistrer, jamais une image à décoder.
    let mut bomb = png;
    bomb[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    let bomb = receive(shell, "/", "Content-Type: image/png\r\n", &bomb);
    assert!(shell.kept(&bomb).unwrap().kind == view::BodyKind::Binary);

    let text = json(shell, "[1]");
    for (webview, path) in [
        ("main", at("image", &bomb)),
        ("preview", at("image", &image)),
        ("main", at("html", &told)),
        ("autre", at("image", &image)),
        ("main", at("image", &svg)),
        ("main", at("image", &text)),
        ("main", "/image/".to_owned()),
        ("main", at("", &image)),
        ("main", "/image/..%2F..%2Fcoffre.bin".to_owned()),
    ] {
        assert_eq!(shell.served(webview, &path), None, "{webview} {path}");
    }
}

/// La page n'a droit qu'à elle-même, et rien de ce schéma ne s'interprète autrement qu'annoncé.
#[test]
fn what_the_scheme_serves_is_locked() {
    let page = || Some(("text/html; charset=utf-8", b"<p>".to_vec()));
    let answer = sandbox::answer(page(), false);
    let header = |name: &str| answer.headers()[name].to_str().unwrap();
    assert_eq!(
        header("content-security-policy"),
        "default-src 'none'; style-src 'unsafe-inline'; sandbox"
    );
    assert_eq!(header("content-type"), "text/html; charset=utf-8");
    assert_eq!(header("x-content-type-options"), "nosniff");
    assert_eq!(header("cache-control"), "no-store");
    assert_eq!(answer.body(), b"<p>");
    assert!(!answer.headers().contains_key("access-control-allow-origin"));
    let nothing = sandbox::answer(None, false);
    assert!(nothing.status() == 404 && nothing.body().is_empty());
}

#[test]
fn only_a_page_of_a_reasonable_size_opens_in_the_preview() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let small = page(shell, "text/html", "<p>a");
    let svg = page(shell, "image/svg+xml", "<svg/>");
    shell.response_open_html(small.clone()).unwrap();
    shell.response_open_html(svg.clone()).unwrap();
    assert_eq!(*bench.desk.previews.lock().unwrap(), [small, svg]);
    let text = json(shell, "[1]");
    assert_eq!(code(shell.response_open_html(text)), "ui.internal");
    let before = stored(&bench).len();
    let giant = page(shell, "text/html", &"<p>x</p>".repeat(140_000));
    assert_eq!(code(shell.response_open_html(giant)), "ui.view_too_large");
    assert_eq!(stored(&bench).len(), before + 1, "aucune vue pour rien");
    // Un octet invalide en devient trois.
    let widened = receive(shell, "/", "Content-Type: text/html\r\n", &[0xff; 400_000]);
    assert_eq!(code(shell.response_open_html(widened)), "ui.view_too_large");
    // C'est le nombre de balises qui coûte, plus que la taille.
    let table = |lines: usize| page(shell, "text/html", &"<tr><td>a".repeat(lines));
    shell.response_open_html(table(25_000)).unwrap();
    let dense = shell.response_open_html(table(25_001));
    assert_eq!(code(dense), "ui.view_too_large");
}
