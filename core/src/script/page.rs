//! Page qu'un script donne à voir : `bru.visualize('html', …)`, d'où vient `pm.visualizer` de Postman.
//!
//! Le script ne donne qu'un modèle Handlebars et ses données. Le rendu se fait dans la page, voir `js/page.js` : ici, rien n'interprète ce
//! modèle, et les données se masquent valeur par valeur.

use super::wire;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const HANDLEBARS: &str = include_str!("js/handlebars/handlebars.js");
const PAGE: &str = include_str!("js/page.js");

/// Pas de `Debug` : elle porte la réponse.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// Vide : le script retire celle qu'un autre a préparée.
    pub template: String,
    #[serde(serialize_with = "wire::as_text", deserialize_with = "wire::apart")]
    pub data: Value,
    /// Options de Handlebars.
    #[serde(serialize_with = "wire::as_text", deserialize_with = "wire::apart")]
    pub options: Value,
}

impl Page {
    /// Chaque texte, clé et nombre, tel que `show` le laisse voir.
    pub fn shown(self, show: &impl Fn(&str) -> String) -> Self {
        Self {
            template: show(&self.template),
            data: shown(self.data, show),
            options: self.options,
        }
    }

    /// Document entier. `from` : début de l'adresse par laquelle la page demande un fichier d'ailleurs, que suit l'adresse encodée.
    pub fn document(&self, from: &str) -> String {
        let Self {
            template,
            data,
            options,
        } = self;
        let given = json!({ "template": template, "data": data, "options": options, "from": from });
        // Rien n'y ferme ce bloc avant sa fin.
        let given = given.to_string().replace('<', "\\u003c");
        format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><script>{HANDLEBARS}</script>\
             <script type=\"application/json\" id=\"iamapi\">{given}</script><script>{PAGE}</script></head><body></body></html>"
        )
    }
}

fn shown(value: Value, show: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::String(text) => show(&text).into(),
        Value::Number(number) => {
            let text = number.to_string();
            let seen = show(&text);
            if seen == text {
                Value::Number(number)
            } else {
                seen.into()
            }
        }
        Value::Array(items) => items.into_iter().map(|item| shown(item, show)).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter();
            let fields = fields.map(|(name, field)| (show(&name), shown(field, show)));
            Value::Object(fields.collect())
        }
        other => other,
    }
}
