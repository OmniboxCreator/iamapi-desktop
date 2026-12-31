//! Le bocal tel qu'un script le voit : les cookies qu'une adresse recevrait.

use super::{Cookie, CookieKey, Jar, SameSite, SiteContext, Stored, set_cookie, site};
use crate::error::{Code, Error, Result};
use crate::request::header_text;
use crate::script;
use crate::vault::Secret;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

impl Jar {
    /// Cookies qu'un envoi vers cette adresse porterait, dans leur ordre, valeurs comprises.
    pub(crate) fn sent_to(&self, url: &Url) -> Vec<Cookie> {
        let shelf = self.shelf(SystemTime::now());
        let cookies = shelf.cookies.iter();
        let mut sent: Vec<_> = cookies
            .filter(|one| one.goes_to(url, SiteContext::Same))
            .collect();
        sent.sort_by_key(|cookie| cookie.rank());
        let read = |one: &Stored| Cookie {
            value: Some(Secret::new(header_text(&one.value))),
            ..one.described()
        };
        sent.into_iter().map(read).collect()
    }

    /// Parmi eux, ceux qu'une suppression vise : tous, ou un seul, celui de ce nom au chemin le plus précis.
    pub(crate) fn aimed(&self, url: &Url, name: Option<&str>) -> Vec<Cookie> {
        let sent = self.sent_to(url).into_iter();
        match name {
            Some(name) => sent.filter(|one| one.key.name == name).take(1).collect(),
            None => sent.collect(),
        }
    }
}

impl script::Cookie {
    /// Cookie à ranger, si cette adresse a le droit de le poser. Sans `domain`, il vaut pour son seul hôte, comme dans un navigateur :
    /// Bruno 4.4.0 l'envoie aussi aux sous-domaines, et ignore sans un mot un domaine étranger.
    pub(crate) fn at(self, url: &Url) -> Result<Cookie> {
        let wanted = self.domain.unwrap_or_default().to_ascii_lowercase();
        let wanted = wanted.strip_prefix('.').unwrap_or(&wanted);
        let foreign = || Error::new(Code::ScriptCookieDomain, [("domain", wanted.to_owned())]);
        let host = url.host().ok_or_else(foreign)?;
        let domain = set_cookie::domain(wanted, &host).ok_or_else(foreign)?;
        let own = host.to_string();
        if self.host_only && !wanted.is_empty() && wanted != own {
            return Err(foreign());
        }
        let is_wide = domain.starts_with('.') && !self.host_only;
        let path = self.path.filter(|path| !path.is_empty());
        let same_site = self.same_site.unwrap_or_default().to_ascii_lowercase();
        Ok(Cookie {
            key: CookieKey {
                domain: if is_wide { domain } else { own },
                path: path.unwrap_or_else(|| site::default_path(url.path()).to_owned()),
                name: self.key,
            },
            value: Some(Secret::new(self.value)),
            expires_at: self.expires.and_then(|ms| {
                let since = Duration::from_millis(ms.try_into().unwrap_or(0));
                UNIX_EPOCH.checked_add(since)
            }),
            host_only: !is_wide,
            secure: self.secure,
            http_only: self.http_only,
            same_site: match &*same_site {
                "strict" => Some(SameSite::Strict),
                "lax" => Some(SameSite::Lax),
                "none" => Some(SameSite::None),
                _ => None,
            },
        })
    }
}

impl From<&Cookie> for script::Cookie {
    fn from(cookie: &Cookie) -> Self {
        let value = cookie.value.as_ref().map(Secret::expose);
        let since = |at: SystemTime| at.duration_since(UNIX_EPOCH).unwrap_or_default();
        let same_site = cookie.same_site.map(|one| match one {
            SameSite::Strict => "strict",
            SameSite::Lax => "lax",
            SameSite::None => "none",
        });
        Self {
            key: cookie.key.name.clone(),
            value: value.unwrap_or_default().to_owned(),
            domain: Some(cookie.key.domain.trim_start_matches('.').to_owned()),
            path: Some(cookie.key.path.clone()),
            secure: cookie.secure,
            http_only: cookie.http_only,
            host_only: cookie.host_only,
            same_site: same_site.map(str::to_owned),
            expires: cookie.expires_at.map(|at| {
                let ms = since(at).as_millis();
                ms.try_into().unwrap_or(i64::MAX)
            }),
        }
    }
}
