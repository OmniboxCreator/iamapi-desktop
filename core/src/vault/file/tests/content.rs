//! Contenu du coffre : aller-retour, fichier altéré, versions futures, accès simultanés.

use super::*;
use serde_json::json;

fn long_key() -> String {
    let line = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7\r\n";
    format!(
        "-----BEGIN PRIVATE KEY-----\r\n{}-----END PRIVATE KEY-----\r\n",
        line.repeat(400)
    )
}

#[test]
fn values_come_back_exactly_after_reopening() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let values = [
        ("vide", String::new()),
        ("gabarit", "{{hôte}} \"\\ \u{0}\u{1d11e}".to_owned()),
        ("clé privée", long_key()),
    ];
    let mut vault = bench.open();
    let access = owner(&mut vault, ID, &collection);
    for (name, value) in &values {
        vault
            .set(&access, "dev", name, Secret::new(value.clone()))
            .unwrap();
    }

    let mut vault = bench.open();
    let access = owner(&mut vault, ID, &collection);
    for (name, value) in &values {
        assert_eq!(exposed(&vault, &access, name).as_ref(), Some(value));
    }
    assert_eq!(exposed(&vault, &access, "absent"), None);
}

#[test]
fn scopes_and_owners_do_not_mix() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let first = owner(&mut vault, ID, &bench.collection("a"));
    let second = owner(&mut vault, Uuid::from_u128(2), &bench.collection("b"));
    vault.set(&first, "dev", "jeton", Secret::new("1")).unwrap();
    vault
        .set(&first, "prod", "jeton", Secret::new("2"))
        .unwrap();
    vault
        .set(&second, "dev", "jeton", Secret::new("3"))
        .unwrap();

    vault.delete(&first, "dev", "jeton").unwrap();
    vault
        .set(&first, "prod", "jeton", Secret::new("4"))
        .unwrap();

    let names = |owner| vault.names(owner).unwrap();
    assert_eq!(names(&first), [("prod".to_owned(), "jeton".to_owned())]);
    assert_eq!(names(&second), [("dev".to_owned(), "jeton".to_owned())]);
    let all = |owner| vault.all(owner).unwrap();
    let kept =
        |scope: &str, value: &str| (scope.to_owned(), "jeton".to_owned(), Secret::new(value));
    assert_eq!(all(&first), [kept("prod", "4")]);
    assert_eq!(all(&second), [kept("dev", "3")]);
    assert_eq!(exposed(&vault, &first, "jeton"), None);
    assert_eq!(exposed(&vault, &second, "jeton").as_deref(), Some("3"));
    let prod = vault.get(&first, "prod", "jeton").unwrap().unwrap();
    assert_eq!(prod.expose(), "4");
}

fn place(scope: &str, name: &str) -> (String, String) {
    (scope.to_owned(), name.to_owned())
}

#[test]
fn many_secrets_are_kept_moved_and_taken_back_in_one_write_each() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let first = owner(&mut vault, ID, &bench.collection("a"));
    let second = owner(&mut vault, Uuid::from_u128(2), &bench.collection("b"));
    let value = |vault: &Vault, owner: &Owner, scope: &str, name: &str| {
        let found = vault.get(owner, scope, name).unwrap();
        found.map(|secret| secret.expose().to_owned())
    };
    let many = (0..3_000).map(|n| (place("attente", &n.to_string()), Secret::new(n.to_string())));
    let twice = [(place("attente", "7"), Secret::new("sept"))];
    vault.set_all(&first, many.chain(twice)).unwrap();
    assert_eq!(vault.names(&first).unwrap().len(), 3_000);
    assert_eq!(
        value(&vault, &first, "attente", "7").as_deref(),
        Some("sept")
    );

    // Deux noms échangés : chacun garde la valeur de l'autre, sans passer par un troisième.
    let swapped = |_: &str, name: &str| match name {
        "7" => Some(place("attente", "8")),
        "8" => Some(place("attente", "7")),
        _ => None,
    };
    vault.transfer(&first, Some(&first), swapped).unwrap();
    assert_eq!(
        value(&vault, &first, "attente", "8").as_deref(),
        Some("sept")
    );
    assert_eq!(value(&vault, &first, "attente", "7").as_deref(), Some("8"));

    vault
        .set(&second, "ici", "1", Secret::new("ancienne"))
        .unwrap();
    let arrive = |scope: &str, name: &str| (scope == "attente").then(|| place("ici", name));
    vault.transfer(&first, Some(&second), arrive).unwrap();
    assert_eq!(vault.names(&first).unwrap(), []);
    assert_eq!(vault.names(&second).unwrap().len(), 3_000);
    assert_eq!(value(&vault, &second, "ici", "1").as_deref(), Some("1"));

    let few = |_: &str, name: &str| (name.len() > 1).then(|| place("", ""));
    vault.transfer(&second, None, few).unwrap();
    assert_eq!(vault.names(&second).unwrap().len(), 10);

    // Reprendre ne remplace rien de ce qui a été saisi depuis, et laisse l'original.
    vault
        .set(&first, "ici", "1", Secret::new("saisie"))
        .unwrap();
    vault.reclaim(&second, &first).unwrap();
    assert_eq!(vault.names(&first).unwrap().len(), 10);
    assert_eq!(value(&vault, &first, "ici", "1").as_deref(), Some("saisie"));
    assert_eq!(value(&vault, &first, "ici", "2").as_deref(), Some("2"));
    assert_eq!(vault.names(&second).unwrap().len(), 10);
    let before = bench.bytes();
    vault.reclaim(&second, &first).unwrap();
    assert_eq!(bench.bytes(), before, "rien à reprendre, rien n'est écrit");
}

#[test]
fn the_file_reveals_nothing_and_changes_only_when_needed() {
    let bench = Bench::new();
    let collection = bench.collection("dossier-témoin");
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &collection);
    let set = |vault: &mut Vault, value| {
        vault
            .set(&owner, "portée-témoin", "nom-témoin", Secret::new(value))
            .unwrap();
        bench.bytes()
    };
    let first = set(&mut vault, "valeur-témoin");

    for text in ["témoin", &ID.to_string(), "portée", "nom-", "valeur"] {
        let found = first.windows(text.len()).any(|w| w == text.as_bytes());
        assert!(!found, "{text} est lisible dans le coffre");
    }
    assert_eq!(set(&mut vault, "valeur-témoin"), first, "écriture inutile");

    // Même contenu, nonce neuf : rien de commun après l'en-tête.
    set(&mut vault, "autre");
    let again = set(&mut vault, "valeur-témoin");
    let start = first.len() - 60;
    assert_eq!(again.len(), first.len());
    let same = (start..first.len())
        .filter(|&i| first[i] == again[i])
        .count();
    assert!(
        same < 20,
        "nonce réutilisé : {same} octets identiques sur 60"
    );
}

/// Chaque octet altéré, chaque coupure : le coffre est dit abîmé (ou d'une version inconnue), jamais
/// « mauvaise phrase de passe », et l'enregistrement suivant n'y touche pas.
#[test]
fn an_altered_or_truncated_file_is_reported_damaged_and_left_alone() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut vault = bench.try_passphrase(PASSPHRASE).unwrap();
    let access = owner(&mut vault, ID, &collection);
    vault.set(&access, "dev", "a", Secret::new("1")).unwrap();
    let good = bench.bytes();
    let altered = (0..good.len()).map(|i| {
        let mut bytes = good.clone();
        bytes[i] ^= 0x01;
        (i, bytes)
    });
    let truncated = (0..good.len()).map(|len| (len, good[..len].to_vec()));

    for (at, bytes) in altered.chain(truncated) {
        bench.overwrite(&bytes);
        let refused = code(bench.try_passphrase(PASSPHRASE));
        let in_version = (8..12).contains(&at) && bytes.len() == good.len();
        let expected = if in_version {
            Code::SecretsVersion
        } else {
            Code::SecretsDamaged
        };
        assert_eq!(refused, expected, "octet {at} sur {}", bytes.len());
        // Un coffre déjà ouvert ne l'écrase pas non plus.
        assert_eq!(
            code(vault.set(&access, "dev", "b", Secret::new("2"))),
            expected
        );
        assert_eq!(bench.bytes(), bytes);
    }

    bench.overwrite(&good);
    assert_eq!(exposed(&vault, &access, "a").as_deref(), Some("1"));
}

/// L'empreinte de l'en-tête n'est pas un sceau : n'importe qui peut la refaire. Un en-tête retouché, même
/// sans effet sur la clé, doit être refusé par le chiffrement.
#[test]
fn a_header_rewritten_with_a_valid_checksum_is_still_refused() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("api"));
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();
    let good = bench.bytes();
    let end = 16 + usize::from(good[12]);

    let mut forged = [&good[..end], b" "].concat();
    forged[12] += 1;
    forged.extend(format::digest(&[&forged]));
    forged.extend(&good[end + 16..]);
    assert!(format::parse(&forged).is_ok(), "exemple mal construit");
    bench.overwrite(&forged);

    assert_eq!(code(bench.try_open()), Code::SecretsDamaged);
}

/// Coffre de version 1 écrit par une autre implémentation (libsodium), d'après l'en-tête de `format.rs` :
/// Argon2id sur 8 Kio et 1 passe, sel `00 01 … 0f`, nonce `64 65 … 7b`.
const VERSION_1: &str = "\
    SUFNQVBJDQoBAAAArQAAAHsia2V5X2lkIjpbMTU1LDY1LDU2LDE0LDc1LDI5LDE2Niw4MywyNCwxNzUsMTgyLDM1LDI5\
    LDI0MCwxMjEsNDVdLCJkZXJpdmF0aW9uIjp7InNhbHQiOlswLDEsMiwzLDQsNSw2LDcsOCw5LDEwLDExLDEyLDEzLDE0\
    LDE1XSwiY29zdCI6eyJtZW1vcnlfa2liIjo4LCJwYXNzZXMiOjEsImxhbmVzIjoxfX19O7ZqtjLZ7eufPr8xCAS+XWRl\
    ZmdoaWprbG1ub3BxcnN0dXZ3eHl6e7n6O45gtrzA1NAkMh4sAsM1wDmyGWnoSkxtoPugWFDJaX227p59sV/ZNYb5l5LF\
    GuMd3Q+nZWWDCz+UR9ULN+pc7SGlIaFm+/GXqdkmt/F1rLAui/sPyW51hzui8L9xdGfCVLEqMZ7849izBP4CGJF4QUPi\
    PC5dNql4uSU7rfHwyRBQ4HKwHm+kTyes6BsFKqu5Y28Tp5ncQeU=";

/// Écrire et relire avec le même code ne dit rien des coffres déjà enregistrés. Si ce test tombe, les
/// utilisateurs perdent leurs secrets : ne pas changer l'exemple, mais lire les deux formats.
#[test]
fn a_vault_already_written_can_still_be_opened() {
    use base64::Engine;
    let bench = Bench::new();
    let bytes = base64::engine::general_purpose::STANDARD.decode(VERSION_1);
    bench.overwrite(&bytes.unwrap());

    let vault = bench.try_passphrase(PASSPHRASE).unwrap();

    let owner = Owner {
        id: ID,
        path: "/projets/api".to_owned(),
        folder: None,
    };
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("s3cr3t"));
}

#[test]
fn a_newer_format_is_refused_without_writing() {
    let bench = Bench::new();
    bench.overwrite(b"IAMAPI\r\n\x02\0\0\0contenu d'un format futur");
    let before = bench.bytes();
    assert_eq!(code(bench.try_open()), Code::SecretsVersion);
    assert_eq!(bench.bytes(), before);
}

/// Un coffre piégé, dont l'empreinte d'en-tête est juste, ne doit pas réclamer 4 Tio.
#[test]
fn an_excessive_cost_is_refused_before_any_allocation() {
    let excessive = [
        (u32::MAX, 1, 1),
        (256 * 1024 + 1, 1, 1),
        (8, u32::MAX, 1),
        (8, 11, 1),
        (40, 1, 5),
        (1 << 27, 1, 1 << 24),
        (0, 1, 1),
    ];
    for (memory_kib, passes, lanes) in excessive {
        let bench = Bench::new();
        let header = Header {
            key_id: [0; 16],
            derivation: Some(Derivation {
                salt: [0; 16],
                cost: Cost {
                    memory_kib,
                    passes,
                    lanes,
                },
            }),
        };
        let key = Key::from_slice(&[1; 32]).unwrap();
        bench.overwrite(&format::seal(&header, &key, b"{}").unwrap());
        assert_eq!(
            code(bench.try_passphrase(PASSPHRASE)),
            Code::SecretsDamaged,
            "{memory_kib} Kio, {passes} passes, {lanes} voies"
        );
    }
}

/// Une version future ajoute des champs à chaque niveau : celle-ci les garde en réécrivant.
#[test]
fn unknown_fields_survive_a_rewrite() {
    let bench = Bench::new();
    let path = bench.collection("api");
    let real = fs::canonicalize(&path).unwrap();
    let real = real.to_str().unwrap();
    let folder = FolderId::of(&path).unwrap().lasting();
    let mut future = json!({
        "owners": { ID.to_string(): {
            "paths": [real],
            "folders": { real: folder },
            "secrets": [
                { "scope": "dev", "name": "a", "value": "1", "hosts": ["api.test"] },
                { "scope": "dev", "name": "b", "value": "2", "note": { "x": 1 } },
            ],
            "color": "bleu",
        }},
        "rules": [1, 2],
    });
    let key = Key::from_slice(&[3; 32]).unwrap();
    bench.keyring.state().keys = vec![key.clone()];
    let header = Header {
        key_id: key.id(),
        derivation: None,
    };
    let sealed = format::seal(&header, &key, future.to_string().as_bytes()).unwrap();
    bench.overwrite(&sealed);

    let mut vault = bench.open();
    let access = owner(&mut vault, ID, &path);
    vault
        .set(&access, "dev", "a", Secret::new("changé"))
        .unwrap();

    let bytes = bench.bytes();
    let plain = format::parse(&bytes).unwrap().open(&key).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    future["owners"][ID.to_string()]["secrets"][0]["value"] = json!("changé");
    assert_eq!(written, future);
}

/// Deux instances, donc deux verrous distincts, comme l'application et la CLI.
#[test]
fn simultaneous_writers_lose_no_update() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let writers = ["app", "cli", "autre"];
    std::thread::scope(|scope| {
        for writer in writers {
            let (bench, collection) = (&bench, &collection);
            scope.spawn(move || {
                let mut vault = bench.open();
                vault.wait = Duration::from_secs(60);
                let owner = owner(&mut vault, ID, collection);
                for i in 0..15 {
                    vault
                        .set(&owner, writer, &i.to_string(), Secret::new("x"))
                        .unwrap();
                }
            });
        }
    });

    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &collection);
    assert_eq!(vault.names(&owner).unwrap().len(), writers.len() * 15);
    assert_eq!(bench.keyring.state().stores, 1, "une seule clé créée");
}

#[test]
fn a_lock_held_too_long_is_an_error_not_a_wait() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &collection);
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();
    let before = bench.bytes();
    let held = vault.lock().unwrap();

    vault.wait = Duration::from_millis(50);
    let refused = vault.set(&owner, "dev", "b", Secret::new("2"));
    assert_eq!(code(refused), Code::SecretsBusy);
    assert_eq!(bench.bytes(), before);
    assert!(exposed(&vault, &owner, "a").is_some(), "lire n'attend pas");

    drop(held);
    vault.set(&owner, "dev", "b", Secret::new("2")).unwrap();
}

#[cfg(unix)]
#[test]
fn files_are_for_the_owner_only_and_no_temporary_file_stays() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("api"));
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();

    let folder = bench.dir.path().join("données");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    let files = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path());
    let mut files: Vec<_> = files.collect();
    files.sort();
    assert!(files.iter().all(|file| mode(file) == 0o600));
    assert_eq!(files, [bench.file(), folder.join("coffre.bin.lock")]);
}

/// Un dossier de données reçu tout fait : écrire suivrait le lien, ou attendrait sans fin sur le tube.
#[cfg(unix)]
#[test]
fn a_lock_that_is_not_an_ordinary_file_is_refused() {
    let bench = Bench::new();
    let lock = bench.dir.path().join("données/coffre.bin.lock");
    let victim = bench.dir.path().join("victime");
    fs::create_dir(lock.parent().unwrap()).unwrap();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("api"));
    let mut save = || code(vault.set(&owner, "dev", "a", Secret::new("1")));

    std::os::unix::fs::symlink(&victim, &lock).unwrap();
    assert_eq!(save(), Code::SecretsFile);
    assert!(!victim.exists(), "fichier créé hors du dossier de données");

    fs::remove_file(&lock).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&lock).status();
    assert!(made.unwrap().success());
    // Tenu ouvert des deux côtés : sans contrôle, le test échoue au lieu de rester bloqué.
    let _held = File::options().read(true).write(true).open(&lock).unwrap();
    assert_eq!(save(), Code::SecretsFile);
    assert!(!bench.file().exists());
}

/// Lire un tube attendrait sans fin, lire un périphérique épuiserait la mémoire. `/dev/null` ne fait ni l'un
/// ni l'autre : sans contrôle, il passe pour un coffre abîmé.
#[cfg(unix)]
#[test]
fn a_vault_that_is_not_an_ordinary_file_is_not_read() {
    let bench = Bench::new();
    fs::create_dir(bench.file().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("/dev/null", bench.file()).unwrap();
    assert_eq!(code(bench.try_open()), Code::SecretsFile);
}

#[test]
fn an_oversized_vault_is_refused_before_being_read() {
    let bench = Bench::new();
    bench.overwrite(b"");
    let file = File::options().write(true).open(bench.file()).unwrap();
    file.set_len(MAX_SIZE as u64 + 1).unwrap();

    let error = bench.try_open().err().unwrap();

    assert_eq!(error.code, Code::SecretsDamaged);
    let cause = std::error::Error::source(&error).expect("lu en entier avant d'être refusé");
    let cause: &io::Error = cause.downcast_ref().unwrap();
    assert_eq!(cause.kind(), io::ErrorKind::FileTooLarge);
}

/// Un coffre trop gros pour être relu serait perdu.
#[test]
fn a_secret_that_would_make_the_vault_unreadable_is_not_saved() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("api"));
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();
    let before = bench.bytes();

    let refused = vault.set(&owner, "dev", "b", Secret::new("x".repeat(MAX_SIZE)));

    assert_eq!(code(refused), Code::SecretsTooLarge);
    assert_eq!(bench.bytes(), before);
}

/// Un dossier illisible n'est pas un coffre absent.
#[test]
fn an_unreadable_vault_is_an_error_without_secret_or_library_message() {
    let bench = Bench::new();
    fs::create_dir_all(bench.file()).unwrap();
    let error = bench.try_open().err().unwrap();
    assert_eq!(error.code, Code::SecretsFile);
    assert_eq!(error.params["path"], bench.file().display().to_string());
}

#[test]
fn a_vault_can_be_shared_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<Vault>();
}
