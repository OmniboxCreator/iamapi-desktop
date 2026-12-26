//! Un geste coupé se refait en entier, ou ne se refait plus : ce qu'il entraîne se garde d'un seul tenant. Un arrêt entre deux
//! écritures se joue en refusant les suivantes, puis en tuant l'application : la base reste telle qu'il l'aurait laissée.

use super::bench::*;
use super::cut::{DEV, at, cut, cut_any};
use super::gestures::{numbered, path};
use crate::api::*;
use crate::gestures::{Step, Subject};
use iamapi_core::store::{NewItem as NewFile, NewKind};
use serde_json::json;
use std::fs;

/// Ce que l'arrêt a empêché d'écrire.
const REFUSED: [&[&str]; 7] = [
    &["collection"],
    &["document"],
    &["note"],
    &["collection", "document"],
    &["collection", "note"],
    &["document", "note"],
    &TABLES,
];

const NAMES: [&str; 3] = ["Verbe GET", "Verbe POST", "Verbe PUT"];

/// Trois requêtes de `Verbes` avec un brouillon et un secret. Un onglet dont le fichier a disparu, avec les siens, cite déjà le
/// chemin où l'une d'elles va arriver.
struct Opened {
    collection: Collection,
    docs: Vec<Doc>,
    lost: Doc,
}

impl Opened {
    fn new(bench: &Bench) -> Self {
        let collection = bench.open_fixture("boutique");
        let open = |path: &str, mine: &str| {
            let doc = bench.doc(&collection, path);
            bench.save_own_secret(&doc, "jeton", &format!("sentinelle {mine}"));
            bench.edit(&doc, |value| value["http"]["url"] = mine.into());
            doc
        };
        let (gone, name) = (bench.path("boutique/Gestes"), "Verbe POST.yml");
        fs::create_dir(&gone).unwrap();
        fs::copy(fixture("boutique/Verbes").join(name), gone.join(name)).unwrap();
        bench.reread(&collection);
        let lost = open("Gestes/Verbe POST.yml", "perdue");
        remove(&gone);
        bench.reread(&collection);
        let docs = NAMES.map(|name| open(&format!("Verbes/{name}.yml"), name));
        Self {
            docs: docs.into(),
            collection,
            lost,
        }
    }

    /// Chacun avec les siens, une seule fois.
    fn check(&self, bench: &Bench, told: &str) {
        let url = |doc: &Doc| match &doc.content {
            Content::Value { value } => value["http"]["url"].as_str().unwrap().to_owned(),
            content => panic!("{told} : {content:?}"),
        };
        for (doc, name) in self.docs.iter().zip(NAMES) {
            let now = bench.shell.doc_read(doc.id.clone()).unwrap();
            let expected = Some(path(&format!("Gestes/{name}.yml")));
            assert_eq!(
                (&now.path, now.state),
                (&expected, DocState::Draft),
                "{told}"
            );
            assert_eq!(url(&now), name, "{told}");
        }
        let lost = bench.shell.doc_read(self.lost.id.clone()).unwrap();
        assert_eq!(
            (&lost.path, lost.state),
            (&None, DocState::Deleted),
            "{told}"
        );
        assert_eq!(url(&lost), "perdue", "{told}");

        bench.until(|| bench.is_settled());
        let scope = |name: &str| format!("request/Gestes/{name}.yml");
        let mut expected = NAMES.map(|name| (scope(name), name)).to_vec();
        expected.push((format!("draft/{}", self.lost.id.0), "perdue"));
        for (scope, mine) in &expected {
            let kept = bench.secret(&self.collection, scope, "jeton");
            assert_eq!(kept, Some(format!("sentinelle {mine}")), "{told}");
        }
        let kept = bench.kept(&self.collection);
        assert_eq!(kept.len(), expected.len(), "{told}");
    }
}

fn rename(name: &str) -> Step {
    Step::Rename(name.to_owned())
}

#[test]
fn a_gesture_cut_while_it_is_being_kept_is_done_again_without_harm() {
    for refused in REFUSED {
        let bench = Bench::new();
        let opened = Opened::new(&bench);
        let space = bench.shell.space(&opened.collection.id).unwrap();
        let subject = Subject::Item(at("Verbes"), at(""), rename("Gestes"));
        let done = bench.shell.gesture(&space, subject, |store| {
            refuse(&bench.sqlite(), refused);
            store.rename(&at("Verbes"), "Gestes")
        });
        done.unwrap();
        let bench = bench.killed();
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        opened.check(&bench, &format!("arrêt avant {refused:?}"));
        // Il n'y a plus rien à finir.
        let bench = bench.restarted();
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        opened.check(&bench, &format!("ensuite, {refused:?}"));
    }
}

/// Une place revient, sans que l'application ne soit fermée : tout ce qui était refusé se garde.
#[test]
fn a_gesture_refused_by_the_database_is_kept_later() {
    let bench = Bench::new();
    let opened = Opened::new(&bench);
    let space = bench.shell.space(&opened.collection.id).unwrap();
    let subject = Subject::Item(at("Verbes"), at(""), rename("Gestes"));
    let done = bench.shell.gesture(&space, subject, |store| {
        refuse(&bench.sqlite(), &TABLES);
        store.rename(&at("Verbes"), "Gestes")
    });
    assert_eq!(done.unwrap().as_str(), "Gestes");
    assert!(
        !bench.is_settled(),
        "aucun secret ne part sans que ce soit noté"
    );
    accept(&bench.sqlite());
    assert!(bench.shell.may_quit(true));
    opened.check(&bench, "sans arrêt");
    let bench = bench.restarted();
    opened.check(&bench, "ensuite");
}

/// Sans sa note, personne ne finirait un geste coupé : l'élément aurait changé de place, pas son brouillon ni ses secrets.
#[test]
fn a_gesture_that_cannot_be_noted_first_changes_nothing() {
    let bench = Bench::new();
    let opened = Opened::new(&bench);
    let (id, from) = (|| opened.collection.id.clone(), || path("Verbes"));
    let before = files(&bench.path("boutique"));
    refuse(&bench.sqlite(), &TABLES);
    let shell = &bench.shell;
    let refused = [
        shell
            .item_rename(id(), from(), "Gestes".to_owned())
            .map(drop),
        shell
            .item_move(id(), from(), path("Étage 1"), None)
            .map(drop),
        shell.item_duplicate(id(), from()).map(drop),
        shell.item_trash(id(), from(), true),
    ];
    for refused in refused {
        assert_eq!(refused.unwrap_err().code, "ui.gesture_refused");
    }
    assert_eq!(files(&bench.path("boutique")), before);
    // La place revenue, la note d'un geste refusé n'arrive pas sans lui.
    accept(&bench.sqlite());
    assert!(shell.may_quit(true));
    let query = "SELECT count(*) FROM collection WHERE json_extract(choices, '$.in_gesture') \
                 OR json_extract(choices, '$.begun') IS NOT NULL";
    let noted = bench
        .sqlite()
        .query_row(query, [], |row| row.get::<_, i64>(0));
    assert_eq!(noted, Ok(0));
    shell
        .item_rename(id(), from(), "Gestes".to_owned())
        .unwrap();
    opened.check(&bench, "une fois la place revenue");
}

/// Quand SQLite refuse tout, un fichier est le seul abri d'un document jamais enregistré, et rien n'y change de place. Un premier
/// secret, lui, attend, sans laisser d'identité dans le dépôt.
#[test]
fn a_document_can_still_be_saved_while_the_database_refuses() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let old = bench.doc(&collection, "Bonjour.yml");
    refuse(&bench.sqlite(), &TABLES);
    bench.edit(&old, |value| value["docs"] = "à moi aussi".into());
    let (own, name, value) = (VariableTarget(None), "jeton".to_owned(), "x".to_owned());
    let refused = (bench.shell).variable_save(old.id, own, name, value, true, None);
    assert_eq!(refused.unwrap_err().code, "ui.draft_storage");
    assert!(!bench.path("minimale/iamapi.json").exists());

    let doc = bench.shell.doc_new(None).unwrap();
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/à moi".into());
    let (id, name) = (collection.id, "Rangée".to_owned());
    let saved = (bench.shell).doc_save_as(doc.id, revision, id, path(""), name);
    assert_eq!(saved.unwrap().state, DocState::Saved);
    let text = fs::read_to_string(bench.path("minimale/Rangée.yml")).unwrap();
    assert!(text.contains("/à moi"), "{text}");
}

/// Tuée pendant un geste, le dossier de la collection est renommé, puis elle est tuée de nouveau pendant qu'elle le suit : elle le
/// reconnaît une seconde fois, avec le même geste à finir.
#[test]
fn a_cut_gesture_is_finished_once_even_if_the_collection_moves_too() {
    let bench = Bench::new();
    let opened = Opened::new(&bench);
    let step = rename("Gestes");
    cut(&bench, &opened.collection, ("Verbes", ""), step, |store| {
        store.rename(&at("Verbes"), "Gestes").unwrap();
    });
    let (from, to) = (bench.path("boutique"), bench.path("renommée"));
    let bench = bench.restarted_after(|| super::bench::rename(&from, &to));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    let base = bench.sqlite();
    let refuse = format!(
        "CREATE TRIGGER refus_collection_UPDATE BEFORE UPDATE ON collection WHEN OLD.root = '{}' \
         BEGIN SELECT RAISE(ABORT, 'plein'); END;",
        from.display()
    );
    base.execute_batch(&refuse).unwrap();
    let collection = bench.open(&to);
    let bench = bench.killed();
    let opened = Opened {
        collection,
        ..opened
    };
    let is_new = |heard: &Collection| heard.id == opened.collection.id;
    // Prête, puis suivie par ce que l'ancien dossier lui laissait encore.
    bench.until(|| {
        bench
            .shell
            .doc_read(opened.docs[0].id.clone())
            .is_ok_and(|doc| doc.collection == Some(opened.collection.id.clone()))
    });
    bench.wait_collection(is_new);
    opened.check(&bench, "suivie une seule fois");
}

/// Le geste a changé `extends` dans un environnement dont un brouillon attend : personne d'autre que lui n'a touché à ce fichier.
#[test]
fn a_draft_whose_file_a_cut_gesture_rewrote_is_not_in_conflict() {
    for is_text in [false, true] {
        let bench = Bench::new();
        let collection = bench.open_fixture("boutique");
        let heir = bench.doc(&collection, "environments/Recette.yml");
        let revision = match is_text {
            true => typed(&bench, &heir, "#CE4F3B", "#112233"),
            false => {
                bench
                    .edit(&heir, |value| value["color"] = "#112233".into())
                    .0
            }
        };
        let step = rename("Local");
        cut(&bench, &collection, (DEV, "environments"), step, |store| {
            store.rename(&at(DEV), "Local").unwrap();
        });
        let bench = bench.restarted();
        assert_eq!(
            bench.wait_doc(&heir.id).state,
            DocState::Draft,
            "l'onglet l'apprend"
        );
        assert_eq!(bench.save(&heir, revision).unwrap().state, DocState::Saved);
        let text = fs::read_to_string(bench.path("boutique/environments/Recette.yml")).unwrap();
        assert!(
            text.contains("extends: Local\n") && text.contains("#112233"),
            "{text}"
        );
    }
}

/// Passe ce document en texte et y tape. Rend la révision du brouillon.
fn typed(bench: &Bench, doc: &Doc, from: &str, to: &str) -> u32 {
    let doc = bench.shell.doc_as_text(doc.id.clone()).unwrap();
    let Content::Text { text } = &doc.content else {
        panic!("{:?}", doc.content);
    };
    assert!(text.contains(from), "{text}");
    let text = text.replace(from, to);
    bench.confide(&doc, Content::Text { text }).0
}

/// Déplace la dernière requête en tête, renomme la troisième, ou en crée une après la première ; puis meurt.
fn cut_among_five(bench: &Bench, collection: &Collection, rank: usize) {
    let new = NewFile {
        kind: NewKind::Request,
        name: "Neuve".to_owned(),
        value: json!({ "info": { "type": "http" }, "http": { "method": "GET", "url": "" } }),
    };
    let subject = match rank {
        0 => Subject::Item(at("R5.yml"), at(""), Step::Move(None)),
        1 => Subject::Item(at("R3.yml"), at(""), rename("Clients")),
        _ => Subject::New(None),
    };
    cut_any(bench, collection, subject, |store| {
        let done = match rank {
            0 => store.relocate(&at("R5.yml"), &at(""), None),
            1 => store.rename(&at("R3.yml"), "Clients"),
            _ => store.create(&at(""), Some(&at("R1.yml")), &new),
        };
        done.unwrap();
    });
}

/// Voisins renumérotés, élément renommé ou créé : en texte, un brouillon porte aussi le nom et le rang.
#[test]
fn a_draft_in_text_takes_the_name_and_rank_a_cut_gesture_gave() {
    for rank in 0..3 {
        let bench = Bench::new();
        let collection = numbered(&bench);
        let open = |path: &str, from: &str, to: &str| {
            let doc = bench.doc(&collection, path);
            let revision = typed(&bench, &doc, from, to);
            (doc, revision)
        };
        let (doc, revision) = open("R3.yml", "8080/", "8080/trois # à moi");
        let (named, _) = open("R2.yml", "name: R2", "name: À moi");
        let (theirs, _) = open("R4.yml", "8080/", "8080/quatre");
        cut_among_five(&bench, &collection, rank);
        // Pendant qu'elle est fermée, un collègue change l'autre.
        let file = bench.path("minimale/R4.yml");
        let changed = fs::read_to_string(&file).unwrap();
        let changed = changed.replace("8080/", "8080/collègue");
        let bench = bench.restarted_after(|| fs::write(&file, changed).unwrap());
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        let tree = bench.tree(&collection);
        let read = |doc: &Doc| bench.shell.doc_read(doc.id.clone()).unwrap();
        let now = read(&doc);
        assert_eq!(now.state, DocState::Draft, "geste {rank}");
        assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
        let text = fs::read_to_string(bench.path("minimale").join(&now.path.unwrap().0)).unwrap();
        assert!(text.contains("8080/trois # à moi"), "geste {rank} : {text}");
        bench.reread(&collection);
        assert_eq!(bench.tree(&collection), tree, "l'ordre a survécu, {rank}");
        assert_eq!(read(&theirs).state, DocState::Conflict, "geste {rank}");
        // Un nom tapé en texte : rien ne prouve plus celui qu'il remplaçait, et il ne se change pas en silence.
        let named = read(&named);
        let expected = match rank {
            1 => DocState::Draft,
            _ => DocState::Conflict,
        };
        assert_eq!(named.state, expected, "geste {rank}");
        assert!(matches!(&named.content, Content::Text { text } if text.contains("name: À moi")));
    }
}

/// Un dossier sans `folder.yml` : c'est le geste coupé qui l'a créé.
#[test]
fn a_draft_of_a_folder_continues_from_the_file_a_cut_gesture_created() {
    for is_text in [false, true] {
        let bench = Bench::new();
        copy(&fixture("minimale"), &bench.path("minimale"));
        copy(&fixture("minimale"), &bench.path("minimale/Clients"));
        let collection = bench.open(&bench.path("minimale"));
        let doc = bench.doc(&collection, "Clients");
        let (draft, _) = bench.edit(&doc, |value| value["docs"] = "à moi".into());
        let revision = match is_text {
            true => typed(&bench, &doc, "à moi", "bien à moi"),
            false => draft,
        };
        let step = rename("Clients: EU");
        cut(&bench, &collection, ("Clients", ""), step, |store| {
            store.rename(&at("Clients"), "Clients: EU").unwrap();
        });
        let bench = bench.restarted();
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        let expected = (Some(path("Clients- EU")), DocState::Draft);
        assert_eq!((now.path, now.state), expected, "{is_text}");
        assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
        let text = fs::read_to_string(bench.path("minimale/Clients- EU/folder.yml")).unwrap();
        assert!(
            text.contains("Clients: EU") && text.contains("à moi"),
            "{text}"
        );
    }
}

/// Collection injoignable au démarrage : la webview tape dans le brouillon avant que le geste coupé n'ait pu se finir.
#[test]
fn what_is_typed_before_a_cut_gesture_is_finished_is_not_a_conflict() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let heir = bench.doc(&collection, "environments/Recette.yml");
    bench.edit(&heir, |value| value["color"] = "#112233".into());
    let step = rename("Local");
    cut(&bench, &collection, (DEV, "environments"), step, |store| {
        store.rename(&at(DEV), "Local").unwrap();
    });
    let (folder, away) = (bench.path("boutique"), bench.path("débranchée"));
    let bench = bench.restarted_after(|| super::bench::rename(&folder, &away));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    let shown = bench.shell.doc_read(heir.id.clone()).unwrap();
    super::bench::rename(&away, &folder);
    bench.shell.collection_retry(collection.id.clone()).unwrap();
    assert_eq!(bench.wait_doc(&heir.id).state, DocState::Draft);
    let (revision, draft) = bench.edit(&shown, |value| value["color"] = "#445566".into());
    assert_eq!(draft.state, DocState::Draft);
    bench.save(&heir, revision).unwrap();
    let text = fs::read_to_string(folder.join("environments/Recette.yml")).unwrap();
    assert!(
        text.contains("extends: Local\n") && text.contains("#445566"),
        "{text}"
    );
}
