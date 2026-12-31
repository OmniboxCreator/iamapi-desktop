//! Ce que les scripts d'une collection ont écrit, gardé en mémoire d'un envoi au suivant : le jeton d'une connexion sert aux requêtes
//! qui la suivent, comme dans Bruno et Postman. Rien n'en va sur le disque.

use super::*;

/// Octets et nombre de valeurs gardées.
const MAX_BYTES: usize = 1 << 20;
const MAX_VALUES: usize = 1024;

/// Portée, dossier ou requête à qui elle est (vide pour les autres portées), nom.
type Place = (Scope, String, String);

/// Pas de `Debug` : des valeurs peuvent être secrètes.
#[derive(Clone, Default)]
pub struct Session {
    /// `None` : supprimée par un script, à une portée où un fichier la déclare.
    written: BTreeMap<Place, Option<Written>>,
    pub(super) saw_secret: bool,
    /// Secrets que les scripts de l'envoi en cours ont pu lire, pour reconnaître dans la requête suivante la valeur qui en contient un.
    /// Seulement dans [`Outside::session`] : [`Hooks::keep`] ne les garde pas d'un envoi à l'autre.
    pub(super) known: Vec<Secret>,
    /// Un script qui a vu un secret a choisi d'appeler cette requête : parmi cent, laquelle part en dit déjà quelque chose.
    pub(super) is_chosen: bool,
    /// Secrets que des scripts ont changés au coffre, par portée et nom, à relire par la requête qui a appelé la leur. Transitoire aussi.
    pub(super) rewritten: BTreeMap<(String, String), Option<Secret>>,
}

impl Session {
    pub fn is_empty(&self) -> bool {
        self.written.is_empty()
    }

    fn fits(&self) -> bool {
        let size = |(_, _, name): &Place, value: &Option<Written>| {
            name.len() + value.as_ref().map_or(0, |one| one.value.to_string().len())
        };
        let bytes: usize = self.written.iter().map(|(at, value)| size(at, value)).sum();
        bytes <= MAX_BYTES && self.written.len() <= MAX_VALUES
    }
}

impl Hooks {
    pub fn wrote(&self) -> bool {
        !self.written.is_empty() || !self.kept.is_empty()
    }

    /// Ajoute à `session` ce que les scripts de cet envoi ont écrit jusqu'ici. Faux : elle n'a plus la place, et rien n'y change.
    pub fn keep(&self, session: &mut Session) -> bool {
        let mut next = session.clone();
        next.saw_secret |= self.saw_secret;
        self.uncover(&mut next, &self.kept);
        for ((scope, name), value) in &self.written {
            let place = (*scope, self.owner(*scope), name.clone());
            // Aucun fichier ne déclare une variable d'exécution : supprimée, il n'en reste rien.
            if value.is_none() && *scope == Scope::Runtime {
                next.written.remove(&place);
            } else {
                next.written.insert(place, value.clone());
            }
        }
        let fits = next.fits();
        if fits {
            *session = next;
        }
        fits
    }

    /// Le coffre a de ces secrets une valeur plus récente que celle qu'un script avait mise à leur place.
    pub(super) fn uncover<'k>(
        &self,
        session: &mut Session,
        kept: impl IntoIterator<Item = &'k (Scope, String)>,
    ) {
        for (scope, name) in kept {
            let place = (*scope, self.owner(*scope), name.clone());
            session.written.remove(&place);
        }
    }

    /// Ajoute ce que le script en cours a écrit. Faux : `session` n'a plus la place.
    pub(super) fn add(&self, session: &mut Session, changes: Vec<script::Change>) -> bool {
        for one in changes {
            let place = (one.scope, self.owner(one.scope), one.name);
            let value = one.value.map(|value| Written::new(value, &session.known));
            session.written.insert(place, value);
        }
        session.fits()
    }

    /// Ce qu'une requête appelée a changé, parmi les variables que cette requête-ci peut lire.
    pub(super) fn changes_between(&self, before: &Session, after: &Session) -> Vec<script::Change> {
        let is_here = |(scope, owner, _): &Place| *owner == self.owner(*scope);
        let written = after.written.iter();
        let written = written.filter(|(place, value)| before.written.get(place) != Some(value));
        let removed = before.written.keys();
        let removed = removed.filter(|place| !after.written.contains_key(place));
        let all = written.map(|(place, value)| (place, value.as_ref()));
        let all = all.chain(removed.map(|place| (place, None)));
        let changes = all.filter(|(place, _)| is_here(place));
        let changes = changes.map(|((scope, _, name), value)| script::Change {
            scope: *scope,
            name: name.clone(),
            value: value.map(|one| one.value.clone()),
            secret: value.is_some_and(|one| one.is_secret),
        });
        changes.collect()
    }

    fn owner(&self, scope: Scope) -> String {
        let owner = match scope {
            Scope::Folder => self.folder.as_ref().map(|folder| &folder.path),
            Scope::Request => Some(&self.file),
            _ => None,
        };
        owner.map(ToString::to_string).unwrap_or_default()
    }
}

impl Context {
    /// Reprend ce que des scripts ont écrit lors des envois d'avant. À appeler avant [`Context::hooks`].
    pub fn resume(&mut self, session: &Session) {
        let Some(mut inputs) = self.inputs.take() else {
            return;
        };
        let folder = self
            .folders
            .last()
            .map(|(folder, _)| folder.path.to_string());
        let own = inputs.path.as_ref().map(ToString::to_string);
        self.scopes.scripts_saw_secret |= session.saw_secret;
        self.touched.known.clone_from(&session.known);
        self.touched.is_chosen = session.is_chosen;
        let mut changed = BTreeSet::new();
        for ((scope, owner, name), value) in &session.written {
            let is_here = match scope {
                Scope::Folder => folder.as_ref() == Some(owner),
                Scope::Request => own.as_ref() == Some(owner),
                _ => true,
            };
            if !is_here {
                continue;
            }
            let is_declared = self.declaration(name).is_secret;
            let value = value.as_ref();
            let value = value.map(|one| content(is_declared || one.is_secret, name, &one.value));
            write(&mut inputs.variables, *scope, name, value);
            inputs.scripted.insert((*scope, name.clone()));
            changed.insert(name.clone());
        }
        let environment = inputs.environment.clone();
        self.sync(
            (&inputs.variables, &inputs.places),
            &inputs.scripted,
            environment.as_ref(),
            &changed,
        );
        self.inputs = Some(inputs);
    }
}
