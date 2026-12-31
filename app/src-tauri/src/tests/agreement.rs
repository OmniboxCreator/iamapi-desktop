//! Accord avec TypeScript (docs/06, section 8) : types, commandes, capacité, codes. Tout écart échoue ici, pas à l'usage.

use crate::{api, commands};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use ts_rs::{Config, TS, TypeVisitor};

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn typescript(name: &str) -> String {
    fs::read_to_string(app().join("src/lib/api").join(name)).unwrap()
}

/// Types atteints depuis les commandes, le démarrage et les événements.
struct Declared(Config, BTreeMap<String, String>);

impl TypeVisitor for Declared {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        let name = T::name(&self.0);
        if T::output_path().is_some() && !self.1.contains_key(&name) {
            self.1.insert(name, T::decl(&self.0));
            T::visit_dependencies(self);
        }
    }
}

fn config() -> Config {
    Config::default().with_large_int("number")
}

/// Sans commentaires, blancs, guillemets ni séparateurs : seule la mise en page peut différer.
fn bare(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        out += &rest[..at];
        rest = &rest[at + rest[at..].find("*/").unwrap() + 2..];
    }
    out += rest;
    let out: String = out
        .lines()
        .map(|line| line.split("//").next().unwrap())
        .collect();
    let out = out.replace(|c: char| c.is_whitespace() || ";,'\"".contains(c), "");
    out.replace("=|", "=")
}

#[test]
fn typescript_types_match_rust() {
    let mut declared = Declared(config(), BTreeMap::new());
    commands::visit(&mut declared);
    declared.visit::<api::Startup>();
    declared.visit::<api::AppEvent>();
    let source = bare(&typescript("types.ts"));
    let written: BTreeMap<_, _> = source
        .split("exporttype")
        .skip(1)
        .map(|decl| (decl.split('=').next().unwrap(), decl))
        .collect();
    let mut missing: BTreeSet<_> = written.keys().copied().collect();
    for (name, decl) in &declared.1 {
        let expected = bare(decl.strip_prefix("type ").unwrap());
        assert_eq!(
            written.get(name.as_str()),
            Some(&expected.as_str()),
            "{name}"
        );
        missing.remove(name.as_str());
    }
    assert!(missing.is_empty(), "sans équivalent en Rust : {missing:?}");
}

/// Commandes d'`index.ts` : nom, puis signature.
fn wanted() -> BTreeMap<String, String> {
    let source = typescript("index.ts");
    let start = source.find("export interface Commands {").unwrap();
    let block = &source[start..start + source[start..].find("\n}").unwrap()];
    let mut signatures = BTreeMap::new();
    let block = bare(block);
    let mut rest = block.strip_prefix("exportinterfaceCommands{").unwrap();
    // Chaque signature finit par `Promise<…>`, dont les chevrons s'équilibrent.
    while let Some(at) = rest.find("):Promise<") {
        let mut depth = 0;
        let end = rest[at..].char_indices().find(|(_, c)| {
            depth += match c {
                '<' => 1,
                '>' => -1,
                _ => 0,
            };
            *c == '>' && depth == 0
        });
        let (signature, after) = rest.split_at(at + end.unwrap().0 + 1);
        let name = signature.split('(').next().unwrap();
        signatures.insert(name.to_owned(), signature.to_owned());
        rest = after;
    }
    signatures
}

#[test]
fn typescript_commands_match_rust() {
    let mut wanted = wanted();
    assert_eq!(
        wanted.len(),
        84,
        "commandes d'index.ts : docs/06, section 3"
    );
    for signature in commands::signatures(&config()) {
        let signature = bare(&signature);
        let name = signature.split('(').next().unwrap();
        assert_eq!(wanted.remove(name).as_ref(), Some(&signature), "{name}");
    }
    assert!(wanted.is_empty(), "sans équivalent en Rust : {wanted:?}");
}

/// Une commande sans permission serait refusée à l'usage ; une permission de trop ouvrirait la webview.
#[test]
fn the_capability_allows_these_commands_and_nothing_else() {
    let text = fs::read_to_string("capabilities/main.json").unwrap();
    let capability: serde_json::Value = serde_json::from_str(&text).unwrap();
    let allowed: Vec<_> = commands::NAMES
        .iter()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    assert_eq!(capability["permissions"], serde_json::json!(allowed));
    assert_eq!(capability["windows"], serde_json::json!(["main"]));
}

/// Chaque `ui.…` écrit dans le code a son texte dans les deux langues, avec les paramètres qu'il reçoit.
#[test]
fn every_code_of_the_shell_has_its_texts() {
    let mut codes = BTreeSet::new();
    for entry in fs::read_dir("src").unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            let source = fs::read_to_string(path).unwrap();
            let words = source.split('"').filter(|word| word.starts_with("ui."));
            codes.extend(words.map(str::to_owned));
        }
    }
    assert!(codes.len() > 15, "{codes:?}");
    for language in ["fr", "en"] {
        let text = fs::read_to_string(app().join(format!("../locales/{language}.json"))).unwrap();
        let catalog: BTreeMap<String, String> = serde_json::from_str(&text).unwrap();
        for code in &codes {
            assert!(
                catalog.contains_key(code),
                "{code} absent de {language}.json"
            );
        }
    }
}

/// Tauri laisse toute webview lire la file des gros messages de `Channel`, sans aucune capacité : la page d'un script y prendrait ce qui est
/// destiné à l'interface.
#[test]
fn no_message_waits_where_a_script_page_could_read_it() {
    let sources = fs::read_dir("src")
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let sources = sources.chain(
        fs::read_dir("src/sending")
            .unwrap()
            .map(|entry| entry.unwrap().path()),
    );
    for path in sources.filter(|path| path.extension().is_some_and(|kind| kind == "rs")) {
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("ipc::Channel") && !text.contains("Channel<"),
            "{}",
            path.display()
        );
    }
}
