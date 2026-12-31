//! Scripts d'une collection Postman.
//!
//! Le JavaScript de l'utilisateur est gardé ; seuls les appels de Postman y sont remplacés ([`calls`]). Aucun script lisible n'est
//! perdu : celui qui emploie un appel sans équivalent est repris en commentaire, et le rapport dit ce qu'il reste à adapter. Une valeur
//! secrète écrite dans un script part au coffre, où il la lit. L'import n'exécute rien et n'ouvre aucune adresse.

mod calls;
mod names;
mod rules;
mod secrets;
mod tokens;

use super::{Hider, TESTS, text, vault};
use crate::error::{Code, Error};
use crate::model::{Script, ScriptType};
use serde_json::Value;

/// Seul appel que l'utilisateur adapte en un mot : le chemin de la requête, au lieu d'un identifiant que Postman n'exporte pas.
const RUN_REQUEST: &str = "pm.execution.runRequest";

/// Au-delà, un script n'est pas repris.
const MAX_LENGTH: usize = 1 << 20;

pub(super) struct Event {
    /// Nom de l'onglet chez Postman.
    pub name: &'static str,
    /// Tel qu'écrit jusqu'à [`adapt`]. `None` : rien n'en est repris.
    pub script: Option<Script>,
    pub reasons: Vec<Error>,
    is_disabled: bool,
}

/// Scripts qui contiennent du code.
pub(super) fn read(events: &Value) -> Vec<Event> {
    let events = events.as_array().into_iter().flatten();
    events.filter_map(event).collect()
}

fn event(event: &Value) -> Option<Event> {
    let script = &event["script"];
    let lines = script["exec"]
        .as_array()
        .map_or(std::slice::from_ref(&script["exec"]), Vec::as_slice);
    let code = lines.iter().map(text).collect::<Vec<_>>().join("\n");
    let is_remote = !text(&script["src"]).trim().is_empty();
    if !is_remote && code.trim().is_empty() {
        return None;
    }
    let (name, kind) = match event["listen"].as_str() {
        Some("prerequest") => ("Pre-request", ScriptType::BeforeRequest),
        _ => (TESTS, ScriptType::AfterResponse),
    };
    let is_known = matches!(event["listen"].as_str(), Some("prerequest" | "test"))
        && (script["type"].is_null() || script["type"] == "text/javascript");
    let is_taken = is_known && !is_remote && code.len() <= MAX_LENGTH;
    let is_on = |value: &Value| matches!(value, Value::Null | Value::Bool(false));
    Some(Event {
        name,
        reasons: match is_taken {
            true => Vec::new(),
            false => vec![Error::new(Code::ImportScript, [("name", name.to_owned())])],
        },
        script: is_taken.then(|| Script {
            kind: Some(kind),
            code: code.into(),
            disabled: false,
        }),
        is_disabled: !is_on(&event["disabled"]) || !is_on(&script["disabled"]),
    })
}

/// Traduit sur place les scripts de `value`, tirés de `events`. `request_id` : identifiant de la requête dans la source.
pub(super) fn adapt(
    events: &mut [Event],
    value: &mut Value,
    block: &str,
    request_id: Option<&str>,
    hider: &mut Hider,
) {
    let rows = value
        .get_mut(block)
        .and_then(|block| block.get_mut("scripts"));
    let rows = rows.and_then(Value::as_array_mut).into_iter().flatten();
    for (event, row) in events
        .iter_mut()
        .filter(|event| event.script.is_some())
        .zip(rows)
    {
        let is_after = event.name == TESTS;
        let (code, reasons) =
            translate(event.name, text(&row["code"]), is_after, request_id, hider);
        let is_told = [Code::ImportScriptVault, Code::ImportVaultComputed];
        let runs = reasons.iter().all(|one| is_told.contains(&one.code));
        row["code"] = match runs && !event.is_disabled {
            true => code,
            false => commented(&code),
        }
        .into();
        // Remplacées, pas ajoutées : une requête trop lourde est écrite deux fois.
        event.reasons = reasons;
    }
}

fn translate(
    name: &str,
    code: String,
    is_after: bool,
    request_id: Option<&str>,
    hider: &mut Hider,
) -> (String, Vec<Error>) {
    let name = ("name", name.to_owned());
    let unreadable = |code, name| (code, vec![Error::new(Code::ImportScriptSyntax, [name])]);
    let hidden = match tokens::read(&code) {
        Some(source) => secrets::hide(&code, &source, hider),
        // Rien ne dit alors ce qui est une chaîne : tout le texte est regardé comme une phrase.
        None => {
            let hidden = hider.literals(&[(None, &code)]).remove(0);
            return unreadable(hidden.unwrap_or(code), name);
        }
    };
    let mut reasons = Vec::new();
    if let Some(hidden) = &hidden {
        let reason = match hidden.is_whole {
            true => Code::ImportScriptVault,
            false => Code::ImportScriptSecret,
        };
        reasons.push(Error::new(reason, [name.clone()]));
    }
    let code = hidden.map_or(code, |hidden| hidden.code);
    let Some(source) = tokens::read(&code) else {
        return unreadable(code, name);
    };
    let translation = calls::Translator::new(&code, &source, is_after, request_id).run();
    if translation.vault.contains(&None) {
        reasons.push(Error::new(Code::ImportVaultComputed, [name.clone()]));
    }
    hider.vault.extend(translation.vault.into_iter().flatten());
    if translation.unknown.is_empty() {
        return (translation.code, reasons);
    }
    let calls = translation.unknown.join(", ");
    let code = format!("IamApi: {calls}\n{}", translation.code);
    let is_called = calls.contains(RUN_REQUEST);
    reasons.push(Error::new(
        Code::ImportScriptCalls,
        [name.clone(), ("calls", calls)],
    ));
    if is_called {
        reasons.push(Error::new(Code::ImportScriptRequest, [name]));
    }
    (code, reasons)
}

/// Chaque ligne en commentaire : ni Bruno ni IamApi ne l'exécutent, et l'utilisateur garde son code.
fn commented(code: &str) -> String {
    let lines = code.split_inclusive(['\n', '\u{2028}', '\u{2029}']);
    // `\r` seul finit aussi une ligne pour JavaScript.
    let lines =
        lines.map(|line| format!("// {}", line.replace("\r\n", "\n").replace('\r', "\n// ")));
    lines.collect()
}
