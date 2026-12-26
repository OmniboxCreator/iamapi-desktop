//! Secrets d'un élément qui change de place : leur portée contient son chemin (docs/06, section 3).
//!
//! Le coffre peut être fermé, en panne, ou attendre l'utilisateur. Un geste ne l'attend donc jamais : il note dans SQLite ce qui
//! reste à faire. [`Shell::settle`] le fait dès que le coffre répond, au démarrage suivant s'il le faut, et avant tout autre
//! usage d'un secret. Un trajet se fait en entier ou pas du tout : coupé en route, il suffit de recommencer.
//!
//! **Une seule liste pour toutes les collections**, dans l'ordre des gestes : ce qui part de l'une a pu y changer de nom avant.
//! Chaque bout cite l'identité que la collection avait alors : `iamapi.json` peut changer avant que le coffre ne s'ouvre.

use crate::api::{DocId, DocKind, Failure};
use crate::collections::{Inside, Space};
use crate::db::Change;
use crate::document::Moves;
use crate::identity::{OWN, uuid_of};
use crate::secrets::{own, scope, scope_of};
use crate::shell::{Shell, hold};
use iamapi_core::error::Result as CoreResult;
use iamapi_core::store::{self, RelPath};
use iamapi_core::vault::{Attachment, Owner, Vault};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Nom de cette liste dans SQLite.
pub const ROUTES: &str = "trajets";

/// Secrets à changer de portée, ou à oublier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub from: Place,
    /// `None` : les oublier.
    pub to: Option<Place>,
    /// Variables renommées : ancien nom, puis nouveau. Le trajet ne vaut alors que pour elles, dans cette seule portée.
    #[serde(default)]
    names: Vec<(String, String)>,
}

impl Route {
    pub fn new(from: Place, to: Option<Place>) -> Self {
        let names = Vec::new();
        Self { from, to, names }
    }

    /// Variables d'un document, une fois son brouillon fini.
    pub fn followed(place: &Place, Moves { renamed, forgotten }: Moves) -> Vec<Self> {
        let forgotten = forgotten.into_iter().map(|name| (name, String::new()));
        let route = |to: Option<Place>, names: Vec<_>| Self {
            from: place.clone(),
            to,
            names,
        };
        let mut routes = vec![
            route(Some(place.clone()), renamed),
            route(None, forgotten.collect()),
        ];
        // Sans nom, un trajet emporterait toute la portée.
        routes.retain(|route| !route.names.is_empty());
        routes
    }

    /// Nouvelle place de ce secret. `None` : ce trajet ne l'emporte pas.
    fn place(&self, scope: &str, name: &str) -> Option<(String, String)> {
        let to = self.to.as_ref().map_or("", |to| &to.scope);
        if self.names.is_empty() {
            return Some((rerouted(scope, &self.from.scope, to)?, name.to_owned()));
        }
        let mut names = self.names.iter();
        let (_, new) = names.find(|(old, _)| old == name && scope == self.from.scope)?;
        Some((to.to_owned(), new.clone()))
    }
}

/// Une portée, avec toutes celles qu'elle contient.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub home: Home,
    pub scope: String,
}

/// À qui est une portée : le dossier et l'UUID d'une collection, ou de l'application ([`OWN`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Home {
    pub root: PathBuf,
    pub uuid: Uuid,
}

/// Ce que vaut ce chemin, ou cette portée, une fois `from` devenu `to`. `None` : `from` n'y est pour rien.
pub fn rerouted(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;
    (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
}

/// Noms sous lesquels le coffre peut connaître une variable, le bon d'abord. `renamed` : ancien nom, puis nouveau, de celles
/// d'un brouillon ; leur valeur ne les suit qu'à l'enregistrement. Ce qu'une variable retirée a laissé sous le nouveau vient après.
pub fn known_names<'n>(
    renamed: &'n [(String, String)],
    name: &'n str,
) -> impl Iterator<Item = &'n str> {
    let is_leaving = renamed.iter().any(|(old, _)| old == name);
    let old = renamed.iter().find(|(_, new)| new == name);
    let old = old.map(|(old, _)| old.as_str());
    old.into_iter().chain((!is_leaving).then_some(name))
}

/// Secrets d'un élément de l'arbre : un dossier emporte aussi ceux de ses requêtes.
pub fn routes(home: &Home, kind: DocKind, from: &RelPath, to: Option<&RelPath>) -> Vec<Route> {
    let kinds = match kind {
        DocKind::Folder => vec![DocKind::Folder, DocKind::Request],
        kind => vec![kind],
    };
    let place = |kind, path| Place {
        home: home.clone(),
        scope: scope_of(kind, path),
    };
    let route = |kind| Route::new(place(kind, from), to.map(|to| place(kind, to)));
    kinds.into_iter().map(route).collect()
}

impl Shell {
    /// À qui sont les secrets de cette collection en ce moment. `None` : sans identité, elle n'en a aucun.
    pub(crate) fn home(&self, space: &Space, inside: &Inside) -> Option<Home> {
        let Some(root) = &space.root else {
            return Some(self.own_home());
        };
        // Dossier injoignable, ou `iamapi.json` illisible : la dernière identité connue.
        let read = inside.store().map(|store| store.id());
        let uuid = match read {
            Ok(Ok(uuid)) => uuid,
            _ => inside.choices.uuid,
        };
        let uuid = uuid.filter(|uuid| *uuid != OWN)?;
        let root = root.clone();
        Some(Home { root, uuid })
    }

    pub(crate) fn own_home(&self) -> Home {
        Home {
            root: self.data.path().to_owned(),
            uuid: OWN,
        }
    }

    /// Trajets d'un document rangé ailleurs. D'une collection à l'autre, ils passent par le dossier de données : chacun n'attend
    /// ainsi qu'une seule collection.
    pub(crate) fn crossing(&self, id: &DocId, from: Place, to: Place) -> Vec<Route> {
        let own = self.own_home();
        if from.home == to.home || from.home == own {
            return vec![Route::new(from, Some(to))];
        }
        let halfway = Place {
            home: own,
            scope: scope(DocKind::Request, None, id),
        };
        let first = Route::new(from, Some(halfway.clone()));
        vec![first, Route::new(halfway, Some(to))]
    }

    /// Note ces trajets, après les autres, et garde ces lignes avec eux. Rien à faire suivre dans un coffre qui n'existe pas.
    pub(crate) fn note_routes(&self, new: Vec<Route>, lines: Vec<rusqlite::Result<Change>>) {
        let is_useful = self.vault_file().exists();
        self.keep_routes(lines, |routes| {
            routes.extend(new.into_iter().filter(|_| is_useful));
        });
    }

    /// Une collection a changé de dossier, ou d'identité sur réponse de l'utilisateur : ses trajets la suivent, avec ces lignes.
    pub(crate) fn rehome(&self, lines: Vec<rusqlite::Result<Change>>, change: impl Fn(&mut Home)) {
        self.keep_routes(lines, |routes| {
            for route in routes {
                change(&mut route.from.home);
                route.to.iter_mut().for_each(|to| change(&mut to.home));
            }
        });
    }

    /// Change la liste, et la garde d'un seul tenant avec ces lignes.
    fn keep_routes(
        &self,
        mut lines: Vec<rusqlite::Result<Change>>,
        change: impl FnOnce(&mut Vec<Route>),
    ) {
        let mut routes = hold(&self.routes);
        let before = routes.clone();
        change(&mut routes);
        if *routes != before {
            lines.push(Change::note(ROUTES, &*routes));
        }
        self.keep(lines);
    }

    /// Fait suivre ces secrets, sauf ceux qui doivent attendre leur collection. Un trajet ne se fait qu'une fois noté, et le suivant,
    /// ou ce qui se range ensuite, une fois celui-ci rayé : refait au démarrage, il emporterait le secret d'un autre, arrivé là
    /// depuis.
    pub(crate) fn settle(&self) -> Result<(), Failure> {
        let is_waiting = !hold(&self.routes).is_empty();
        let left = match is_waiting {
            true => self.vault(|vault| self.follow_all(vault))?,
            false => Vec::new(),
        };
        for scope in left {
            // Un document jamais enregistré n'a pas de chemin à citer ; sans accès au coffre, il n'a pas eu de secret non plus.
            if let Some((_, path)) = scope.split_once('/').filter(|(kind, _)| *kind != "draft") {
                self.fail(Failure::ui("ui.secrets_left").with("path", path));
            }
        }
        match self.db.catch_up() {
            true => Ok(()),
            false => Err(Failure::ui("ui.draft_storage")),
        }
    }

    /// Même chose, hors de tout usage d'un secret. Un coffre fermé les garde pour plus tard, et son état le dit déjà.
    pub(crate) fn settle_or_tell(&self) {
        if hold(&self.routes).is_empty() || self.if_open(|_| ()).is_none() {
            return;
        }
        if let Err(failure) = self.settle() {
            self.fail(failure);
        }
    }

    /// Le coffre est tenu du début à la fin : aucun autre fil ne joue ces trajets en même temps. Rend les portées qui ne suivront
    /// pas.
    fn follow_all(&self, vault: &mut Vault) -> CoreResult<Vec<String>> {
        let (mut waiting, mut left): (Vec<Route>, _) = (Vec::new(), Vec::new());
        loop {
            let next = hold(&self.routes).get(waiting.len()).cloned();
            let Some(route) = next.filter(|_| self.db.catch_up()) else {
                return Ok(left);
            };
            let from = &route.from;
            // Ce qu'il doit emporter n'est pas encore arrivé.
            let is_early = waiting.iter().filter_map(|before| before.to.as_ref());
            let mut is_early = is_early.filter(|to| to.home == from.home);
            let is_early = is_early.any(|to| rerouted(&to.scope, &from.scope, "").is_some());
            match is_early {
                true => waiting.push(route),
                false => match follow(vault, &route, self.data.path())? {
                    Followed::Waiting => waiting.push(route),
                    followed => {
                        if let Followed::Left = followed {
                            left.push(route.from.scope);
                        }
                        self.keep_routes(Vec::new(), |routes| drop(routes.remove(waiting.len())));
                    }
                },
            }
        }
    }
}

enum Followed {
    Done,
    /// La question « copie ou partage ? » n'a pas de réponse, ou le dossier est parti sans qu'on l'ait rouvert ailleurs.
    Waiting,
    /// Avant cette réponse, une copie n'a pas accès aux secrets : elle n'en donne donc pas à une autre collection. Ils restent
    /// à l'original.
    Left,
}

/// Accès aux secrets d'une collection, même fermée.
enum Access {
    Open(Owner),
    Asked,
    Away,
}

fn follow(vault: &mut Vault, route: &Route, data: &Path) -> CoreResult<Followed> {
    let Route { from, to, names } = route;
    let is_same = |to: &Place| (to.home.uuid, &to.scope) == (from.home.uuid, &from.scope);
    // L'arrivée est le départ, vue de deux clones peut-être.
    if names.is_empty() && to.as_ref().is_some_and(is_same) {
        return Ok(Followed::Done);
    }
    let source = match access(vault, &from.home, data)? {
        Access::Open(owner) => owner,
        Access::Asked if to.as_ref().is_some_and(|to| to.home != from.home) => {
            return Ok(Followed::Left);
        }
        _ => return Ok(Followed::Waiting),
    };
    let target = match to {
        None => None,
        Some(to) => match landing(vault, &to.home, data)? {
            Access::Open(owner) => Some(owner),
            _ => return Ok(Followed::Waiting),
        },
    };
    vault.transfer(&source, target.as_ref(), |scope, name| {
        route.place(scope, name)
    })?;
    Ok(Followed::Done)
}

/// Accès à l'arrivée d'un trajet. Une copie dont l'identité a changé avant la réponse, ou par elle, n'a plus que la nouvelle : la
/// question que ce secret attendait ne se posera plus.
///
/// shortcut: réponse coupée avant d'être gardée, et original effacé avant le démarrage suivant : la copie passe pour lui, et le
/// secret reste sous l'ancienne identité. Noter la réponse avant d'écrire `iamapi.json` si le cas se présente.
fn landing(vault: &mut Vault, home: &Home, data: &Path) -> CoreResult<Access> {
    let found = access(vault, home, data)?;
    let Access::Asked = found else {
        return Ok(found);
    };
    let now = store::Collection::open(&home.root).ok();
    match now.as_ref().and_then(uuid_of) {
        Some(uuid) if uuid != home.uuid => {
            let root = home.root.clone();
            access(vault, &Home { root, uuid }, data)
        }
        _ => Ok(found),
    }
}

/// Sans rien enregistrer : reconnaître un dossier déplacé fait aussi suivre ses brouillons, ce que seul [`Shell::attach`] sait
/// faire.
fn access(vault: &mut Vault, home: &Home, data: &Path) -> CoreResult<Access> {
    if home.uuid == OWN {
        return own(vault, data).map(Access::Open);
    }
    let still_there = |old: &Path| store::holds(old, home.uuid);
    match vault.peek(home.uuid, &home.root, still_there) {
        Ok(Attachment::Copy(_)) => Ok(Access::Asked),
        Ok(
            Attachment::Known(owner)
            | Attachment::New(owner)
            | Attachment::Renewed { owner, .. }
            | Attachment::Moved { owner, .. },
        ) => Ok(Access::Open(owner)),
        // Le dossier est en cause, pas le coffre : les autres collections n'attendent pas.
        Err(_) if !is_readable(&home.root) => Ok(Access::Away),
        Err(error) => Err(error),
    }
}

/// Même exigence que le coffre : un chemin réel, en Unicode.
fn is_readable(root: &Path) -> bool {
    fs::canonicalize(root).is_ok_and(|real| real.to_str().is_some())
}
