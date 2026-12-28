//! Secrets externes d'une requête : lesquels lire, et où ranger leur valeur.

use super::load::MAX_LOCATION;
use super::{Context, Prepared, Source, Target};
use crate::error::{Code, Error, Result};
use crate::external::{Access, Failure, Reader, Wanted};
use crate::request::{self, Defaults};
use crate::vars::{self, EXTERNAL, Missing, Origin, Rendered};
use crate::vault::Secret;
use std::collections::HashSet;

impl Context {
    /// Comme [`Context::load`], pour un appelant qui traite [`Context::wanted`] avant de proposer une saisie.
    /// Aucun coffre externe n'est contacté avant [`Context::fetch`].
    pub fn load_with_external(source: &dyn Source, target: &Target) -> Result<Self> {
        super::load::load(source, target, true, false)
    }

    /// Secret externe que désigne cette variable, au nom et à l'origine que rendent [`Context::variables`] et
    /// `Resolved::missing`. Sans valeur, il n'est pas à saisir : il sera lu à l'envoi.
    pub fn external(&self, name: &str, origin: &Origin) -> Option<&Wanted> {
        let name = name.strip_prefix(EXTERNAL).unwrap_or(name);
        let (declared, wanted) = self.externals.get(name)?;
        (declared == origin).then_some(wanted)
    }

    pub(super) fn pending(&self, one: &Missing) -> Option<&Wanted> {
        self.external(&one.name, one.origin.as_ref()?)
    }

    /// Le coffre de ce poste donnerait-il une valeur à cette variable ? Un secret externe n'y est pas, mais son emplacement peut citer
    /// un secret qui y est.
    pub(super) fn needs_vault(&self, missing: &Missing) -> bool {
        let is_local = |one: &Missing| one.secret && self.pending(one).is_none();
        match self.pending(missing) {
            Some(wanted) => {
                let location = self.located(&wanted.location);
                location.is_ok_and(|location| location.missing.iter().any(is_local))
            }
            None => missing.secret,
        }
    }

    /// Emplacement, ses variables remplacées par leur valeur.
    fn located(&self, written: &str) -> Result<Rendered> {
        self.placing
            .as_ref()
            .unwrap_or(&self.scopes)
            .render(written)
    }

    /// Ce secret, à l'endroit où le lire, et le même tel qu'il se montre : un emplacement qui cite un secret reste comme il est écrit.
    fn placed(&self, wanted: &Wanted) -> Result<(Wanted, Wanted)> {
        let location = self.located(&wanted.location)?;
        if !location.missing.is_empty() {
            let names = [("names", request::names(&location.missing))];
            return Err(Error::new(Code::RequestMissingVariables, names));
        }
        if location.text.len() > MAX_LOCATION {
            return Err(Error::new(Code::ExternalLocation, []));
        }
        let placed = Wanted {
            location: location.text,
            ..wanted.clone()
        };
        let shown = match location.uses.iter().any(|one| one.secret) {
            true => wanted.clone(),
            false => placed.clone(),
        };
        Ok((placed, shown))
    }

    /// Un environnement en déclare que cette version ne saura pas lire : autre fournisseur, ou ligne illisible.
    pub fn has_unserved_external(&self) -> bool {
        self.has_unserved_external
    }

    /// Secrets externes que cette requête emploie, et qui n'ont pas encore été lus, leur emplacement tel qu'écrit. Vide : rien à
    /// lire, donc personne à contacter.
    ///
    /// shortcut: la phrase de passe d'un certificat écrit pour un autre hôte n'y est pas ; si une redirection ou un serveur de jetons y
    /// mène, l'envoi s'arrête en nommant cette variable. À lever si une équipe range ces phrases de passe dans un coffre externe.
    pub fn wanted(&self, prepared: &Prepared) -> Vec<Wanted> {
        let mut known = HashSet::new();
        let missing = prepared.resolved.missing.iter();
        let found = missing.filter_map(|one| self.pending(one));
        found
            .filter(|one| known.insert(&one.name))
            .cloned()
            .collect()
    }

    /// Lit ces secrets et leur donne leur valeur. [`Context::prepare`] est à refaire ensuite. Ceux qui n'ont pas pu être lus restent
    /// sans valeur, et l'envoi les refuse ; une clé absente d'un secret bien lu compte aussi.
    pub async fn fetch(
        &mut self,
        wanted: &[Wanted],
        reader: &Reader,
        access: &Access<'_>,
    ) -> Vec<Failure> {
        let mut failures = Vec::new();
        let (mut asked, mut shown) = (Vec::new(), Vec::new());
        for one in wanted {
            match self.placed(one) {
                Ok((placed, one)) => {
                    asked.push(placed);
                    shown.push(one);
                }
                Err(error) => failures.push(failure(one, access, error)),
            }
        }
        let mut known = Vec::new();
        for (one, read) in shown.iter().zip(reader.read(access, &asked).await) {
            let secret = match read {
                Ok(secret) => secret,
                Err(error) => {
                    failures.push(failure(one, access, error));
                    continue;
                }
            };
            let Some((origin, _)) = self.externals.get(&one.name) else {
                continue;
            };
            self.scopes.fill(origin, &one.name, &secret);
            // Avec chaque texte qu'il contient, et leur forme échappée.
            let whole = format!("{{{{{EXTERNAL}{}}}}}", one.name);
            let whole = self.scopes.render(&whole).map(|whole| whole.secrets);
            let is_shown = |one: &Secret| !one.expose().trim().is_empty();
            self.read
                .extend(whole.into_iter().flatten().filter(is_shown));
            known.push(one);
        }
        failures.extend(self.absent_keys(&known, access));
        failures
    }

    /// Clés que la requête cite et que ces secrets, lus, n'ont pas.
    fn absent_keys(&self, read: &[&Wanted], access: &Access<'_>) -> Vec<Failure> {
        let defaults: &Defaults = access.defaults;
        let Ok(prepared) = self.prepare(defaults) else {
            // L'appelant recevra cette erreur en refaisant la même chose.
            return Vec::new();
        };
        let missing = prepared.resolved.missing.iter();
        let absent = missing.filter_map(|one| {
            let cited = one.name.strip_prefix(EXTERNAL).unwrap_or(&one.name);
            let (name, key) = self.scopes.external(cited)?;
            let wanted = read.iter().find(|read| read.name == name && !one.secret)?;
            let key = vars::keys(key).join(".").chars().take(255).collect();
            Some(failure(
                wanted,
                access,
                Error::new(Code::ExternalKey, [("key", key)]),
            ))
        });
        absent.collect()
    }
}

fn failure(wanted: &Wanted, access: &Access<'_>, error: Error) -> Failure {
    Failure {
        wanted: wanted.clone(),
        account: access.chosen(wanted),
        error,
    }
}
