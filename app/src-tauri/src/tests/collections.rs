//! Ouvrir, relire et fermer des collections ; à qui sont leurs secrets.

use super::bench::*;
use crate::api::*;
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

pub fn tab(doc: &Doc, temporary: bool) -> Tab {
    Tab {
        doc: doc.id.clone(),
        collection: doc.collection.clone(),
        path: doc.path.clone(),
        name: doc.name.clone(),
        method: "GET".to_owned(),
        temporary,
    }
}

/// Absent de la VM Windows : là, le contenu des fichiers suffit.
#[cfg(unix)]
pub fn git(dir: &Path, args: &[&str]) -> String {
    let mut git = Command::new("git");
    let git = git.args([
        "-c",
        "user.name=essai",
        "-c",
        "user.email=essai@exemple.test",
        "-c",
        "core.autocrlf=false",
    ]);
    let done = git.arg("-C").arg(dir).args(args).output().unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap()
}

#[test]
fn a_collection_shows_its_environments() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    assert_eq!(collection.name, "Boutique de l'Atelier");
    assert_eq!(collection.state, CollectionState::Ready);
    // La webview ne reçoit la collection que par cet événement.
    bench.wait_collection(|heard| *heard == collection);

    let environments: Vec<_> = collection
        .environments
        .iter()
        .map(|found| {
            (
                found.path.0.as_str(),
                found.color.as_deref(),
                found.address.as_deref(),
            )
        })
        .collect();
    let expected = [
        (
            "environments/Développement.yml",
            Some("#2E8B57"),
            Some("http://127.0.0.1:8080"),
        ),
        (
            "environments/Production été.yml",
            Some("#B02A37"),
            Some("https://api.exemple.test"),
        ),
        (
            "environments/Recette.yml",
            Some("#CE4F3B"),
            Some("https://recette.exemple.test"),
        ),
    ];
    assert_eq!(environments, expected);
    // Celui que l'équipe a choisi dans Bruno.
    assert_eq!(
        collection.environment,
        Some(RelPath("environments/Développement.yml".to_owned()))
    );
}

#[test]
fn the_tree_is_flat_and_in_the_order_of_bruno() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let tree = bench.shell.collection_tree(collection.id.clone()).unwrap();
    let at = |path: &str| tree.iter().position(|node| node.path.0 == path).unwrap();
    let post = &tree[at("Verbes/Verbe POST.yml")];
    assert_eq!(
        (post.depth, post.name.as_str(), post.method.as_str()),
        (2, "Verbe POST", "POST")
    );
    assert_eq!((&post.kind, &post.failure), (&NodeKind::Http, &None));
    assert!(at("Verbes") < at("Verbes/Verbe POST.yml"));
    assert_eq!(tree[at("Verbes")].kind, NodeKind::Folder);
    assert!(
        !tree
            .iter()
            .any(|node| node.path.0.starts_with("environments"))
    );
}

/// Lire n'écrit rien : ni dans le dépôt de l'utilisateur, ni à côté.
#[test]
fn opening_reading_and_closing_leaves_git_clean() {
    let bench = Bench::new();
    let root = bench.path("boutique");
    copy(&fixture("boutique"), &root);
    #[cfg(unix)]
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &["commit", "-qm", "départ"],
    ] {
        git(&root, args);
    }
    let content = || {
        let files = files(&root).into_iter();
        files
            .map(|file| (fs::read(&file).unwrap(), file))
            .collect::<Vec<_>>()
    };
    let before = content();

    let collection = bench.open(&root);
    for node in bench.shell.collection_tree(collection.id.clone()).unwrap() {
        let doc = bench.doc(&collection, &node.path.0);
        let _ = bench.shell.doc_compare(doc.id.clone(), false).unwrap();
        bench.shell.doc_close(doc.id).unwrap();
    }
    let chosen = collection.environments[2].path.clone();
    bench
        .shell
        .environment_select(collection.id.clone(), Some(chosen.clone()))
        .unwrap();
    bench
        .shell
        .environment_protect(collection.id.clone(), chosen, true)
        .unwrap();
    bench.shell.collection_close(collection.id).unwrap();
    assert!(content() == before, "un fichier de la collection a changé");
    #[cfg(unix)]
    assert_eq!(git(&root, &["status", "--porcelain", "--ignored"]), "");
}

#[test]
fn choices_are_kept_for_this_folder_even_when_it_is_closed() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let production = collection.environments[1].path.clone();
    bench
        .shell
        .environment_select(collection.id.clone(), Some(production.clone()))
        .unwrap();
    bench
        .shell
        .environment_protect(collection.id.clone(), production.clone(), true)
        .unwrap();
    bench.wait_collection(|heard| heard.environments[1].protected);

    let unknown = Some(RelPath("environments/Absent.yml".to_owned()));
    let refused = bench
        .shell
        .environment_select(collection.id.clone(), unknown)
        .unwrap_err();
    assert_eq!(refused.code, "store.missing");

    let bench = bench.restarted();
    let again = bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    assert_eq!(again.environment, Some(production.clone()));
    assert!(again.environments[1].protected && !again.environments[0].protected);

    // « Aucun » est un choix, que le premier démarrage ne doit pas défaire.
    bench
        .shell
        .environment_select(collection.id.clone(), None)
        .unwrap();
    bench.shell.collection_close(collection.id.clone()).unwrap();
    let again = bench.open(&bench.path("boutique"));
    assert_eq!((again.id, again.environment), (collection.id, None));
    assert!(again.environments[1].protected);
}

#[test]
fn a_folder_that_is_not_a_collection_is_refused_and_forgotten() {
    let bench = Bench::new();
    let folder = bench.path("vide");
    fs::create_dir(&folder).unwrap();
    bench.desk.folders.lock().unwrap().push_back(folder);
    assert_eq!(
        bench.shell.collection_open().unwrap_err().code,
        "store.not_collection"
    );
    assert_eq!(
        bench.shell.collection_open().unwrap(),
        None,
        "dialogue refermé"
    );
    assert!(bench.restarted().startup.collections.is_empty());
}

#[test]
fn opening_the_same_folder_twice_gives_the_same_collection() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    assert_eq!(bench.open(&bench.path("minimale")).id, collection.id);
    #[cfg(unix)]
    {
        let link = bench.path("lien");
        std::os::unix::fs::symlink(bench.path("minimale"), &link).unwrap();
        assert_eq!(bench.open(&link).id, collection.id);
    }
    assert_eq!(bench.restarted().startup.collections.len(), 1);
}

/// Une collection dont la requête porte un jeton en clair, comme en laissent des fichiers écrits à la main.
fn with_a_clear_token(bench: &Bench) -> Collection {
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let file = folder.join("Bonjour.yml");
    let text = fs::read_to_string(&file).unwrap();
    let clear = "\n  auth:\n    type: bearer\n    token: ecrit-en-clair\n\nsettings";
    fs::write(&file, text.replace("\n\nsettings", clear)).unwrap();
    bench.open(&folder)
}

/// Un disque débranché n'arrête ni l'application, ni les autres collections. Son brouillon se voit, se modifie et se garde
/// en attendant son retour : l'onglet pose donc la question habituelle avant de se fermer.
#[test]
fn an_unreachable_collection_still_shows_and_keeps_its_drafts() {
    let bench = Bench::new();
    let away = with_a_clear_token(&bench);
    let here = bench.open_fixture("boutique");
    let doc = bench.doc(&away, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/gardé".into());
    let (folder, unplugged) = (bench.path("minimale"), bench.path("débranché"));
    let bench = bench.restarted_after(|| super::bench::rename(&folder, &unplugged));
    let lost = bench.wait_collection(|heard| heard.id == away.id).state;
    assert!(
        matches!(lost, CollectionState::Unreachable { .. }),
        "{lost:?}"
    );
    bench.wait_collection(|heard| heard.id == here.id && heard.state == CollectionState::Ready);

    let shown = bench.shell.doc_read(doc.id.clone()).unwrap();
    assert_eq!(shown.state, DocState::Draft);
    assert!(shown.issues.is_empty());
    let (revision, _) = bench.edit(&shown, |value| value["http"]["method"] = "PUT".into());
    let refused = bench.shell.collection_close(away.id.clone()).unwrap_err();
    assert_eq!(refused.code, "ui.collection_has_drafts");

    super::bench::rename(&unplugged, &folder);
    bench.shell.collection_retry(away.id.clone()).unwrap();
    bench.wait_collection(|heard| heard.id == away.id && heard.state == CollectionState::Ready);
    let doc = bench.wait_doc(&doc.id);
    assert_eq!((doc.state, doc.revision), (DocState::Draft, revision));
    assert_eq!(bench.save(&doc, revision).unwrap().state, DocState::Saved);
    let text = fs::read_to_string(folder.join("Bonjour.yml")).unwrap();
    for line in ["method: PUT", "url: /gardé", "token: ecrit-en-clair"] {
        assert!(text.contains(line), "{text}");
    }
}

/// Ce qui a besoin du fichier dit pourquoi il manque, et n'abandonne rien.
#[test]
fn without_its_folder_a_document_can_only_be_read_and_typed() {
    let bench = Bench::new();
    let away = bench.open_fixture("minimale");
    let idle = bench.doc(&away, "");
    let doc = bench.doc(&away, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/gardé".into());
    let tabs = vec![tab(&idle, false)];
    let session = Session {
        tabs,
        ..Session::default()
    };
    bench.shell.session_save(session).unwrap();
    let folder = bench.path("minimale");
    let bench = bench.restarted_after(|| fs::remove_dir_all(folder).unwrap());
    let id = || doc.id.clone();
    for refused in [
        // Sans brouillon, l'erreur dit aussi qu'il n'y a rien à perdre.
        bench.shell.doc_read(idle.id),
        bench.save(&doc, revision),
        bench.shell.doc_revert(id()),
        bench.shell.doc_keep(id()),
        bench.shell.doc_as_text(id()),
    ] {
        assert_eq!(refused.unwrap_err().code, "store.not_collection");
    }
    assert_eq!(bench.shell.doc_read(id()).unwrap().state, DocState::Draft);
}

/// Lire 2 000 fichiers prend du temps. Ce qui est tapé pendant ce temps est gardé avant la fin de cette lecture.
#[test]
fn typing_does_not_wait_for_the_folder_to_be_read_again() {
    let bench = Bench::new();
    let folder = bench.path("minimale");
    copy(&fixture("minimale"), &folder);
    let text = fs::read_to_string(folder.join("Bonjour.yml")).unwrap();
    for rank in 0..2000 {
        fs::write(folder.join(format!("{rank}.yml")), &text).unwrap();
    }
    let collection = bench.open(&folder);
    let doc = bench.doc(&collection, "Bonjour.yml");
    fs::remove_file(folder.join("7.yml")).unwrap();
    bench.forget_events();

    bench.shell.reread_all();
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| !space.is_rereading());
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let is_read = |event: &AppEvent| matches!(event, AppEvent::TreeChanged { .. });
    assert!(!bench.events().iter().any(is_read), "la frappe a attendu");
    bench.wait(|event| is_read(event).then_some(()));
    // La lecture, commencée avant cette frappe, ne la défait pas.
    let doc = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!((doc.state, doc.revision), (DocState::Draft, revision));
}

/// Un partage réseau perdu bloque qui l'attend. Ni les autres collections, ni la fermeture n'en dépendent.
#[test]
fn a_collection_that_no_longer_answers_blocks_nothing_else() {
    let bench = Bench::new();
    let stuck = bench.open_fixture("minimale");
    let other = bench.open_fixture("boutique");
    let space = bench.shell.space(&stuck.id).unwrap();
    let _stuck = space.lock();
    assert_eq!(bench.doc(&other, "Accueil.yml").state, DocState::Saved);
    assert!(bench.shell.may_close());
    bench
        .shell
        .clipboard_write("texte".to_owned(), false)
        .unwrap();
    let copied = bench.desk.copied.lock().unwrap().clone();
    assert_eq!(
        copied,
        [("texte".to_owned(), true)],
        "dans le doute, hors de l'historique"
    );
}

#[test]
fn a_collection_with_a_draft_cannot_be_closed() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/x".into());
    let refused = bench
        .shell
        .collection_close(collection.id.clone())
        .unwrap_err();
    assert_eq!(refused.code, "ui.collection_has_drafts");
    bench.shell.doc_close(doc.id).unwrap();
    bench.shell.collection_close(collection.id.clone()).unwrap();
    assert!(bench.shell.collection_tree(collection.id).is_err());
    assert!(bench.restarted().startup.collections.is_empty());
}

#[test]
fn a_renamed_collection_renames_its_tab() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "");
    let file = bench.path("minimale/opencollection.yml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace(&doc.name, "Maximale")).unwrap();
    bench.shell.reread_all();
    assert_eq!(bench.wait_doc(&doc.id).name, "Maximale");
}

/// Un `git pull` : arbre, environnements et documents ouverts suivent, et seul ce qui a changé est annoncé.
#[test]
fn a_change_made_elsewhere_is_announced_once() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Accueil.yml");
    let other = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let file = bench.path("boutique/Accueil.yml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("name: ", "name: Nouvel ")).unwrap();
    let environment = bench.path("boutique/environments/Recette.yml");
    let text = fs::read_to_string(&environment).unwrap();
    fs::write(&environment, text.replace("#CE4F3B", "#CE4F3Z")).unwrap();
    bench.forget_events();

    bench.shell.reread_all();
    let now = bench.wait_doc(&doc.id);
    assert_eq!(now.state, DocState::Saved);
    assert!(now.name.starts_with("Nouvel "), "{}", now.name);
    assert_ne!((now.base, now.content), (doc.base, doc.content));
    bench.wait(|event| matches!(event, AppEvent::TreeChanged { .. }).then_some(()));
    let recette = bench.wait_collection(|_| true).environments.pop().unwrap();
    assert_eq!(
        recette.color, None,
        "une couleur du fichier n'est jamais posée sans contrôle"
    );
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    assert!(
        bench.events().is_empty(),
        "{:?}, et rien pour {:?}",
        bench.events(),
        other.id
    );
}

// ---- Copie ou déplacement

/// Ouvre la collection et lui donne un secret, donc une identité.
fn with_secret(bench: &Bench, name: &str) -> Collection {
    let collection = bench.open_fixture(name);
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "jeton", "sentinelle-1").unwrap();
    bench.shell.doc_close(doc.id).unwrap();
    collection
}

/// Le coffre donne-t-il ce secret à cette collection ? La copie au presse-papiers le dit : un secret connu en est exclu.
fn holds_the_secret(bench: &Bench) -> bool {
    bench
        .shell
        .clipboard_write("Bearer sentinelle-1".to_owned(), false)
        .unwrap();
    bench.desk.copied.lock().unwrap().last().unwrap().1
}

fn copied(collection: &Collection) -> bool {
    matches!(collection.state, CollectionState::Copied { .. })
}

#[test]
fn a_copy_has_no_secret_until_the_user_answers() {
    let bench = Bench::new();
    let original = with_secret(&bench, "minimale");
    bench.shell.collection_close(original.id.clone()).unwrap();
    copy(&bench.path("minimale"), &bench.path("copie"));

    let bench = bench.restarted();
    let copy = bench.open(&bench.path("copie"));
    let asked = bench.wait_collection(|heard| heard.id == copy.id && copied(heard));
    let CollectionState::Copied {
        original: cited,
        verified,
        ..
    } = asked.state
    else {
        panic!()
    };
    assert_eq!(
        (Path::new(&cited), verified),
        (&*fs::canonicalize(bench.path("minimale")).unwrap(), true)
    );
    assert!(!holds_the_secret(&bench));
    // Tout marche sauf les secrets.
    let doc = bench.doc(&copy, "Bonjour.yml");
    let refused = bench.shell.variable_save(
        doc.id,
        VariableTarget(None),
        "x".to_owned(),
        "y".to_owned(),
        true,
        None,
    );
    assert_eq!(refused.unwrap_err().code, "secrets.copy");

    let answered = bench
        .shell
        .collection_identify(copy.id.clone(), CopyAnswer::Share)
        .unwrap();
    assert_eq!(answered.state, CollectionState::Ready);
    assert!(holds_the_secret(&bench));
}

#[test]
fn answering_that_it_is_a_copy_gives_it_its_own_identity() {
    let bench = Bench::new();
    with_secret(&bench, "minimale");
    copy(&bench.path("minimale"), &bench.path("copie"));
    let copy = bench.open(&bench.path("copie"));
    bench.wait_collection(|heard| heard.id == copy.id && copied(heard));
    let answered = bench
        .shell
        .collection_identify(copy.id, CopyAnswer::Copy)
        .unwrap();
    assert_eq!(answered.state, CollectionState::Ready);
    let id = |name: &str| fs::read_to_string(bench.path(name).join("iamapi.json")).unwrap();
    assert_ne!(id("minimale"), id("copie"));
    assert_eq!(
        bench
            .shell
            .collection_identify(answered.id, CopyAnswer::Share)
            .unwrap_err()
            .code,
        "ui.internal"
    );
}

/// Renommé sur place : aucune question, et tout suit, brouillon compris.
#[test]
fn a_renamed_folder_keeps_its_secrets_choices_and_drafts() {
    let bench = Bench::new();
    let old = with_secret(&bench, "minimale");
    let doc = bench.doc(&old, "Bonjour.yml");
    let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/suit".into());
    let (from, to) = (bench.path("minimale"), bench.path("renommée"));
    let bench = bench.restarted_after(|| super::bench::rename(&from, &to));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));

    let new = bench.open(&bench.path("renommée"));
    let moved = bench.wait_doc(&doc.id);
    assert_eq!(
        (moved.collection.as_ref(), moved.state),
        (Some(&new.id), DocState::Draft)
    );
    // Le coffre répond sur un autre fil.
    bench.until(|| holds_the_secret(&bench));
    assert!(bench.save(&moved, revision).unwrap().state == DocState::Saved);
    let text = fs::read_to_string(bench.path("renommée/Bonjour.yml")).unwrap();
    assert!(text.contains("url: /suit"), "{text}");
    bench.shell.collection_close(old.id).unwrap();
}

/// Sans secret, le coffre ne connaît pas la collection. Sans enregistrement, elle n'a même pas d'identité.
#[test]
fn a_renamed_folder_keeps_its_choices_and_drafts_without_any_secret() {
    for is_saved in [false, true] {
        let bench = Bench::new();
        let old = bench.open_fixture("boutique");
        let doc = bench.doc(&old, "Accueil.yml");
        if is_saved {
            let (revision, _) = bench.edit(&doc, |value| value["docs"] = "neuf".into());
            bench.save(&doc, revision).unwrap();
        }
        assert_eq!(bench.path("boutique/iamapi.json").exists(), is_saved);
        let doc = bench.shell.doc_read(doc.id).unwrap();
        bench.edit(&doc, |value| value["http"]["url"] = "/suit".into());
        let production = old.environments[1].path.clone();
        let (id, protected) = (old.id.clone(), production.clone());
        bench
            .shell
            .environment_protect(id, protected, true)
            .unwrap();

        let (from, to) = (bench.path("boutique"), bench.path("renommée"));
        let bench = bench.restarted_after(|| super::bench::rename(&from, &to));
        bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
        let new = bench.open(&bench.path("renommée"));
        assert!(
            new.environments[1].protected,
            "l'environnement de production"
        );
        // Déjà là quand l'ouverture rend la main : rien ne s'ouvre en double.
        let moved = bench.doc(&new, "Accueil.yml");
        assert_eq!((moved.id, moved.state), (doc.id, DocState::Draft));
        let Content::Value { value } = &moved.content else {
            panic!()
        };
        assert_eq!(value["http"]["url"], "/suit");
        // L'ancienne n'a plus rien : la fermer ne perd rien.
        bench.shell.collection_close(old.id).unwrap();
        let bench = bench.restarted();
        assert_eq!(bench.startup.session.tabs[0].collection, Some(new.id));
    }
}

/// Renommé pendant que l'application tourne : les onglets déjà lus suivent aussi.
#[test]
fn a_folder_renamed_while_it_is_open_takes_its_tabs_along() {
    for has_secret in [false, true] {
        let bench = Bench::new();
        let old = match has_secret {
            true => with_secret(&bench, "minimale"),
            false => bench.open_fixture("minimale"),
        };
        let doc = bench.doc(&old, "Bonjour.yml");
        let (revision, _) = bench.edit(&doc, |value| value["http"]["url"] = "/suit".into());
        super::bench::rename(&bench.path("minimale"), &bench.path("renommée"));
        bench.forget_events();
        let new = bench.open(&bench.path("renommée"));
        let moved = bench.wait_doc(&doc.id);
        let expected = (Some(new.id), DocState::Draft, revision);
        assert_eq!((moved.collection, moved.state, moved.revision), expected);
        bench.save(&doc, revision).unwrap();
        let text = fs::read_to_string(bench.path("renommée/Bonjour.yml")).unwrap();
        assert!(text.contains("url: /suit"), "{text}");
    }
}

/// Le dossier d'une collection fermée, atteint par un second chemin : il n'a pas été renommé, elle garde ses choix.
#[cfg(unix)]
#[test]
fn a_second_path_to_a_folder_does_not_take_the_choices_of_the_first() {
    let bench = Bench::new();
    let first = bench.open_fixture("boutique");
    let chosen = Some(first.environments[1].path.clone());
    assert_ne!(first.environment, chosen);
    let select = &bench.shell;
    select
        .environment_select(first.id.clone(), chosen.clone())
        .unwrap();
    bench.shell.collection_close(first.id).unwrap();
    std::os::unix::fs::symlink(bench.path("boutique"), bench.path("lien")).unwrap();
    let second = bench.open(&bench.path("lien"));
    assert_eq!(second.environment, first.environment);
    bench.shell.collection_close(second.id).unwrap();
    assert_eq!(bench.open(&bench.path("boutique")).environment, chosen);
}

/// Deux clones : l'un est sur un disque débranché, l'autre a été déplacé. Le premier garde ses brouillons.
#[test]
fn an_unplugged_clone_does_not_lose_its_drafts_to_the_other() {
    let bench = Bench::new();
    let (first, second) = (bench.path("disque/minimale"), bench.path("autre/minimale"));
    copy(&fixture("minimale"), &first);
    let unplugged = bench.open(&first);
    let doc = bench.doc(&unplugged, "Bonjour.yml");
    bench.save_secret(&doc, "jeton", "sentinelle-1").unwrap();
    bench.edit(&doc, |value| value["http"]["url"] = "/débranché".into());
    copy(&first, &second);
    let clone = bench.open(&second);
    bench.wait_collection(|heard| heard.id == clone.id && copied(heard));
    let shared = bench.shell.collection_identify(clone.id, CopyAnswer::Share);
    assert_eq!(shared.unwrap().state, CollectionState::Ready);

    fs::create_dir(bench.path("ailleurs")).unwrap();
    let moves =
        ["disque", "autre"].map(|name| (bench.path(name), bench.path("ailleurs").join(name)));
    let bench = bench.restarted_after(|| {
        for (from, to) in moves {
            rename(&from, &to);
        }
    });
    let new = bench.open(&bench.path("ailleurs/autre/minimale"));
    let asked = bench.wait_collection(|heard| heard.id == new.id && copied(heard));
    let CollectionState::Copied { candidates, .. } = asked.state else {
        panic!()
    };
    let own = fs::canonicalize(&bench.dir.0)
        .unwrap()
        .join("autre")
        .join("minimale");
    let from = candidates.iter().position(|path| Path::new(path) == own);
    let from = from.unwrap_or_else(|| panic!("{candidates:?}")) as u16;
    bench
        .shell
        .collection_identify(new.id, CopyAnswer::Moved { from })
        .unwrap();
    let still = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!(
        (still.collection, still.state),
        (Some(unplugged.id), DocState::Draft)
    );
}

/// Une réponse que personne n'a demandée ne fait pas passer pour prête une collection pas encore lue.
#[test]
fn an_answer_without_a_question_changes_nothing() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let folder = bench.path("minimale");
    let bench =
        bench.restarted_after(|| super::bench::rename(&folder, &folder.with_file_name("parti")));
    bench.wait_collection(|heard| matches!(heard.state, CollectionState::Unreachable { .. }));
    let refused = bench
        .shell
        .collection_identify(collection.id.clone(), CopyAnswer::Share);
    assert!(refused.is_err());
    super::bench::rename(&folder.with_file_name("parti"), &folder);
    bench.shell.collection_retry(collection.id.clone()).unwrap();
    assert_eq!(bench.doc(&collection, "Bonjour.yml").state, DocState::Saved);
}

/// L'UUID sous lequel l'application range le mot de passe du proxy, écrit par la collection dans son propre fichier.
#[test]
fn a_collection_cannot_take_the_identity_of_the_application() {
    let bench = Bench::new();
    let settings = Settings::default();
    bench
        .shell
        .settings_save(settings, Some("sentinelle-proxy".to_owned()))
        .unwrap();
    copy(&fixture("minimale"), &bench.path("minimale"));
    let identity = r#"{"id": "69616d61-7069-4000-8000-000000000001"}"#;
    fs::write(bench.path("minimale/iamapi.json"), identity).unwrap();
    let collection = bench.open(&bench.path("minimale"));
    let space = bench.shell.space(&collection.id).unwrap();
    bench.shell.attach(&space);
    let state = space.describe(&space.lock()).state;
    assert_eq!(state, CollectionState::Ready, "aucune question");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "j", "sentinelle-j").unwrap();
    let own = ("collection".to_owned(), "j".to_owned());
    assert_eq!(
        bench.kept(&collection),
        [own],
        "ni question, ni secret de l'application"
    );
    let now = fs::read_to_string(bench.path("minimale/iamapi.json")).unwrap();
    assert!(!now.contains("69616d61-7069"), "{now}");
}

/// L'ancien dossier n'a pas pu être relu : l'utilisateur désigne celui qu'il a déplacé.
#[test]
fn a_moved_folder_is_followed_once_the_user_says_so() {
    let bench = Bench::new();
    let old = with_secret(&bench, "minimale");
    bench.shell.collection_close(old.id.clone()).unwrap();
    let away = bench.path("ailleurs/minimale");
    fs::create_dir(away.parent().unwrap()).unwrap();
    super::bench::rename(&bench.path("minimale"), &away);
    let new = bench.open(&away);
    let asked = bench.wait_collection(|heard| heard.id == new.id && copied(heard));
    let CollectionState::Copied {
        verified,
        candidates,
        ..
    } = asked.state
    else {
        panic!()
    };
    assert_eq!((verified, candidates.len()), (false, 1));
    assert!(!holds_the_secret(&bench));

    let outside = bench
        .shell
        .collection_identify(new.id.clone(), CopyAnswer::Moved { from: 7 });
    assert_eq!(outside.unwrap_err().code, "ui.internal");
    // La question est reposée : la bonne réponse passe encore.
    let answered = bench
        .shell
        .collection_identify(new.id, CopyAnswer::Moved { from: 0 })
        .unwrap();
    assert_eq!(answered.state, CollectionState::Ready);
    assert!(holds_the_secret(&bench));
}
