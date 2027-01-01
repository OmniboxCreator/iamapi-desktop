//! Fermer, ou être arrêté : rien ne se perd sans que l'utilisateur le sache (docs/06, section 6).

use super::bench::*;
use crate::api::*;
use std::fs;
use std::thread;
use std::time::Duration;

/// Assez pour constater que la webview n'a pas répondu ; aucun essai ne dépend de sa valeur.
const A_MOMENT: Duration = Duration::from_millis(50);

/// Le rang de la fermeture annoncée, à rendre avec la réponse.
fn closing(bench: &Bench) -> u32 {
    bench.wait(|event| match event {
        AppEvent::Closing { rank } => Some(*rank),
        _ => None,
    })
}

fn questions(bench: &Bench) -> usize {
    bench.desk.questions.lock().unwrap().len()
}

/// Un enregistrement attend son disque, et la dernière frappe l'attend aussi.
#[test]
fn keystrokes_that_could_not_be_confided_are_never_dropped_silently() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let space = bench.shell.space(&collection.id).unwrap();
    let saving = space.lock();
    thread::scope(|scope| {
        let webview = scope.spawn(|| {
            bench.edit(&doc, |value| value["http"]["url"] = "/derniers-mots".into());
            bench.shell.app_quit(1).unwrap();
        });
        assert!(bench.shell.may_close());
        let has_confided = bench.shell.close(A_MOMENT);
        assert!(!has_confided);
        assert!(
            !bench.shell.may_quit(has_confided),
            "l'utilisateur préfère rester"
        );
        assert_eq!(questions(&bench), 1);
        *bench.desk.accepts.lock().unwrap() = true;
        assert!(bench.shell.may_quit(has_confided), "ou fermer quand même");
        drop(saving);
        webview.join().unwrap();
    });
    assert!(drafts(&bench)[0].contains("/derniers-mots"));

    // Cette réponse valait pour la fermeture refusée, pas pour la suivante.
    assert!(!bench.shell.close(A_MOMENT));
    bench.forget_events();
    let has_confided = thread::scope(|scope| {
        scope.spawn(|| {
            let rank = closing(&bench);
            bench.shell.app_quit(rank).unwrap();
        });
        bench.shell.close(Duration::from_secs(30))
    });
    assert!(has_confided && bench.shell.may_quit(has_confided));
    assert_eq!(questions(&bench), 2, "tout est gardé : aucune question");
}

/// Un disque lent : la réponse à la fermeture abandonnée arrive pendant la suivante, où des frappes attendent encore.
#[test]
fn an_answer_to_an_abandoned_closing_does_not_close_the_next_one() {
    let bench = Bench::new();
    assert!(!bench.shell.close(A_MOMENT));
    let late = closing(&bench);
    bench.forget_events();
    let has_confided = thread::scope(|scope| {
        scope.spawn(|| {
            let rank = closing(&bench);
            assert_ne!(rank, late);
            bench.shell.app_quit(late).unwrap();
        });
        bench.shell.close(Duration::from_millis(500))
    });
    assert!(!has_confided);
}

/// Un en-tête rempli devient `Authorization`, le coffre est fermé, et la fermeture arrive avant cette frappe.
#[test]
fn a_value_confided_while_closing_is_never_lost_silently() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let has_confided = thread::scope(|scope| {
        scope.spawn(|| {
            let rank = closing(&bench);
            bench.edit(&doc, |value| {
                value["http"]["auth"] =
                    serde_json::json!({ "type": "bearer", "token": "sentinelle" })
            });
            bench.shell.app_quit(rank).unwrap();
        });
        bench.shell.close(Duration::from_secs(30))
    });
    assert!(has_confided && !bench.shell.may_quit(has_confided));
    let asked = bench.desk.questions.lock().unwrap().clone();
    assert_eq!(asked, [bench.shell.say("ui.quit_memory")]);
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(bench.shell.may_quit(has_confided), "ou fermer quand même");
}

/// Compter ce que la fermeture ferait perdre n'attend pas un disque : dans le doute, ce serait se taire.
#[test]
fn values_in_memory_are_counted_even_when_their_collection_is_busy() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let type_token = |token: &str| {
        bench.edit(&doc, |value| {
            value["http"]["auth"] = serde_json::json!({ "type": "bearer", "token": token })
        })
    };
    type_token("sentinelle");
    let space = bench.shell.space(&collection.id).unwrap();
    let saving = space.lock();
    assert!(!bench.shell.may_close());
    drop(saving);
    bench.shell.doc_close(doc.id).unwrap();
    assert!(bench.shell.may_close());
}

/// Le fichier disparaît, avec les valeurs en clair qu'il portait. Personne n'a rien tapé.
#[test]
fn closing_tells_that_the_values_of_a_vanished_file_will_be_lost() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let file = bench.path("minimale/Bonjour.yml");
    let text = fs::read_to_string(&file).unwrap();
    let clear = "\n  auth:\n    type: bearer\n    token: sentinelle-9f3\n\nsettings";
    fs::write(&file, text.replace("\n\nsettings", clear)).unwrap();
    let doc = bench.doc(&collection, "Bonjour.yml");
    fs::remove_file(&file).unwrap();
    bench.shell.reread_all();
    assert_eq!(bench.wait_doc(&doc.id).state, DocState::Deleted);
    assert!(!bench.shell.may_close());
    assert_eq!(questions(&bench), 1);

    let bench = bench.restarted();
    let doc = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!(doc.issues[0].code, "ui.secret_lost");
    assert!(bench.shell.may_close(), "déjà perdue");
}

/// Le geste découvre que le fichier n'est plus là, et échoue : ses valeurs ne vivent plus qu'ici.
#[test]
fn a_refused_save_or_revert_still_counts_the_values_of_a_vanished_file() {
    for save in [true, false] {
        let bench = Bench::new();
        let folder = bench.path("minimale/Dossier");
        copy(&fixture("minimale"), &bench.path("minimale"));
        fs::create_dir(&folder).unwrap();
        let text = fs::read_to_string(bench.path("minimale/Bonjour.yml")).unwrap();
        let clear = "\n  auth:\n    type: bearer\n    token: sentinelle-9f3\n\nsettings";
        fs::write(folder.join("A.yml"), text.replace("\n\nsettings", clear)).unwrap();
        let collection = bench.open(&bench.path("minimale"));
        let doc = bench.doc(&collection, "Dossier/A.yml");
        let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
        assert!(bench.shell.may_close());
        fs::remove_dir_all(&folder).unwrap();
        let refused = match save {
            true => bench.save(&doc, revision),
            false => bench.shell.doc_revert(doc.id.clone()),
        };
        assert_eq!(refused.unwrap_err().code, "store.missing");
        assert!(!bench.shell.may_close());
    }
}

/// Un brouillon jeté ne renaît pas, même si SQLite refusait son effacement.
#[test]
fn a_refused_deletion_is_done_again_by_itself() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/jeté".into());
    refuse(&bench.sqlite(), &TABLES);
    bench.shell.doc_close(doc.id).unwrap();
    assert!(!bench.shell.may_quit(true), "encore refusé");
    accept(&bench.sqlite());
    bench.until(|| drafts(&bench).is_empty());
    assert!(bench.shell.may_quit(true));
    assert!(bench.holding("/jeté").is_empty(), "journal compris");
    assert!(bench.restarted().startup.session.tabs.is_empty());
}

/// Un onglet déjà gardé, une collection fermée : tout ce que SQLite a refusé se refait, la version la plus récente seule.
#[test]
fn a_refused_session_or_closing_is_kept_again_but_never_over_a_newer_one() {
    let session = |width: f64| Session {
        tree_width: Some(width),
        ..Session::default()
    };
    let width = |bench: &Bench| {
        let query = "SELECT json_extract(value, '$.treeWidth') FROM note WHERE name = 'session'";
        let connection = bench.sqlite();
        connection.query_row(query, [], |row| row.get::<_, f64>(0))
    };
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    refuse(&bench.sqlite(), &TABLES);
    assert!(bench.shell.session_save(session(301.0)).is_err());
    bench.shell.collection_close(collection.id).unwrap();
    accept(&bench.sqlite());
    bench.until(|| width(&bench) == Ok(301.0));

    refuse(&bench.sqlite(), &TABLES);
    assert!(bench.shell.session_save(session(302.0)).is_err());
    accept(&bench.sqlite());
    bench.shell.session_save(session(303.0)).unwrap();
    assert!(bench.shell.may_quit(true));
    assert_eq!(width(&bench), Ok(303.0));
    let bench = bench.restarted();
    assert_eq!(bench.startup.session, session(303.0));
    assert!(bench.startup.collections.is_empty(), "fermée");
}

/// Un jeton tapé en texte, puis retiré : le brouillon reste, pas ce qu'il a contenu.
#[test]
fn quitting_erases_what_a_draft_no_longer_holds() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let mut doc = bench.shell.doc_as_text(doc.id).unwrap();
    for token in ["sentinelle-9f3", "'{{jeton}}'"] {
        let text = format!("http:\n  auth: {{ type: bearer, token: {token} }}\n");
        bench.confide(&doc, Content::Text { text });
        doc.revision += 1;
    }
    assert!(!bench.holding("sentinelle-9f3").is_empty());
    assert!(bench.shell.may_quit(true));
    assert!(bench.holding("sentinelle-9f3").is_empty());
    assert!(drafts(&bench)[0].contains("{{jeton}}"));
}

fn drafts(bench: &Bench) -> Vec<String> {
    let connection = bench.sqlite();
    let mut query = connection
        .prepare("SELECT draft FROM document WHERE draft IS NOT NULL")
        .unwrap();
    let rows = query.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn a_refused_draft_is_reported_then_kept_as_soon_as_possible() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    refuse(&bench.sqlite(), &TABLES);
    let (_, draft) = bench.edit(&doc, |value| value["http"]["url"] = "/refusé".into());
    assert_eq!(draft.state, DocState::Draft);
    bench.wait(|event| match event {
        AppEvent::BackgroundFailure { failure } => {
            (failure.code == "ui.draft_storage").then_some(())
        }
        _ => None,
    });
    assert!(drafts(&bench).is_empty());
    accept(&bench.sqlite());
    // Personne ne retape rien.
    bench.until(|| drafts(&bench).iter().any(|draft| draft.contains("/refusé")));
}

#[test]
fn closing_never_loses_a_refused_draft_silently() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    assert!(bench.shell.may_quit(true));
    refuse(&bench.sqlite(), &TABLES);
    bench.edit(&doc, |value| value["http"]["url"] = "/refusé".into());
    assert!(!bench.shell.may_quit(true));
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(bench.shell.may_quit(true));
    assert_eq!(bench.desk.questions.lock().unwrap().len(), 2);
    // La place est revenue : la fermeture garde tout, sans rien demander.
    accept(&bench.sqlite());
    assert!(bench.shell.may_quit(true));
    assert_eq!(bench.desk.questions.lock().unwrap().len(), 2);
    assert!(drafts(&bench)[0].contains("/refusé"));
}

/// Sous Linux, SQLite continue d'écrire sans erreur dans un fichier effacé.
#[cfg(unix)]
#[test]
fn a_deleted_data_folder_is_reported() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    fs::remove_dir_all(bench.data()).unwrap();
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    bench.wait(|event| matches!(event, AppEvent::BackgroundFailure { .. }).then_some(()));
    assert!(bench.shell.session_save(Session::default()).is_err());
    assert!(!bench.shell.may_quit(true));
}

/// Un jeton tapé dans un document ouvert en texte, puis abandonné.
#[test]
fn an_abandoned_draft_leaves_no_trace() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let type_secret = || {
        let doc = bench.doc(&collection, "Bonjour.yml");
        let doc = bench.shell.doc_as_text(doc.id).unwrap();
        let text = "http:\n  auth: { type: bearer, token: sentinelle-9f3 }\n".to_owned();
        bench.confide(&doc, Content::Text { text });
        assert!(!bench.holding("sentinelle-9f3").is_empty());
        doc.id
    };
    bench.shell.doc_revert(type_secret()).unwrap();
    assert!(bench.holding("sentinelle-9f3").is_empty(), "abandonné");
    bench.shell.doc_close(type_secret()).unwrap();
    assert!(bench.holding("sentinelle-9f3").is_empty(), "fermé");
}
