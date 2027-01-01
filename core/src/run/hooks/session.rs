//! Ce que les scripts d'une collection ont écrit, gardé en mémoire d'un envoi au suivant : le jeton d'une connexion sert aux requêtes
//! qui la suivent, comme dans Bruno et Postman. Rien n'en va sur le disque.

use super::*;
use crate::series::Turn;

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
    /// Itération d'une série, et sa ligne de données : des variables d'exécution, sous celles qu'écrivent les scripts.
    iteration: Option<usize>,
    row: Row,
    /// `bru.runner.iterationData`, dès qu'un script l'a changé.
    pub(super) data: Option<Row>,
}

impl Session {
    /// À appeler avant chaque requête d'une série, sur la session de sa file. Au début d'une itération, la ligne de données l'emporte sur
    /// ce que des scripts avaient laissé sous les mêmes noms. Le reste passe d'une requête à l'autre comme d'un envoi à l'autre.
    pub fn begin(&mut self, turn: &Turn) {
        if self.iteration.replace(turn.iteration) != Some(turn.iteration) {
            let row = std::mem::replace(&mut self.row, turn.row.clone());
            let data = self.data.take().unwrap_or_default();
            let is_column = |name: &str| {
                [&row, &data, &turn.row]
                    .iter()
                    .any(|one| one.contains_key(name))
            };
            self.written
                .retain(|(scope, _, name), _| *scope != Scope::Runtime || !is_column(name));
        }
        self.known.clear();
        self.rewritten.clear();
        self.is_chosen = false;
    }

    /// Sans celles qu'un script a retirées par `iterationData.unset`.
    fn columns(&self) -> Row {
        let is_left = |name: &str| {
            self.data
                .as_ref()
                .is_none_or(|data| data.contains_key(name))
        };
        let mut columns = self.row.clone();
        columns.retain(|name, _| is_left(name));
        columns
    }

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

    /// Ajoute à `session` ce que les scripts de cet envoi ont écrit jusqu'ici. Faux : elle n'a plus la place, et rien n'y change. Une file
    /// de série garde plutôt [`Outside::session`], qui porte aussi `iterationData`.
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
        let row = session.columns();
        for (name, value) in &row {
            let value = match column(self.declaration(name).is_secret, name, value) {
                Content::Secret(secret, kind) => VarValue::Secret(secret, kind),
                _ => VarValue::Literal(value.clone()),
            };
            self.lay(name.clone(), value, None);
            self.row.insert(name.clone());
        }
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
            let is_bare = value.is_none() && *scope == Scope::Runtime;
            if !is_here || is_bare && row.contains_key(name) {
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
        inputs.row = row;
        self.inputs = Some(inputs);
    }
}

/// Ce que l'envoi en cours savait de ses secrets ne passe pas à la requête suivante de la file, comme entre deux envois.
#[test]
fn a_lane_hands_over_what_two_sends_would() {
    let mut session = Session {
        saw_secret: true,
        known: vec![Secret::new("S3cret-du-coffre")],
        is_chosen: true,
        rewritten: [(("collection".into(), "cle".into()), None)].into(),
        ..Session::default()
    };
    session.begin(&Turn {
        iteration: 0,
        iterations: 1,
        row: Row::new(),
    });
    assert!(session.known.is_empty() && session.rewritten.is_empty());
    assert!(!session.is_chosen && session.saw_secret);
}
