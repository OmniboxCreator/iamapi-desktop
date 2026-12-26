//! Domaines, chemins et sites : à qui un cookie appartient.

use crate::net::is_loopback;
use url::{Host, Url};

/// Domaine que des sites sans rapport se partagent (`com`, `co.uk`, `github.io`), d'après la liste publique
/// embarquée. Un nom inconnu de la liste, sans point (`localhost`, `intranet`), en est un aussi.
pub(super) fn is_public_suffix(domain: &str) -> bool {
    let name = domain.strip_suffix('.').unwrap_or(domain);
    let suffix = psl::suffix(name.as_bytes());
    suffix.map_or(!name.contains('.'), |suffix| suffix == name)
}

/// Même site, au sens de HTML : même schéma et même domaine enregistrable. `http` et `https` sont donc
/// deux sites.
pub(crate) fn same_site(one: &Url, other: &Url) -> bool {
    let is_same_host = match (one.host(), other.host()) {
        (Some(Host::Domain(one)), Some(Host::Domain(other))) => {
            registrable(one) == registrable(other)
        }
        (one, other) => one == other,
    };
    one.scheme() == other.scheme() && is_same_host
}

/// `exemple.fr` pour `a.b.exemple.fr`. Un suffixe public n'appartient à personne : il vaut pour lui-même.
fn registrable(name: &str) -> &str {
    if is_public_suffix(name) {
        return name;
    }
    let domain = psl::domain(name.as_bytes());
    let domain = domain.and_then(|domain| name.get(name.len() - domain.as_bytes().len()..));
    domain.unwrap_or(name)
}

/// Site à qui compter un cookie de ce domaine. Une adresse IP n'a pas de domaine enregistrable.
pub(super) fn owner(domain: &str) -> String {
    let name = domain.trim_start_matches('.');
    match Host::parse(name) {
        Ok(Host::Domain(_)) => registrable(name).to_owned(),
        _ => name.to_owned(),
    }
}

/// Une réponse `https` ne peut pas être forgée en route, ni celle de ce poste : `net` le joint sans DNS,
/// directement ou par un proxy de ce poste que l'utilisateur a choisi.
pub(super) fn is_secure(url: &Url) -> bool {
    url.scheme() == "https" || url.host().is_some_and(|host| is_loopback(&host))
}

/// Ce domaine de cookie vaut-il pour cet hôte ? Un point devant : aussi pour les sous-domaines.
pub(super) fn covers(domain: &str, host: &Host<&str>) -> bool {
    match (domain.strip_prefix('.'), host) {
        (Some(domain), Host::Domain(name)) => {
            let parent = name.strip_suffix(domain);
            parent.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }
        (_, host) => host.to_string() == domain,
    }
}

/// L'un des deux domaines contient l'autre.
pub(super) fn overlaps(one: &str, other: &str) -> bool {
    let (one, other) = (one.trim_start_matches('.'), other.trim_start_matches('.'));
    let within = |inner: &str, outer: &str| {
        let parent = inner.strip_suffix(outer);
        parent.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    within(one, other) || within(other, one)
}

pub(super) fn path_matches(cookie: &str, path: &str) -> bool {
    let rest = path.strip_prefix(cookie);
    rest.is_some_and(|rest| rest.is_empty() || cookie.ends_with('/') || rest.starts_with('/'))
}

/// Chemin d'un cookie reçu sans `Path` : le dossier de l'adresse.
pub(super) fn default_path(path: &str) -> &str {
    match path.rfind('/') {
        None | Some(0) => "/",
        Some(end) => &path[..end],
    }
}
