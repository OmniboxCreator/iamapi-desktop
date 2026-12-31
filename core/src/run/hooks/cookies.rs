//! `bru.cookies` : le bocal de la collection, lu et écrit par ses scripts.
//!
//! Un cookie lu est un secret comme un autre : sa valeur est masquée, et ce que le script écrit ensuite ne part que vers un serveur
//! accepté. Un cookie écrit par un script qui a vu un secret partira tout seul vers son serveur : l'accord est demandé en l'écrivant.
//! En supprimant aussi : ce qui reste, choisi parmi cent cookies posés d'avance, dit ce que le script a lu.

use super::*;
use crate::cookies;
use crate::net::{origin_of, server_of};
use crate::request::Proxy;
use crate::script::{Answered, Cookie, CookieCall, MAX_SECRETS, Ran};
use url::Url;

/// Adresse désignée par un script. Sans schéma, `scheme` : celui qui montre tous les cookies à la lecture, le moins sûr à l'écriture.
fn place(address: &str, scheme: &str) -> Result<Url> {
    let whole = match address.contains("://") {
        true => address.to_owned(),
        false => format!("{scheme}://{address}"),
    };
    let unreadable = || Error::new(Code::NetUrl, []);
    let url = Url::parse(&whole).map_err(|_| unreadable())?;
    // Relue comme `net` la lira : un seul des deux ne suffit pas à dire à quel serveur elle mène.
    origin_of(url.as_str()).map(|_| url).ok_or_else(unreadable)
}

impl<C: Consent> Network<'_, C> {
    pub(super) async fn jar(&self, call: CookieCall) -> Ran {
        let mut secrets = Vec::new();
        let answer = self.open_jar(call, &mut secrets).await;
        Ran {
            answer: answer.map(Answered::Cookies),
            changes: Vec::new(),
            secrets,
        }
    }

    async fn open_jar(&self, call: CookieCall, secrets: &mut Vec<Secret>) -> Result<Vec<Cookie>> {
        let jar = self.outside.jar.ok_or_else(restricted)?;
        let mut shown = Vec::new();
        match call {
            CookieCall::List { url } => {
                let sent = jar.sent_to(&place(&url, "https")?);
                shown.extend(sent.iter().map(Cookie::from));
                self.hide_cookies(&shown, secrets)?;
                hold(self.outside.session).saw_secret |= !shown.is_empty();
            }
            CookieCall::Save { url, cookies } => {
                shown = self
                    .save(jar, &place(&url, "http")?, cookies, secrets)
                    .await?;
            }
            CookieCall::Remove { url, name } => self.forget(jar, &url, Some(&name)).await?,
            CookieCall::Empty { url } => self.forget(jar, &url, None).await?,
            // Tout ou rien : cela ne dit pas plus que d'envoyer la requête ou de la sauter.
            CookieCall::Clear {} => jar.clear(),
        }
        Ok(shown)
    }

    /// Tous, ou aucun. Les rend tels qu'ils sont rangés.
    async fn save(
        &self,
        jar: &Jar,
        url: &Url,
        cookies: Vec<Cookie>,
        secrets: &mut Vec<Secret>,
    ) -> Result<Vec<Cookie>> {
        let cookies = cookies.into_iter().map(|one| one.at(url));
        let mut cookies = cookies.collect::<Result<Vec<_>>>()?;
        // Avant la question : un accord ne se demande pas pour ce qui sera refusé.
        cookies.iter().try_for_each(cookies::Cookie::check)?;
        let mut shown: Vec<_> = cookies.iter().map(Cookie::from).collect();
        self.hide_cookies(&shown, secrets)?;
        if self.agree_cookies(url, &cookies).await? {
            // Accepté en TLS, ce serveur ne les recevra pas en clair. Un cookie ne distingue pas les ports (RFC 6265, 8.5).
            let is_tls = url.scheme() == "https";
            cookies.iter_mut().for_each(|one| one.secure |= is_tls);
            shown.iter_mut().for_each(|one| one.secure |= is_tls);
        }
        for cookie in cookies {
            jar.save(cookie, None)?;
        }
        Ok(shown)
    }

    async fn forget(&self, jar: &Jar, address: &str, name: Option<&str>) -> Result<()> {
        let url = place(address, "https")?;
        let gone = jar.aimed(&url, name);
        if !gone.is_empty() {
            self.agree_cookies(&url, &gone).await?;
        }
        let keys: Vec<_> = gone.into_iter().map(|one| one.key).collect();
        jar.delete(&keys);
        Ok(())
    }

    /// Accord pour chaque serveur qui recevrait ces cookies. Faux : aucun script n'a encore vu de secret, rien n'est demandé.
    async fn agree_cookies(&self, url: &Url, cookies: &[cookies::Cookie]) -> Result<bool> {
        if !self.has_seen_secret() {
            return Ok(false);
        }
        let wide = |one: &cookies::Cookie| format!("{}://*{}", url.scheme(), one.key.domain);
        let servers: BTreeSet<_> = match server_of(url.as_str()) {
            Some(own) => {
                let each = cookies.iter();
                each.map(|one| {
                    if one.host_only {
                        own.clone()
                    } else {
                        wide(one)
                    }
                })
                .collect()
            }
            None => BTreeSet::new(),
        };
        // Rien ne part maintenant : il n'y a ni proxy, ni écriture à confirmer.
        let sent = ("GET", url.as_str(), &Proxy::Off);
        self.agree(sent, &[], servers.into_iter().collect()).await?;
        Ok(true)
    }

    /// Le script relit le bocal autant qu'il veut, et y écrit ce qu'il veut : chaque valeur compte une fois, et leur total a une limite.
    fn hide_cookies(&self, cookies: &[Cookie], secrets: &mut Vec<Secret>) -> Result<()> {
        let found = cookies.iter();
        let found = found.flat_map(|one| cookies::secrets(&format!("{}={}", one.key, one.value)));
        let learned = &mut *hold(&self.calls.learned);
        let is_known = |one: &Secret| {
            let known = &learned.cookies;
            known.binary_search_by(|kept| kept.expose().cmp(one.expose()))
        };
        let fresh: Vec<_> = found.filter(|one| is_known(one).is_err()).collect();
        let fresh = request::distinct(fresh);
        let sizes = learned.cookies.iter().chain(&fresh);
        if sizes.map(|one| one.expose().len()).sum::<usize>() > MAX_SECRETS {
            let kib = ("kib", (MAX_SECRETS >> 10).to_string());
            return Err(Error::new(Code::ScriptCookies, [kib]));
        }
        learned.secrets.extend_from_slice(&fresh);
        learned.cookies.extend_from_slice(&fresh);
        learned.cookies = request::distinct(std::mem::take(&mut learned.cookies));
        secrets.extend(fresh);
        Ok(())
    }
}
