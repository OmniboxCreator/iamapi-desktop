//! Secrets qui partent ou qui restent quand la collection change en chemin : autre dépôt, clone, identité remplacée, dossier
//! disparu avant que le coffre ne s'ouvre.

use super::bench::*;
use super::gestures::path;
use crate::api::*;
use crate::routes::Place;
use serde_json::json;
use std::fs;

const HELLO: &str = "request/Bonjour.yml";
const THEIRS: &str = "{\n  \"id\": \"7f3c1f0e-5d1b-4c57-9a51-0a4f2f7f9b11\"\n}\n";

/// Un coffre à phrase de passe, ouvert.
fn with_a_passphrase() -> Bench {
    let bench = Bench::with(Ring::absent());
    // Un coffre neuf ne demande sa clé qu'au premier secret.
    bench.shell.try_vault().unwrap_err();
    unlock(&bench);
    bench
}

fn unlock(bench: &Bench) {
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
}

fn keep_a_secret(bench: &Bench, collection: &Collection, path: &str, value: &str) {
    let doc = bench.doc(collection, path);
    bench.save_own_secret(&doc, "jeton", value);
    bench.shell.doc_close(doc.id).unwrap();
}

/// Portées des secrets de cette collection.
fn scopes(bench: &Bench, collection: &Collection) -> Vec<String> {
    let kept = bench.kept(collection).into_iter();
    kept.map(|(scope, _)| scope).collect()
}

fn save_as(bench: &Bench, doc: &Doc, to: &Collection, parent: &str, name: &str) -> Doc {
    let (id, name) = (to.id.clone(), name.to_owned());
    let revision = bench.shell.doc_read(doc.id.clone()).unwrap().revision;
    let saved = bench
        .shell
        .doc_save_as(doc.id.clone(), revision, id, path(parent), name);
    saved.unwrap()
}

/// Efface le fichier d'un document ouvert, comme un autre programme.
fn lose(bench: &Bench, collection: &Collection, path: &str) {
    fs::remove_file(bench.path(path)).unwrap();
    bench.reread(collection);
}

/// Secrets des requêtes sans collection.
fn loose(bench: &Bench) -> Vec<(String, String)> {
    let own = bench.shell.own_owner().unwrap();
    bench.shell.vault(|vault| vault.names(&own)).unwrap()
}

fn ready(bench: &Bench) {
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
}

/// Changer l'ordre ne change pas le chemin, donc pas la portée : recopier puis effacer détruirait le secret.
#[test]
fn a_new_order_leaves_secrets_where_they_are() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let post = "Verbes/Verbe POST.yml";
    keep_a_secret(&bench, &collection, post, "sentinelle-1");
    let id = collection.id.clone();
    let moved = bench.shell.item_move(id, path(post), path("Verbes"), None);
    assert_eq!(moved.unwrap().0, post);
    let kept = bench.secret(&collection, "request/Verbes/Verbe POST.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-1"));
}

/// Rangé au chemin même qu'il vient de perdre : l'arrivée est le départ.
#[test]
fn a_document_saved_back_at_its_own_path_keeps_its_secret() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    lose(&bench, &collection, "minimale/Bonjour.yml");
    let saved = save_as(&bench, &doc, &collection, "", "Bonjour");
    assert_eq!((saved.id, saved.path), (doc.id, Some(path("Bonjour.yml"))));
    let kept = bench.secret(&collection, HELLO, "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-1"));
}

/// Deux clones qui partagent leurs secrets : deux dossiers, un seul coffre.
#[test]
fn a_document_saved_in_a_clone_that_shares_its_secrets_keeps_them() {
    let bench = Bench::new();
    let first = bench.open_fixture("minimale");
    let doc = bench.doc(&first, "Bonjour.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    copy(&bench.path("minimale"), &bench.path("clone"));
    let second = bench.open(&bench.path("clone"));
    let is_asked = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == second.id && is_asked(heard));
    let answered = bench
        .shell
        .collection_identify(second.id.clone(), CopyAnswer::Share);
    answered.unwrap();
    fs::remove_file(bench.path("clone/Bonjour.yml")).unwrap();
    bench.reread(&second);
    lose(&bench, &first, "minimale/Bonjour.yml");
    save_as(&bench, &doc, &second, "", "Bonjour");
    let kept = bench.secret(&second, HELLO, "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-1"));
}

/// Coffre fermé pendant trois gestes sur deux collections : à son ouverture, ils se font dans l'ordre où ils ont été demandés.
#[test]
fn secrets_that_cross_collections_go_in_the_order_of_the_gestures() {
    for is_target_first in [true, false] {
        let bench = with_a_passphrase();
        let open = |name| bench.open_fixture(name);
        let (first, second) = match is_target_first {
            true => {
                let second = open("boutique");
                (open("minimale"), second)
            }
            false => (open("minimale"), open("boutique")),
        };
        let doc = bench.doc(&first, "Bonjour.yml");
        bench.save_own_secret(&doc, "jeton", "sentinelle-1");
        bench.edit(&doc, |value| value["docs"] = json!("à moi"));
        let bench = bench.restarted();
        ready(&bench);
        ready(&bench);
        let id = first.id.clone();
        let renamed = bench
            .shell
            .item_rename(id, path("Bonjour.yml"), "Salut".to_owned());
        renamed.unwrap();
        lose(&bench, &first, "minimale/Salut.yml");
        save_as(&bench, &doc, &second, "", "Ici");
        let id = second.id.clone();
        let renamed = bench
            .shell
            .item_rename(id, path("Ici.yml"), "Ailleurs".to_owned());
        renamed.unwrap();
        unlock(&bench);
        bench.until(|| bench.is_settled());
        assert_eq!(scopes(&bench, &second), ["request/Ailleurs.yml"]);
        assert_eq!(scopes(&bench, &first), Vec::<String>::new());
    }
}

/// La collection d'où vient la requête est fermée puis effacée avant que le coffre ne s'ouvre : lui la connaît encore.
#[test]
fn a_secret_still_arrives_from_a_collection_deleted_since() {
    let bench = with_a_passphrase();
    let (first, second) = (
        bench.open_fixture("minimale"),
        bench.open_fixture("boutique"),
    );
    let doc = bench.doc(&first, "Bonjour.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    bench.edit(&doc, |value| value["docs"] = json!("à moi"));
    let bench = bench.restarted();
    ready(&bench);
    ready(&bench);
    bench.doc(&first, "Bonjour.yml");
    lose(&bench, &first, "minimale/Bonjour.yml");
    save_as(&bench, &doc, &second, "", "Ici");
    bench.shell.collection_close(first.id).unwrap();
    remove(&bench.path("minimale"));
    unlock(&bench);
    bench.until(|| bench.is_settled());
    let kept = bench.secret(&second, "request/Ici.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-1"));
}

/// Avant la réponse à « copie ou partage ? », une copie n'a pas accès aux secrets : elle ne les donne pas non plus. Rien n'est
/// perdu, et l'interface le dit au lieu de réessayer sans fin.
#[test]
fn a_copy_that_was_not_identified_gives_no_secret_away() {
    let bench = Bench::new();
    let original = bench.open_fixture("minimale");
    keep_a_secret(&bench, &original, "Bonjour.yml", "sentinelle-1");
    copy(&bench.path("minimale"), &bench.path("copie"));
    let clone = bench.open(&bench.path("copie"));
    let is_asked = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == clone.id && is_asked(heard));
    let target = bench.open_fixture("boutique");
    let doc = bench.doc(&clone, "Bonjour.yml");
    lose(&bench, &clone, "copie/Bonjour.yml");
    save_as(&bench, &doc, &target, "", "Ici");
    let told = bench.wait(|event| match event {
        AppEvent::BackgroundFailure { failure } => Some(failure.clone()),
        _ => None,
    });
    assert_eq!(told.code, "ui.secrets_left");
    assert_eq!(told.params["path"], "Bonjour.yml");
    let id = target.id.clone();
    let renamed = bench
        .shell
        .item_rename(id, path("Ici.yml"), "Ailleurs".to_owned());
    renamed.unwrap();
    let shared = bench
        .shell
        .collection_identify(clone.id.clone(), CopyAnswer::Share);
    shared.unwrap();
    bench.until(|| bench.is_settled());
    assert_eq!(scopes(&bench, &original), [HELLO]);
    let target = bench.shell.space(&target.id).unwrap();
    let owner = bench.shell.owner(&target).unwrap();
    let kept = bench.shell.vault(|vault| vault.names(&owner)).unwrap();
    assert_eq!(kept, [], "ni à l'ancien nom, ni au nouveau");
}

/// Un `git pull` remplace `iamapi.json` avant que le coffre ne réponde : ce que l'utilisateur a demandé vaut pour l'identité
/// qu'avait la collection à ce moment-là.
#[test]
fn a_gesture_applies_to_the_identity_the_collection_had_then() {
    for is_trashed in [true, false] {
        let bench = Bench::new();
        let collection = bench.open_fixture("minimale");
        keep_a_secret(&bench, &collection, "Bonjour.yml", "sentinelle-1");
        let id = collection.id.clone();
        let file = bench.path("minimale/iamapi.json");
        let ours = fs::read(&file).unwrap();
        {
            let _busy = bench.shell.safe.lock().unwrap();
            match is_trashed {
                true => (bench.shell).item_trash(id, path("Bonjour.yml"), true),
                false => (bench.shell)
                    .item_rename(id, path("Bonjour.yml"), "Salut".to_owned())
                    .map(drop),
            }
            .unwrap();
            fs::write(&file, THEIRS).unwrap();
        }
        let space = bench.shell.space(&collection.id).unwrap();
        let is = |uuid: &str| {
            space
                .lock()
                .choices
                .uuid
                .is_some_and(|now| now.to_string() == uuid)
        };
        bench.reread(&collection);
        bench.until(|| is("7f3c1f0e-5d1b-4c57-9a51-0a4f2f7f9b11") && bench.is_settled());
        fs::write(&file, &ours).unwrap();
        bench.reread(&collection);
        bench.until(|| !is("7f3c1f0e-5d1b-4c57-9a51-0a4f2f7f9b11"));
        let expected: &[&str] = match is_trashed {
            true => &[],
            false => &["request/Salut.yml"],
        };
        assert_eq!(scopes(&bench, &collection), expected);
    }
}

/// `git stash`, puis `git stash pop` : la question portait sur une identité que le dossier n'a plus.
#[test]
fn a_question_about_an_identity_that_left_is_withdrawn() {
    for is_answered in [false, true] {
        let bench = Bench::new();
        let original = bench.open_fixture("minimale");
        keep_a_secret(&bench, &original, "Bonjour.yml", "sentinelle-original");
        copy(&bench.path("minimale"), &bench.path("copie"));
        let clone = bench.open(&bench.path("copie"));
        let is_asked = |heard: &Collection| {
            heard.id == clone.id && matches!(heard.state, CollectionState::Copied { .. })
        };
        bench.wait_collection(is_asked);
        let id = || clone.id.clone();
        (bench.shell)
            .collection_identify(id(), CopyAnswer::Copy)
            .unwrap();
        keep_a_secret(&bench, &clone, "Bonjour.yml", "sentinelle-copie");
        let file = bench.path("copie/iamapi.json");
        let (own, theirs) = (fs::read(&file).unwrap(), bench.path("minimale/iamapi.json"));
        bench.forget_events();
        fs::copy(theirs, &file).unwrap();
        bench.reread(&clone);
        bench.wait_collection(is_asked);
        if is_answered {
            // L'utilisateur répond avant que personne n'ait vu le fichier revenir.
            bench.stop_watching(&clone);
            fs::write(&file, &own).unwrap();
            (bench.shell)
                .collection_identify(id(), CopyAnswer::Share)
                .unwrap();
        } else {
            fs::write(&file, &own).unwrap();
            bench.reread(&clone);
            bench.wait_collection(|heard| {
                heard.id == clone.id && heard.state == CollectionState::Ready
            });
        }
        assert_eq!(scopes(&bench, &clone), [HELLO]);
        let kept = bench.secret(&clone, HELLO, "jeton");
        assert_eq!(kept.as_deref(), Some("sentinelle-copie"));
        assert_eq!(fs::read(&file).unwrap(), own, "son identité n'a pas changé");
    }
}

/// Sur un partage réseau, personne n'annonce le changement : relire le dossier le voit.
#[test]
fn an_identity_changed_unseen_is_found_when_the_folder_is_read_again() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    keep_a_secret(&bench, &collection, "Bonjour.yml", "sentinelle-1");
    bench.stop_watching(&collection);
    fs::write(bench.path("minimale/iamapi.json"), THEIRS).unwrap();
    bench.reread(&collection);
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| {
        let inside = space.lock();
        let uuid = inside.choices.uuid.map(|uuid| uuid.to_string());
        uuid.as_deref() == Some("7f3c1f0e-5d1b-4c57-9a51-0a4f2f7f9b11") && inside.owner.is_some()
    });
    assert_eq!(bench.kept(&collection), []);
}

/// Coffre fermé, un geste, puis le dossier de la collection est renommé : ses trajets l'ont suivi.
#[test]
fn waiting_secrets_follow_a_collection_that_moves() {
    let bench = with_a_passphrase();
    let old = bench.open_fixture("minimale");
    keep_a_secret(&bench, &old, "Bonjour.yml", "sentinelle-1");
    let bench = bench.restarted();
    ready(&bench);
    let (id, name) = (old.id.clone(), "Salut".to_owned());
    bench
        .shell
        .item_rename(id, path("Bonjour.yml"), name)
        .unwrap();
    let (from, to) = (bench.path("minimale"), bench.path("renommée"));
    let bench = bench.restarted_after(|| rename(&from, &to));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    let new = bench.open(&to);
    let moved = bench.shell.routes.lock().unwrap().clone();
    assert!(
        moved.iter().all(|route| route.from.home.root == to),
        "{moved:?}"
    );
    unlock(&bench);
    bench.until(|| bench.is_settled());
    assert_eq!(scopes(&bench, &new), ["request/Salut.yml"]);
}

/// Même chose, et un `git pull` a remplacé `iamapi.json` pendant l'arrêt : le geste vaut toujours pour l'identité d'alors, et ses
/// secrets se retrouvent quand elle revient.
#[test]
fn waiting_secrets_keep_the_identity_of_a_collection_that_moves() {
    let bench = with_a_passphrase();
    let old = bench.open_fixture("minimale");
    keep_a_secret(&bench, &old, "Bonjour.yml", "sentinelle-1");
    let bench = bench.restarted();
    ready(&bench);
    let (id, name) = (old.id.clone(), "Salut".to_owned());
    bench
        .shell
        .item_rename(id, path("Bonjour.yml"), name)
        .unwrap();
    let (from, to) = (bench.path("minimale"), bench.path("renommée"));
    let ours = fs::read(from.join("iamapi.json")).unwrap();
    let bench = bench.restarted_after(|| {
        rename(&from, &to);
        fs::write(to.join("iamapi.json"), THEIRS).unwrap();
    });
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    let new = bench.open(&to);
    unlock(&bench);
    bench.until(|| bench.is_settled());
    assert_eq!(scopes(&bench, &new), Vec::<String>::new());
    let space = bench.shell.space(&new.id).unwrap();
    let theirs = space.lock().choices.uuid;
    fs::write(to.join("iamapi.json"), ours).unwrap();
    bench.reread(&new);
    bench.until(|| space.lock().choices.uuid != theirs);
    assert_eq!(scopes(&bench, &new), ["request/Salut.yml"]);
}

/// Parti d'un dossier que le coffre connaît déjà ailleurs, et que l'application n'a pas encore reconnu : ni ce trajet, ni celui
/// qui dépend de son arrivée ne se perdent.
#[test]
fn a_secret_that_cannot_leave_yet_keeps_the_next_route_waiting() {
    let bench = Bench::new();
    let (first, second) = (
        bench.open_fixture("minimale"),
        bench.open_fixture("boutique"),
    );
    let doc = bench.doc(&first, "Bonjour.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    let home = |collection: &Collection| {
        let space = bench.shell.space(&collection.id).unwrap();
        bench.shell.home(&space, &space.lock())
    };
    let file = bench.path("boutique/iamapi.json");
    fs::write(file, THEIRS).unwrap();
    let place = |home, scope: &str| Place {
        home,
        scope: scope.to_owned(),
    };
    let from = place(home(&first).unwrap(), HELLO);
    let to = place(home(&second).unwrap(), "request/Ici.yml");
    let away = bench.path("pas encore reconnu");
    let mut routes = bench.shell.crossing(&doc.id, from, to);
    assert_eq!(routes.len(), 2);
    routes[0].from.home.root = away.clone();
    bench.shell.note_routes(routes, Vec::new());
    bench.shell.settle().unwrap();
    assert_eq!(bench.shell.routes.lock().unwrap().len(), 2);
    let root = bench.path("minimale");
    bench.shell.rehome(Vec::new(), |home| {
        if home.root == away {
            home.root.clone_from(&root);
        }
    });
    bench.shell.settle().unwrap();
    assert!(bench.is_settled());
    let space = bench.shell.space(&second.id).unwrap();
    let owner = bench.shell.owner(&space).unwrap();
    let kept = bench.shell.vault(|vault| vault.names(&owner)).unwrap();
    assert_eq!(kept, [("request/Ici.yml".to_owned(), "jeton".to_owned())]);
}

/// Rangé dans une copie avant la réponse : « c'est une copie » lui donne une autre identité, et ce secret est pour elle.
#[test]
fn a_secret_sent_to_a_copy_waits_for_its_own_identity() {
    let bench = Bench::new();
    let original = bench.open_fixture("minimale");
    keep_a_secret(&bench, &original, "Bonjour.yml", "sentinelle-1");
    copy(&bench.path("minimale"), &bench.path("copie"));
    let clone = bench.open(&bench.path("copie"));
    let is_asked = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == clone.id && is_asked(heard));
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-2");
    save_as(&bench, &doc, &clone, "", "Ici");
    assert!(!bench.is_settled(), "la question attend");
    let answered = (bench.shell).collection_identify(clone.id.clone(), CopyAnswer::Copy);
    answered.unwrap();
    assert!(bench.is_settled());
    assert_eq!(scopes(&bench, &clone), ["request/Ici.yml"]);
    assert_eq!(scopes(&bench, &original), [HELLO]);
}

/// Fermé coffre verrouillé : ses secrets partent quand il s'ouvre, au lieu d'y rester pour toujours.
#[test]
fn a_request_never_saved_takes_its_secrets_away_even_with_a_locked_vault() {
    let bench = with_a_passphrase();
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let bench = bench.restarted();
    bench.shell.doc_close(doc.id).unwrap();
    unlock(&bench);
    bench.until(|| bench.is_settled());
    assert_eq!(loose(&bench), []);
}

/// L'arrêt tombe entre la nouvelle identité de la copie, sur le disque, et ce que SQLite en garde : plus personne ne reposera la
/// question que ce secret attend.
#[test]
fn an_answer_cut_before_it_is_kept_leaves_no_secret_halfway() {
    let bench = Bench::new();
    let original = bench.open_fixture("minimale");
    keep_a_secret(&bench, &original, "Bonjour.yml", "sentinelle-1");
    copy(&bench.path("minimale"), &bench.path("copie"));
    let clone = bench.open(&bench.path("copie"));
    let is_asked = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == clone.id && is_asked(heard));
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-2");
    save_as(&bench, &doc, &clone, "", "Ici");
    refuse(&bench.sqlite(), &TABLES);
    let answered = (bench.shell).collection_identify(clone.id.clone(), CopyAnswer::Copy);
    answered.unwrap();
    let bench = bench.killed();
    bench.wait_collection(|heard| heard.id == clone.id && heard.state == CollectionState::Ready);
    bench.until(|| bench.is_settled());
    let kept = bench.secret(&clone, "request/Ici.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-2"));
    assert_eq!(loose(&bench), []);
    assert_eq!(scopes(&bench, &original), [HELLO]);
}

/// Coupée en chemin, la fermeture oublie le document et ses secrets, ou ni l'un ni les autres : seul, un secret resterait au coffre
/// sans que rien ne le cite.
#[test]
fn a_request_never_saved_is_forgotten_with_its_secrets_or_not_at_all() {
    for has_draft in [true, false] {
        let bench = Bench::new();
        let doc = bench.shell.doc_new(None).unwrap();
        bench.save_own_secret(&doc, "jeton", "sentinelle-1");
        if has_draft {
            bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
        }
        refuse(&bench.sqlite(), &["note"]);
        bench.shell.doc_close(doc.id.clone()).unwrap();
        let bench = bench.killed();
        // Sans brouillon ni onglet, le démarrage l'oublie de lui-même.
        assert_eq!(bench.shell.doc_read(doc.id.clone()).is_ok(), has_draft);
        if has_draft {
            assert_eq!(loose(&bench).len(), 1);
            bench.shell.doc_close(doc.id).unwrap();
        }
        bench.until(|| bench.is_settled());
        assert_eq!(loose(&bench), [], "{has_draft}");
    }
}

/// Un document rangé dans une collection y passe avec ses secrets, ou reste avec eux.
#[test]
fn a_document_saved_elsewhere_is_kept_there_with_its_secrets_or_not_at_all() {
    let bench = Bench::new();
    let to = bench.open_fixture("minimale");
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    refuse(&bench.sqlite(), &["note"]);
    save_as(&bench, &doc, &to, "", "Rangée");
    let bench = bench.killed();
    ready(&bench);
    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    assert_eq!((now.path, now.state), (None, DocState::Draft));
    let draft = (format!("draft/{}", doc.id.0), "jeton".to_owned());
    assert_eq!(loose(&bench), [draft]);
    save_as(&bench, &doc, &to, "", "Rangée encore");
    bench.until(|| bench.is_settled());
    assert_eq!(loose(&bench), []);
    assert_eq!(scopes(&bench, &to), ["request/Rangée encore.yml"]);
}

/// Un secret attend d'entrer dans une collection que le coffre ne connaît pas encore, et son dossier est renommé : coupée pendant
/// qu'elle le suit, l'application n'emmène pas les documents sans le trajet, qui viserait pour toujours un dossier disparu.
#[test]
fn a_renamed_collection_is_followed_with_its_waiting_secrets_or_not_at_all() {
    let bench = with_a_passphrase();
    copy(&fixture("minimale"), &bench.path("minimale"));
    fs::write(bench.path("minimale/iamapi.json"), THEIRS).unwrap();
    let old = bench.open(&bench.path("minimale"));
    let doc = bench.shell.doc_new(None).unwrap();
    bench.save_own_secret(&doc, "jeton", "sentinelle-1");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let bench = bench.restarted();
    ready(&bench);
    let saved = save_as(&bench, &doc, &old, "", "Ici");
    bench.edit(&saved, |value| value["http"]["url"] = "/y".into());
    let (from, to) = (bench.path("minimale"), bench.path("renommée"));
    let bench = bench.restarted_after(|| rename(&from, &to));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    refuse(&bench.sqlite(), &["note"]);
    let new = bench.open(&to);
    let bench = bench.killed();
    bench.wait_collection(|heard| heard.id == new.id && heard.state == CollectionState::Ready);
    unlock(&bench);
    bench.until(|| bench.is_settled());
    let kept = bench.secret(&new, "request/Ici.yml", "jeton");
    assert_eq!(kept.as_deref(), Some("sentinelle-1"));
    let now = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!(now.collection, Some(new.id));
}
