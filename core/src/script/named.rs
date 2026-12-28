//! Requêtes désignées par `bru.runRequest`.

use super::Outgoing;
use crate::error::{Code, Error, Result};
use crate::request::{Body, Defaults, Proxy, Resolved};
use crate::run::{Context, Source, Target};
use crate::store::{Collection, RelPath};
use crate::vault::Secret;
use serde_json::Value;
use std::path::Path;

/// Un script isolé peut lire la collection de son dossier, sans identité de coffre.
struct Local(Collection);

impl Source for Local {
    fn document(&self, path: &RelPath) -> Result<Option<Value>> {
        match self.0.read(path) {
            Ok(file) => Ok(Some(file.value)),
            Err(error) if error.code == Code::StoreMissing => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn secret(&self, _: &str, _: &str) -> Result<Option<Secret>> {
        Ok(None)
    }
}

impl Outgoing {
    /// Prépare une requête HTTP autonome de la collection du script, sans exécuter ses scripts.
    pub fn named(root: &Path, path: &str, defaults: &Defaults) -> Result<Resolved> {
        let denied = || Error::new(Code::ScriptRestricted, []);
        if path.len() > 4096 || path.split('/').count() > crate::store::MAX_DEPTH {
            return Err(denied());
        }
        let local = Local(Collection::open(root)?);
        local.0.read(&RelPath::new("opencollection.yml")?)?;
        let name = path.strip_suffix(".yml").unwrap_or(path);
        let file = RelPath::new(&format!("{name}.yml"))?;
        let request = local.0.read_script_request(&file)?;
        let parsed = crate::model::Request::from_value(&request);
        if parsed.value.kind() != "http" {
            return Err(denied());
        }
        let target = Target {
            path: Some(&file),
            request: &request,
            environment: None,
        };
        let prepared = Context::load(&local, &target)?.prepare(defaults)?;
        prepared.check()?;
        let mut resolved = prepared.resolved;
        let sensitive = crate::convert::is_telling;
        let url = url::Url::parse(&resolved.url).map_err(|_| denied())?;
        if !prepared.ignored.is_empty()
            || resolved.auth.is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query_pairs().any(|(name, _)| sensitive(&name))
            || !matches!(resolved.body, Body::Empty | Body::Bytes(_))
            || resolved
                .headers
                .iter()
                .any(|header| header.sensitive || sensitive(&header.name))
            || !resolved.recipients.is_empty()
            || resolved.grant.is_some()
            || resolved.login.is_some()
            || resolved.signing.is_some()
            || !resolved.certificates.is_empty()
            || !matches!(resolved.proxy, Proxy::System | Proxy::Off)
            || !resolved.settings.verify_tls
        {
            return Err(denied());
        }
        resolved.settings.forward_auth = false;
        resolved.settings.timeout = defaults.timeout;
        resolved.settings.redirects = resolved
            .settings
            .redirects
            .map(|count| count.min(defaults.max_redirects));
        Ok(resolved)
    }
}
