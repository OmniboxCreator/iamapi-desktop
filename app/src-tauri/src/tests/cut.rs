//! Tuée pendant un geste : au démarrage suivant, fichier, brouillon et secrets sont au même endroit, une seule fois.

use super::bench::*;
use crate::api::*;
use crate::gestures::{Step, Subject};
use iamapi_core::store::{Collection as Store, RelPath as StorePath};
use std::fs;
use std::io::{BufRead, BufReader};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

const ROLE: &str = "IAMAPI_TEST_PLAYER";
const WORK: &str = "IAMAPI_TEST_WORK";
const NAMES: [&str; 2] = ["Verbes", "Gestes"];

pub(super) fn at(path: &str) -> StorePath {
    StorePath::new(path).unwrap()
}

/// Joue le geste jusqu'au disque, puis meurt sans avoir rien fait suivre.
pub(super) fn cut(
    bench: &Bench,
    collection: &Collection,
    (from, to): (&str, &str),
    step: Step,
    work: impl Fn(&Store),
) {
    let subject = Subject::Item(at(from), at(to), step);
    cut_any(bench, collection, subject, work);
}

pub(super) fn cut_any(
    bench: &Bench,
    collection: &Collection,
    subject: Subject,
    work: impl Fn(&Store),
) {
    let space = bench.shell.space(&collection.id).unwrap();
    let died = catch_unwind(AssertUnwindSafe(|| {
        let _ = bench.shell.gesture(&space, subject, |store| {
            work(store);
            panic!("tuée ici")
        });
    }));
    assert!(died.is_err());
}

/// Collection dont une requête et son dossier ont un secret, et la requête un brouillon.
fn with_a_draft_and_secrets(bench: &Bench) -> (Collection, Doc) {
    let collection = bench.open_fixture("boutique");
    let folder = bench.doc(&collection, "Verbes");
    bench.save_own_secret(&folder, "jeton", "sentinelle-dossier");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-requête");
    bench.edit(&doc, |value| value["http"]["url"] = "/brouillon".into());
    (collection, doc)
}

/// Où sont-ils tous, une fois l'application relancée ?
fn check(bench: &Bench, collection: &Collection, doc: &Doc, folder: &str, request: &str) {
    let now = bench.shell.doc_read(doc.id.clone()).unwrap();
    let path = format!("{folder}/{request}");
    assert_eq!(now.path, Some(RelPath(path.clone())));
    assert_eq!(now.state, DocState::Draft, "ni disparu, ni en conflit");
    let Content::Value { value } = &now.content else {
        panic!()
    };
    assert_eq!(value["http"]["url"], "/brouillon");
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| bench.is_settled());
    let mut kept = bench.kept(collection);
    kept.sort();
    let scopes = [format!("folder/{folder}"), format!("request/{path}")];
    assert_eq!(
        kept,
        scopes.map(|scope| (scope, "jeton".to_owned())),
        "une seule fois"
    );
    assert!(!space.lock().choices.in_gesture);
    // L'onglet et le fichier ne font qu'un.
    assert_eq!(bench.doc(collection, &path).id, doc.id);
}

#[test]
fn a_folder_renamed_just_before_the_end_is_followed_at_the_next_start() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let rename = Step::Rename("Gestes".to_owned());
    cut(&bench, &collection, ("Verbes", ""), rename, |store| {
        store.rename(&at("Verbes"), "Gestes").unwrap();
    });
    let bench = bench.restarted();
    let told = bench.wait_doc(&doc.id);
    assert_eq!(
        told.path.unwrap().0,
        "Gestes/Verbe POST.yml",
        "l'onglet l'apprend"
    );
    check(&bench, &collection, &doc, "Gestes", "Verbe POST.yml");
    // La fois suivante, il n'y a plus rien à finir.
    check(
        &bench.restarted(),
        &collection,
        &doc,
        "Gestes",
        "Verbe POST.yml",
    );
}

/// Le dossier a changé de nom, mais pas encore le nom que son `folder.yml` affiche.
#[test]
fn a_folder_renamed_by_half_gets_its_displayed_name_too() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let root = bench.path("boutique");
    let rename = Step::Rename("Gestes".to_owned());
    cut(&bench, &collection, ("Verbes", ""), rename, |_| {
        super::bench::rename(&root.join("Verbes"), &root.join("Gestes"));
        fs::write(root.join("Gestes/.iamapi-a1B2c3.tmp"), "info:").unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Gestes", "Verbe POST.yml");
    let left = files(&root.join("Gestes"));
    assert_eq!(
        left.len(),
        11,
        "l'écriture coupée ne traîne pas dans le dépôt"
    );
    let tree = bench.shell.collection_tree(collection.id).unwrap();
    let folder = tree.iter().find(|node| node.path.0 == "Gestes").unwrap();
    assert_eq!(folder.name, "Gestes");
}

/// Coupé avant de toucher au disque, ou juste après avoir réservé le nouveau nom : le geste n'a pas eu lieu.
#[test]
fn a_gesture_cut_before_it_began_leaves_everything_in_place() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let reserved = bench.path("boutique/Gestes");
    let rename = Step::Rename("Gestes".to_owned());
    cut(&bench, &collection, ("Verbes", ""), rename, |_| {
        fs::create_dir(&reserved).unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Verbe POST.yml");
    assert!(!reserved.exists());
}

/// Un fichier se récrit sous son nouveau nom : seul son contenu le désigne, parmi des voisines qui peuvent lui ressembler.
#[test]
fn a_request_moved_just_before_the_end_is_found_by_its_content() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let id = || collection.id.clone();
    let twin = RelPath("Verbes/Verbe POST.yml".to_owned());
    bench.shell.item_duplicate(id(), twin.clone()).unwrap();
    let step = Step::Rename("Créer".to_owned());
    let from = "Verbes/Verbe POST.yml";
    cut(&bench, &collection, (from, "Verbes"), step, |store| {
        store.rename(&at(from), "Créer").unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Créer.yml");
}

#[test]
fn a_folder_moved_just_before_the_end_is_followed_with_its_order() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let root = bench.path("boutique");
    let after = "Étage 1/Étage 2 – à côté";
    let step = Step::Move(Some(after.to_owned()));
    cut(&bench, &collection, ("Verbes", "Étage 1"), step, |_| {
        super::bench::rename(&root.join("Verbes"), &root.join("Étage 1/Verbes"));
    });
    let bench = bench.restarted();
    check(
        &bench,
        &collection,
        &doc,
        "Étage 1/Verbes",
        "Verbe POST.yml",
    );
    let folders = bench.tree(&collection).into_iter();
    let folders = folders.filter(|path| path == after || path == "Étage 1/Verbes");
    assert_eq!(folders.collect::<Vec<_>>(), [after, "Étage 1/Verbes"]);
}

/// À la corbeille, mais ni ses brouillons, ni ses secrets n'avaient encore été effacés.
#[test]
fn a_folder_trashed_just_before_the_end_takes_its_drafts_and_secrets() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let (from, bin) = (bench.path("boutique/Verbes"), bench.path("corbeille"));
    let step = Step::Trash(true);
    cut(&bench, &collection, ("Verbes", ""), step, |_| {
        super::bench::rename(&from, &bin)
    });
    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    assert_eq!(
        bench.shell.doc_read(doc.id).unwrap_err().code,
        "ui.doc_gone"
    );
    bench.until(|| bench.is_settled());
    assert_eq!(bench.kept(&collection), []);
}

/// Ce nom était pris : `store` en a réservé un autre.
#[test]
fn a_numbered_name_reserved_for_nothing_is_released() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let taken = NewItem::Folder;
    let (id, name) = (collection.id.clone(), "Gestes".to_owned());
    let parent = RelPath(String::new());
    (bench.shell)
        .item_create(id, parent, None, taken, name)
        .unwrap();
    let reserved = bench.path("boutique/Gestes (2)");
    let rename = Step::Rename("Gestes".to_owned());
    cut(&bench, &collection, ("Verbes", ""), rename, |_| {
        fs::create_dir(&reserved).unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Verbe POST.yml");
    assert!(!reserved.exists());
    assert!(bench.path("boutique/Gestes/folder.yml").exists());
}

/// Recopier un dossier réserve aussi son nom ; et la copie finie d'un fichier, elle, est à l'utilisateur.
#[test]
fn a_copy_cut_before_or_after_its_end_leaves_no_empty_folder_and_removes_no_file() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let root = bench.path("boutique");
    cut(&bench, &collection, ("Verbes", ""), Step::Copy, |_| {
        fs::create_dir(root.join("Verbes (2)")).unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Verbe POST.yml");
    assert!(!root.join("Verbes (2)").exists());

    let from = "Verbes/Verbe POST.yml";
    cut(&bench, &collection, (from, "Verbes"), Step::Copy, |store| {
        store.duplicate(&at(from)).unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Verbe POST.yml");
    assert!(root.join("Verbes/Verbe POST (2).yml").exists());
}

pub(super) const DEV: &str = "environments/Développement.yml";

/// Coupé entre l'écriture du nouveau fichier et le retrait de l'ancien : les deux existent, et `extends` cite déjà le nouveau.
#[test]
fn an_environment_renamed_by_half_is_renamed_for_good() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, DEV);
    bench.save_own_secret(&doc, "jeton", "sentinelle");
    bench.edit(&doc, |value| value["color"] = "#112233".into());
    let (id, chosen) = (collection.id.clone(), RelPath(DEV.to_owned()));
    bench.shell.environment_select(id, Some(chosen)).unwrap();
    let old = bench.path("boutique").join(DEV);
    let rename = Step::Rename("Local".to_owned());
    cut(
        &bench,
        &collection,
        (DEV, "environments"),
        rename,
        |store| {
            let before = fs::read(&old).unwrap();
            store.rename(&at(DEV), "Local").unwrap();
            fs::write(&old, before).unwrap();
        },
    );
    let bench = bench.restarted();
    let ready = bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    let new = RelPath("environments/Local.yml".to_owned());
    assert_eq!(ready.environment.as_ref(), Some(&new));
    let now = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!((now.path, now.state), (Some(new), DocState::Draft));
    assert!(!old.exists());
    let child = fs::read_to_string(bench.path("boutique/environments/Recette.yml")).unwrap();
    assert!(child.contains("extends: Local\n"), "{child}");
    bench.until(|| bench.is_settled());
    let kept = [("environment/Local".to_owned(), "jeton".to_owned())];
    assert_eq!(bench.kept(&collection), kept);
}

#[test]
fn a_request_renamed_by_half_is_not_left_twice() {
    let bench = Bench::new();
    let (collection, doc) = with_a_draft_and_secrets(&bench);
    let from = "Verbes/Verbe POST.yml";
    let old = bench.path("boutique").join(from);
    let step = Step::Rename("Créer".to_owned());
    cut(&bench, &collection, (from, "Verbes"), step, |store| {
        let before = fs::read(&old).unwrap();
        store.rename(&at(from), "Créer").unwrap();
        fs::write(&old, before).unwrap();
    });
    let bench = bench.restarted();
    check(&bench, &collection, &doc, "Verbes", "Créer.yml");
    assert!(!old.exists());
}

/// Tuée une seconde fois, pendant la reprise : la copie est effacée, et `extends` cite un environnement qui n'existe pas encore.
fn cut_in_recovery(bench: Bench, meanwhile: impl FnOnce(&Path)) -> Bench {
    let collection = bench.open_fixture("boutique");
    let folder = bench.path("boutique/environments");
    let rename = Step::Rename("Local".to_owned());
    cut(
        &bench,
        &collection,
        (DEV, "environments"),
        rename,
        |store| {
            let before = fs::read(folder.join("Développement.yml")).unwrap();
            store.rename(&at(DEV), "Local").unwrap();
            fs::write(folder.join("Développement.yml"), before).unwrap();
            fs::remove_file(folder.join("Local.yml")).unwrap();
        },
    );
    let query =
        "UPDATE collection SET choices = json_set(choices, '$.begun.is_redone', json('true'))";
    let base = bench.sqlite();
    // Une fois l'application fermée : elle récrirait la ligne à sa façon.
    let bench = bench.restarted_after(|| {
        base.execute(query, []).unwrap();
        meanwhile(&folder);
    });
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    bench
}

fn is_renamed_for_good(bench: &Bench) {
    let folder = bench.path("boutique/environments");
    assert!(folder.join("Local.yml").exists() && !folder.join("Développement.yml").exists());
    let child = fs::read_to_string(folder.join("Recette.yml")).unwrap();
    assert!(child.contains("extends: Local\n"), "{child}");
}

#[cfg(unix)]
fn allow(dir: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
fn is_failure(event: &AppEvent) -> bool {
    matches!(event, AppEvent::BackgroundFailure { .. })
}

#[test]
fn a_recovery_cut_in_turn_is_finished_too() {
    is_renamed_for_good(&cut_in_recovery(Bench::new(), |_| ()));
}

/// Un antivirus tient le fichier, le dossier est en lecture seule : oublié là, le geste laisserait `extends` citer pour toujours un
/// environnement qui n'existe pas.
#[cfg(unix)]
#[test]
fn a_refused_recovery_is_said_and_tried_again() {
    let bench = cut_in_recovery(Bench::new(), |folder| allow(folder, 0o500));
    let folder = bench.path("boutique/environments");
    assert!(folder.join("Développement.yml").exists());
    assert!(bench.events().iter().any(is_failure));
    let bench = bench.restarted_after(|| allow(&folder, 0o700));
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    is_renamed_for_good(&bench);
}

/// Même refus, un peu plus tôt : la copie d'un geste coupé ne s'efface pas. Si l'utilisateur modifie ensuite l'un des deux
/// fichiers, plus rien ne dit lequel garder, et le geste ne se refait pas à côté.
#[cfg(unix)]
#[test]
fn a_copy_that_cannot_be_removed_is_tried_again() {
    for is_edited in [false, true] {
        let bench = Bench::new();
        let collection = bench.open_fixture("boutique");
        let folder = bench.path("boutique/environments");
        let old = folder.join("Développement.yml");
        let step = Step::Rename("Local".to_owned());
        cut(&bench, &collection, (DEV, "environments"), step, |store| {
            let before = fs::read(&old).unwrap();
            store.rename(&at(DEV), "Local").unwrap();
            fs::write(&old, before).unwrap();
        });
        let bench = bench.restarted_after(|| allow(&folder, 0o500));
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        assert!(old.exists() && folder.join("Local.yml").exists());
        assert!(bench.events().iter().any(is_failure));
        let bench = bench.restarted_after(|| {
            allow(&folder, 0o700);
            if is_edited {
                let text = fs::read_to_string(&old).unwrap();
                fs::write(&old, format!("{text}color: '#112233'\n")).unwrap();
            }
        });
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        match is_edited {
            false => is_renamed_for_good(&bench),
            true => assert!(old.exists() && !folder.join("Local (2).yml").exists()),
        }
    }
}

/// Une seule note se garde : un autre geste la remplacerait, et `extends` citerait pour toujours un environnement absent.
#[cfg(unix)]
#[test]
fn a_refused_recovery_goes_before_any_other_gesture() {
    let bench = cut_in_recovery(Bench::new(), |folder| allow(folder, 0o500));
    let spaces = crate::shell::hold(&bench.shell.spaces).clone();
    let space = spaces.iter().find(|space| space.id.is_some()).unwrap();
    let rename = || {
        let subject = Subject::Item(at("Verbes"), at(""), Step::Rename("Gestes".to_owned()));
        let done = bench.shell.gesture(space, subject, |store| {
            store.rename(&at("Verbes"), "Gestes")
        });
        done.map(|path| path.to_string())
    };
    assert_eq!(rename().unwrap_err().code, "ui.gesture_unfinished");
    assert!(bench.path("boutique/Verbes").exists() && space.lock().choices.in_gesture);
    allow(&bench.path("boutique/environments"), 0o700);
    assert_eq!(rename().unwrap(), "Gestes");
    is_renamed_for_good(&bench);
    assert!(!space.lock().choices.in_gesture);
}

/// Application fermée, l'utilisateur a recopié la requête à la main, ou l'a modifiée : ce n'est plus notre copie.
#[test]
fn a_copy_made_by_the_user_is_never_removed() {
    for is_edited in [false, true] {
        let bench = Bench::new();
        let (collection, doc) = with_a_draft_and_secrets(&bench);
        let from = "Verbes/Verbe POST.yml";
        let folder = bench.path("boutique/Verbes");
        let copy = match is_edited {
            true => "Créer.yml",
            false => "À moi.yml",
        };
        let step = Step::Rename("Créer".to_owned());
        cut(&bench, &collection, (from, "Verbes"), step, |_| {
            let text = fs::read_to_string(folder.join("Verbe POST.yml")).unwrap();
            fs::write(folder.join(copy), &text).unwrap();
            if is_edited {
                let text = text.replace("method: POST", "method: PUT");
                fs::write(folder.join("Verbe POST.yml"), text).unwrap();
            }
        });
        let bench = bench.restarted();
        assert_eq!(bench.shell.doc_read(doc.id).unwrap().path, doc.path);
        let names = [copy, "Verbe POST.yml"];
        assert!(
            names.iter().all(|name| folder.join(name).exists()),
            "{names:?}"
        );
    }
}

/// Rien ne dit laquelle est la bonne : aucune ne prend le brouillon ni le secret, et aucune n'est effacée.
#[test]
fn between_two_candidates_nothing_is_chosen() {
    for is_old_there in [false, true] {
        let bench = Bench::new();
        let (collection, doc) = with_a_draft_and_secrets(&bench);
        let from = "Verbes/Verbe POST.yml";
        let folder = bench.path("boutique/Verbes");
        let step = Step::Rename("Créer".to_owned());
        cut(&bench, &collection, (from, "Verbes"), step, |store| {
            let before = fs::read(folder.join("Verbe POST.yml")).unwrap();
            store.rename(&at(from), "Créer").unwrap();
            fs::copy(folder.join("Créer.yml"), folder.join("Créer (2).yml")).unwrap();
            if is_old_there {
                fs::write(folder.join("Verbe POST.yml"), before).unwrap();
            }
        });
        let bench = bench.restarted();
        let now = bench.shell.doc_read(doc.id.clone()).unwrap();
        let state = match is_old_there {
            true => DocState::Draft,
            false => DocState::Deleted,
        };
        assert_eq!((now.path, now.state), (doc.path, state));
        assert!(folder.join("Créer.yml").exists() && folder.join("Créer (2).yml").exists());
        let kept = bench.kept(&collection).into_iter();
        let mut kept: Vec<_> = kept.map(|(scope, _)| scope).collect();
        kept.sort();
        assert_eq!(kept, ["folder/Verbes", "request/Verbes/Verbe POST.yml"]);
    }
}

/// Fichier temporaire, copie d'un dossier entier : Git les montrerait. Dupliquer et créer ne changent rien de place, mais écrivent
/// aussi.
#[test]
fn what_a_cut_gesture_was_writing_leaves_the_repository() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let root = bench.path("boutique");
    let before = files(&root);
    cut_any(&bench, &collection, Subject::New(None), |_| {
        for name in ["", "Verbes", "environments", "Étage 1/Étage 2 – à côté"] {
            fs::write(root.join(name).join(".iamapi-a1B2c3.tmp"), "info:").unwrap();
            let copy = root.join(name).join(".iamapi-abc123.tmp");
            fs::create_dir_all(copy.join("dedans")).unwrap();
            fs::write(copy.join("dedans/Une.yml"), "info:").unwrap();
        }
    });
    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    assert_eq!(files(&root), before);
    assert!(!root.join(".iamapi-abc123.tmp").exists());
}

/// Une collection reçue peut contenir un lien vers n'importe où : sous Windows, le suivre contacte le partage qu'il désigne.
#[cfg(unix)]
#[test]
fn a_link_is_never_followed_by_a_gesture_nor_by_its_cleaning() {
    let bench = Bench::new();
    let outside = bench.path("dehors");
    fs::create_dir(&outside).unwrap();
    let precious = outside.join(".iamapi-precieux.tmp");
    fs::write(&precious, "à quelqu'un d'autre").unwrap();
    copy(&fixture("boutique"), &bench.path("boutique"));
    std::os::unix::fs::symlink(&outside, bench.path("boutique/Docs")).unwrap();
    let collection = bench.open(&bench.path("boutique"));
    assert!(bench.tree(&collection).contains(&"Docs".to_owned()));
    let space = bench.shell.space(&collection.id).unwrap();
    let subject = Subject::Item(at("Docs"), at(""), Step::Rename("x".to_owned()));
    let mut noted = None;
    let refused = bench.shell.gesture(&space, subject, |store| {
        noted = Some(serde_json::to_value(&space.lock().choices.begun).unwrap());
        store.rename(&at("Docs"), "x")
    });
    assert_eq!(refused.unwrap_err().code, "store.link");
    assert_eq!(noted.unwrap()["mark"], serde_json::Value::Null);
    cut_any(&bench, &collection, Subject::New(None), |_| {});
    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    assert!(precious.exists());
}

/// Rôle de l'enfant : joue sans fin le geste demandé. Renommer va dans un sens, puis dans l'autre.
#[test]
fn player() {
    let given = |name| std::env::var_os(name).map(PathBuf::from);
    let (Some(dir), Some(work)) = (given(ROLE), given(WORK)) else {
        return;
    };
    let bench = Bench::on(Home::at(dir), Ring::shared());
    let collection = bench.startup.collections[0].id.clone();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    println!("prêt");
    let rename = |from: String, to: &str| {
        let id = collection.clone();
        // L'un des deux n'existe pas au premier tour, selon le nom où l'enfant précédent est mort.
        let done = bench.shell.item_rename(id, RelPath(from), to.to_owned());
        done.is_ok().then(|| println!("fait"));
    };
    loop {
        match work.to_str() {
            Some("dossier") => {
                rename(NAMES[0].to_owned(), NAMES[1]);
                rename(NAMES[1].to_owned(), NAMES[0]);
            }
            Some("environnement") => {
                rename(DEV.to_owned(), "Local");
                rename("environments/Local.yml".to_owned(), "Développement");
            }
            _ => {
                let (id, from) = (collection.clone(), RelPath("Gros".to_owned()));
                bench.shell.item_duplicate(id, from).unwrap();
                println!("fait");
            }
        }
    }
}

/// Laisse l'enfant faire `done` gestes, puis le tue un peu plus loin.
fn kill_during(home: &Home, work: &str, done: usize, delay: Duration) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::cut::player", "--nocapture"])
        .env(ROLE, &home.0)
        .env(WORK, work)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let said = lines.map_while(Result::ok);
    // Après chaque geste annoncé, un autre commence.
    let mut said = said.filter(|line| line.contains("prêt") || line.contains("fait"));
    said.nth(done).unwrap();
    std::thread::sleep(delay);
    child.kill().unwrap();
    child.wait().unwrap();
}

/// Tuée n'importe où, et reprise là où elle est morte. Plusieurs brouillons et leurs secrets : l'arrêt tombe aussi entre l'un et
/// l'autre.
#[test]
fn killed_anywhere_in_a_rename_nothing_is_lost_nor_doubled() {
    const VERBS: [&str; 6] = ["DELETE", "GET", "HEAD", "PATCH", "PURGE", "PUT"];
    let home = Home::new();
    let bench = Bench::on(Arc::clone(&home), Ring::shared());
    let collection = bench.open_fixture("boutique");
    let docs = VERBS.map(|verb| {
        let doc = bench.doc(&collection, &format!("Verbes/Verbe {verb}.yml"));
        bench.save_own_secret(&doc, "jeton", &format!("sentinelle-{verb}"));
        bench.edit(&doc, |value| value["http"]["url"] = verb.into());
        doc
    });
    drop(bench);
    let mut met = [0, 0];
    for round in 0..24 {
        let delay = Duration::from_micros(1500 * round as u64);
        kill_during(&home, "dossier", 1 + round % 3, delay);
        let bench = Bench::on(Arc::clone(&home), Ring::shared());
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        let there = NAMES.map(|name| bench.path("boutique").join(name).exists());
        assert_ne!(there[0], there[1], "un seul des deux, tour {round}");
        let at = usize::from(there[1]);
        met[at] += 1;
        let folder = files(&bench.path("boutique").join(NAMES[at]));
        assert_eq!(folder.len(), 11, "tour {round}");
        eprintln!("tour {round} : {}", NAMES[at]);
        for (doc, verb) in docs.iter().zip(VERBS) {
            let now = bench.shell.doc_read(doc.id.clone()).unwrap();
            let path = format!("{}/Verbe {verb}.yml", NAMES[at]);
            let expected = (Some(RelPath(path.clone())), DocState::Draft);
            assert_eq!((now.path, now.state), expected, "tour {round}");
            assert!(
                matches!(now.content, Content::Value { value } if value["http"]["url"] == verb)
            );
            bench.until(|| bench.is_settled());
            let kept = bench.secret(&collection, &format!("request/{path}"), "jeton");
            assert_eq!(kept, Some(format!("sentinelle-{verb}")), "tour {round}");
        }
        assert_eq!(bench.kept(&collection).len(), VERBS.len(), "une seule fois");
    }
    eprintln!("retrouvé sous l'un et l'autre nom : {met:?}");
}

/// Un environnement est aussi cité ailleurs : l'arrêt peut tomber entre ces écritures.
#[test]
fn killed_anywhere_an_environment_keeps_one_file_its_heirs_and_its_secrets() {
    let home = Home::new();
    let bench = Bench::on(Arc::clone(&home), Ring::shared());
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, DEV);
    bench.save_own_secret(&doc, "jeton", "sentinelle");
    let (id, chosen) = (collection.id.clone(), RelPath(DEV.to_owned()));
    bench.shell.environment_select(id, Some(chosen)).unwrap();
    let heir = bench.doc(&collection, "environments/Recette.yml");
    bench.edit(&heir, |value| value["color"] = "#112233".into());
    drop(bench);
    for round in 0..16 {
        let delay = Duration::from_micros(1500 * round as u64);
        kill_during(&home, "environnement", 1 + round % 2, delay);
        let bench = Bench::on(Arc::clone(&home), Ring::shared());
        let ready = bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        let folder = bench.path("boutique/environments");
        let there = ["Développement", "Local"].into_iter();
        let mut there = there.filter(|name| folder.join(format!("{name}.yml")).exists());
        let name = there.next().unwrap();
        assert_eq!(there.next(), None, "un seul des deux, tour {round}");
        assert_eq!(files(&folder).len(), 3, "tour {round}");
        let child = fs::read_to_string(folder.join("Recette.yml")).unwrap();
        assert!(
            child.contains(&format!("extends: {name}\n")),
            "tour {round} : {child}"
        );
        let chosen = ready.environment.map(|path| path.0);
        assert_eq!(
            chosen,
            Some(format!("environments/{name}.yml")),
            "tour {round}"
        );
        bench.until(|| bench.is_settled());
        let kept = [(format!("environment/{name}"), "jeton".to_owned())];
        assert_eq!(bench.kept(&collection), kept, "tour {round}");
        let heir = bench.shell.doc_read(heir.id.clone()).unwrap();
        assert_eq!(heir.state, DocState::Draft, "tour {round} : pas en conflit");
        let Content::Value { value } = &heir.content else {
            panic!()
        };
        assert_eq!(
            (&value["extends"], &value["color"]),
            (&name.into(), &"#112233".into())
        );
    }
}

/// Recopier un gros dossier dure : fermer l'application pendant ce temps n'en laisse rien.
#[test]
fn killed_during_a_copy_nothing_is_left_of_it() {
    let home = Home::new();
    let bench = Bench::on(Arc::clone(&home), Ring::shared());
    let root = bench.path("boutique");
    copy(&fixture("boutique"), &root);
    fs::create_dir(root.join("Gros")).unwrap();
    for rank in 0..400 {
        fs::copy(
            root.join("Accueil.yml"),
            root.join(format!("Gros/{rank}.yml")),
        )
        .unwrap();
    }
    bench.open(&root);
    drop(bench);
    let is_ours = |name: &str| name.starts_with(".iamapi-");
    let entries = || {
        let entries = fs::read_dir(&root).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.collect::<Vec<_>>()
    };
    let mut met = 0;
    for round in 0..6 {
        kill_during(&home, "copie", 0, Duration::from_millis(4 + 9 * round));
        met += usize::from(entries().iter().any(|name| is_ours(name)));
        let bench = Bench::on(Arc::clone(&home), Ring::shared());
        bench.wait_collection(|heard| heard.state == CollectionState::Ready);
        let left = entries();
        assert!(
            !left.iter().any(|name| is_ours(name)),
            "tour {round} : {left:?}"
        );
        for copy in left.iter().filter(|name| name.starts_with("Gros (")) {
            assert_eq!(files(&root.join(copy)).len(), 401, "entière, ou absente");
        }
    }
    eprintln!("tuée {met} fois sur 6 pendant une copie");
}
