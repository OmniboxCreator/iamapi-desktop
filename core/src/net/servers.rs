//! Serveurs auxquels un secret peut aller, tels que l'utilisateur les accepte et que le coffre les retient (D-SEC-07).

use super::endpoint::{Endpoint, is_loopback};
use crate::request::Header;

/// Serveur de cette adresse : `https://hôte`, et son port s'il n'est pas celui du schéma. `None` : illisible, l'envoi la refusera,
/// ou ce poste lui-même, d'où rien ne sort.
pub fn server_of(address: &str) -> Option<String> {
    let endpoint = Endpoint::parse(address).ok()?.0;
    (!is_loopback(&endpoint.host)).then(|| endpoint.origin())
}

/// Serveurs qui reçoivent une requête à cette adresse : le sien, et celui que nomme un en-tête `Host` écrit autrement. Une façade
/// partagée, un CDN par exemple, donne la requête à celui-là. Aucun pour ce poste.
pub fn servers_of(address: &str, headers: &[Header]) -> Vec<String> {
    let Some(own) = server_of(address) else {
        return Vec::new();
    };
    let scheme = own.split_once("://").map_or("", |(scheme, _)| scheme);
    let hosts = headers.iter().filter(|one| one.is("Host"));
    let named = hosts.map(|one| format!("{scheme}://{}", one.value));
    // Illisible, il se montre tel quel : le serveur, lui, en fera peut-être quelque chose.
    let named = named.map(|one| origin_of(&one).unwrap_or(one));
    let mut servers: Vec<_> = named.filter(|one| *one != own).collect();
    servers.insert(0, own);
    servers.dedup();
    servers
}

/// Même chose pour un accord écrit par l'utilisateur, ce poste compris : une redirection peut y mener.
pub fn origin_of(address: &str) -> Option<String> {
    Some(Endpoint::parse(address).ok()?.0.origin())
}

/// Ce qui est accepté pour `accepted` l'est-il pour `server` ? Pour lui seul, ou pour lui passé en TLS. L'inverse, non : n'importe
/// qui sur le chemin lirait ce qui part.
pub fn covers(accepted: &str, server: &str) -> bool {
    let secured = || {
        accepted
            .strip_prefix("http://")
            .zip(server.strip_prefix("https://"))
    };
    accepted == server || secured().is_some_and(|(one, other)| one == other)
}

/// Serveurs que chacune de ces listes accepte. Aucune liste : aucun serveur.
pub fn common(lists: impl IntoIterator<Item = Vec<String>>) -> Vec<String> {
    let lists: Vec<_> = lists.into_iter().collect();
    // Pris dans toutes : accepté en clair ici et en TLS là, un serveur ne figure tel quel que dans l'une d'elles.
    let mut common = lists.concat();
    let is_in = |list: &Vec<String>, server: &str| list.iter().any(|one| covers(one, server));
    common.retain(|server| lists.iter().all(|list| is_in(list, server)));
    common.sort_unstable();
    common.dedup();
    common
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::HeaderOrigin;

    #[test]
    fn a_host_header_names_another_server() {
        let servers = |address: &str, host: &str| {
            let host = Header::automatic("host", host.to_owned(), HeaderOrigin::Automatic);
            servers_of(address, &[host])
        };
        assert_eq!(
            servers("https://api.test/a", "API.test"),
            ["https://api.test"]
        );
        assert_eq!(
            servers("https://10.0.0.1/", "pirate.test:9"),
            ["https://10.0.0.1", "https://pirate.test:9"]
        );
        assert_eq!(
            servers("http://a.test/", "b c"),
            ["http://a.test", "http://b c"]
        );
        assert_eq!(servers("http://localhost/", "pirate.test"), [""; 0]);
        assert_eq!(servers_of("http://a.test/", &[]), ["http://a.test"]);
    }

    #[test]
    fn a_server_is_named_as_it_is_joined() {
        for (address, expected) in [
            ("https://API.test/a?b", Some("https://api.test")),
            ("https://api.test:443", Some("https://api.test")),
            ("http://api.test:443/", Some("http://api.test:443")),
            ("https://bücher.test/", Some("https://xn--bcher-kva.test")),
            ("http://[2001:db8::1]:80/", Some("http://[2001:db8::1]")),
            ("http://localhost:3000/", None),
            ("https://a.localhost/", None),
            ("http://127.0.0.2/", None),
            ("http://[::1]:9/", None),
            ("https://bon.test@pirate.test/", None),
            ("api.test", None),
            ("", None),
        ] {
            assert_eq!(server_of(address).as_deref(), expected, "{address}");
        }
    }

    #[test]
    fn an_agreement_covers_one_server_and_its_encrypted_twin() {
        for (accepted, server, expected) in [
            ("https://a.test", "https://a.test", true),
            ("http://a.test", "https://a.test", true),
            ("https://a.test", "http://a.test", false),
            ("https://a.test", "https://a.test:8443", false),
            ("https://a.test", "https://a.test.pirate.test", false),
            ("kerberos://ATELIER", "kerberos://ATELIER", true),
            ("kerberos://ATELIER", "https://ATELIER", false),
        ] {
            assert_eq!(covers(accepted, server), expected, "{accepted} {server}");
        }
    }

    #[test]
    fn a_body_goes_only_where_all_its_secrets_may() {
        let list = |servers: &[&str]| {
            servers
                .iter()
                .map(|&one| one.to_owned())
                .collect::<Vec<_>>()
        };
        let lists = [
            list(&["https://a.test", "https://b.test"]),
            list(&["http://b.test", "https://c.test"]),
        ];
        assert_eq!(common(lists.clone()), ["https://b.test"]);
        assert_eq!(common(lists.into_iter().rev()), ["https://b.test"]);
        assert_eq!(common([list(&["https://a.test"]), Vec::new()]), [""; 0]);
        assert_eq!(common([]), [""; 0]);
    }
}
