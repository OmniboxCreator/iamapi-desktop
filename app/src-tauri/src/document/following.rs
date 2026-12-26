//! Ce que devient un document quand son fichier change de nom, de place ou d'ordre.

use super::{Body, Change, Disk, Document, Draft, Rows, blank, object};
use crate::api::DocState;
use crate::secrets::lines;
use crate::values::{carry, is_same_request, without_held};
use iamapi_core::store::{Hash, RelPath};
use iamapi_core::yaml;
use serde_json::Value;
use std::sync::Arc;

impl Document {
    /// Un collègue a seulement renommé ou reclassé la requête : l'enregistrement prend toujours nom et ordre dans le fichier,
    /// ce n'est donc pas un conflit. En texte, si : il les remettrait comme avant.
    pub(super) fn follow_name(&mut self) {
        let (Some(draft), Some(disk)) = (&mut self.draft, &self.disk) else {
            return;
        };
        let is_form = matches!(draft.body, Body::Value(_));
        let from = draft.file.as_deref();
        if is_form && from.is_some_and(|from| is_same_request(from, &disk.print)) {
            let from = draft.file.replace(disk.print.clone());
            self.rebase(from.as_ref());
        }
    }

    /// Changé de place. Une lecture commencée avant cherchait l'ancienne : elle est dépassée.
    pub fn moved(&mut self, path: RelPath) {
        self.path = Some(path);
        self.version += 1;
    }

    /// Un de nos gestes vient de récrire ce fichier : il y a trouvé `before`, et laissé `after`. Si c'est la version connue ici,
    /// et que rien n'a changé depuis, le brouillon continue de la nouvelle, et y prend ce que le geste a changé : l'enregistrer
    /// le déferait. Sinon un autre programme y a touché, et c'est une relecture comme une autre.
    pub fn advance(&mut self, before: Option<Hash>, after: Hash, now: Disk) {
        let is_known = match (&self.disk, before) {
            (Some(disk), Some(before)) => disk.hash == Some(before),
            (None, None) => self.is_read && self.gone.is_none(),
            _ => false,
        };
        if !is_known || now.hash != Some(after) {
            self.seen(Some(now));
            return;
        }
        let from = self.disk.as_ref().map(|disk| disk.print.clone());
        let was = match &self.disk {
            Some(disk) => disk.value.clone(),
            None => Ok(blank(self.kind, &self.name).into()),
        };
        let change = was.ok().zip(now.value.clone().ok());
        if let Some(draft) = self.draft.as_mut().filter(|draft| draft.file == from) {
            if let Some((was, new)) = &change {
                draft.body.carry(was, new);
            }
            draft.file = Some(now.print.clone());
        }
        self.seen(Some(now));
        self.changed_since(from.as_ref(), change);
        self.rebase(from.as_ref());
    }

    /// L'application est morte pendant un geste qui avait récrit ce fichier, et plus rien ne dit ce qu'il y avait trouvé. Ce que nos
    /// gestes changent y est donc remis comme le brouillon le dit encore : si c'est alors la version dont il part, lui seul y a
    /// touché, et tout se passe comme dans [`Document::advance`]. Sinon, c'est un conflit. Vrai : le brouillon continue.
    pub fn recover(&mut self) -> bool {
        if self.state() != DocState::Conflict {
            return false;
        }
        let (Some(said), Some(now)) = (self.value(), self.disk.clone()) else {
            return false;
        };
        let (Some(text), Ok(value), Some(hash)) = (&now.text, &now.value, now.hash) else {
            return false;
        };
        let was = yaml::patch(text, &as_said(value, &said)).map(Disk::of);
        let (Ok(was), Some(draft)) = (was, &self.draft) else {
            return false;
        };
        // Sans fichier au départ, un dossier montrait celui qu'il n'avait pas encore.
        let blank = || yaml::emit(&blank(self.kind, &self.name)).map(|text| Disk::of(text).print);
        let from = draft.file.clone();
        let base = from.clone().or_else(|| blank().ok()).unwrap_or_default();
        let is_ours = match &draft.body {
            Body::Value(_) => is_same_request(&base, &was.print),
            Body::Text(_) => base == was.print,
        };
        if is_ours {
            let before = from.is_some().then_some(hash);
            self.disk = from.map(|print| Disk {
                print,
                hash: before,
                ..was
            });
            self.advance(before, hash, now);
        }
        is_ours
    }

    /// Une frappe partie de la version `from` ne sait pas ce qu'un geste vient de changer : elle le reprendra en arrivant.
    fn changed_since(&mut self, from: Option<&String>, change: Option<Change>) {
        let issued = self.issued.iter_mut();
        for issued in issued.filter(|issued| issued.file.as_ref() == from) {
            issued.changes.extend(change.clone());
        }
    }

    /// Empreinte de son fichier disparu, si personne n'a touché à ce qui en reste.
    pub fn remains(&self) -> Option<Hash> {
        self.gone.as_ref().filter(|_| self.draft.is_none())?.hash
    }

    /// Un autre élément a pris la place de son fichier disparu : il se range désormais comme s'il n'en avait jamais eu.
    pub fn left_out(&mut self) {
        self.seen(None);
        self.path = None;
    }

    /// Rangé dans un nouveau fichier : `was` est ce que valait la révision `revision`, et `now` ce que le fichier en a fait, avec
    /// son nom et son rang. Tapé depuis, le reste est un brouillon de ce fichier.
    pub fn stored(
        &mut self,
        (path, name): (RelPath, String),
        was: Value,
        now: Disk,
        revision: u32,
    ) {
        let typed = self.draft.take().filter(|_| self.revision != revision);
        let from = self.file().map(|file| file.print.clone());
        let change = now.value.clone().ok().map(|now| (was.into(), now));
        self.changed_since(from.as_ref(), change.clone());
        self.written(now);
        self.moved(path);
        self.name = name;
        let file = self.disk.as_ref().map(|disk| disk.print.clone());
        self.draft = typed.map(|mut draft| {
            if let Some((was, now)) = &change {
                draft.body.carry(was, now);
            }
            Draft { file, ..draft }
        });
        if let Some(whole) = self.draft.as_ref().and_then(|draft| draft.body.value()) {
            self.rows = Rows::new(lines(self.kind, &whole));
        }
    }
}

/// Ce fichier, où ce que nos gestes changent est comme `said` le dit : nom, rang, et environnement cité.
fn as_said(now: &Value, said: &Value) -> Value {
    const CHANGED: [(&str, &str); 5] = [
        ("/info", "name"),
        ("/info", "seq"),
        ("", "name"),
        ("", "extends"),
        ("/extensions/bruno/presets", "defaultEnvironment"),
    ];
    let mut before = now.clone();
    for (parent, key) in CHANGED {
        let fields = before.pointer_mut(parent).and_then(Value::as_object_mut);
        let Some(field) = fields.filter(|fields| fields.contains_key(key)) else {
            continue;
        };
        match said.pointer(parent).and_then(|said| said.get(key)) {
            Some(value) => drop(field.insert(key.to_owned(), value.clone())),
            None => drop(field.shift_remove(key)),
        }
    }
    before
}

impl Body {
    /// Son objet. `None` : ce texte ne se lit pas.
    pub(super) fn value(&self) -> Option<Arc<Value>> {
        match self {
            Self::Value(whole) => Some(without_held(whole)),
            Self::Text(text) => object(yaml::parse(text).ok()?).ok().map(Arc::new),
        }
    }

    /// En texte, seules les lignes concernées changent. Illisible, il reste tel qu'il est tapé.
    pub(super) fn carry(&mut self, before: &Value, after: &Value) {
        match self {
            Self::Value(whole) => carry(Arc::make_mut(whole), before, after),
            Self::Text(text) => {
                let Ok(mut value) = yaml::parse(text) else {
                    return;
                };
                carry(&mut value, before, after);
                if let Ok(carried) = yaml::patch(text, &value) {
                    *text = carried;
                }
            }
        }
    }
}
