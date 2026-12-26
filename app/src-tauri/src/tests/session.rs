//! Démarrer, garder la session, protéger le dossier de données.

use super::bench::*;
use crate::api::*;
use crate::data::{DataDir, Refused};
use crate::db::Unusable;
use crate::shell::Ground;
use std::fs;

#[test]
fn a_blank_profile_starts_with_nothing_to_sign_in_to() {
    let bench = Bench::new();
    let Startup {
        settings,
        session,
        collections,
        failures,
        ..
    } = &bench.startup;
    assert_eq!(
        (settings, session),
        (&Settings::default(), &Session::default())
    );
    assert!(
        collections.is_empty() && failures.is_empty(),
        "{failures:?}"
    );
    bench.wait(|event| {
        matches!(
            event,
            AppEvent::VaultChanged {
                vault: Vault::Ready
            }
        )
        .then_some(())
    });
    let doc = bench.shell.doc_new(None).unwrap();
    assert_eq!(
        (doc.path, doc.collection, doc.state),
        (None, None, DocState::Saved)
    );
}

fn tab(doc: &Doc) -> Tab {
    super::collections::tab(doc, false)
}

#[test]
fn tabs_drafts_and_layout_come_back() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let accueil = bench.doc(&collection, "Accueil.yml");
    let post = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let (revision, _) = bench.edit(&post, |value| value["http"]["url"] = "/brouillon".into());
    let untitled = bench.shell.doc_new(None).unwrap();
    bench.edit(&untitled, |value| {
        value["http"]["url"] = "/sans-titre".into()
    });
    let session = Session {
        tabs: vec![tab(&accueil), tab(&post), tab(&untitled)],
        active: Some(post.id.clone()),
        expanded: [(collection.id.clone(), vec![RelPath("Verbes".to_owned())])].into(),
        tree_width: Some(301.5),
        response_position: ResponsePosition::Bottom,
        request_share: [40.0, 62.25],
        response_format: ResponseFormat::Raw,
    };
    bench.shell.session_save(session.clone()).unwrap();

    let bench = bench.restarted();
    assert_eq!(bench.startup.session, session);
    let [found] = &bench.startup.collections[..] else {
        panic!("{:?}", bench.startup.collections);
    };
    assert_eq!((&found.id, &found.root), (&collection.id, &collection.root));
    assert_eq!(
        found.state,
        CollectionState::Loading,
        "rien n'est lu avant la première image"
    );
    let ready = bench.wait_collection(|collection| collection.state == CollectionState::Ready);
    assert_eq!(ready, collection);

    let again = bench.shell.doc_read(post.id.clone()).unwrap();
    assert_eq!((again.state, again.revision), (DocState::Draft, revision));
    let Content::Value { value } = &again.content else {
        panic!()
    };
    assert_eq!(value["http"]["url"], "/brouillon");
    let again = bench.shell.doc_read(untitled.id).unwrap();
    assert_eq!(
        (again.name.as_str(), again.state),
        (untitled.name.as_str(), DocState::Draft)
    );
    assert_eq!(
        bench.shell.doc_read(accueil.id).unwrap().state,
        DocState::Saved
    );
}

/// Arrêt brutal entre les deux écritures : un brouillon sans onglet en rouvre un, un onglet sans document disparaît, et
/// un document que plus rien ne réclame est oublié.
#[test]
fn a_session_older_than_the_documents_is_completed() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let kept = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&kept, |value| value["http"]["method"] = "PUT".into());
    let idle = bench.shell.doc_new(None).unwrap();
    let mut gone = tab(&kept);
    gone.doc = DocId("disparu".to_owned());
    let session = Session {
        tabs: vec![gone],
        ..Session::default()
    };
    bench.shell.session_save(session).unwrap();

    let bench = bench.restarted();
    let mut expected = tab(&kept);
    expected.method = "PUT".to_owned();
    assert_eq!(bench.startup.session.tabs, [expected]);
    assert_eq!(
        bench.shell.doc_read(idle.id).unwrap_err().code,
        "ui.doc_gone"
    );
}

/// Un clic sur une autre requête remplace un onglet temporaire, et fermerait donc ce brouillon sans rien demander.
#[test]
fn the_tab_of_a_draft_is_never_temporary() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let post = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let accueil = bench.doc(&collection, "Accueil.yml");
    let tabs = [&post, &accueil].map(|doc| super::collections::tab(doc, true));
    let session = Session {
        tabs: tabs.to_vec(),
        ..Session::default()
    };
    bench.shell.session_save(session).unwrap();
    // Arrêt brutal avant que la session ne le sache.
    bench.edit(&post, |value| value["http"]["url"] = "/x".into());
    let bench = bench.restarted();
    let tabs = &bench.startup.session.tabs;
    let temporary: Vec<_> = tabs.iter().map(|tab| tab.temporary).collect();
    assert_eq!(temporary, [false, true]);
}

/// Un fichier YAML a jusqu'à 128 niveaux, `serde_json` s'arrête avant : un seul brouillon condamnait toute la base.
#[test]
fn a_deeply_nested_draft_comes_back_with_the_others() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let deep = format!("x: {}{}", "[".repeat(126), "]".repeat(126));
    let text = fs::read_to_string(bench.path("minimale/Bonjour.yml")).unwrap();
    let file = bench.path("minimale/Profond.yml");
    fs::write(&file, format!("{text}{deep}\n")).unwrap();
    let doc = bench.doc(&collection, "Profond.yml");
    let other = bench.doc(&collection, "Bonjour.yml");
    for doc in [&doc, &other] {
        bench.edit(doc, |value| value["http"]["url"] = "/précieux".into());
    }
    let bench = bench.restarted();
    assert_eq!(bench.startup.failures, []);
    for id in [doc.id, other.id] {
        let doc = bench.shell.doc_read(id).unwrap();
        let revision = doc.revision;
        assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    }
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(&deep) && text.contains("/précieux"));
}

/// Une ligne abîmée se met de côté seule. Sa copie garde ce qui n'a pas pu être lu.
#[test]
fn an_unreadable_draft_does_not_take_the_others_away() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let lost = bench.doc(&collection, "Accueil.yml");
    let kept = bench.doc(&collection, "Verbes/Verbe POST.yml");
    for doc in [&lost, &kept] {
        bench.edit(doc, |value| value["http"]["url"] = "/x".into());
    }
    let query = "UPDATE document SET draft = 'illisible 7q4z' WHERE id = ?1";
    let bench = {
        let (file, id) = (bench.data().join("iamapi.sqlite"), lost.id.0.clone());
        bench.restarted_after(|| {
            let connection = rusqlite::Connection::open(file).unwrap();
            assert_eq!(connection.execute(query, [id]).unwrap(), 1);
        })
    };
    let codes = |bench: &Bench| {
        let failures = bench.startup.failures.iter();
        failures
            .map(|failure| failure.code.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(&bench), ["ui.storage_partial"]);
    assert_eq!(bench.startup.collections[0].id, collection.id);
    let doc = bench.shell.doc_read(kept.id.clone()).unwrap();
    assert_eq!(doc.state, DocState::Draft);
    let holding = bench.holding("illisible 7q4z");
    let aside = |file: &std::path::PathBuf| file.to_string_lossy().contains("iamapi.illisible-");
    assert!(holding.iter().any(aside), "{holding:?}");
    assert!(codes(&bench.restarted()).is_empty(), "dit une seule fois");
}

/// Abîmés, les choix d'une collection n'emportent ni elle, ni ses brouillons, que plus rien ne montrerait.
#[test]
fn unreadable_choices_do_not_hide_the_drafts_of_their_collection() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/précieux".into());
    let session = Session {
        tabs: vec![tab(&doc)],
        ..Session::default()
    };
    bench.shell.session_save(session.clone()).unwrap();
    let file = bench.data().join("iamapi.sqlite");
    // Dossier absent : rien d'autre que la relecture ne peut réparer cette ligne.
    let (folder, away) = (bench.path("minimale"), bench.path("absent"));
    let bench = bench.restarted_after(|| {
        super::bench::rename(&folder, &away);
        let connection = rusqlite::Connection::open(file).unwrap();
        let query = "UPDATE collection SET choices = '{ 7q4z'";
        assert_eq!(connection.execute(query, []).unwrap(), 1);
    });
    assert_eq!(bench.startup.failures[0].code, "ui.storage_partial");
    assert_eq!(bench.startup.collections[0].id, collection.id);
    assert_eq!(bench.startup.session, session);
    let holding = bench.holding("7q4z");
    let aside = |file: &std::path::PathBuf| file.to_string_lossy().contains("iamapi.illisible-");
    assert!(holding.iter().any(aside), "{holding:?}");

    let bench = bench.restarted();
    assert_eq!(bench.startup.failures, [], "dit une seule fois");
    let bench = bench.restarted_after(|| super::bench::rename(&away, &folder));
    let again = bench.doc(&collection, "Bonjour.yml");
    assert_eq!((again.id, again.state), (doc.id, DocState::Draft));
}

#[test]
fn a_damaged_database_is_set_aside_and_the_application_starts() {
    let bench = Bench::new();
    let data = bench.data();
    let Bench {
        dir, ring, shell, ..
    } = bench;
    drop(shell);
    let damaged = b"pas une base SQLite, mais mes brouillons y sont peut-etre".repeat(30);
    // Attend la fin des fils de lecture, comme au démarrage suivant.
    drop(Bench::on(dir.clone(), ring.clone()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while let Err(refused) = DataDir::open(&data) {
        assert!(std::time::Instant::now() < deadline, "{refused:?}");
    }
    for end in ["-wal", "-shm"] {
        let _ = fs::remove_file(data.join(format!("iamapi.sqlite{end}")));
    }
    fs::write(data.join("iamapi.sqlite"), &damaged).unwrap();

    let bench = Bench::on(dir, ring);
    let codes: Vec<_> = bench
        .startup
        .failures
        .iter()
        .map(|failure| failure.code.as_str())
        .collect();
    assert_eq!(codes, ["ui.storage"]);
    let aside = files(&data).into_iter().filter(|file| {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        name.starts_with("iamapi.illisible-") && name.ends_with(".sqlite")
    });
    let aside: Vec<_> = aside.collect();
    assert_eq!(aside.len(), 1, "{:?}", files(&data));
    assert_eq!(fs::read(&aside[0]).unwrap(), damaged, "rien n'est perdu");
    let collection = bench.open_fixture("minimale");
    assert_eq!(bench.restarted().startup.collections[0].id, collection.id);
}

/// La base d'avant ne disait pas pour quel serveur un certificat n'était pas contrôlé : il l'est de nouveau, et rien d'autre ne change.
#[test]
fn data_from_the_first_version_keep_their_drafts_and_choices() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.verify_tls(&doc, false).unwrap();
    let (revision, _) = bench.edit(&doc, |value| value["http"]["method"] = "PUT".into());
    let base = bench.sqlite();
    let bench = bench.restarted_after(|| {
        // La table telle que cette version la créait.
        let first = "ALTER TABLE document RENAME TO neuve;
            CREATE TABLE document (
                id TEXT PRIMARY KEY,
                root TEXT,
                path TEXT,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                as_text INTEGER NOT NULL,
                verify_tls INTEGER NOT NULL,
                revision INTEGER NOT NULL,
                draft TEXT
            ) STRICT;
            INSERT INTO document
                SELECT id, root, path, kind, name, as_text, 0, revision, draft FROM neuve;
            DROP TABLE neuve;
            UPDATE collection SET choices = json_set(
                json_remove(choices, '$.unchecked'), '$.unverified', json('[\"Bonjour.yml\"]'));
            PRAGMA user_version = 1;";
        base.execute_batch(first).unwrap();
        drop(base);
    });
    assert_eq!(bench.startup.failures, []);
    let again = bench.doc(&collection, "Bonjour.yml");
    assert_eq!((&again.id, again.state), (&doc.id, DocState::Draft));
    assert_eq!(again.revision, revision);
    assert!(bench.is_checked(&again));
}

/// Une version future y range peut-être ce que celle-ci effacerait.
#[test]
fn data_from_a_newer_version_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    drop(
        Ground::open(DataDir::open(dir.path()).unwrap())
            .ok()
            .unwrap(),
    );
    let file = dir.path().join("iamapi.sqlite");
    let connection = rusqlite::Connection::open(&file).unwrap();
    connection.pragma_update(None, "user_version", 3).unwrap();
    drop(connection);
    let opened = Ground::open(DataDir::open(dir.path()).unwrap());
    assert!(matches!(opened, Err(Unusable::Newer)));
    assert!(
        !files(dir.path())
            .iter()
            .any(|file| file.to_string_lossy().contains("illisible"))
    );
}

#[test]
fn unreadable_settings_are_reported_and_set_aside_only_when_they_change() {
    let bench = Bench::new();
    let file = bench.data().join("reglages.json");
    let changed = Settings {
        zoom: 130,
        theme: Theme::Light,
        ..Settings::default()
    };
    assert_eq!(
        bench.shell.settings_save(changed.clone(), None).unwrap(),
        changed
    );
    assert_eq!(bench.desk.dressed.lock().unwrap().last(), Some(&changed));
    let bench = bench.restarted();
    assert_eq!(bench.startup.settings, changed);

    fs::write(&file, "{ zoom: 12").unwrap();
    let bench = bench.restarted();
    assert_eq!(bench.startup.settings, Settings::default());
    assert_eq!(bench.startup.failures[0].code, "ui.settings_unreadable");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "{ zoom: 12",
        "laissé intact"
    );

    let out_of_range = Settings {
        zoom: 5000,
        ..changed
    };
    assert_eq!(
        bench.shell.settings_save(out_of_range, None).unwrap().zoom,
        200
    );
    let aside = bench.data().join("reglages.illisible.json");
    assert_eq!(fs::read_to_string(aside).unwrap(), "{ zoom: 12");
}

/// Accès refusé ou panne du disque : ce n'est pas un premier démarrage.
#[cfg(unix)]
#[test]
fn settings_that_cannot_be_read_are_not_mistaken_for_absent_ones() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    bench
        .shell
        .settings_save(Settings::default(), None)
        .unwrap();
    let file = bench.data().join("reglages.json");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    // L'utilisateur root passe outre les droits : rien à vérifier alors.
    if fs::read(&file).is_err() {
        let bench = bench.restarted();
        let code = bench
            .startup
            .failures
            .first()
            .map(|failure| failure.code.as_str());
        assert_eq!(code, Some("ui.settings_unreadable"));
    }
}

/// Un réglage ajouté plus tard, ou retiré du fichier, vaut son défaut : les autres restent.
#[test]
fn a_missing_setting_takes_its_default() {
    let settings: Settings =
        serde_json::from_str(r#"{ "zoom": 90, "proxy": { "host": "p" } }"#).unwrap();
    assert_eq!((settings.zoom, settings.max_redirects), (90, 5));
    assert_eq!(
        (settings.proxy.host.as_str(), settings.proxy.port),
        ("p", None)
    );
}

/// Une seconde instance écraserait session et brouillons.
#[test]
fn only_one_instance_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let first = DataDir::open(dir.path()).unwrap();
    assert!(matches!(DataDir::open(dir.path()), Err(Refused::Busy)));
    drop(first);
    assert!(DataDir::open(dir.path()).is_ok());
}

#[test]
fn a_folder_that_cannot_be_written_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fichier");
    fs::write(&file, "").unwrap();
    assert!(matches!(DataDir::open(&file), Err(Refused::Unusable)));
    assert!(matches!(
        DataDir::open(&file.join("dedans")),
        Err(Refused::Unusable)
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.path().join("lecture seule");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        // L'utilisateur root passe outre les droits : rien à vérifier alors.
        if fs::write(locked.join("essai"), "").is_err() {
            assert!(matches!(DataDir::open(&locked), Err(Refused::Unusable)));
        }
    }
}

/// Brouillons, journal, coffre et réglages ne se lisent que par leur propriétaire (D-SEC-03).
#[cfg(unix)]
#[test]
fn every_file_of_the_data_folder_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let dir = Home::new();
    // Créé à la main pour le mode portable, avec les droits habituels.
    let data = dir.0.join("données");
    fs::create_dir(&data).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o755)).unwrap();

    let bench = Bench::on(dir, Ring::new());
    bench
        .shell
        .settings_save(Settings::default(), Some("mot de passe".to_owned()))
        .unwrap();
    bench.shell.error_log("essai".to_owned()).unwrap();
    assert_eq!(mode(&data), 0o700);
    let files = files(&data);
    let names: Vec<_> = files
        .iter()
        .map(|file| file.file_name().unwrap().to_str().unwrap())
        .collect();
    for expected in [
        "coffre.bin",
        "coffre.bin.lock",
        "iamapi.sqlite",
        "iamapi.sqlite-wal",
        "journal.txt",
        "reglages.json",
        "verrou",
    ] {
        assert!(names.contains(&expected), "{names:?}");
    }
    for file in &files {
        assert_eq!(mode(file), 0o600, "{}", file.display());
    }
}

/// Ce que `on_navigation` laisse passer. Même nom d'hôte, un autre port est un autre serveur.
#[test]
fn only_the_application_itself_can_be_shown() {
    let (own, other) = match cfg!(windows) {
        true => ("http://tauri.localhost", "tauri://localhost"),
        false => ("tauri://localhost", "http://tauri.localhost"),
    };
    let is_own = |url: &str| crate::window::is_own_page(&url.parse().unwrap());
    for own in [
        own.to_owned(),
        format!("{own}/"),
        format!("{own}/index.html?a#b"),
    ] {
        assert!(is_own(&own), "{own}");
    }
    for foreign in [
        other,
        &format!("{own}:8099/"),
        "https://tauri.localhost/",
        "http://tauri.localhost.test/",
        "tauri://ailleurs/",
        "file:///etc/passwd",
        "data:text/html,x",
        "about:blank",
    ] {
        assert!(!is_own(foreign), "{foreign}");
    }
}

#[test]
fn the_journal_is_bounded() {
    let bench = Bench::new();
    let line = "x".repeat(5000);
    for _ in 0..600 {
        bench.shell.log(&line);
    }
    let size = fs::metadata(bench.data().join("journal.txt"))
        .unwrap()
        .len();
    assert!((400_000..1_100_000).contains(&size), "{size} octets");
}

mod place {
    use crate::window::{Place, Screen};
    use tauri::{PhysicalPosition, PhysicalSize};

    fn screen(x: i32, y: i32, width: u32, height: u32) -> Screen {
        (
            PhysicalPosition::new(x, y),
            PhysicalSize::new(width, height),
        )
    }

    fn place(x: i32, y: i32, width: u32, height: u32) -> Place {
        let text =
            format!(r#"{{"x":{x},"y":{y},"width":{width},"height":{height},"maximized":false}}"#);
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn a_window_is_never_opened_where_nobody_can_reach_it() {
        let both = [screen(0, 0, 1920, 1080), screen(1920, 0, 1280, 1024)];
        let on_second = place(2000, 50, 1000, 700);
        assert_eq!(on_second.on(&both), on_second);
        // À cheval sur deux écrans, ou un peu dehors : c'est un choix.
        for chosen in [
            place(1500, 0, 1000, 700),
            place(-600, 10, 1000, 700),
            place(0, 1000, 1000, 700),
        ] {
            assert_eq!(chosen.on(&both), chosen);
        }
        // Le second écran est débranché, ou la barre de titre est au-dessus du bord.
        let one = &both[..1];
        for lost in [
            on_second,
            place(-990, 10, 1000, 700),
            place(100, -40, 1000, 700),
            place(100, 1070, 1000, 700),
        ] {
            assert_eq!(lost.on(one), place(460, 190, 1000, 700), "{lost:?}");
        }
        assert_eq!(place(5000, 0, 4000, 3000).on(one), place(0, 0, 1920, 1080));
        assert_eq!(
            on_second.on(&[]),
            on_second,
            "aucun écran connu : le système décidera"
        );
    }
}
