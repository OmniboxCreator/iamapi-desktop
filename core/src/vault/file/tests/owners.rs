//! Une collection déplacée garde ses secrets ; une copie ne les obtient qu'après accord (D-SEC-05).

use super::*;

mod recognized;

const MARKER: &str = "collection.txt";

/// Coffre avec un secret, enregistré pour une collection marquée de son UUID.
fn with_secret() -> (Bench, Vault, PathBuf) {
    with_secret_at("origine")
}

fn with_secret_at(name: &str) -> (Bench, Vault, PathBuf) {
    let bench = Bench::new();
    let path = copied(&bench, name);
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &path);
    vault
        .set(&owner, "dev", "jeton", Secret::new("s3cr3t"))
        .unwrap();
    (bench, vault, path)
}

/// Ce que fera l'appelant : relire l'UUID du dossier.
fn still_there(path: &Path) -> io::Result<bool> {
    Ok(fs::read_to_string(path.join(MARKER))? == ID.to_string())
}

fn attach(vault: &mut Vault, path: &Path) -> Attachment {
    vault.attach(ID, path, still_there).unwrap()
}

/// Question que pose l'ouverture de `path`.
fn asked(vault: &mut Vault, path: &Path) -> Copied {
    match attach(vault, path) {
        Attachment::Copy(pending) => pending,
        other => panic!("accès accordé sans question : {other:?}"),
    }
}

#[test]
fn a_moved_then_renamed_collection_keeps_its_secrets() {
    let (bench, mut vault, first) = with_secret();
    let mut previous = first;
    for next in ["ailleurs", "renommée"] {
        let next = bench.dir.path().join(next);
        let known = fs::canonicalize(&previous).unwrap();
        fs::rename(&previous, &next).unwrap();

        let Attachment::Moved { owner, from } = attach(&mut vault, &next) else {
            panic!("déplacement non reconnu")
        };
        assert_eq!(
            from, known,
            "l'appelant retrouve ses données par l'ancien chemin"
        );
        assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
        assert!(matches!(
            attach(&mut bench.open(), &next),
            Attachment::Known(_)
        ));
        previous = next;
    }
}

#[test]
fn a_copy_gets_no_secret_until_the_user_agrees() {
    let (bench, mut vault, original) = with_secret();
    let copy = bench.collection("copie");
    fs::copy(original.join(MARKER), copy.join(MARKER)).unwrap();

    let Attachment::Copy(pending) = attach(&mut vault, &copy) else {
        panic!("copie non reconnue")
    };
    assert_eq!(pending.original, fs::canonicalize(&original).unwrap());
    assert!(pending.verified);
    assert!(
        matches!(attach(&mut vault, &copy), Attachment::Copy(_)),
        "la question reste posée tant que rien n'est tranché"
    );

    let owner = vault.share(pending).unwrap();

    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    let mut reopened = bench.open();
    for path in [&copy, &original] {
        assert!(matches!(attach(&mut reopened, path), Attachment::Known(_)));
    }
}

/// Deux dossiers de même UUID ouverts avant tout enregistrement : tous deux « nouveaux ». Le premier
/// qui enregistre est le propriétaire, l'autre redevient une copie.
#[test]
fn a_copy_opened_before_the_first_secret_is_caught_later() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let first = owner(&mut vault, ID, &bench.collection("a"));
    let second = owner(&mut vault, ID, &bench.collection("b"));

    vault.set(&first, "dev", "jeton", Secret::new("1")).unwrap();

    assert_eq!(code(vault.get(&second, "dev", "jeton")), Code::SecretsCopy);
    assert_eq!(code(vault.names(&second)), Code::SecretsCopy);
    assert_eq!(code(vault.all(&second)), Code::SecretsCopy);
    assert_eq!(
        code(vault.delete(&second, "dev", "jeton")),
        Code::SecretsCopy
    );
    let set = vault.set(&second, "dev", "jeton", Secret::new("2"));
    assert_eq!(code(set), Code::SecretsCopy);
    assert_eq!(exposed(&vault, &first, "jeton").as_deref(), Some("1"));
}

#[test]
fn an_unknown_collection_is_new_and_nothing_is_written_for_it() {
    let (bench, mut vault, _) = with_secret();
    let before = bench.bytes();
    let path = bench.collection("autre");
    let attached = vault
        .attach(Uuid::from_u128(9), &path, |_| Ok(true))
        .unwrap();
    assert!(matches!(attached, Attachment::New(_)));
    assert_eq!(bench.bytes(), before);
}

/// Un `git pull` apporte l'UUID d'un collègue : les secrets sont encore là, sous l'ancien.
#[test]
fn a_folder_whose_identity_changed_leads_to_its_former_secrets() {
    let (bench, mut vault, path) = with_secret();
    // Autres UUID passés par ce dossier et par un voisin, sans plus rien à reprendre.
    let neighbour = bench.collection("voisin");
    for (id, path) in [(7, &neighbour), (8, &path)] {
        let attached = vault.attach(Uuid::from_u128(id), path, |_| Ok(true));
        let (Attachment::New(empty) | Attachment::Renewed { owner: empty, .. }) = attached.unwrap()
        else {
            panic!("UUID déjà connu")
        };
        vault.set(&empty, "dev", "a", Secret::new("1")).unwrap();
        vault.delete(&empty, "dev", "a").unwrap();
    }
    let before = bench.bytes();
    let id = Uuid::from_u128(9);
    let attached = vault.attach(id, &neighbour, |_| Ok(true)).unwrap();
    assert!(matches!(attached, Attachment::New(_)), "{attached:?}");

    let Attachment::Renewed { owner, former } = vault.attach(id, &path, |_| Ok(true)).unwrap()
    else {
        panic!("ancien UUID non signalé")
    };

    assert_eq!(bench.bytes(), before);
    assert_eq!(exposed(&vault, &owner, "jeton"), None);
    assert_eq!(exposed(&vault, &former, "jeton").as_deref(), Some("s3cr3t"));
    vault
        .set(&owner, "dev", "jeton", Secret::new("s3cr3t"))
        .unwrap();
    let again = vault.attach(id, &path, |_| Ok(true)).unwrap();
    assert!(matches!(again, Attachment::Known(_)), "{again:?}");
}

/// La commande lit les secrets d'une collection renommée, et laisse l'application retenir son nouveau nom.
#[test]
fn peeking_never_writes() {
    let (bench, vault, path) = with_secret();
    let next = bench.dir.path().join("renommée");
    fs::rename(&path, &next).unwrap();
    let before = bench.bytes();
    let peek = |path: &Path| vault.peek(ID, path, still_there).unwrap();

    let Attachment::Moved { owner, .. } = peek(&next) else {
        panic!("déplacement non reconnu")
    };
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    fs::remove_file(bench.dir.path().join("données/coffre.bin.lock")).unwrap();
    assert!(matches!(peek(&next), Attachment::Moved { .. }));

    assert_eq!(bench.bytes(), before);
    assert!(!bench.dir.path().join("données/coffre.bin.lock").exists());
    // Une copie reste une copie.
    let copy = copied(&bench, "ailleurs");
    fs::rename(&next, &path).unwrap();
    assert!(matches!(peek(&copy), Attachment::Copy(_)));
}

#[cfg(unix)]
#[test]
fn a_folder_reached_through_a_link_is_the_same_folder() {
    let (bench, mut vault, original) = with_secret();
    let link = bench.dir.path().join("lien");
    std::os::unix::fs::symlink(&original, &link).unwrap();
    assert!(matches!(attach(&mut vault, &link), Attachment::Known(_)));
}

/// Autre disque, avec un lien laissé à l'ancienne place : un seul dossier, donc aucune copie. Le lien
/// n'est pas retenu : une copie peut prendre sa place.
#[cfg(unix)]
#[test]
fn a_moved_folder_still_reached_by_its_old_path_is_not_a_copy() {
    for opened in ["origine", "gros-disque"] {
        let (bench, mut vault, original) = with_secret();
        let real = bench.dir.path().join("gros-disque");
        fs::rename(&original, &real).unwrap();
        std::os::unix::fs::symlink(&real, &original).unwrap();

        let Attachment::Moved { owner, .. } = attach(&mut vault, &bench.dir.path().join(opened))
        else {
            panic!("déplacement pris pour une copie")
        };
        assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));

        fs::remove_file(&original).unwrap();
        let _ = asked(&mut vault, &copied(&bench, "origine"));
    }
}

/// Collection ouverte à deux endroits, avec l'accord de l'utilisateur.
fn shared() -> (Bench, Vault, PathBuf, PathBuf) {
    let (bench, mut vault, first) = with_secret();
    let second = copied(&bench, "second");
    let Attachment::Copy(pending) = attach(&mut vault, &second) else {
        panic!("copie non reconnue")
    };
    let _ = vault.share(pending).unwrap();
    (bench, vault, first, second)
}

/// Dossier `name` qui porte l'UUID de la collection.
fn copied(bench: &Bench, name: &str) -> PathBuf {
    let path = bench.collection(name);
    fs::write(path.join(MARKER), ID.to_string()).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn moving_one_shared_folder_does_not_forget_the_other() {
    let (bench, mut vault, first, second) = shared();
    let real = bench.dir.path().join("gros-disque");
    fs::rename(&second, &real).unwrap();
    std::os::unix::fs::symlink(&real, &second).unwrap();

    assert!(matches!(
        attach(&mut vault, &real),
        Attachment::Moved { .. }
    ));
    assert!(matches!(attach(&mut vault, &first), Attachment::Known(_)));
}

/// Un dossier posé plus tard à la place disparue est une copie comme une autre.
#[cfg(unix)]
#[test]
fn a_move_seen_through_a_link_forgets_the_places_found_abandoned() {
    let (bench, mut vault, first, second) = shared();
    fs::remove_dir_all(first).unwrap();
    let real = bench.dir.path().join("gros-disque");
    fs::rename(&second, &real).unwrap();
    std::os::unix::fs::symlink(&real, &second).unwrap();

    assert!(matches!(
        attach(&mut vault, &real),
        Attachment::Moved { .. }
    ));

    let _ = asked(&mut vault, &copied(&bench, "origine"));
}

/// Collection déplacée sur un disque débranché depuis, avec un lien laissé à l'ancienne place.
#[cfg(unix)]
#[test]
fn a_dead_link_left_at_the_old_place_raises_the_question() {
    let (bench, mut vault, original) = with_secret_at("projets/api");
    let known = fs::canonicalize(&original).unwrap();
    let disk = bench.collection("disque");
    fs::rename(&original, disk.join("api")).unwrap();
    std::os::unix::fs::symlink(disk.join("api"), &original).unwrap();
    fs::rename(&disk, bench.dir.path().join("débranché")).unwrap();

    let pending = asked(&mut vault, &copied(&bench, "copie"));

    assert_eq!(pending.original, known);
    assert!(!pending.verified);
}

#[test]
fn a_copy_is_caught_even_if_only_the_last_known_folder_remains() {
    let (bench, mut vault, first, second) = shared();
    fs::remove_dir_all(first).unwrap();

    let Attachment::Copy(pending) = attach(&mut vault, &copied(&bench, "troisième")) else {
        panic!("copie non reconnue")
    };
    assert_eq!(pending.original, fs::canonicalize(second).unwrap());
}

#[test]
fn a_folder_left_by_a_move_is_no_longer_trusted() {
    let (bench, mut vault, original) = with_secret();
    let next = bench.dir.path().join("ailleurs");
    fs::rename(&original, &next).unwrap();
    assert!(matches!(
        attach(&mut vault, &next),
        Attachment::Moved { .. }
    ));

    let copy = copied(&bench, "origine");
    assert!(matches!(attach(&mut vault, &copy), Attachment::Copy(_)));
}

/// Dépôt Git passé sur une branche qui n'a pas encore le fichier de l'UUID : le dossier n'a pas bougé.
#[test]
fn a_folder_that_only_lost_its_marker_raises_the_question() {
    let (bench, mut vault, original) = with_secret();
    let (marker, away) = (original.join(MARKER), original.join("opencollection.yml"));
    fs::rename(&marker, &away).unwrap();

    let pending = asked(&mut vault, &copied(&bench, "clone"));
    assert!(!pending.verified);

    fs::rename(&away, &marker).unwrap();
    assert!(matches!(
        attach(&mut vault, &original),
        Attachment::Known(_)
    ));
}

/// Un seul dossier peut avoir deux chemins réels sous Linux : montage lié, disque insensible à la casse.
/// `/proc` en offre un exemple sans droits particuliers. L'application et la commande qui l'ouvrent chacune
/// par le sien gardent toutes deux leur accès.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_with_two_real_paths_is_known_by_both() {
    // Résolus ici : `thread-self` est celui qui le lit, et le coffre regarde les dossiers depuis d'autres fils.
    let [first, second] = &["/proc/self/net/stat", "/proc/thread-self/net/stat"]
        .map(|path| fs::canonicalize(path).unwrap());
    assert_ne!(first, second, "exemple mal construit");
    let bench = Bench::new();
    let mut vault = bench.open();
    let access = owner(&mut vault, ID, first);
    vault
        .set(&access, "dev", "jeton", Secret::new("s3cr3t"))
        .unwrap();

    let Attachment::Moved { owner, .. } = vault.attach(ID, second, |_| Ok(true)).unwrap() else {
        panic!("un seul dossier pris pour une copie")
    };

    for (owner, value) in [(&access, "un"), (&owner, "deux")] {
        vault
            .set(owner, "dev", "jeton", Secret::new(value))
            .unwrap();
        assert_eq!(exposed(&vault, owner, "jeton").as_deref(), Some(value));
    }
    for path in [first, second] {
        let reopened = bench.open().attach(ID, path, |_| Ok(true)).unwrap();
        assert!(matches!(reopened, Attachment::Known(_)), "{path:?}");
    }
}

/// Les racines de deux disques portent souvent le même numéro, comme `/proc` et `/sys`.
#[cfg(target_os = "linux")]
#[test]
fn two_folders_with_the_same_number_on_two_disks_are_a_copy() {
    use std::os::unix::fs::MetadataExt;
    let [first, second] = ["/proc", "/sys"].map(Path::new);
    let number = |path| fs::metadata(path).unwrap().ino();
    assert_eq!(number(first), number(second), "exemple mal construit");
    let bench = Bench::new();
    let mut vault = bench.open();
    let access = owner(&mut vault, ID, first);
    vault
        .set(&access, "dev", "jeton", Secret::new("s3cr3t"))
        .unwrap();

    let attached = vault.attach(ID, second, |_| Ok(true)).unwrap();

    assert!(matches!(attached, Attachment::Copy(_)), "{attached:?}");
}

/// Deux dossiers aux noms différents s'afficheraient pareil : aucun n'est accepté, et l'erreur dit pourquoi.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_name_that_is_not_unicode_has_its_own_error() {
    use std::os::unix::ffi::OsStrExt;
    let (bench, mut vault, original) = with_secret();
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9");
    let renamed = bench.dir.path().join(name);
    fs::rename(original, &renamed).unwrap();
    let refused = vault.attach(ID, &renamed, still_there);
    assert_eq!(code(refused), Code::SecretsFolderName);
}

/// Un disque débranché emporte aussi le dossier parent : rien ne prouve un déplacement.
#[test]
fn a_folder_that_vanished_with_its_parent_raises_the_question() {
    let (bench, mut vault, _) = with_secret();
    let disk = bench.collection("disque");
    fs::create_dir(disk.join("api")).unwrap();
    let id = Uuid::from_u128(7);
    let access = owner(&mut vault, id, &disk.join("api"));
    vault.set(&access, "dev", "a", Secret::new("1")).unwrap();
    let before = bench.bytes();

    fs::rename(&disk, bench.dir.path().join("débranché")).unwrap();
    let copy = bench.collection("copie");

    let Attachment::Copy(pending) = vault.attach(id, &copy, still_there).unwrap() else {
        panic!("accès accordé sans question")
    };
    assert!(!pending.verified);
    assert_eq!(bench.bytes(), before, "emplacement d'origine oublié");
}

#[test]
fn an_original_that_cannot_be_read_raises_the_question() {
    let (bench, mut vault, original) = with_secret();
    let copy = copied(&bench, "copie");
    let before = bench.bytes();

    let denied = |_: &Path| Err(io::ErrorKind::PermissionDenied.into());
    let Attachment::Copy(pending) = vault.attach(ID, &copy, denied).unwrap() else {
        panic!("accès accordé sans question")
    };

    assert_eq!(pending.original, fs::canonicalize(&original).unwrap());
    assert!(!pending.verified);
    assert_eq!(bench.bytes(), before);
}

/// Le dossier d'origine existe, mais ses droits ne laissent rien lire.
#[cfg(unix)]
#[test]
fn a_forbidden_original_raises_the_question() {
    use std::os::unix::fs::PermissionsExt;
    let (bench, mut vault, original) = with_secret();
    let copy = copied(&bench, "copie");
    let mode = |mode| fs::set_permissions(&original, fs::Permissions::from_mode(mode)).unwrap();

    mode(0o000);
    let attached = attach(&mut vault, &copy);
    mode(0o755);

    assert!(matches!(attached, Attachment::Copy(_)), "{attached:?}");
}

/// Des droits retirés au dossier parent, qui se laisse ou non lister : l'original n'est pas absent.
#[cfg(unix)]
#[test]
fn an_original_in_a_forbidden_folder_raises_the_question() {
    use std::os::unix::fs::PermissionsExt;
    for forbidden in [0o000, 0o400] {
        let (bench, mut vault, original) = with_secret_at("disque/api");
        let copy = copied(&bench, "copie");
        let disk = original.parent().unwrap();
        let mode = |mode| fs::set_permissions(disk, fs::Permissions::from_mode(mode)).unwrap();

        mode(forbidden);
        let attached = attach(&mut vault, &copy);
        mode(0o755);

        let Attachment::Copy(pending) = attached else {
            panic!("accès accordé sans question : {forbidden:o}")
        };
        assert!(!pending.verified);
    }
}

/// L'original est introuvable, mais son dossier parent ne se laisse pas lister.
#[cfg(unix)]
#[test]
fn an_original_missing_from_an_unlistable_folder_raises_the_question() {
    use std::os::unix::fs::PermissionsExt;
    let (bench, mut vault, original) = with_secret_at("disque/api");
    let copy = copied(&bench, "copie");
    let disk = original.parent().unwrap();
    fs::rename(&original, disk.join("autre")).unwrap();
    let mode = |mode| fs::set_permissions(disk, fs::Permissions::from_mode(mode)).unwrap();

    mode(0o300);
    let attached = attach(&mut vault, &copy);
    mode(0o755);

    assert!(matches!(attached, Attachment::Copy(_)), "{attached:?}");
}

/// Un disque démonté laisse un point de montage vide. La collection était dans ce disque, ou c'était le
/// disque entier.
#[test]
fn an_empty_mount_point_raises_the_question() {
    for place in ["disque/api", "disque"] {
        let (bench, mut vault, _) = with_secret_at(place);
        let disk = bench.dir.path().join("disque");
        fs::remove_dir_all(&disk).unwrap();
        fs::create_dir(&disk).unwrap();
        let before = bench.bytes();

        let pending = asked(&mut vault, &copied(&bench, "copie"));

        assert!(!pending.verified, "{place}");
        assert_eq!(bench.bytes(), before, "emplacement d'origine oublié");
    }
}

/// Dépôt dont la branche courante n'a pas la collection, ouverte depuis un autre arbre de travail.
#[test]
fn a_collection_that_vanished_elsewhere_raises_the_question() {
    for is_moved in [false, true] {
        let (bench, mut vault, original) = with_secret_at("depot/api");
        fs::write(bench.dir.path().join("depot/LISEZMOI"), "").unwrap();
        let aside = bench.dir.path().join("de-cote");
        fs::rename(&original, &aside).unwrap();
        let other = copied(&bench, "arbre/api");

        let pending = asked(&mut vault, &other);
        assert!(!pending.verified);
        assert_eq!(pending.unverified().len(), 1);
        assert!(pending.original.ends_with("depot/api"));
        let answered = match is_moved {
            true => vault.relocate(pending),
            false => vault.share(pending),
        };
        assert_eq!(
            exposed(&vault, &answered.unwrap(), "jeton").as_deref(),
            Some("s3cr3t")
        );

        // Retour sur la branche qui a la collection.
        fs::rename(&aside, &original).unwrap();
        let back = attach(&mut vault, &original);
        assert_eq!(matches!(back, Attachment::Known(_)), !is_moved, "{back:?}");
    }
}

#[test]
fn a_missing_folder_is_an_error() {
    let (bench, mut vault, _) = with_secret();
    let absent = bench.dir.path().join("absent");
    let refused = vault.attach(ID, &absent, still_there);
    assert_eq!(code(refused), Code::SecretsFile);
}

/// Renommer le dossier parent ne laisse aucune preuve du déplacement : l'utilisateur le confirme.
#[test]
fn a_collection_declared_moved_leaves_its_old_place() {
    let (bench, mut vault, mut previous) = with_secret_at("projets/api");
    for parent in ["travaux", "archives"] {
        let known = fs::canonicalize(&previous).unwrap();
        let next = parent_renamed(&bench, &previous, parent);

        let pending = asked(&mut vault, &next);
        assert_eq!(pending.original, known);
        assert!(!pending.verified);
        let owner = vault.relocate(pending).unwrap();

        assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
        let reopened = attach(&mut bench.open(), &next);
        assert!(matches!(reopened, Attachment::Known(_)));
        previous = next;
    }
    for old in ["projets/api", "travaux/api"] {
        assert!(asked(&mut vault, &copied(&bench, old)).verified);
    }
}

/// L'autre dossier accepté n'a pas bougé : le citer ne laisserait que [`Vault::share`], et la liste des
/// emplacements grandirait à chaque renommage.
#[test]
fn the_question_names_the_folder_that_may_have_moved() {
    let (bench, mut vault, mut previous) = with_secret_at("projets/api");
    let clone = copied(&bench, "clone/api");
    let pending = asked(&mut vault, &clone);
    let _ = vault.share(pending).unwrap();

    for parent in ["travaux", "archives"] {
        let known = fs::canonicalize(&previous).unwrap();
        let next = parent_renamed(&bench, &previous, parent);
        let pending = asked(&mut vault, &next);
        assert_eq!(pending.original, known);
        assert!(!pending.verified);
        let _ = vault.relocate(pending).unwrap();
        previous = next;
    }

    for place in [&clone, &previous] {
        assert!(matches!(attach(&mut vault, place), Attachment::Known(_)));
    }
    for old in ["projets/api", "travaux/api"] {
        let _ = asked(&mut vault, &copied(&bench, old));
    }
}

/// Plusieurs dossiers acceptés ont bougé ensemble : la question cite l'ancienne place de celui qu'on ouvre.
#[test]
fn folders_moved_together_are_each_matched_to_their_old_place() {
    for opened in ["client/api", "autre/api"] {
        let (bench, mut vault, _) = with_secret_at("projets/client/api");
        let second = copied(&bench, "projets/autre/api");
        let pending = asked(&mut vault, &second);
        let _ = vault.share(pending).unwrap();
        let root = fs::canonicalize(bench.dir.path()).unwrap();
        fs::rename(root.join("projets"), root.join("travaux")).unwrap();

        let pending = asked(&mut vault, &root.join("travaux").join(opened));

        assert_eq!(pending.original, root.join("projets").join(opened));
    }
}

/// Deux clones de même nom, introuvables tous les deux : rien ne dit lequel a été déplacé, l'utilisateur
/// choisit.
#[test]
fn the_user_can_tell_which_unreachable_folder_was_moved() {
    for moved in ["projets", "essai"] {
        let (bench, mut vault, _) = with_secret_at("projets/api");
        let pending = asked(&mut vault, &copied(&bench, "essai/api"));
        let _ = vault.share(pending).unwrap();
        let root = fs::canonicalize(bench.dir.path()).unwrap();
        let other = if moved == "essai" { "projets" } else { "essai" };
        fs::rename(root.join(other), root.join("débranché")).unwrap();
        fs::rename(root.join(moved), root.join("travaux")).unwrap();

        let mut pending = asked(&mut vault, &root.join("travaux/api"));
        assert!(pending.unverified().contains(&pending.original));
        let mut places = pending.unverified().to_vec();
        places.sort();
        assert_eq!(places, ["essai/api", "projets/api"].map(|p| root.join(p)));
        pending.original = root.join(moved).join("api");
        let _ = vault.relocate(pending).unwrap();

        let _ = asked(&mut vault, &copied(&bench, &format!("{moved}/api")));
        let kept = copied(&bench, &format!("{other}/api"));
        assert!(matches!(attach(&mut vault, &kept), Attachment::Known(_)));
    }
}

/// Un dossier relu, ou inconnu du coffre, n'a pas pu être déplacé ici.
#[test]
fn only_an_unreachable_folder_can_be_declared_moved() {
    for chosen in ["clone/api", "inconnu"] {
        let (bench, mut vault, original) = with_secret_at("projets/api");
        let pending = asked(&mut vault, &copied(&bench, "clone/api"));
        let _ = vault.share(pending).unwrap();
        let next = parent_renamed(&bench, &original, "travaux");
        let before = bench.bytes();

        let mut pending = asked(&mut vault, &next);
        assert_eq!(pending.unverified().len(), 1);
        pending.original = fs::canonicalize(bench.dir.path()).unwrap().join(chosen);

        assert_eq!(code(vault.relocate(pending)), Code::SecretsCopy, "{chosen}");
        assert_eq!(bench.bytes(), before);
    }
}

/// Nouvel emplacement de `collection` une fois son dossier parent renommé.
fn parent_renamed(bench: &Bench, collection: &Path, name: &str) -> PathBuf {
    let parent = bench.dir.path().join(name);
    fs::rename(collection.parent().unwrap(), &parent).unwrap();
    parent.join(collection.file_name().unwrap())
}

#[test]
fn a_copy_whose_original_is_still_there_cannot_be_declared_moved() {
    let (bench, mut vault, _) = with_secret();
    let pending = asked(&mut vault, &copied(&bench, "copie"));
    let before = bench.bytes();

    assert_eq!(code(vault.relocate(pending)), Code::SecretsCopy);

    assert_eq!(bench.bytes(), before);
}

/// La seconde réponse n'ajoute pas l'emplacement une seconde fois, et ne réécrit rien.
#[test]
fn two_processes_can_share_the_same_copy() {
    let (bench, mut vault, _) = with_secret();
    let copy = copied(&bench, "copie");
    let mut other = bench.open();
    let (here, there) = (asked(&mut vault, &copy), asked(&mut other, &copy));
    let _ = other.share(there).unwrap();
    let before = bench.bytes();

    let owner = vault.share(here).unwrap();

    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    assert_eq!(bench.bytes(), before);
}

/// L'application et la CLI posent la même question, et reçoivent la même réponse.
#[test]
fn two_processes_can_be_told_of_the_same_move() {
    let (bench, mut vault, original) = with_secret_at("projets/api");
    let next = parent_renamed(&bench, &original, "travaux");
    let mut other = bench.open();
    let (here, there) = (asked(&mut vault, &next), asked(&mut other, &next));
    let _ = other.relocate(there).unwrap();
    let before = bench.bytes();

    let owner = vault.relocate(here).unwrap();

    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    assert_eq!(bench.bytes(), before);
}

/// Un autre processus a retenu une copie entre la question et la réponse, celle-ci ou une autre.
#[test]
fn a_move_is_refused_if_the_known_places_changed_meanwhile() {
    for place in ["travaux/api", "ailleurs"] {
        let (bench, mut vault, original) = with_secret_at("projets/api");
        let next = parent_renamed(&bench, &original, "travaux");
        let pending = asked(&mut vault, &next);
        let mut other = bench.open();
        let elsewhere = asked(&mut other, &copied(&bench, place));
        let _ = other.share(elsewhere).unwrap();
        let before = bench.bytes();

        assert_eq!(code(vault.relocate(pending)), Code::SecretsCopy, "{place}");

        assert_eq!(bench.bytes(), before);
    }
}

#[test]
fn sharing_after_a_move_told_elsewhere_does_not_bring_the_old_place_back() {
    let (bench, mut vault, original) = with_secret_at("projets/api");
    let next = parent_renamed(&bench, &original, "travaux");
    let mut other = bench.open();
    let (here, there) = (asked(&mut vault, &next), asked(&mut other, &next));
    let _ = other.relocate(there).unwrap();

    let owner = vault.share(here).unwrap();

    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    let _ = asked(&mut vault, &copied(&bench, "projets/api"));
}

/// Un des emplacements connus n'existe plus : un dossier posé là plus tard est une copie comme une autre.
#[test]
fn a_place_found_abandoned_is_forgotten_with_the_answer() {
    let answers: [fn(&mut Vault, Copied) -> Result<Owner>; 2] = [Vault::share, Vault::relocate];
    for answer in answers {
        let (bench, mut vault, first) = with_secret();
        let second = copied(&bench, "projets/api");
        let pending = asked(&mut vault, &second);
        let _ = vault.share(pending).unwrap();
        fs::remove_dir_all(first).unwrap();
        let next = parent_renamed(&bench, &second, "travaux");

        let pending = asked(&mut vault, &next);
        let owner = answer(&mut vault, pending).unwrap();

        assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
        let _ = asked(&mut vault, &copied(&bench, "origine"));
    }
}

/// Un autre processus a déjà retenu cette copie, avant la disparition du premier dossier.
#[test]
fn an_abandoned_place_is_forgotten_even_if_the_copy_is_already_known() {
    let (bench, mut vault, first, _) = shared();
    let third = copied(&bench, "troisième");
    let mut other = bench.open();
    let early = asked(&mut other, &third);
    fs::remove_dir_all(first).unwrap();
    let late = asked(&mut vault, &third);
    let _ = other.share(early).unwrap();

    let _ = vault.share(late).unwrap();

    let _ = asked(&mut vault, &copied(&bench, "origine"));
}

/// Un dossier effacé n'est pas une copie : ses secrets restent accessibles à qui sait où il était. Ailleurs, rien ne le prouve.
#[test]
fn a_folder_that_is_gone_keeps_the_access_it_had_and_no_other_gets_it() {
    let (bench, mut vault, path) = with_secret();
    fs::remove_dir_all(&path).unwrap();
    let Attachment::Known(owner) = attach(&mut vault, &path) else {
        panic!("dossier oublié")
    };
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
    let elsewhere = bench.dir.path().join("ailleurs");
    let refused = vault.attach(ID, &elsewhere, still_there);
    assert_eq!(code(refused), Code::SecretsFile);
    let refused = vault.attach(Uuid::from_u128(99), &path, still_there);
    assert_eq!(code(refused), Code::SecretsFile);
}
