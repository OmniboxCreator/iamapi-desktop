//! Une collection à l'identité changée retrouve ses secrets après accord, et seulement après (docs/06, « Identité changée »).

use super::bench::*;
use crate::api::*;
use std::time::Duration;
use std::{fs, thread};
use uuid::Uuid;

const ID: &str = "11111111-2222-4333-8444-555555555555";

/// Collection qui a deux secrets, puis reçoit d'un collègue un autre UUID. Rend la question posée.
fn renewed(bench: &Bench) -> (Collection, Collection) {
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "commun", "sentinelle-1").unwrap();
    bench.save_own_secret(&doc, "propre", "sentinelle-2");
    fs::write(
        bench.path("minimale/iamapi.json"),
        format!("{{\"id\": \"{ID}\"}}"),
    )
    .unwrap();
    bench.shell.reread_all();
    let asked = bench.wait_collection(is_asked);
    (collection, asked)
}

fn is_asked(collection: &Collection) -> bool {
    matches!(collection.state, CollectionState::Renewed { .. })
}

fn places(collection: &Collection) -> Vec<(&str, &str)> {
    let CollectionState::Renewed { secrets } = &collection.state else {
        panic!("{:?}", collection.state)
    };
    let places = secrets
        .iter()
        .map(|one| (one.scope.as_str(), one.name.as_str()));
    places.collect()
}

const BOTH: [(&str, &str); 2] = [("collection", "commun"), ("request/Bonjour.yml", "propre")];

#[test]
fn secrets_come_back_only_once_the_user_agrees() {
    let bench = Bench::new();
    let (collection, asked) = renewed(&bench);
    assert_eq!(places(&asked), BOTH);
    assert!(!format!("{asked:?}").contains("sentinelle"));
    assert_eq!(bench.kept(&collection), [], "rien avant l'accord");

    // Saisie depuis, celle-ci reste.
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "commun", "neuve").unwrap();
    let now = bench
        .shell
        .collection_reclaim(collection.id.clone(), true)
        .unwrap();
    assert_eq!(now.state, CollectionState::Ready);
    let value = |scope: &str, name: &str| bench.secret(&collection, scope, name);
    assert_eq!(value("collection", "commun").as_deref(), Some("neuve"));
    assert_eq!(
        value("request/Bonjour.yml", "propre").as_deref(),
        Some("sentinelle-2")
    );

    let again = bench.shell.collection_reclaim(collection.id.clone(), true);
    assert_eq!(
        again.unwrap_err().code,
        "ui.internal",
        "la question a sa réponse"
    );
    let bench = bench.restarted();
    bench.until(|| bench.kept(&collection).len() == 2);
    assert!(!bench.events().iter().any(
        |event| matches!(event, AppEvent::CollectionChanged { collection } if is_asked(collection))
    ));
}

/// Le coffre connaît ce dossier dès le premier secret saisi : la question ne doit pas disparaître avec lui.
#[test]
fn a_secret_typed_before_the_answer_does_not_withdraw_the_question() {
    let bench = Bench::new();
    let (collection, _) = renewed(&bench);
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "autre", "neuve").unwrap();
    let bench = bench.restarted();
    assert_eq!(places(&bench.wait_collection(is_asked)), BOTH);
    bench
        .shell
        .collection_reclaim(collection.id.clone(), true)
        .unwrap();
    assert_eq!(bench.kept(&collection).len(), 3);
}

#[test]
fn a_refusal_is_kept_on_this_computer_and_the_secrets_stay_in_the_vault() {
    let bench = Bench::new();
    let (collection, _) = renewed(&bench);
    let left = bench
        .shell
        .collection_reclaim(collection.id.clone(), false)
        .unwrap();
    assert_eq!(left.state, CollectionState::Ready);
    assert_eq!(bench.kept(&collection), []);
    let bench = bench.restarted();
    assert_eq!(bench.kept(&collection), []);
    let space = bench.shell.space(&collection.id).unwrap();
    assert_eq!(space.lock().state, CollectionState::Ready);
    // Une troisième identité repose la question : ce refus ne valait que pour celle-là.
    let other = ID.replace('1', "7");
    fs::write(
        bench.path("minimale/iamapi.json"),
        format!("{{\"id\": \"{other}\"}}"),
    )
    .unwrap();
    bench.shell.reread_all();
    assert_eq!(places(&bench.wait_collection(is_asked)), BOTH);
}

/// L'identité change encore pendant que l'utilisateur répond : son accord portait sur celle qu'il a vue, pas sur celle-là.
#[test]
fn an_answer_is_worth_nothing_for_an_identity_it_did_not_show() {
    let bench = Bench::new();
    let (collection, _) = renewed(&bench);
    let other = ID.replace('1', "7");
    let space = bench.shell.space(&collection.id).unwrap();
    {
        // Avant que la surveillance ne le dise.
        let _unseen = space.identifying.lock().unwrap();
        fs::write(
            bench.path("minimale/iamapi.json"),
            format!("{{\"id\": \"{other}\"}}"),
        )
        .unwrap();
        space.lock().owner = None;
        let answered = bench
            .shell
            .collection_reclaim(collection.id.clone(), true)
            .unwrap();
        assert_eq!(places(&answered), BOTH, "la question se pose de nouveau");
    }
    assert_eq!(bench.kept(&collection), [], "rien n'est repris sans accord");
    let now = bench
        .shell
        .collection_reclaim(collection.id.clone(), true)
        .unwrap();
    assert_eq!(now.state, CollectionState::Ready);
    assert_eq!(bench.kept(&collection).len(), 2);
}

/// Une annonce en retard fait redemander au coffre à qui est la collection : la question reste posée pendant qu'il répond, et ce que
/// l'utilisateur répond à cet instant vaut.
#[test]
fn the_question_stays_while_the_vault_is_asked_again() {
    let bench = Bench::new();
    let (collection, _) = renewed(&bench);
    let space = bench.shell.space(&collection.id).unwrap();
    let busy = bench.shell.safe.lock().unwrap();
    bench.shell.identity_seen(&space, Uuid::from_u128(7));
    bench.until(|| space.lock().owner.is_none());
    let CollectionState::Renewed { secrets } = space.lock().state.clone() else {
        panic!("plus rien à répondre");
    };
    assert_eq!(secrets.len(), 2);
    drop(busy);
    let answered = bench
        .shell
        .collection_reclaim(collection.id.clone(), true)
        .unwrap();
    assert_eq!(answered.state, CollectionState::Ready);
    drop(space.identifying.lock());
    assert_eq!(space.lock().state, CollectionState::Ready, "ni reposée");
    assert_eq!(bench.kept(&collection).len(), 2);
}

/// Celle d'une copie se retire le temps de se reposer : la réponse l'attend.
#[test]
fn an_answer_about_a_copy_waits_for_its_question() {
    let bench = Bench::new();
    let original = bench.open_fixture("minimale");
    let doc = bench.doc(&original, "Bonjour.yml");
    bench.save_secret(&doc, "commun", "sentinelle-1").unwrap();
    copy(&bench.path("minimale"), &bench.path("copie"));
    let twin = bench.open(&bench.path("copie"));
    let is_copied = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == twin.id && is_copied(heard));
    let (shell, id) = (&bench.shell, || twin.id.clone());
    let space = shell.space(&twin.id).unwrap();
    let busy = shell.safe.lock().unwrap();
    shell.identity_seen(&space, Uuid::from_u128(7));
    bench.until(|| space.lock().copied.is_none());
    let answered = thread::scope(|scope| {
        let answer = scope.spawn(|| shell.collection_identify(id(), CopyAnswer::Share));
        // Trop court, l'essai passerait à tort ; il n'échoue jamais pour cela.
        thread::sleep(Duration::from_millis(100));
        drop(busy);
        answer.join().unwrap()
    });
    assert_eq!(answered.unwrap().state, CollectionState::Ready);
    assert_eq!(bench.kept(&twin).len(), 1);
}

/// L'ancienne identité revient, par un changement de branche : ses secrets aussi, et il n'y a plus rien à demander.
#[test]
fn the_question_leaves_with_the_identity_it_was_about() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "commun", "sentinelle-1").unwrap();
    let file = bench.path("minimale/iamapi.json");
    let first = fs::read(&file).unwrap();
    fs::write(&file, format!("{{\"id\": \"{ID}\"}}")).unwrap();
    bench.shell.reread_all();
    bench.wait_collection(is_asked);
    bench.forget_events();
    fs::write(&file, first).unwrap();
    bench.shell.reread_all();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    let known = bench.secret(&collection, "collection", "commun");
    assert_eq!(known.as_deref(), Some("sentinelle-1"));
}
