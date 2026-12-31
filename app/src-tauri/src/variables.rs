//! Variables visibles depuis un document, et la valeur d'un secret sur un geste explicite.

use crate::api::*;
use crate::collections::{MANIFEST, Space, still};
use crate::reading::{Cited, Part, Reading, Subject};
use crate::secrets::{employed_texts, lines};
use crate::shell::Shell;
use crate::shown::origin;
use iamapi_core::run::Source;
use iamapi_core::store::RelPath as StorePath;
use iamapi_core::vars;
use iamapi_core::vault::Secret;
use serde_json::Value;
use std::collections::HashMap;

impl Shell {
    pub fn variables_list(&self, doc: DocId) -> Result<Vec<Variable>, Failure> {
        let space = self.place(&doc)?;
        let _unmoved = still(&space.moving);
        let (subject, context, _) = self.case(&space, &doc, &Cited::default(), Part::Parents)?;
        // Une lecture par document, pas une par variable : un environnement peut en avoir mille.
        let mut written: HashMap<String, HashMap<String, String>> = HashMap::new();
        let variables = context.variables().into_iter().map(|mut listed| {
            // Elle se modifierait dans un fichier dont la valeur ne sert pas.
            if listed.by_script {
                listed.origin = vars::Origin::Runtime;
            }
            let place = format!("{:?}", listed.origin);
            let texts = written
                .entry(place)
                .or_insert_with(|| self.written_in(&space, &doc, &subject, &listed.origin));
            let is_from_file = !listed.secret && !listed.by_script;
            let written = texts.get(&listed.name).filter(|_| is_from_file).cloned();
            Variable {
                written: written.or_else(|| listed.value.clone()),
                origin: origin(&listed.origin, &subject),
                shadows: listed
                    .shadows
                    .iter()
                    .map(|at| origin(at, &subject))
                    .collect(),
                name: listed.name,
                value: listed.value,
                secret: listed.secret,
                missing: listed.missing,
            }
        });
        Ok(variables.collect())
    }

    /// Valeurs que ce niveau écrit, telles quelles : ce sont elles qui se modifient. La résolue effacerait les `{{…}}` qu'elles
    /// citent.
    fn written_in(
        &self,
        space: &Space,
        doc: &DocId,
        subject: &Subject,
        origin: &vars::Origin,
    ) -> HashMap<String, String> {
        let reading = Reading::new(self, space, doc);
        let read = |path: Option<StorePath>| reading.document(&path?).ok().flatten();
        let (kind, file) = match origin {
            vars::Origin::Request | vars::Origin::Runtime => {
                (DocKind::Request, Some(Value::clone(&subject.value)))
            }
            vars::Origin::Folder(at) => (DocKind::Folder, read(at.path.join("folder.yml").ok())),
            vars::Origin::Environment(at) => (DocKind::Environment, read(Some(at.path.clone()))),
            vars::Origin::Global => return HashMap::new(),
            vars::Origin::Collection => (DocKind::Collection, read(StorePath::new(MANIFEST).ok())),
        };
        file.map(|file| employed_texts(lines(kind, &file)))
            .unwrap_or_default()
    }

    pub fn secret_reveal(&self, doc: DocId, name: String) -> Result<String, Failure> {
        let value = self.revealed(&doc, &name)?;
        Ok(value.expose().to_owned())
    }

    /// Sans que la valeur passe par la webview.
    pub fn secret_copy(&self, doc: DocId, name: String) -> Result<(), Failure> {
        let value = self.revealed(&doc, &name)?;
        match self.host.copy(value.expose(), true) {
            true => Ok(()),
            false => Err(Failure::ui("ui.clipboard")),
        }
    }

    /// Valeur que ce nom a ici, donc celle d'un niveau plus fort s'il y en a un ; ou celle qu'un repère `$masked:…` cache.
    fn revealed(&self, doc: &DocId, name: &str) -> Result<Secret, Failure> {
        let space = self.place(doc)?;
        if let Some(pointer) = name.strip_prefix("$masked:") {
            let mut inside = self.ready(&space)?;
            return match self.opened(&mut inside, doc)?.marked(pointer) {
                Some(Value::String(text)) => Ok(Secret::new(text)),
                Some(other) => Ok(Secret::new(other.to_string())),
                None => Err(Failure::ui("ui.secret_lost").on(pointer)),
            };
        }
        let read = || {
            let _unmoved = still(&space.moving);
            let (_, context, refusal) = self.case(&space, doc, &Cited::default(), Part::Parents)?;
            Ok((context.value(&format!("{{{{{name}}}}}")), refusal))
        };
        let value = self.insist(&space, read, |(value, refusal)| {
            value.is_none() && refusal.is_some()
        })?;
        value
            .map(Secret::new)
            .ok_or_else(|| Failure::ui("request.missing_variables").with("names", name))
    }
}
