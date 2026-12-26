//! Entrées hostiles : jamais de panique, et un dégât reste local.

use super::*;

/// Chemins (pointeurs JSON) de tous les nœuds, racine exclue.
fn paths(value: &Value, prefix: &str, found: &mut Vec<String>) {
    let children: Vec<(String, &Value)> = match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(list) => list
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => return,
    };
    for (key, child) in children {
        let path = format!("{prefix}/{key}");
        found.push(path.clone());
        paths(child, &path, found);
    }
}

fn wrong_values() -> [Value; 8] {
    [
        json!(null),
        json!(true),
        json!(1e300),
        json!(u64::MAX),
        json!("\u{0}inherit"),
        json!([[[]], null, 1, "x", {}]),
        json!({"type": {"type": []}}),
        json!({}),
    ]
}

/// Met chaque mauvaise valeur à chaque endroit : les autres sections doivent rester intactes.
fn mutate_everywhere(source: &Value, read: impl Fn(&Value) -> (Value, Vec<Error>)) {
    let mut found = Vec::new();
    paths(source, "", &mut found);
    assert!(found.len() > 40, "exemple trop pauvre");
    for path in &found {
        for wrong in wrong_values() {
            let mut damaged = source.clone();
            *damaged.pointer_mut(path).unwrap() = wrong.clone();
            let (written, found) = read(&damaged);
            for issue in &found {
                let at = issue.params["path"].as_str();
                assert!(
                    at.starts_with(path.as_str()),
                    "{wrong} en {path} signalé en {at}"
                );
            }
            let section = path.split('/').nth(1).unwrap();
            for (key, value) in source.as_object().unwrap() {
                if key != section {
                    assert_eq!(&written[key], value, "{wrong} en {path} a changé {key}");
                }
            }
        }
    }
}

#[test]
fn a_wrong_value_anywhere_stays_local() {
    mutate_everywhere(&full_http(), |value| {
        let parsed = Request::from_value(value);
        (parsed.value.to_value(), parsed.issues)
    });
    mutate_everywhere(&full_collection(), |value| {
        let parsed = OpenCollection::from_value(value);
        (parsed.value.to_value(), parsed.issues)
    });
    mutate_everywhere(&full_environment(), |value| {
        let parsed = Environment::from_value(value);
        (parsed.value.to_value(), parsed.issues)
    });
}

/// Mot de passe, jeton, corps d'un type inconnu, requête d'une collection en un seul fichier… : où
/// qu'il soit écrit, un secret ne doit pas passer dans un journal ou un test en échec.
#[test]
fn debug_never_shows_the_content_of_the_file() {
    let secret = "S3CR3T";
    let unknown = json!({"info": {"type": "http"}, "http": {
        "auth": {"type": "futur", "clientSecret": "s"}, "body": {"type": "futur", "data": "d"}
    }});
    let mut folder = full_collection();
    folder["items"][0]["request"] = json!({"auth": {"type": "basic", "password": "p"}});
    for source in [full_http(), unknown, folder, full_environment()] {
        let mut found = Vec::new();
        paths(&source, "", &mut found);
        for path in &found {
            let mut source = source.clone();
            let place = source.pointer_mut(path).unwrap();
            if place.is_object() || place.is_array() {
                continue;
            }
            *place = json!(secret);
            for shown in [
                format!("{:?}", Request::from_value(&source)),
                format!("{:?}", Folder::from_value(&source)),
                format!("{:?}", OpenCollection::from_value(&source)),
                format!("{:?}", Environment::from_value(&source)),
            ] {
                assert!(!shown.contains(secret), "{path}");
            }
        }
    }
}

#[test]
fn a_file_that_is_not_an_object_is_one_issue() {
    for value in [json!(null), json!([]), json!("x"), json!(1), json!(true)] {
        let request = Request::from_value(&value);
        assert_eq!(issues(&request.issues), ["model.root"]);
        // Surtout pas une requête HTTP vide.
        assert_eq!(
            (request.value.kind(), request.value.to_value()),
            ("", value.clone())
        );
        assert_eq!(issues(&Folder::from_value(&value).issues), ["model.root"]);
        assert_eq!(
            issues(&OpenCollection::from_value(&value).issues),
            ["model.root"]
        );
        assert_eq!(
            issues(&Environment::from_value(&value).issues),
            ["model.root"]
        );
    }
}

/// Le double de la limite de `serde_json` (128). Bien au-delà, copier un `Value` épuise la pile.
const DEEP: usize = 256;

/// `json!` recopierait tout à chaque niveau : l'objet est déplacé.
fn nested_folders(depth: usize) -> Value {
    let mut deep = json!({"info": {"type": "folder"}});
    for _ in 0..depth {
        let mut parent = json!({"info": {"type": "folder"}, "items": []});
        parent["items"] = Value::Array(vec![deep]);
        deep = parent;
    }
    deep
}

/// La lecture ne descend pas dans les dossiers imbriqués.
#[test]
fn nested_folders_are_kept_unread() {
    let deep = nested_folders(DEEP);
    let parsed = Folder::from_value(&deep);
    assert_eq!(issues(&parsed.issues), Vec::<String>::new());
    assert_eq!(parsed.value.items.len(), 1);
    assert_eq!(*parsed.value.items[0], deep["items"][0]);
}

#[test]
fn deep_nesting_in_the_wrong_place_is_one_issue() {
    let mut source = json!({"info": {"type": "http"}, "http": {"auth": {"type": "futur"}}});
    source["http"]["url"] = nested_folders(DEEP);
    source["http"]["auth"]["x"] = nested_folders(DEEP);
    let parsed = Request::from_value(&source);
    assert_eq!(issues(&parsed.issues), ["model.text /http/url"]);
    let Details::Http(http) = parsed.value.details else {
        panic!()
    };
    assert_eq!(
        http.auth,
        Some(Auth::Unknown(Masked(source["http"]["auth"].clone())))
    );
}

#[test]
fn huge_numbers_are_text_or_an_issue_but_never_wrap() {
    let source = json!({
        "info": {"type": "http", "seq": 4_294_967_296_u64},
        "http": {"headers": [{"name": "A", "value": u64::MAX}, {"name": "B", "value": i64::MIN}]},
        "settings": {"timeout": u64::MAX, "maxRedirects": 1e300, "keepAliveInterval": 1.5}
    });
    let parsed = Request::from_value(&source);
    assert_eq!(
        issues(&parsed.issues),
        [
            "model.integer /info/seq",
            "model.integer /settings/timeout",
            "model.integer /settings/maxRedirects",
            "model.integer /settings/keepAliveInterval",
        ]
    );
    let Details::Http(http) = &parsed.value.details else {
        panic!()
    };
    let values: Vec<_> = http.headers.iter().map(|h| &*h.value).collect();
    assert_eq!(values, ["18446744073709551615", "-9223372036854775808"]);
}

#[test]
fn merged_duplicate_keys_read_like_any_object() {
    let text =
        r#"{"info": {"type": "graphql", "type": "http"}, "http": {"url": "/a", "url": "/b"}}"#;
    let request = request(&serde_json::from_str(text).unwrap());
    assert_eq!((request.kind(), request.url()), ("http", "/b"));
}

#[test]
fn many_wrong_lines_are_all_reported() {
    let headers = vec![json!(1); 20_000];
    let parsed =
        Request::from_value(&json!({"info": {"type": "http"}, "http": {"headers": headers}}));
    assert_eq!(parsed.issues.len(), 20_000);
    assert_eq!(parsed.issues[19_999].params["path"], "/http/headers/19999");
}
