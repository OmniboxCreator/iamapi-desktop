//! Un dossier connu se reconnaît à ce qu'il est, pas à la place laissée vide.

use super::*;
use crate::files::wait_to_replace;

/// Sous Windows, l'ancien nom mène encore au dossier.
#[test]
fn a_folder_whose_name_only_changes_case_keeps_its_secrets() {
    let (bench, mut vault, original) = with_secret();
    let renamed = bench.dir.path().join("Origine");
    let known = fs::canonicalize(&original).unwrap();
    fs::rename(&original, &renamed).unwrap();
    let Attachment::Moved { from, .. } = attach(&mut vault, &renamed) else {
        panic!("déplacement non reconnu")
    };
    assert_eq!(from, known);
    assert!(matches!(attach(&mut vault, &renamed), Attachment::Known(_)));
}

#[test]
fn a_collection_renamed_alone_in_its_folder_raises_no_question() {
    let (_bench, mut vault, original) = with_secret_at("projets/api");
    let renamed = original.with_file_name("api-2");
    fs::rename(&original, &renamed).unwrap();
    assert!(matches!(
        attach(&mut vault, &renamed),
        Attachment::Moved { .. }
    ));
}

/// Ses premiers secrets lui viennent d'une autre, pas d'une saisie : son dossier est retenu de même.
#[test]
fn a_collection_that_received_its_first_secrets_can_be_renamed_too() {
    let other = Uuid::from_u128(2);
    for is_reclaimed in [false, true] {
        let (bench, mut vault, _) = with_secret();
        let source = owner(&mut vault, ID, &bench.dir.path().join("origine"));
        let here = bench.collection("projets/api");
        let target = owner(&mut vault, other, &here);
        match is_reclaimed {
            true => vault.reclaim(&source, &target).unwrap(),
            false => {
                let same = |scope: &str, name: &str| Some((scope.to_owned(), name.to_owned()));
                vault.transfer(&source, Some(&target), same).unwrap();
            }
        }
        let renamed = here.with_file_name("api-2");
        fs::rename(&here, &renamed).unwrap();
        let found = vault.attach(other, &renamed, |_| Ok(true)).unwrap();
        let Attachment::Moved { owner, .. } = found else {
            panic!("reprise : {is_reclaimed}, {found:?}")
        };
        assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    }
}

/// Collection ouverte à deux endroits. Le premier porte maintenant un autre UUID : il existe encore, donc sa relecture sert
/// de point de rencontre. Le second a changé de nom.
fn renamed_next_to_another() -> (Bench, Vault, PathBuf) {
    let (bench, vault, first, second) = shared();
    fs::write(first.join(MARKER), Uuid::from_u128(9).to_string()).unwrap();
    let next = bench.dir.path().join("ailleurs");
    fs::rename(second, &next).unwrap();
    (bench, vault, next)
}

/// L'application et la CLI ouvrent ensemble la collection déplacée.
#[test]
fn two_processes_can_record_the_same_move() {
    let (bench, mut vault, next) = renamed_next_to_another();

    let other_first = |path: &Path| {
        let other = attach(&mut bench.open(), &next);
        assert!(matches!(other, Attachment::Moved { .. }));
        still_there(path)
    };
    let Attachment::Moved { owner, .. } = vault.attach(ID, &next, other_first).unwrap() else {
        panic!("déplacement non reconnu")
    };
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
}

#[test]
fn a_move_recorded_elsewhere_meanwhile_is_not_overwritten() {
    let (bench, mut vault, here) = renamed_next_to_another();
    let elsewhere = bench.dir.path().join("là");

    let refused = vault.attach(ID, &here, |path| {
        fs::rename(&here, &elsewhere).unwrap();
        let other = attach(&mut bench.open(), &elsewhere);
        assert!(matches!(other, Attachment::Moved { .. }));
        still_there(path)
    });

    assert_eq!(code(refused), Code::SecretsCopy);
    assert!(matches!(
        attach(&mut vault, &elsewhere),
        Attachment::Known(_)
    ));
}

/// L'UUID est public, il se valide dans Git. À côté d'une collection effacée ou rangée ailleurs, un dossier qui en porte
/// l'exemplaire n'est pas elle sous un autre nom.
#[test]
fn a_neighbour_that_only_carries_the_identity_raises_the_question() {
    for is_deleted in [true, false] {
        let (bench, mut vault, original) = with_secret();
        let known = fs::canonicalize(&original).unwrap();
        wait_to_replace(&original);
        match is_deleted {
            true => fs::remove_dir_all(&original).unwrap(),
            false => fs::rename(&original, bench.collection("archives").join("api")).unwrap(),
        }
        let hostile = copied(&bench, "outil-gratuit");
        let before = bench.bytes();

        let peeked = vault.peek(ID, &hostile, still_there).unwrap();
        assert!(matches!(peeked, Attachment::Copy(_)), "{peeked:?}");
        let pending = asked(&mut vault, &hostile);

        assert_eq!((pending.verified, &pending.original), (false, &known));
        assert_eq!(bench.bytes(), before, "emplacement d'origine oublié");
    }
}

/// Un disque qui ne date pas ses dossiers n'en laisse reconnaître aucun : deux inconnus ne sont pas pour autant le même.
#[test]
fn a_neighbour_on_a_disk_without_creation_dates_raises_the_question() {
    let (bench, vault, original) = with_secret();
    let mut content = vault.read().unwrap().unwrap();
    let mut owned = content.owners.remove(&ID).unwrap();
    owned.folders.clear();
    let mut owner = owner_at(ID, &copied(&bench, "outil-gratuit")).unwrap();
    owner.folder = None;
    fs::remove_dir_all(&original).unwrap();

    let (attached, moved) = vault.recognize_elsewhere(owner, owned, still_there);

    assert!(matches!(attached, Attachment::Copy(_)), "{attached:?}");
    assert!(moved.is_none());
}

/// Le même dossier, rangé ailleurs : la question est posée, et l'utilisateur répond qu'il l'a déplacé.
#[test]
fn a_folder_moved_elsewhere_raises_the_question() {
    let (bench, mut vault, original) = with_secret();
    let moved = bench.collection("archives").join("origine");
    fs::rename(&original, &moved).unwrap();

    let pending = asked(&mut vault, &moved);

    assert!(!pending.verified);
    let owner = vault.relocate(pending).unwrap();
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
}

/// Récupéré une seconde fois au même endroit, le dépôt est un autre dossier : c'est lui dont il faut suivre le nom. De même
/// pour un coffre écrit avant que les dossiers n'y soient reconnus.
#[test]
fn a_known_place_follows_the_folder_that_is_there_now() {
    for is_old_vault in [false, true] {
        let (bench, mut vault, original) = with_secret();
        if is_old_vault {
            let forget = |content: &mut Content| {
                content.owners.get_mut(&ID).unwrap().folders.clear();
                Ok(true)
            };
            vault.update(forget).unwrap();
        } else {
            wait_to_replace(&original);
            fs::remove_dir_all(&original).unwrap();
            copied(&bench, "origine");
        }
        assert!(matches!(
            attach(&mut vault, &original),
            Attachment::Known(_)
        ));
        let before = bench.bytes();
        assert!(matches!(
            attach(&mut vault, &original),
            Attachment::Known(_)
        ));
        assert_eq!(bench.bytes(), before, "rien à retenir de plus");

        let renamed = bench.dir.path().join("renommée");
        fs::rename(&original, &renamed).unwrap();
        assert!(matches!(
            attach(&mut vault, &renamed),
            Attachment::Moved { .. }
        ));
    }
}

/// Ne rien pouvoir retenir ne coupe pas de ses secrets une collection déjà connue.
#[test]
fn a_known_folder_keeps_its_access_while_the_vault_is_busy() {
    let (bench, mut vault, original) = with_secret();
    wait_to_replace(&original);
    fs::remove_dir_all(&original).unwrap();
    copied(&bench, "origine");
    let other = bench.open();
    let _busy = other.lock().unwrap();
    vault.wait = Duration::ZERO;

    let Attachment::Known(owner) = attach(&mut vault, &original) else {
        panic!("dossier oublié")
    };

    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
}

/// Le coffre attendrait, et avec lui toutes les autres collections (D-PERF-05). Aucun disque d'essai ne sait se taire : la
/// réponse qui tarde est la nôtre.
#[test]
fn a_known_folder_that_does_not_answer_is_not_waited_for() {
    let (bench, mut vault, _, silent) = shared();
    let silent = fs::canonicalize(silent).unwrap();
    vault.look = |old, here| {
        if old.ends_with("second") {
            thread::sleep(Duration::from_secs(60));
        }
        look(old, here)
    };
    let copy = copied(&bench, "copie");
    let start = Instant::now();

    let asked = vault.attach(ID, &copy, |old| {
        assert!(!old.ends_with("second"), "relu une seconde fois");
        still_there(old)
    });

    assert!(start.elapsed() < Duration::from_secs(30));
    let Attachment::Copy(pending) = asked.unwrap() else {
        panic!("accès accordé sans question")
    };
    assert_eq!(
        (pending.verified, pending.unverified()),
        (false, &[silent][..])
    );
}

/// À la main : `IAMAPI_TEST_UNREACHABLE` désigne un partage dont le serveur ne répond pas.
#[test]
#[ignore = "demande un partage injoignable"]
fn a_known_share_that_is_unreachable_is_given_up() {
    let share = std::env::var("IAMAPI_TEST_UNREACHABLE").unwrap();
    let (bench, mut vault, _) = with_secret();
    let known_there = |content: &mut Content| {
        content.owners.get_mut(&ID).unwrap().paths = vec![share];
        Ok(true)
    };
    vault.update(known_there).unwrap();
    let copy = copied(&bench, "copie");
    let start = Instant::now();
    assert!(!asked(&mut vault, &copy).verified);
    println!("attach : {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(2));
}
