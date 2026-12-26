//! Déclare les commandes, et refuse de livrer le faux cœur.
use std::path::Path;
use std::{env, fs, process};

/// Chaîne témoin du faux cœur, la même que dans `src/lib/api/fake.ts`.
const FAKE_MARKER: &[u8] = b"iamapi-fake-core";

fn main() {
    println!("cargo:rerun-if-changed=../dist");
    println!("cargo:rerun-if-changed=../dist-fake");
    println!("cargo:rerun-if-env-changed=IAMAPI_DEMO");
    println!("cargo:rerun-if-env-changed=IAMAPI_ESSAI");
    println!("cargo:rustc-check-cfg=cfg(demo)");
    println!("cargo:rustc-check-cfg=cfg(essai)");
    let is_trial = env::var_os("IAMAPI_ESSAI").is_some();
    if is_trial {
        println!("cargo:rustc-cfg=essai");
    }
    let is_demo = env::var_os("IAMAPI_DEMO").is_some();
    if is_demo {
        println!("cargo:rustc-cfg=demo");
    } else if contains_fake(Path::new("../dist")) {
        stop(
            "dist/ contient le faux cœur : lancer « npm run build » avant de construire l'application",
        );
    }
    // Déclarer les commandes les soumet aux capacités : sans cette liste, Tauri les autorise toutes. Un test la compare à
    // celle de `commands.rs`.
    let mut allowed = allowed();
    if is_trial {
        // Sa permission est dans `essai.conf.json`.
        allowed.push("essai_note");
    }
    let commands = tauri_build::AppManifest::new().commands(allowed.leak());
    // Droits de l'utilisateur courant, jamais d'élévation. ASCII seulement : le fichier transite par un .rc où un accent
    // devient un octet invalide, et Windows refuse alors de lancer l'exécutable.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    let attributes = tauri_build::Attributes::new()
        .app_manifest(commands)
        .windows_attributes(windows);
    if let Err(error) = tauri_build::try_build(attributes) {
        stop(&format!("{error:#}"));
    }
}

/// `allow-doc-open`, dans la capacité, autorise `doc_open`.
fn allowed() -> Vec<&'static str> {
    println!("cargo:rerun-if-changed=capabilities/main.json");
    let text = fs::read_to_string("capabilities/main.json").unwrap_or_default();
    let words = text
        .split('"')
        .filter_map(|word| word.strip_prefix("allow-"));
    let names = words.map(|name| &*name.replace('-', "_").leak());
    names.collect()
}

fn stop(reason: &str) -> ! {
    println!("cargo:error={reason}");
    process::exit(1)
}

fn contains_fake(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return contains_fake(&path);
        }
        let content = fs::read(&path).unwrap_or_default();
        content
            .windows(FAKE_MARKER.len())
            .any(|part| part == FAKE_MARKER)
    })
}
