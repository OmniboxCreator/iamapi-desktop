//! `require` : la collection, et rien d'autre (F-SCRIPT-03, D-SAFE-02).

use super::*;
use std::fs;
use tempfile::TempDir;

/// Une collection et ses alentours.
fn collection(files: &[(&str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let around = [
        ("col/opencollection.yml", "info:\n  name: Essai\n"),
        ("hors.js", "module.exports = 'dehors'"),
    ];
    for (path, text) in around.iter().chain(files) {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

fn within(folder: &TempDir, code: &str) -> Job {
    Job {
        root: Some(folder.path().join("col")),
        ..job(code)
    }
}

#[tokio::test]
async fn moment_never_loads_a_locale_from_the_collection() {
    let folder = collection(&[("col/locale/fr.js", "globalThis.loaded = true")]);
    let code = "moment.locale('fr'); console.log(moment.locale(), typeof loaded);";
    assert_eq!(shown(&within(&folder, code)).await, "en undefined");
}

#[tokio::test]
async fn modules_of_the_collection_are_loaded_once() {
    let folder = collection(&[
        (
            "col/lib/outils.js",
            "exports.n = (globalThis.n ?? 0) + 1; globalThis.n = exports.n; exports.ici = [__dirname, __filename]; exports.ville = require('../données.json').ville; exports.chai = require('chai');",
        ),
        ("col/données.json", "{\"ville\":\"Besançon\"}"),
        (
            "col/lib/index.js",
            "module.exports = require('./autre.cjs')",
        ),
        ("col/lib/autre.cjs", "this.x = 1; module.exports = 'autre';"),
        (
            "col/a.js",
            "exports.debut = true; exports.b = require('./b').nom;",
        ),
        (
            "col/b.js",
            "exports.nom = require('./a').debut ? 'cycle toléré' : 'perdu';",
        ),
    ]);
    let code = "const o = require('./lib/outils.js');
        console.log(o.n, require('./lib/outils').n, require('.\\\\lib\\\\../lib/outils.js') === o, o.ici.join(), o.ville, o.chai === require('chai'));
        console.log(require('./lib'), require('./a').b);";
    assert_eq!(
        shown(&within(&folder, code)).await,
        "1 1 true lib,lib/outils.js Besançon true\nautre cycle toléré"
    );
}

/// « UTF-8 avec BOM », comme l'enregistre le Bloc-notes.
#[tokio::test]
async fn a_byte_order_mark_is_not_part_of_a_module() {
    let folder = collection(&[
        ("col/a.js", "\u{feff}exports.a = 1;"),
        ("col/b.json", "\u{feff}{\"b\":2}"),
    ]);
    let code = "console.log(require('./a').a, require('./b').b)";
    assert_eq!(shown(&within(&folder, code)).await, "1 2");
}

/// Le parent ne garde pas tout ce qu'un script lui fait lire.
#[tokio::test]
async fn the_modules_kept_to_place_errors_are_bounded() {
    let large = format!(
        "exports.f = () => {{ rien }}; //{}",
        "x".repeat(MAX_BODY / 2)
    );
    let folder = collection(&[("col/a.js", &large), ("col/b.js", &large)]);
    let code = "const a = require('./a'), b = require('./b');\ntest('a', a.f);\ntest('b', b.f);";
    let outcome = Inside::new()
        .await
        .run(&within(&folder, code), &Nobody)
        .await;
    journal(&outcome);
    let places = outcome.tests.iter().map(|test| {
        let failure = test.failure.as_ref().unwrap();
        assert_eq!(failure.message, "ReferenceError: rien is not defined");
        failure.trace[0].file.to_string()
    });
    let places: Vec<_> = places.collect();
    assert_eq!(places, ["a.js", "dossier/requête (1).yml"]);
}

/// Écrit dans `require`, et fin du code de l'erreur.
const REFUSED: [(&str, &str); 20] = [
    ("./.env", "module_kind"),
    ("./.git/config.json", "module_outside"),
    ("./.caché", "module_kind"),
    ("./notes.txt", "module_kind"),
    ("./sans", "module_kind"),
    ("./lib", "module_missing"),
    ("./absent.js", "module_missing"),
    ("../hors.js", "module_outside"),
    ("./lib/../../hors.js", "module_outside"),
    ("..\\hors.js", "module_outside"),
    ("/etc/hostname", "module_outside"),
    ("C:/Windows/win.ini", "module_outside"),
    ("C:hors.js", "module_outside"),
    ("\\\\serveur\\partage\\x.js", "module_outside"),
    ("//./C:/Windows/win.ini", "module_outside"),
    ("./lib/x.js::$DATA", "module_outside"),
    ("./CON", "module_outside"),
    ("./NUL.js", "module_outside"),
    ("./lib/x.js.", "module_outside"),
    ("./a\0.js", "module_outside"),
];

/// Modules de Node et de QuickJS, et nos propres noms.
const SYSTEM: [&str; 14] = [
    "fs",
    "node:fs",
    "child_process",
    "net",
    "http",
    "os",
    "vm",
    "module",
    "std",
    "qjs:os",
    "prelude",
    "__proto__",
    "constructor",
    "",
];

#[tokio::test]
async fn nothing_else_can_be_read() {
    let folder = collection(&[
        ("col/.env", "MOT=s3cr3t"),
        ("col/.git/config.json", "{\"jeton\":1}"),
        ("col/.caché.js", "module.exports = 1"),
        ("col/notes.txt", "s3cr3t"),
        ("col/sans", "s3cr3t"),
        ("col/lib/x.js", ""),
    ]);
    let mut child = Inside::new().await;
    for (name, code) in REFUSED {
        let script = format!(
            "try {{ require({}); console.log('LU') }} catch (e) {{ console.log(e.message) }}",
            serde_json::json!(name)
        );
        let outcome = child.run(&within(&folder, &script), &Nobody).await;
        let codes = [
            Code::ScriptModuleKind,
            Code::ScriptModuleMissing,
            Code::ScriptModuleOutside,
        ];
        let expected = codes
            .into_iter()
            .find(|known| known.as_str().ends_with(code))
            .unwrap();
        let expected = Error::new(expected, [("name", name.to_owned())]);
        assert_eq!(
            journal(&outcome),
            crate::i18n::message(Lang::Fr, &expected),
            "{name}"
        );
    }
    for name in SYSTEM {
        let script = format!(
            "try {{ require('{name}'); console.log('LU') }} catch (e) {{ console.log(e.message.split(' ')[0]) }}"
        );
        let outcome = child.run(&within(&folder, &script), &Nobody).await;
        assert_eq!(journal(&outcome), "Bibliothèque", "{name}");
    }
}

/// D-SAFE-02 : le contrôle porte sur l'endroit où mène un lien, pas sur son nom.
#[tokio::test]
async fn a_link_is_followed_before_it_is_checked() {
    let folder = collection(&[
        ("col/.env", "MOT=s3cr3t"),
        ("col/vrai.js", "module.exports = 'vrai'"),
    ]);
    let col = folder.path().join("col");
    for (target, name) in [
        ("../hors.js", "sort.js"),
        (".env", "env.js"),
        ("vrai.js", "bon.js"),
    ] {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, col.join(name)).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(target.replace('/', "\\"), col.join(name)).unwrap();
    }
    let code = "for (const name of ['./sort.js', './env.js', './bon.js']) {
          try { console.log(require(name)) } catch (e) { console.log(e.message) } }";
    assert_eq!(
        shown(&within(&folder, code)).await,
        "« ./sort.js » : un script ne lit que les fichiers de sa collection.
« ./env.js » : un script ne lit que des fichiers .js, .cjs et .json, jamais un fichier caché.
vrai"
    );
}

#[tokio::test]
async fn an_error_in_a_module_is_placed_in_it() {
    let folder = collection(&[
        (
            "col/lib/fautif.js",
            "exports.lancer = () => {\n  throw new Error('voulue');\n};",
        ),
        ("col/mal.js", "\nlet = ;"),
    ]);
    let mut child = Inside::new().await;
    let outcome = child
        .run(
            &within(&folder, "\nrequire('./lib/fautif').lancer();"),
            &Nobody,
        )
        .await;
    let failure = outcome.failure.unwrap();
    let trace: Vec<_> = failure
        .trace
        .iter()
        .map(|one| (one.file.as_str(), one.line, one.column))
        .collect();
    assert_eq!(
        trace,
        [("lib/fautif.js", 2, 13), ("dossier/requête (1).yml", 2, 25)]
    );
    assert_eq!(
        failure.excerpt[1],
        (2, "  throw new Error('voulue');".to_owned())
    );
    let outcome = child
        .run(&within(&folder, "require('./mal')"), &Nobody)
        .await;
    let first = outcome.failure.unwrap().trace.remove(0);
    assert_eq!((first.file.as_str(), first.line), ("mal.js", 2));
}

#[tokio::test]
async fn without_a_collection_nothing_is_found() {
    let code = "try { require('./a.js') } catch (e) { console.log(e.message) }";
    assert_eq!(
        shown(&job(code)).await,
        "« ./a.js » introuvable dans la collection."
    );
}

#[tokio::test]
async fn packages_use_the_collection_root_and_the_same_checks_as_files() {
    let folder = collection(&[
        (
            "col/node_modules/@acme/p/package.json",
            r#"{"main":"./src/a.cjs"}"#,
        ),
        (
            "col/node_modules/@acme/p/src/a.cjs",
            "module.exports = require('dep') + require('./n.json')",
        ),
        ("col/node_modules/@acme/p/src/n.json", "2"),
        ("col/node_modules/dep/index.js", "module.exports = 40"),
        ("col/node_modules/fs/index.js", "module.exports = 99"),
        (
            "col/node_modules/escape/package.json",
            r#"{"main":"../../../hors.js"}"#,
        ),
        (
            "col/node_modules/native/package.json",
            r#"{"main":"a.node"}"#,
        ),
        ("col/node_modules/native/a.node", "module.exports = 1"),
        ("col/node_modules/chai/index.js", "throw Error('shadow')"),
    ]);
    let code = r#"
        const answer = require('@acme/p');
        expect(answer).to.equal(42);
        expect(require('dep/index.js')).to.equal(40);
        expect(require('@acme/p/src/n.json')).to.equal(2);
        expect(answer).to.equal(require('./node_modules/@acme/p/src/a.cjs'));
        for (const name of ['escape', 'native', 'node:fs', 'dep/../../hors.js']) {
            expect(() => require(name)).to.throw();
        }
        console.log(answer);
    "#;
    assert_eq!(shown(&within(&folder, code)).await, "42");
}
