//! Toutes les modifications qu'un utilisateur peut faire à un objet, et leur inverse.

use serde_json::{Map, Value, json};

const ONE_LINE: [&str; 6] = [
    "nombre (seq)",
    "booléen",
    "null vers texte",
    "texte simple",
    "texte à guillemets obligés",
    "retoucher une ligne de corps",
];

#[derive(Clone, Debug)]
pub(crate) enum Act {
    Set(Value),
    Insert(usize, Value),
    RemoveItem(usize),
    Move(usize, usize),
    /// Clé ajoutée à ce rang.
    PutKey(usize, String, Value),
    RemoveKey(String),
}

pub(crate) struct Op {
    pub name: &'static str,
    /// Nœud visé, ou collection modifiée : clés et rangs depuis la racine.
    pub path: Vec<Value>,
    pub act: Act,
}

fn at<'v>(value: &'v mut Value, path: &[Value]) -> &'v mut Value {
    path.iter().fold(value, |v, step| match step {
        Value::String(key) => &mut v[key.as_str()],
        index => &mut v[usize::try_from(index.as_u64().unwrap()).unwrap()],
    })
}

impl Op {
    pub fn apply(&self, value: &Value) -> Value {
        let mut value = value.clone();
        let target = at(&mut value, &self.path);
        match &self.act {
            Act::Set(new) => *target = new.clone(),
            Act::Insert(i, new) => target.as_array_mut().unwrap().insert(*i, new.clone()),
            Act::RemoveItem(i) => drop(target.as_array_mut().unwrap().remove(*i)),
            Act::Move(from, to) => {
                let items = target.as_array_mut().unwrap();
                let item = items.remove(*from);
                items.insert(*to, item);
            }
            Act::PutKey(i, key, new) => drop(target.as_object_mut().unwrap().shift_insert(
                *i,
                key.clone(),
                new.clone(),
            )),
            Act::RemoveKey(key) => drop(target.as_object_mut().unwrap().shift_remove(key)),
        }
        value
    }

    /// Ne doit changer qu'une ligne du fichier.
    pub fn is_one_line(&self) -> bool {
        ONE_LINE.contains(&self.name)
    }

    pub fn describe(&self) -> Value {
        match &self.act {
            Act::Set(new) => json!({ "set": new }),
            Act::Insert(i, new) => json!({ "insert": i, "value": new }),
            Act::RemoveItem(i) => json!({ "remove": i }),
            Act::Move(from, to) => json!({ "move": [from, to] }),
            Act::PutKey(_, key, new) => json!({ "put": key, "value": new }),
            Act::RemoveKey(key) => json!({ "remove": key }),
        }
    }
}

pub(crate) fn all(value: &Value) -> Vec<Op> {
    let mut ops = Vec::new();
    visit(value, &mut Vec::new(), &mut ops);
    ops
}

fn visit(value: &Value, path: &mut Vec<Value>, ops: &mut Vec<Op>) {
    let here = path.clone();
    let mut add = |name, act| {
        ops.push(Op {
            name,
            path: here.clone(),
            act,
        })
    };
    match value {
        Value::Object(map) => objects(map, path, &mut add),
        Value::Array(items) => lists(items, &mut add),
        Value::String(text) => strings(text, &mut add),
        Value::Number(n) => add(
            "nombre (seq)",
            Act::Set((n.as_f64().unwrap() as i64 / 7 + 1000).into()),
        ),
        Value::Bool(b) => add("booléen", Act::Set((!b).into())),
        Value::Null => add("null vers texte", Act::Set("rempli".into())),
    }
    let children: Vec<(Value, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.as_str().into(), v)).collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.into(), v))
            .collect(),
        _ => Vec::new(),
    };
    for (step, child) in children {
        path.push(step);
        visit(child, path, ops);
        path.pop();
    }
}

fn strings(text: &str, add: &mut impl FnMut(&'static str, Act)) {
    if text.contains('\n') {
        add(
            "remplacer un corps",
            Act::Set("{\n  \"neuf\": [\n    1\n  ]\n}".into()),
        );
        let lines: Vec<&str> = text.split('\n').collect();
        let mut edited: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        edited[(lines.len() - 1) / 2].push_str(" // retouche");
        add(
            "retoucher une ligne de corps",
            Act::Set(edited.join("\n").into()),
        );
        return;
    }
    add("texte simple", Act::Set("valeur neuve".into()));
    add(
        "texte à guillemets obligés",
        Act::Set("{{hôte}}/users: #1".into()),
    );
    add(
        "texte vers plusieurs lignes",
        Act::Set("un\n  deux\n\ntrois".into()),
    );
}

fn lists(items: &[Value], add: &mut impl FnMut(&'static str, Act)) {
    let new = match items.first() {
        Some(Value::Object(_)) | None => json!({ "name": "X-Neuf", "value": "{{jeton}}" }),
        _ => json!("neuf"),
    };
    add(
        "ajouter en fin de liste",
        Act::Insert(items.len(), new.clone()),
    );
    if !items.is_empty() {
        add("ajouter en tête de liste", Act::Insert(0, new));
    }
    for i in 0..items.len() {
        add("supprimer un élément", Act::RemoveItem(i));
        if i > 0 && items[i] != items[0] {
            add("déplacer un élément", Act::Move(i, 0));
            add("déplacer un élément", Act::Move(0, i));
        }
    }
}

fn objects(map: &Map<String, Value>, path: &[Value], add: &mut impl FnMut(&'static str, Act)) {
    for (rank, (key, value)) in map.iter().enumerate() {
        let is_switch = key == "disabled" && value == &Value::Bool(true);
        add(
            if is_switch {
                "activer une ligne"
            } else {
                "supprimer une clé"
            },
            Act::RemoveKey(key.clone()),
        );
        if rank == 0 && !map.contains_key("ajout") {
            add(
                "ajouter une clé",
                Act::PutKey(1, "ajout".into(), "x".into()),
            );
        }
    }
    let is_item = matches!(path.last(), Some(Value::Number(_)));
    if is_item && !map.contains_key("disabled") {
        add(
            "désactiver une ligne",
            Act::PutKey(map.len(), "disabled".into(), true.into()),
        );
    }
    if !map.contains_key("groupe") {
        let group = json!({ "type": "bearer", "liste": [{ "a": 1 }] });
        add(
            "ajouter un groupe",
            Act::PutKey(map.len(), "groupe".into(), group),
        );
    }
}
