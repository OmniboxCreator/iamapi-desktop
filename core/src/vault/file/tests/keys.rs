//! D'où vient la clé, et tout ce qui doit être refusé sans toucher au coffre.

use super::*;
use Code::*;

/// Ouvre puis enregistre : le code de la première erreur, ou `None`.
fn save(bench: &Bench, keyring: &Fake, passphrase: Option<&str>) -> Option<Code> {
    let collection = bench.collection("api");
    let opened = match passphrase {
        Some(passphrase) => bench.try_passphrase(passphrase),
        None => Vault::open(&bench.file(), keyring.boxed()),
    };
    let saved = opened.and_then(|mut vault| {
        let owner = owner(&mut vault, ID, &collection);
        vault.set(&owner, "dev", "nouveau", Secret::new("valeur"))
    });
    saved.err().map(|error| error.code)
}

/// Le tableau complet : coffre {absent, à trousseau, à phrase} × trousseau × phrase de passe.
const SITUATIONS: [(&str, &str, Option<&str>, Option<Code>); 18] = [
    ("absent", "vide", None, None),
    ("absent", "autre clé", None, None),
    ("absent", "indisponible", None, Some(SecretsNoKey)),
    ("absent", "verrouillé", None, Some(SecretsKeyring)),
    ("absent", "indisponible", Some(PASSPHRASE), None),
    ("absent", "indisponible", Some(""), Some(SecretsNoKey)),
    ("trousseau", "le bon", None, None),
    ("trousseau", "vide", None, Some(SecretsKeyMissing)),
    ("trousseau", "autre clé", None, Some(SecretsKeyMissing)),
    ("trousseau", "indisponible", None, Some(SecretsKeyring)),
    ("trousseau", "verrouillé", None, Some(SecretsKeyring)),
    (
        "trousseau",
        "le bon",
        Some(PASSPHRASE),
        Some(SecretsPassphraseUnused),
    ),
    ("phrase", "vide", None, Some(SecretsPassphraseRequired)),
    (
        "phrase",
        "indisponible",
        None,
        Some(SecretsPassphraseRequired),
    ),
    ("phrase", "indisponible", Some(PASSPHRASE), None),
    (
        "phrase",
        "indisponible",
        Some("une autre"),
        Some(SecretsPassphraseWrong),
    ),
    (
        "phrase",
        "indisponible",
        Some(""),
        Some(SecretsPassphraseRequired),
    ),
    (
        "trousseau",
        "le bon",
        Some(""),
        Some(SecretsPassphraseUnused),
    ),
];

#[test]
fn every_key_situation_has_its_own_outcome() {
    let with_key = |key: Option<Key>| {
        let fake = Fake::default();
        fake.state().keys.extend(key);
        fake
    };
    let other_key = || Key::from_slice(&[7; 32]);
    for (vault, keyring, passphrase, expected) in SITUATIONS {
        let bench = Bench::new();
        match vault {
            "trousseau" => assert_eq!(save(&bench, &bench.keyring, None), None),
            "phrase" => assert_eq!(save(&bench, &bench.keyring, Some(PASSPHRASE)), None),
            _ => {}
        }
        let before = fs::read(bench.file()).ok();
        let keyring = match keyring {
            "vide" => with_key(None),
            "autre clé" => with_key(other_key()),
            "indisponible" => Fake::failing(SecretsNoKey),
            "verrouillé" => Fake::failing(SecretsKeyring),
            _ => bench.keyring.clone(),
        };
        keyring.state().stores = 0;
        let had_key = !keyring.state().keys.is_empty();

        let outcome = save(&bench, &keyring, passphrase);

        let case = format!("coffre {vault}, phrase {passphrase:?}, attendu {expected:?}");
        assert_eq!(outcome, expected, "{case}");
        if expected.is_some() {
            assert_eq!(
                fs::read(bench.file()).ok(),
                before,
                "{case} : coffre modifié"
            );
        }
        let may_create =
            vault == "absent" && !had_key && passphrase.is_none() && expected.is_none();
        assert_eq!(keyring.state().stores, usize::from(may_create), "{case}");
    }
}

#[test]
fn opening_and_reading_an_absent_vault_creates_nothing() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let locked = Fake::failing(Code::SecretsKeyring);

    let mut vault = Vault::open(&bench.file(), locked.boxed()).unwrap();
    let owner = owner(&mut vault, ID, &collection);
    assert!(vault.get(&owner, "dev", "jeton").unwrap().is_none());
    vault.delete(&owner, "dev", "jeton").unwrap();

    assert!(!bench.file().exists());
}

/// Trousseau où un autre coffre range sa première clé juste avant celui-ci.
struct Raced(Fake);

impl KeyStore for Raced {
    fn load(&self) -> Result<Vec<Key>> {
        self.0.load()
    }

    fn store(&self, key: &Key) -> Result<()> {
        self.0.store(&Key::random().unwrap())?;
        self.0.store(key)
    }
}

/// Deux clés dans le trousseau, rendues dans un ordre qui change d'une session à l'autre.
#[test]
fn a_vault_finds_its_own_key_among_several() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let raced = Box::new(Raced(bench.keyring.clone()));
    let mut vault = Vault::open(&bench.file(), raced).unwrap();
    let owner = owner(&mut vault, ID, &collection);
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();

    for _ in 0..2 {
        assert_eq!(exposed(&bench.open(), &owner, "a").as_deref(), Some("1"));
        bench.keyring.state().keys.reverse();
    }
}

/// Une clé que le trousseau n'a pas gardée rendrait le coffre illisible dès la prochaine session.
#[test]
fn no_vault_is_written_with_a_key_the_keyring_did_not_keep() {
    let bench = Bench::new();
    bench.keyring.state().forgetful = true;
    assert_eq!(
        save(&bench, &bench.keyring, None),
        Some(Code::SecretsKeyring)
    );
    assert!(!bench.file().exists());
}

/// Le trousseau se verrouille pendant que l'application tourne : la clé déjà lue suffit.
#[test]
fn an_open_vault_does_not_ask_the_keyring_again() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &collection);
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();

    bench.keyring.state().failure = Some(Code::SecretsKeyring);

    vault.set(&owner, "dev", "b", Secret::new("2")).unwrap();
    assert_eq!(exposed(&vault, &owner, "a").as_deref(), Some("1"));
}

/// L'autre processus a créé le coffre, avec un autre sel, après l'ouverture de celui-ci.
#[test]
fn a_vault_created_meanwhile_is_joined_not_replaced() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut first = bench.try_passphrase(PASSPHRASE).unwrap();
    let mut second = bench.try_passphrase(PASSPHRASE).unwrap();
    let mut keyring = bench.open();
    let owner = owner(&mut first, ID, &collection);

    first.set(&owner, "dev", "a", Secret::new("1")).unwrap();
    second.set(&owner, "dev", "b", Secret::new("2")).unwrap();
    let refused = keyring.set(&owner, "dev", "c", Secret::new("3"));

    assert_eq!(code(refused), Code::SecretsPassphraseRequired);
    assert_eq!(exposed(&first, &owner, "b").as_deref(), Some("2"));
    assert_eq!(exposed(&second, &owner, "a").as_deref(), Some("1"));
}

/// L'utilisateur a retiré le coffre, une autre fenêtre en a créé un, avec un autre sel : la clé déjà en
/// mémoire n'est plus la bonne.
#[test]
fn a_vault_replaced_meanwhile_is_opened_with_its_own_key() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut first = bench.try_passphrase(PASSPHRASE).unwrap();
    let owner = owner(&mut first, ID, &collection);
    first.set(&owner, "dev", "a", Secret::new("1")).unwrap();

    fs::remove_file(bench.file()).unwrap();
    let mut second = bench.try_passphrase(PASSPHRASE).unwrap();
    second.set(&owner, "dev", "a", Secret::new("2")).unwrap();

    assert_eq!(exposed(&first, &owner, "a").as_deref(), Some("2"));
}

/// Les coûts réels, une seule fois : le coffre se rouvre et porte bien ces coûts.
#[test]
fn the_real_passphrase_cost_is_written_in_the_vault() {
    let bench = Bench::new();
    let collection = bench.collection("api");
    let mut vault = Vault::open_with_passphrase(&bench.file(), Secret::new(PASSPHRASE)).unwrap();
    let owner = owner(&mut vault, ID, &collection);
    vault.set(&owner, "dev", "a", Secret::new("1")).unwrap();

    let bytes = bench.bytes();
    let header = format::parse(&bytes).unwrap().header;
    let derivation = header.derivation.unwrap();
    assert_eq!(derivation.cost, Cost::DEFAULT);
    assert!(derivation.cost.memory_kib >= 64 * 1024 && derivation.cost.passes >= 3);
}

#[test]
fn each_vault_has_its_own_salt() {
    let salts = [Bench::new(), Bench::new()].map(|bench| {
        assert_eq!(save(&bench, &bench.keyring, Some(PASSPHRASE)), None);
        let bytes = bench.bytes();
        format::parse(&bytes)
            .ok()
            .unwrap()
            .header
            .derivation
            .unwrap()
            .salt
    });
    assert_ne!(salts[0], salts[1]);
}
