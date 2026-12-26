//! Combien de réponses et de vues sont gardées, et ce qui les retire.

use super::bench::*;
use super::responses::*;
use crate::api::*;
use crate::shell::{Shell, hold};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::thread;
use std::time::Duration;

const JSON: &str = "Content-Type: application/json\r\n";
const MAX_BYTES: u64 = 2 << 30;

/// Garde cette réponse pour ce document. `size` : taille annoncée, seule à compter pour la place prise.
fn keep(shell: &Shell, doc: &DocId, body: &str, size: Option<u64>) -> ResponseId {
    let mut kept = received(shell, "/", JSON, body.as_bytes());
    kept.doc = doc.clone();
    if let Some(size) = size {
        kept.exchange.response.body.size = size;
    }
    arrived(shell, kept)
}

fn is_kept(shell: &Shell, response: &ResponseId) -> bool {
    shell.kept(response).is_ok()
}

fn is_readable(shell: &Shell, view: &ResponseView) -> bool {
    shell.response_rows(view.id.clone(), 0, 1).is_ok()
}

fn tabs<const N: usize>(shell: &Shell) -> [DocId; N] {
    [(); N].map(|()| shell.doc_new(None).unwrap().id)
}

// ---- Bornes

#[test]
fn the_last_twenty_responses_are_kept_within_two_gibibytes() {
    let bench = Bench::new();
    let shell = &bench.shell;
    // Aucun onglet ne montre celles-ci : seuls « Derniers envois » les rouvriraient.
    let closed = doc("fermé");
    let sent = |body: &str, size| keep(shell, &closed, body, size);
    let responses: Vec<_> = (0..22).map(|n| sent(&n.to_string(), None)).collect();
    assert!(!is_kept(shell, &responses[1]) && is_kept(shell, &responses[2]));
    assert_eq!(stored(&bench).len(), 20);

    let (first, second) = (sent("[]", Some(3 << 29)), sent("[]", Some(1 << 28)));
    assert!(is_kept(shell, &first) && is_kept(shell, &second));
    // Les plus anciennes partent, jamais celle qui arrive.
    let third = sent("[]", Some(1 << 30));
    assert!(!is_kept(shell, &first) && is_kept(shell, &second) && is_kept(shell, &third));
    let last = sent("[]", Some(5 << 30));
    assert!(!is_kept(shell, &second) && !is_kept(shell, &third) && is_kept(shell, &last));
    assert_eq!(stored(&bench).len(), 1);
}

#[test]
fn the_response_being_shown_is_not_erased_to_make_room() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let closed = doc("fermé");
    let reopened = keep(shell, &closed, &numbers(60_000), Some(MAX_BYTES - 400_000));
    let later = [(); 2].map(|()| keep(shell, &closed, "[]", Some(150_000)));
    let view = pretty(shell, &reopened).unwrap();
    assert!(is_kept(shell, &reopened) && is_readable(shell, &view));
    assert!(later.iter().all(|response| !is_kept(shell, response)));
}

/// Son onglet la montre encore : ni vingt envois ailleurs, ni leur taille, ne l'effacent.
#[test]
fn an_open_document_keeps_its_last_response() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let [first, second, third] = tabs(shell);
    let former = keep(shell, &first, "[0]", None);
    let shown = keep(shell, &first, "[1]", None);
    let view = pretty(shell, &shown).unwrap();
    let others: Vec<_> = (0..22)
        .map(|n| keep(shell, &second, &n.to_string(), None))
        .collect();
    assert!(!is_kept(shell, &former));
    assert_eq!(texts(shell, &view), ["[", "  1", "]"]);
    assert!(save_to(&bench, &shown, &bench.path("reçue.json")).unwrap());
    // Elle ne prend la place d'aucun des vingt derniers envois.
    let are_kept: Vec<_> = others.iter().map(|other| is_kept(shell, other)).collect();
    assert_eq!(are_kept, [[false; 2].as_slice(), &[true; 20]].concat());

    let heavy = [&first, &second, &third].map(|doc| keep(shell, doc, "[2]", Some(MAX_BYTES)));
    assert!(heavy.iter().all(|response| is_kept(shell, response)));
    assert_eq!(stored(&bench).len(), 20);
}

/// Tableau de nombres, dont la vue mise en forme prend cinq octets par élément.
fn numbers(count: usize) -> String {
    format!("[{}0]", "1,".repeat(count))
}

/// Un onglet ouvert ne perd jamais que ses vues, la plus grosse d'abord : elles se refont.
#[test]
fn heavy_tabs_lose_a_view_to_the_next_one_never_their_body() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let docs: [_; 3] = tabs(shell);
    let small = keep(shell, &docs[0], &numbers(1000), Some(MAX_BYTES - 200_000));
    let large = keep(shell, &docs[1], &numbers(40_000), Some(0));
    let views = [&small, &large].map(|response| pretty(shell, response).unwrap());
    // Recevoir n'enlève rien à l'onglet affiché.
    let next = keep(shell, &docs[2], "[3]", Some(150_000));
    assert!(views.iter().all(|view| is_readable(shell, view)));

    let asked = pretty(shell, &next).unwrap();
    assert!(is_readable(shell, &asked) && is_readable(shell, &views[0]));
    assert!(!is_readable(shell, &views[1]));
    assert_eq!(pretty(shell, &large).unwrap().rows, 40_003);
}

/// La place manque, et la plus grosse vue est justement celle que l'écran demande.
#[test]
fn the_view_being_asked_for_stays_however_heavy() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let [first, second, third] = tabs(shell);
    let others = [&first, &second].map(|doc| {
        let response = keep(shell, doc, &numbers(20_000), Some(MAX_BYTES / 2));
        pretty(shell, &response).unwrap()
    });
    let heavy = keep(shell, &third, &numbers(60_000), None);
    let asked = pretty(shell, &heavy).unwrap();
    assert!(is_readable(shell, &asked));
    let left = others.iter().filter(|view| is_readable(shell, view));
    assert_eq!(left.count(), 1);
}

/// Leurs corps prennent déjà toute la place : retirer de petites vues, ou une petite réponse, n'en rendrait pas.
#[test]
fn going_back_and_forth_between_heavy_tabs_rebuilds_nothing() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let [heavy, light] = [Some(1 << 20), None].map(|size| keep(shell, &doc("fermé"), "[]", size));
    let tabs: [_; 2] = tabs(shell);
    let tabs = tabs.map(|doc| keep(shell, &doc, &numbers(10_000), Some(MAX_BYTES / 5 * 3)));
    let views = [&tabs[0], &tabs[1]].map(|response| pretty(shell, response).unwrap().id);
    for _ in 0..3 {
        for (response, view) in tabs.iter().zip(&views) {
            assert_eq!(pretty(shell, response).unwrap().id, *view);
        }
    }
    assert!(!is_kept(shell, &heavy) && is_kept(shell, &light));
}

/// « Derniers envois » rouvre une réponse dont l'onglet est fermé, tant que la requête a un fichier.
#[test]
fn a_closed_document_only_takes_the_responses_nothing_can_reopen() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let collection = bench.open_fixture("minimale");
    let saved = bench.doc(&collection, "Bonjour.yml").id;
    let [unsaved] = tabs(shell);
    let (first, second) = (
        keep(shell, &saved, "[1]", None),
        keep(shell, &unsaved, "[1]", None),
    );
    shell.doc_close(saved).unwrap();
    shell.doc_close(unsaved).unwrap();
    assert!(is_kept(shell, &first) && !is_kept(shell, &second));
    // Plus aucun onglet ne la montre : elle passe comme les autres.
    for n in 0..20 {
        keep(shell, &doc("fermé"), &n.to_string(), None);
    }
    assert!(!is_kept(shell, &first));
}

/// « Derniers envois » la rouvre dans un nouveau document : son onglet la montre comme s'il l'avait reçue.
#[test]
fn a_reopened_response_stays_with_the_tab_that_shows_it() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let collection = bench.open_fixture("minimale");
    let former = bench.doc(&collection, "Bonjour.yml").id;
    let [left, shown, last] = ["[0]", "[1]", "[2]"].map(|body| keep(shell, &former, body, None));
    shell.doc_close(former.clone()).unwrap();
    let tab = bench.doc(&collection, "Bonjour.yml").id;
    assert_ne!(tab, former);
    for response in [&left, &shown] {
        shell
            .response_reopen(response.clone(), tab.clone())
            .unwrap();
    }
    let view = pretty(shell, &shown).unwrap();
    let send_elsewhere = |count: usize| {
        for n in 0..count {
            keep(shell, &doc("fermé"), &n.to_string(), None);
        }
    };
    send_elsewhere(20);
    assert_eq!(texts(shell, &view), ["[", "  1", "]"]);
    // Celle qu'il ne montre plus, et celle qu'aucun onglet n'a rouverte.
    assert!(!is_kept(shell, &left) && !is_kept(shell, &last));

    // Fermé, il emporte la vue, et ne retient plus la réponse.
    shell.doc_close(tab).unwrap();
    assert!(!is_readable(shell, &view) && is_kept(shell, &shown));
    send_elsewhere(1);
    assert!(!is_kept(shell, &shown));
    assert_eq!(stored(&bench).len(), 20);
}

/// Un onglet jamais fermé rouvre aussi l'un de ses envois passés. Le suivant le remplace à l'écran.
#[test]
fn a_new_response_takes_the_place_of_a_reopened_one() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let [tab] = tabs(shell);
    let [reopened, _] = ["[0]", "[1]"].map(|body| keep(shell, &tab, body, None));
    shell
        .response_reopen(reopened.clone(), tab.clone())
        .unwrap();
    let send_elsewhere = || {
        for n in 0..20 {
            keep(shell, &doc("fermé"), &n.to_string(), None);
        }
    };
    send_elsewhere();
    assert!(is_kept(shell, &reopened));
    let new = keep(shell, &tab, "[2]", None);
    send_elsewhere();
    assert!(!is_kept(shell, &reopened) && is_kept(shell, &new));
}

// ---- Interruptions

/// Onglet fermé pendant la construction : plus personne ne l'attend, mais la réponse se rouvre encore.
#[test]
fn closing_a_document_stops_its_view() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let collection = bench.open_fixture("minimale");
    let saved = bench.doc(&collection, "Bonjour.yml").id;
    let response = keep(shell, &saved, &large(), None);
    let building = building(&bench, &response);
    shell.doc_close(saved).unwrap();
    assert_eq!(building.join().unwrap(), "ui.cancelled");
    assert!(is_kept(shell, &response));
}

#[test]
fn a_search_stops_with_its_view() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = json(shell, &large().replacen('0', "\"aiguille\"", 1));
    let view = raw(shell, &response).unwrap().id;
    let search = |view: ViewId| shell.response_search(view, "aiguille".to_owned(), 0);
    // Elle y est : seule une recherche arrêtée ne la trouve pas.
    let former = shell.view(&view).unwrap().new_search();
    thread::scope(|scope| {
        let searching = scope.spawn(|| search(view.clone()));
        bench.until(|| former.load(Relaxed));
        shell.response_clear(response.clone()).unwrap();
        assert_eq!(code(searching.join().unwrap()), "ui.cancelled");
    });
}

/// Deux commandes n'arrivent pas toujours dans l'ordre où l'écran les a demandées.
#[test]
fn a_search_stopped_by_an_older_one_never_says_nothing_was_found() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = json(shell, &large().replacen(",0]", ",\"aiguille\"]", 1));
    let view = raw(shell, &response).unwrap().id;
    let search = |query: &str| shell.response_search(view.clone(), query.to_owned(), 0);
    let former = shell.view(&view).unwrap().new_search();
    thread::scope(|scope| {
        let last = scope.spawn(|| search("aiguille"));
        bench.until(|| former.load(Relaxed));
        assert_eq!(search("aiguill").unwrap().unwrap().length, 7);
        assert_eq!(code(last.join().unwrap()), "ui.cancelled");
    });
    assert_eq!(search("aiguille").unwrap().unwrap().length, 8);
}

/// La place manque ailleurs : seule une vue finie en rend, et l'écran attend celle qui se construit.
#[test]
fn making_room_leaves_a_view_under_construction() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let [first, second] = tabs(shell);
    let response = keep(shell, &first, &large(), None);
    let built = raw(shell, &response).unwrap();
    let building = building(&bench, &response);
    pretty(shell, &keep(shell, &second, "[1]", Some(MAX_BYTES))).unwrap();
    assert!(!is_readable(shell, &built));
    assert_eq!(building.join().unwrap(), "aucune erreur");
}

// ---- Fermer l'application

/// Un fichier que le système a refusé d'effacer, tenu par un antivirus par exemple, part à la fermeture.
#[test]
fn closing_also_takes_what_could_not_be_erased_before() {
    let bench = Bench::new();
    let folder = bench.shell.responses();
    fs::write(folder.join("a".repeat(24)), "x").unwrap();
    // Un nom d'une autre longueur, ou d'autres caractères, n'est pas de nous.
    let names = ["a-".repeat(12), "a".repeat(23), "a".repeat(25)];
    let foreign = names.map(|name| folder.join(name));
    foreign
        .iter()
        .for_each(|file| fs::write(file, "x").unwrap());
    assert!(bench.shell.may_quit(true));
    assert_eq!(stored(&bench), foreign);
}

#[test]
fn closing_waits_for_the_file_being_saved() {
    let bench = Bench::new();
    let shell = &bench.shell;
    let response = json(shell, "[1]");
    let saving = hold(&shell.held.saving);
    let closing = {
        let shell = Arc::clone(shell);
        thread::spawn(move || shell.may_quit(true))
    };
    bench.until(|| !is_kept(shell, &response));
    // Sans attendre, elle aurait fini depuis longtemps.
    thread::sleep(Duration::from_millis(300));
    assert!(!closing.is_finished());
    drop(saving);
    assert!(closing.join().unwrap());
}
