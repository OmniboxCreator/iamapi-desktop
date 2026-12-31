//! Serveurs acceptés, rangés avec chaque secret.

use super::*;

const HERE: &str = "https://api.test";
const THERE: &str = "https://autre.test";

fn place(name: &str) -> (String, String) {
    ("dev".to_owned(), name.to_owned())
}

fn servers(vault: &Vault, owner: &Owner, name: &str) -> Vec<String> {
    let known = vault.servers(owner).unwrap().into_iter();
    let mut found = known.filter(|(at, _)| *at == place(name));
    found.next().map(|(_, servers)| servers).unwrap_or_default()
}

/// Retapée, une valeur garde ses serveurs ; effacée puis saisie de nouveau, non. Un autre programme les relit.
#[test]
fn accepted_servers_stay_with_their_secret() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("a"));
    for name in ["jeton", "cle"] {
        vault.set(&owner, "dev", name, Secret::new("v1")).unwrap();
    }
    assert_eq!(servers(&vault, &owner, "jeton"), [""; 0]);
    let here = (place("jeton"), HERE.to_owned());
    vault.accept(&owner, &[here.clone(), here.clone()]).unwrap();
    vault
        .accept(&owner, &[(place("absent"), HERE.to_owned())])
        .unwrap();
    let written = bench.bytes();
    vault.accept(&owner, &[here]).unwrap();
    assert!(bench.bytes() == written, "rien de neuf : rien d'écrit");

    vault
        .set(&owner, "dev", "jeton", Secret::new("v2"))
        .unwrap();
    assert_eq!(servers(&bench.open(), &owner, "jeton"), [HERE]);
    assert_eq!(servers(&vault, &owner, "cle"), [""; 0]);
    assert_eq!(vault.names(&owner).unwrap().len(), 2);

    vault.delete(&owner, "dev", "jeton").unwrap();
    vault
        .set(&owner, "dev", "jeton", Secret::new("v2"))
        .unwrap();
    assert_eq!(servers(&vault, &owner, "jeton"), [""; 0]);
}

/// Renommé, un secret emporte ses serveurs. Il ne prend pas ceux de la valeur qu'il remplace : ils ont été acceptés pour elle.
#[test]
fn a_moved_secret_brings_its_own_servers() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("a"));
    for (name, server) in [("un", HERE), ("deux", THERE)] {
        vault.set(&owner, "dev", name, Secret::new(name)).unwrap();
        vault
            .accept(&owner, &[(place(name), server.to_owned())])
            .unwrap();
    }
    let rename = |_: &str, name: &str| (name == "un").then(|| place("deux"));
    vault.transfer(&owner, Some(&owner), rename).unwrap();
    assert_eq!(exposed(&vault, &owner, "deux").as_deref(), Some("un"));
    assert_eq!(servers(&vault, &owner, "deux"), [HERE]);
}

#[test]
fn revocation_is_persistent_and_scoped() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("a"));
    for name in ["jeton", "cle"] {
        vault.set(&owner, "dev", name, Secret::new("v")).unwrap();
        for server in [HERE, "http://api.test", THERE] {
            vault
                .accept(&owner, &[(place(name), server.to_owned())])
                .unwrap();
        }
    }
    vault.revoke(&owner, &place("jeton"), HERE).unwrap();
    let mut vault = bench.open();
    assert_eq!(servers(&vault, &owner, "jeton"), [THERE]);
    assert_eq!(servers(&vault, &owner, "cle").len(), 3);
    vault.revoke(&owner, &place("jeton"), THERE).unwrap();
    let vault = bench.open();
    let rules = vault.server_rules(&owner).unwrap();
    let of = |name: &str| rules.iter().find(|one| one.place == place(name)).unwrap();
    assert!(of("jeton").was_revoked && of("jeton").servers.is_empty());
    assert!(!of("cle").was_revoked);
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("v"));
}

/// Un script a pu y copier un autre secret : à chaque écriture, seuls restent les serveurs acceptés aussi pour les scripts.
#[test]
fn a_value_written_by_a_script_only_goes_where_scripts_may_talk() {
    let bench = Bench::new();
    let mut vault = bench.open();
    let owner = owner(&mut vault, ID, &bench.collection("a"));
    let accept = |vault: &mut Vault, server: &str| {
        let one = (place("jeton"), server.to_owned());
        vault.accept(&owner, &[one]).unwrap();
    };
    let write = |vault: &mut Vault, value: &str| {
        let trusted = ["http://api.test".to_owned()];
        let value = Secret::new(value);
        vault
            .rewrite(&owner, place("jeton"), value, &trusted)
            .unwrap();
    };
    let is_revoked = |vault: &Vault| {
        let rules = vault.server_rules(&owner).unwrap();
        rules[0].was_revoked && rules[0].is_scripted
    };
    vault
        .set(&owner, "dev", "jeton", Secret::new("v1"))
        .unwrap();
    accept(&mut vault, HERE);
    accept(&mut vault, THERE);
    write(&mut vault, "v2");
    assert_eq!(servers(&bench.open(), &owner, "jeton"), [HERE]);
    assert!(is_revoked(&vault), "sa première destination se demande");
    // L'utilisateur l'accepte pour cette valeur-là. La suivante peut être un autre secret.
    accept(&mut vault, THERE);
    write(&mut vault, "v3");
    assert_eq!(servers(&vault, &owner, "jeton"), [HERE]);
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("v3"));

    // Saisie de nouveau par l'utilisateur : ce n'est plus celle d'un script.
    vault
        .set(&owner, "dev", "jeton", Secret::new("v4"))
        .unwrap();
    assert!(!is_revoked(&vault));

    // Sans valeur jusque-là : aucun serveur, et pas le privilège du premier envoi.
    vault.delete(&owner, "dev", "jeton").unwrap();
    write(&mut vault, "v6");
    assert!(servers(&vault, &owner, "jeton").is_empty() && is_revoked(&vault));
}
