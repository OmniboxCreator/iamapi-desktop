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
    assert!(rules.contains(&(place("jeton"), vec![], true)));
    assert!(
        rules
            .iter()
            .any(|(at, _, revoked)| *at == place("cle") && !revoked)
    );
    assert_eq!(exposed(&vault, &owner, "jeton").as_deref(), Some("v"));
}
