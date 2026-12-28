//! Traduction fermée. Une instruction inconnue écarte tout le script.
//! Seuls des noms validés et des entiers validés entrent dans le code produit.
//! L'import n'exécute rien et n'ouvre aucune adresse.

use super::{TESTS, text};
use crate::model::{Script, ScriptType};
use serde_json::Value;

pub(super) struct Event {
    pub name: &'static str,
    pub script: Option<Script>,
}

pub(super) fn read(events: &Value) -> Vec<Event> {
    events
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(event)
        .collect()
}

fn event(event: &Value) -> Option<Event> {
    let script = &event["script"];
    let lines = script["exec"]
        .as_array()
        .map_or(std::slice::from_ref(&script["exec"]), Vec::as_slice);
    let remote = !text(&script["src"]).trim().is_empty();
    if !remote && lines.iter().all(|v| text(v).trim().is_empty()) {
        return None;
    }
    let name = if event["listen"] == "prerequest" {
        "Pre-request"
    } else {
        TESTS
    };
    let script = if remote {
        None
    } else {
        translate(event, lines)
    };
    Some(Event { name, script })
}

fn translate(event: &Value, lines: &[Value]) -> Option<Script> {
    let kind = match event["listen"].as_str()? {
        "prerequest" => ScriptType::BeforeRequest,
        "test" => ScriptType::AfterResponse,
        _ => return None,
    };
    let script = &event["script"];
    if !matches!(&script["type"], Value::Null) && script["type"] != "text/javascript" {
        return None;
    }
    for disabled in [&event["disabled"], &script["disabled"]] {
        if !matches!(disabled, Value::Null | Value::Bool(false)) {
            return None;
        }
    }
    let source = lines
        .iter()
        .map(Value::as_str)
        .collect::<Option<Vec<_>>>()?
        .join("\n");
    if source.len() > 64 * 1024 {
        return None;
    }
    let mut input = Input(source.trim());
    let mut code = Vec::new();
    while !input.0.is_empty() {
        let statement = if input.take("pm.test") {
            if kind != ScriptType::AfterResponse {
                return None;
            }
            input.test()?
        } else {
            input.assignment(kind)?
        };
        code.push(statement);
        if !input.take(";") && !input.0.is_empty() {
            return None;
        }
    }
    // getBody rend le texte brut si le JSON est invalide. Ne pas en lire les caractères comme un tableau.
    if code
        .iter()
        .any(|statement| statement.contains("jsonBody()"))
    {
        code.insert(0, "const jsonBody = () => { const body = res.getBody(); expect(body).to.be.json; return body; };".into());
    }
    Some(Script {
        kind: Some(kind),
        code: code.join("\n").into(),
        disabled: false,
    })
}

struct Input<'a>(&'a str);
impl<'a> Input<'a> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest.trim_start();
            true
        } else {
            false
        }
    }

    fn need(&mut self, token: &str) -> Option<()> {
        self.take(token).then_some(())
    }

    fn quoted(&mut self) -> Option<&'a str> {
        let quote = self.0.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let (name, rest) = self.0[1..].split_once(quote)?;
        if name.len() > 200
            || name
                .chars()
                .any(|c| !c.is_alphanumeric() && !" _-.!?".contains(c))
        {
            return None;
        }
        self.0 = rest.trim_start();
        Some(name)
    }

    fn test(&mut self) -> Option<String> {
        self.need("(")?;
        let name = self.quoted()?;
        self.need(",")?;
        let function = self.take("function");
        self.need("(")?;
        self.need(")")?;
        if !function {
            self.need("=>")?;
        }
        let block = self.take("{");
        if function && !block {
            return None;
        }
        let assertion = self.assertion()?;
        if block {
            self.take(";");
            self.need("}")?;
        }
        self.need(")")?;
        let label = Value::String(name.into());
        Some(format!("test({label}, () => {assertion});"))
    }

    fn assertion(&mut self) -> Option<String> {
        if self.take("pm.response.to.have.header") {
            self.need("(")?;
            let name = self.quoted()?;
            if name.is_empty() || name.contains([' ', '?']) || !name.is_ascii() {
                return None;
            }
            self.need(")")?;
            let key = Value::String(name.to_ascii_lowercase());
            return Some(format!(
                "expect(res.getHeaders()).to.have.own.property({key})"
            ));
        }
        let (actual, comparison) = if self.take("pm.response.to.have.status") {
            ("res.getStatus()".to_owned(), "equal")
        } else {
            self.need("pm.expect")?;
            self.need("(")?;
            let actual = self.response()?;
            self.need(")")?;
            let comparison = if self.take(".to.be.below") {
                "below"
            } else if self.take(".to.be.above") {
                "above"
            } else {
                self.need(".to.equal")?;
                "equal"
            };
            (actual, comparison)
        };
        self.need("(")?;
        let expected = self.number()?;
        if actual == "res.getStatus()" && comparison == "equal" && !(100..600).contains(&expected) {
            return None;
        }
        self.need(")")?;
        Some(format!("expect({actual}).to.{comparison}({expected})"))
    }

    fn number(&mut self) -> Option<u32> {
        let digits = self.0.split(|c: char| !c.is_ascii_digit()).next()?;
        if digits.len() > 1 && digits.starts_with('0') {
            return None;
        }
        self.0 = self.0[digits.len()..].trim_start();
        digits.parse().ok()
    }

    fn response(&mut self) -> Option<String> {
        if self.take("pm.response.code") {
            return Some("res.getStatus()".into());
        }
        if self.take("pm.response.responseTime") {
            return Some("res.getResponseTime()".into());
        }
        self.need("pm.response.json()")?;
        let mut value = "jsonBody()".to_owned();
        loop {
            if self.take("[") {
                let index = self.number()?;
                self.need("]")?;
                value.push('[');
                value.push_str(&index.to_string());
                value.push(']');
            } else if self.take(".") {
                let key = self
                    .0
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .next()?;
                if !key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    || matches!(key, "constructor" | "prototype" | "__proto__")
                {
                    return None;
                }
                self.0 = self.0[key.len()..].trim_start();
                value.push('.');
                value.push_str(key);
            } else {
                return Some(value);
            }
        }
    }

    fn scope(&mut self) -> Option<&'static str> {
        if self.take("pm.environment.") {
            Some("EnvVar")
        } else if self.take("pm.collectionVariables.") {
            Some("CollectionVar")
        } else if self.take("pm.globals.") {
            Some("GlobalEnvVar")
        } else {
            None
        }
    }

    fn key(&mut self) -> Option<Value> {
        self.need("(")?;
        let name = self.quoted()?;
        crate::script::valid_name(name).then(|| Value::String(name.into()))
    }

    fn assignment(&mut self, kind: ScriptType) -> Option<String> {
        // pm.variables.get parcourt plusieurs portées et ne correspond pas à bru.getVar.
        let scope = if self.take("pm.variables.") {
            "Var"
        } else {
            self.scope()?
        };
        if self.take("unset") {
            let key = self.key()?;
            self.need(")")?;
            return Some(format!("bru.delete{scope}({key});"));
        }
        self.need("set")?;
        let key = self.key()?;
        self.need(",")?;
        let value = if self.take("Date.now()") {
            "Date.now()".to_owned()
        } else if let Some(from) = self.scope() {
            self.need("get")?;
            let name = self.key()?;
            self.need(")")?;
            format!("bru.get{from}({name})")
        } else if kind == ScriptType::AfterResponse {
            self.response()?
        } else {
            return None;
        };
        self.need(")")?;
        Some(format!("bru.set{scope}({key}, {value});"))
    }
}

/// Si le masquage a dû réécrire un nom, la traduction n'est plus fidèle.
/// Retirer le script et le signaler dans le rapport.
pub(super) fn check(events: &mut [Event], value: &mut Value, block: &str) {
    let Some(fields) = value.get_mut(block).and_then(Value::as_object_mut) else {
        return;
    };
    let Some(rows) = fields.get_mut("scripts").and_then(Value::as_array_mut) else {
        return;
    };
    let mut translated = events.iter_mut().filter(|e| e.script.is_some());
    rows.retain(|row| {
        let Some(event) = translated.next() else {
            return false;
        };
        if event
            .script
            .as_ref()
            .is_some_and(|s| row["code"].as_str() == Some(&*s.code))
        {
            return true;
        }
        event.script = None;
        false
    });
    if rows.is_empty() {
        fields.shift_remove("scripts");
    }
    if fields.is_empty()
        && let Some(map) = value.as_object_mut()
    {
        map.shift_remove(block);
    }
}

pub(super) fn report(events: &[Event], notes: &mut super::Notes) {
    for event in events.iter().filter(|e| e.script.is_none()) {
        notes.name(super::Code::ImportScript, "name", event.name);
    }
}
