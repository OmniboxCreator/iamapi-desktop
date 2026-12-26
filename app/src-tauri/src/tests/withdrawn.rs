//! Réponses d'une requête qui n'est plus là : jetée à la main, retirée avec un import annulé, ou partie avec sa collection. La règle est
//! la même : son onglet emporte ses vues, « Derniers envois » la montre encore, et la rouvrir dit que le fichier manque.

use super::bench::*;
use super::imports::{path, shop};
use super::responses::{arrived, code, pretty, received, stored};
use crate::api::*;
use std::fs;

const JSON: &str = "Content-Type: application/json\r\n";

/// Garde une réponse pour ce document, et la montre.
fn shown(bench: &Bench, doc: &DocId) -> (ResponseId, ResponseView) {
    let mut kept = received(&bench.shell, "/", JSON, b"[1]");
    kept.doc = doc.clone();
    let response = arrived(&bench.shell, kept);
    let view = pretty(&bench.shell, &response).unwrap();
    (response, view)
}

fn is_kept(bench: &Bench, response: &ResponseId) -> bool {
    bench.shell.kept(response).is_ok()
}

fn is_readable(bench: &Bench, view: &ResponseView) -> bool {
    bench.shell.response_rows(view.id.clone(), 0, 1).is_ok()
}

#[test]
fn a_withdrawn_request_leaves_its_responses_like_one_thrown_by_hand() {
    // L'import va-t-il dans une collection neuve ? Et ce qui retire la requête.
    for (is_new, way) in [
        (false, "corbeille"),
        (false, "import annulé"),
        (true, "import annulé"),
        (true, "collection fermée"),
    ] {
        let case = format!("{way}, collection neuve : {is_new}");
        let bench = Bench::new();
        let known = bench.open_fixture("minimale");
        let other = bench.doc(&known, "Bonjour.yml");
        let plan = bench.pick(&shop(), (!is_new).then_some(&known), "");
        let made = bench.apply(&plan).unwrap().unwrap();
        let collection = bench.collection(&made.collection);
        let request = made.lines.iter().find(|line| line.request).unwrap();
        let file = request.target.clone().unwrap();
        let doc = bench.doc(&collection, &file.0);
        let (sent, view) = shown(&bench, &doc.id);
        let (elsewhere, other_view) = shown(&bench, &other.id);
        // « Derniers envois » en a rouvert une seconde, dont le premier onglet est fermé.
        bench.shell.doc_close(doc.id).unwrap();
        assert!(!is_readable(&bench, &view), "{case}");
        let doc = bench.doc(&collection, &file.0);
        let again = (bench.shell).response_reopen(sent.clone(), doc.id.clone());
        again.unwrap();
        let view = pretty(&bench.shell, &sent).unwrap();

        let id = || collection.id.clone();
        match way {
            "corbeille" => bench.shell.item_trash(id(), file.clone(), false).unwrap(),
            "import annulé" => assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []),
            _ => bench.shell.collection_close(id()).unwrap(),
        }
        assert!(!is_readable(&bench, &view), "{case}");
        assert!(is_kept(&bench, &sent), "{case}");
        assert_eq!(
            code(bench.shell.doc_open(id(), file)),
            "store.missing",
            "{case}"
        );
        assert_eq!(code(bench.shell.doc_read(doc.id)), "ui.doc_gone", "{case}");
        assert!(is_readable(&bench, &other_view) && is_kept(&bench, &elsewhere));
    }
}

/// Sans fichier, plus rien ne rouvrirait ses réponses : elles s'effacent, quel que soit ce qui retire le document.
#[test]
fn a_request_without_a_file_takes_its_responses_with_its_collection() {
    for is_undone in [true, false] {
        let bench = Bench::new();
        let plan = bench.pick(&shop(), None, "");
        let made = bench.apply(&plan).unwrap().unwrap();
        // Envoyée, puis son adresse effacée : il ne reste rien à garder de cette requête.
        let blank = (bench.shell).doc_new(Some(made.collection.clone()));
        let (sent, _) = shown(&bench, &blank.unwrap().id);
        match is_undone {
            true => assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []),
            false => bench.shell.collection_close(made.collection).unwrap(),
        }
        assert!(!is_kept(&bench, &sent));
        bench.until(|| stored(&bench).is_empty());
    }
}

/// Un dossier renommé hors de l'application, puis ouvert sous son nouveau nom, ou par un lien : ses onglets suivent, avec ce qu'ils
/// montrent, et leurs réponses se rouvrent de là.
#[test]
fn responses_follow_a_folder_opened_again() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let (sent, view) = shown(&bench, &doc.id);
    alias(&bench.path("minimale"), &bench.path("lien"));
    assert_eq!(bench.open(&bench.path("lien")).id, collection.id);
    assert!(is_readable(&bench, &view));

    // Le lien disparaît d'abord : il ne mènerait plus nulle part.
    match cfg!(windows) {
        true => fs::remove_dir(bench.path("lien")).unwrap(),
        false => fs::remove_file(bench.path("lien")).unwrap(),
    }
    rename(&bench.path("minimale"), &bench.path("renommée"));
    bench.forget_events();
    let moved = bench.open(&bench.path("renommée"));
    assert_ne!(moved.id, collection.id);
    assert_eq!(bench.wait_doc(&doc.id).collection, Some(moved.id.clone()));
    assert!(is_readable(&bench, &view) && is_kept(&bench, &sent));
    assert_eq!(bench.doc(&moved, "Bonjour.yml").id, doc.id);
    bench.shell.doc_close(doc.id).unwrap();
    let tab = bench.doc(&moved, "Bonjour.yml").id;
    bench.shell.response_reopen(sent.clone(), tab).unwrap();
    assert!(pretty(&bench.shell, &sent).is_ok());
    let old = bench.shell.doc_open(collection.id, path("Bonjour.yml"));
    assert_ne!(code(old), "ui.internal", "elle dit pourquoi");
}
