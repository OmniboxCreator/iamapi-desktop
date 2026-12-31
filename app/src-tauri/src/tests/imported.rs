//! Ce qui vient d'un import s'envoie, avec ses secrets, et s'annule même pendant qu'une réponse est attendue.

use super::bench::*;
use super::responses::stored;
use super::servers::*;
use super::shots::*;
use crate::api::*;
use serde_json::{Value, json};
use std::thread;

const SENTINEL: &str = "sentinelle-7f3a9c";

/// Collection Postman d'une requête, dont le jeton est en clair et le reste dans l'environnement.
fn exported() -> Value {
    let auth = json!({ "type": "bearer", "bearer": [{ "key": "token", "value": format!("{SENTINEL}-jeton") }] });
    let headers = json!([{ "key": "X-Cle", "value": "{{cle}}" }]);
    let request =
        json!({ "method": "GET", "url": "{{hote}}/clients", "header": headers, "auth": auth });
    json!({
        "info": { "name": "Achats", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "item": [{ "name": "Lister", "request": request }],
    })
}

fn environment(server: &Server) -> Value {
    json!({
        "name": "Local",
        "values": [
            { "key": "hote", "value": server.at(""), "enabled": true },
            { "key": "cle", "value": format!("{SENTINEL}-cle"), "type": "secret", "enabled": true },
        ],
        "_postman_variable_scope": "environment",
    })
}

impl Bench {
    /// Importe la collection dans une neuve, ou dans `to`, puis son environnement avec elle, et le choisit. Rend le plan de la
    /// première, la collection et sa requête.
    fn import_both(
        &self,
        server: &Server,
        to: Option<&Collection>,
    ) -> (ImportPlan, Collection, Doc) {
        let plan = self.pick(&exported(), to, "");
        let made = self.apply(&plan).unwrap().unwrap();
        let collection = self.collection(&made.collection);
        // Le dernier import est celui qui s'annule : l'environnement d'une collection qui existe vient donc d'abord.
        if to.is_none() {
            self.import_environment(server, &collection);
        }
        self.choose(&collection, LOCAL);
        let request = made.lines.iter().find(|line| line.request).unwrap();
        let doc = self.doc(&collection, &request.target.clone().unwrap().0);
        (plan, collection, doc)
    }

    fn import_environment(&self, server: &Server, collection: &Collection) {
        let plan = self.pick(&environment(server), Some(collection), "");
        let made = self.apply(&plan).unwrap().unwrap();
        assert_eq!(made.lines[0].target, Some(path(LOCAL)));
    }
}

const LOCAL: &str = "environments/Local.yml";

#[test]
fn an_imported_request_leaves_with_its_secrets_and_its_environment() {
    let server = Server::new(|_| json("{}"));
    let bench = Bench::new();
    let (_, _, doc) = bench.import_both(&server, None);
    let sent = bench.send_in(&doc, LOCAL).unwrap();
    let received = server.next().to_lowercase();
    assert!(received.starts_with("get /clients http/1.1\r\n"));
    for line in [
        "x-cle: sentinelle-7f3a9c-cle",
        "authorization: bearer sentinelle-7f3a9c-jeton",
    ] {
        assert!(
            received.contains(&format!("\r\n{line}\r\n")),
            "{line} : {received}"
        );
    }
    assert!(!format!("{sent:?}").contains(SENTINEL));
}

/// La requête s'arrête, ne laisse rien, et tout l'import s'en va, qu'il ait créé la collection ou non.
#[test]
fn an_import_is_undone_while_one_of_its_requests_waits() {
    let server = Server::new(|_| Reply::Stalled(String::new()));
    let bench = Bench::new();
    let known = bench.open_fixture("minimale");
    bench.import_environment(&server, &known);
    // Celui-ci n'a pas d'environnement à lui : il annulerait sinon le mauvais.
    let mut alone = exported();
    alone["item"][0]["request"]["url"] = server.at("/clients").into();
    alone["item"][0]["request"]["header"] = json!([]);
    let fresh = bench.pick(&alone, None, "");
    let made = bench.apply(&fresh).unwrap().unwrap();
    let made_in = bench.collection(&made.collection);
    let doc = bench.doc(&made_in, "Lister.yml");
    bench.undo_during(&server, &doc, None, &fresh);
    assert!(bench.shell.space(&made.collection).is_err(), "fermée");
    assert!(!bench.path("ici/Achats").exists());

    let (plan, _, doc) = bench.import_both(&server, Some(&known));
    bench.undo_during(&server, &doc, Some(LOCAL), &plan);
    assert!(!bench.path("minimale/Achats").exists());
    assert!(bench.path("minimale").join(LOCAL).exists());
    let scopes = bench.kept(&known).into_iter().map(|(scope, _)| scope);
    assert_eq!(scopes.collect::<Vec<_>>(), ["environment/Local"]);
}

impl Bench {
    fn undo_during(
        &self,
        server: &Server,
        doc: &Doc,
        environment: Option<&str>,
        plan: &ImportPlan,
    ) {
        let shot = Shot {
            environment: environment.map(path),
            ..Shot::default()
        };
        let send = shot.send.clone();
        thread::scope(|scope| {
            let sent = scope.spawn(|| self.shoot(doc, shot));
            self.wait_phase(&send, Phase::Wait);
            // Avant d'annuler : Windows jette ce qu'une connexion coupée n'a pas encore fait lire.
            server.next();
            assert_eq!(self.shell.import_undo(plan.id.clone()).unwrap(), []);
            assert_eq!(sent.join().unwrap().unwrap_err().code, "ui.cancelled");
        });
        server.wait_closed();
        self.until(|| self.is_settled() && stored(self).is_empty());
        assert_eq!(
            self.shell.doc_read(doc.id.clone()).unwrap_err().code,
            "ui.doc_gone"
        );
    }
}

/// Annulé pendant qu'il s'écrit : il s'arrête, il n'en reste ni fichier, ni secret, ni identité donnée à la collection, et le plan sert
/// encore.
#[test]
fn an_import_is_cancelled_while_it_is_written() {
    for is_new in [true, false] {
        let bench = Bench::new();
        let known = (!is_new).then(|| bench.open_fixture("minimale"));
        let before = files(&bench.dir.0.join("minimale"));
        let mut large = exported();
        large["item"] = (0..200)
            .map(|n| {
                let mut request = large["item"][0].clone();
                request["name"] = format!("Lister {n}").into();
                request
            })
            .collect();
        let plan = bench.pick(&large, known.as_ref(), "");
        thread::scope(|scope| {
            let applied = scope.spawn(|| bench.apply(&plan));
            bench.wait(|event| match event {
                AppEvent::ImportProgress {
                    plan: id,
                    written,
                    total,
                } if *id == plan.id => {
                    assert!(written <= total && *total > 200);
                    Some(())
                }
                _ => None,
            });
            assert_eq!(bench.shell.import_undo(plan.id.clone()).unwrap(), []);
            assert_eq!(applied.join().unwrap().unwrap_err().code, "ui.cancelled");
        });
        bench.until(|| bench.is_settled() && bench.waits_for_nothing());
        assert_eq!(files(&bench.dir.0.join("minimale")), before);
        assert_eq!(std::fs::read_dir(bench.path("ici")).unwrap().count(), 0);
        assert_eq!(
            bench.shell.import_undo(plan.id.clone()).unwrap_err().code,
            "import.gone"
        );

        let made = bench.apply(&plan).unwrap().unwrap();
        let collection = bench.collection(&made.collection);
        assert_eq!(bench.kept(&collection).len(), plan.secrets.len());
    }
}

#[test]
fn example_plan_can_be_cancelled_applied_and_undone() {
    let bench = Bench::new();
    let plan = bench.shell.example_plan().unwrap();
    assert!(
        plan.lines
            .iter()
            .all(|line| matches!(line.status, ImportStatus::Converted))
    );
    assert_eq!(plan.requests, 3);
    assert!(plan.secrets.is_empty());
    assert!(bench.shell.import_apply(plan.id.clone()).unwrap().is_none());
    let result = bench.apply(&plan).unwrap().unwrap();
    let collection = bench.collection(&result.collection);
    for line in result.lines.iter().filter(|line| line.request) {
        let path = &line.target.as_ref().unwrap().0;
        let _ = bench.doc(&collection, path);
    }
    assert!(bench.shell.import_undo(plan.id).unwrap().is_empty());
    assert!(!bench.path("ici/IamApi Demo").exists());
}
