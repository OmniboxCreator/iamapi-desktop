//! `kill -9` pendant la saisie (D-DATA-04) : un autre processus tape sur la vraie base, et meurt sans prévenir.

use super::bench::*;
use crate::api::*;
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const ROLE: &str = "IAMAPI_TEST_TYPIST";

/// Rôle de l'enfant : confie une frappe après l'autre, et annonce chacune une fois Rust d'accord.
#[test]
fn typist() {
    let Some(dir) = std::env::var_os(ROLE).map(PathBuf::from) else {
        return;
    };
    let bench = Bench::on(Home::at(dir), Ring::new());
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.shell.session_save(Session::default()).unwrap();
    for revision in 2..=u32::MAX {
        let content =
            json!({ "info": { "type": "http" }, "http": { "url": format!("/{revision}") } });
        let content = Content::Value { value: content };
        bench
            .shell
            .doc_draft(doc.id.clone(), revision, doc.base.clone(), content)
            .unwrap();
        println!("gardé {revision}");
    }
}

/// La webview confie au plus tard une seconde après la première frappe : si tout ce qui est confié survit, la perte ne
/// dépasse pas ce délai. Le parcours complet, clavier compris, est dans `app/scripts/essai`.
#[test]
fn whatever_was_confided_survives_a_kill() {
    for kept in [1, 7, 40] {
        let home = Home::new();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::killed::typist", "--nocapture"])
            .env(ROLE, &home.0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok);
        let mut lines = lines.filter_map(|line| line.split_once("gardé ")?.1.parse::<u32>().ok());
        let first = lines.nth(kept - 1).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        // Annoncées avant la mort, encore dans le tube : elles comptent aussi.
        let last = lines.last().unwrap_or(first);

        let bench = Bench::on(home, Ring::new());
        let [tab] = &bench.startup.session.tabs[..] else {
            panic!(
                "un brouillon sans onglet en rouvre un : {:?}",
                bench.startup
            );
        };
        let doc = bench.shell.doc_read(tab.doc.clone()).unwrap();
        assert!(
            doc.revision >= last,
            "{last} annoncée, {} retrouvée",
            doc.revision
        );
        let Content::Value { value } = &doc.content else {
            panic!()
        };
        assert_eq!(value["http"]["url"], format!("/{}", doc.revision));
        assert_eq!(doc.state, DocState::Draft);
        let file = fs::read(bench.path("minimale/Bonjour.yml")).unwrap();
        assert_eq!(file, fs::read(fixture("minimale/Bonjour.yml")).unwrap());
    }
}
