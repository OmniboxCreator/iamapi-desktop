//! Cookies : un bocal par collection, un autre pour les requêtes qui n'en ont pas. Une requête reçue par Git ne profite pas de la
//! session d'une autre.

use crate::api::*;
use crate::collections::Space;
use crate::shell::Shell;
use crate::shown::millis;
use iamapi_core::cookies;
use iamapi_core::error::{Code, Error};
use iamapi_core::vault::Secret;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

impl Shell {
    fn jar_of(&self, collection: Option<CollectionId>) -> Result<Arc<Space>, Failure> {
        match collection {
            Some(collection) => self.space(&collection),
            None => Ok(Arc::clone(&self.loose)),
        }
    }

    pub fn cookies_list(&self, collection: Option<CollectionId>) -> Result<Vec<Cookie>, Failure> {
        let kept = self.jar_of(collection)?.jar.list().into_iter();
        let cookies = kept.map(|cookie| Cookie {
            key: CookieKey {
                domain: cookie.key.domain,
                path: cookie.key.path,
                name: cookie.key.name,
            },
            value: None,
            expires_at: cookie.expires_at.map(millis),
            host_only: cookie.host_only,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site: cookie.same_site.map(|site| match site {
                cookies::SameSite::Strict => SameSite::Strict,
                cookies::SameSite::Lax => SameSite::Lax,
                cookies::SameSite::None => SameSite::None,
            }),
        });
        Ok(cookies.collect())
    }

    pub fn cookie_reveal(
        &self,
        collection: Option<CollectionId>,
        key: CookieKey,
    ) -> Result<String, Failure> {
        let value = self.jar_of(collection)?.jar.value(&own(key));
        let value = value.ok_or_else(|| Error::new(Code::CookiesMissing, []))?;
        Ok(value.expose().to_owned())
    }

    pub fn cookie_save(
        &self,
        collection: Option<CollectionId>,
        cookie: Cookie,
        replaces: Option<CookieKey>,
    ) -> Result<(), Failure> {
        let cookie = cookies::Cookie {
            key: own(cookie.key),
            value: cookie.value.map(Secret::new),
            expires_at: cookie.expires_at.and_then(moment),
            host_only: cookie.host_only,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site: cookie.same_site.map(|site| match site {
                SameSite::Strict => cookies::SameSite::Strict,
                SameSite::Lax => cookies::SameSite::Lax,
                SameSite::None => cookies::SameSite::None,
            }),
        };
        let space = self.jar_of(collection)?;
        Ok(space.jar.save(cookie, replaces.map(own).as_ref())?)
    }

    pub fn cookies_delete(
        &self,
        collection: Option<CollectionId>,
        keys: Vec<CookieKey>,
    ) -> Result<(), Failure> {
        let keys: Vec<_> = keys.into_iter().map(own).collect();
        self.jar_of(collection)?.jar.delete(&keys);
        Ok(())
    }
}

fn own(key: CookieKey) -> cookies::CookieKey {
    cookies::CookieKey {
        domain: key.domain,
        path: key.path,
        name: key.name,
    }
}

/// Plus loin que ce que Windows sait dater, un cookie dure jusqu'à la fermeture. Avant 1970, il est expiré, sans plus.
fn moment(millis: i64) -> Option<SystemTime> {
    let span = Duration::from_millis(millis.try_into().unwrap_or_default());
    UNIX_EPOCH.checked_add(span)
}
