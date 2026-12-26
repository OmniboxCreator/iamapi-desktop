use super::*;
use std::collections::BTreeMap;
use std::fs;

fn read(path: &Path) -> Value {
    crate::yaml::parse(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Seule requête refusée : celle dont le corpus ne fournit volontairement pas la clé.
const REFUSED: [(&str, &str); 1] = [(
    "OAuth 1 par clé RSA",
    "request.file_missing path=fichiers/cle.pem",
)];

struct Walk {
    collection: Value,
    root: std::path::PathBuf,
    results: BTreeMap<String, Result<Resolved>>,
}

impl Walk {
    fn folder(&mut self, path: &Path, folders: &[Value]) {
        let entries = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        for path in entries {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() && name != "environments" {
                let file = path.join("folder.yml");
                let folder = if file.exists() {
                    read(&file)
                } else {
                    Value::Null
                };
                self.folder(&path, &[folders, &[folder]].concat());
            } else if path.extension().is_some_and(|kind| kind == "yml")
                && !["opencollection", "folder"].contains(&&*name)
            {
                self.request(name, &read(&path), folders);
            }
        }
    }

    fn request(&mut self, name: String, file: &Value, folders: &[Value]) {
        let parsed = Request::from_value(file);
        if !matches!(parsed.value.details, crate::model::Details::Http(_)) {
            return;
        }
        assert!(parsed.issues.is_empty(), "{name} : mal lu");
        let case = Case {
            collection: self.collection.clone(),
            folders: folders.to_vec(),
            request: file.clone(),
            vars: Vec::new(),
            defaults: defaults(&self.root),
        }
        .var("host", "http://h")
        .var("id", "7");
        self.results.insert(name, case.run());
    }
}

#[test]
fn every_http_request_of_the_corpus_resolves_or_says_why() {
    let mut results = BTreeMap::new();
    for collection in ["boutique", "minimale", "protocoles", "serialiseur"] {
        let root = fixtures().join(collection);
        let mut walk = Walk {
            collection: read(&root.join("opencollection.yml")),
            root: root.clone(),
            results: BTreeMap::new(),
        };
        walk.folder(&root, &[]);
        results.append(&mut walk.results);
    }

    let refused: Vec<_> = results
        .iter()
        .filter_map(|(name, result)| Some((&**name, result.as_ref().err()?.to_string())))
        .collect();

    assert_eq!(refused, REFUSED.map(|(name, error)| (name, error.into())));
    let waiting = |result: &Result<Resolved>| result.as_ref().is_ok_and(|one| one.grant.is_some());
    assert_eq!(results.values().filter(|result| waiting(result)).count(), 5);
    assert!(results.len() > 45, "{} requêtes lues", results.len());
}
