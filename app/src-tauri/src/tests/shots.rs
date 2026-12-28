//! De quoi envoyer depuis un essai : une collection écrite sur place, et les gestes de la webview.

use super::bench::*;
use crate::api::*;
use std::fs;
use std::sync::Arc;
use tauri::async_runtime::block_on;

/// Un envoi tel que la webview le demande, ordinaire tant qu'on n'en change rien.
pub struct Shot {
    pub send: SendId,
    pub environment: Option<RelPath>,
    pub confirmed: Vec<Write>,
    pub insecure: bool,
    pub allow_missing: bool,
    pub scripts: Option<String>,
    pub answers: Vec<(String, String)>,
}

impl Default for Shot {
    fn default() -> Self {
        Self {
            send: id(),
            environment: None,
            confirmed: Vec::new(),
            insecure: false,
            allow_missing: false,
            scripts: None,
            answers: Vec::new(),
        }
    }
}

pub fn id() -> SendId {
    SendId(uuid::Uuid::new_v4().to_string())
}

pub fn path(path: &str) -> RelPath {
    RelPath(path.to_owned())
}

impl Bench {
    /// Écrit ces fichiers dans une collection neuve, sans l'ouvrir. `opencollection.yml` peut en être.
    pub fn write(&self, folder: &str, files: &[(&str, &str)]) {
        let folder = self.path(folder);
        fs::create_dir_all(&folder).unwrap();
        let manifest = folder.join("opencollection.yml");
        if !manifest.exists() {
            fs::write(manifest, "opencollection: 1.0.0\ninfo:\n  name: Essai\n").unwrap();
        }
        for (name, text) in files {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
    }

    pub fn open_with(&self, files: &[(&str, &str)]) -> Collection {
        self.write("essai", files);
        let collection = self.open(&self.path("essai"));
        // Le coffre et l'identité arrivent par d'autres fils.
        self.wait(|event| matches!(event, AppEvent::VaultChanged { .. }).then_some(()));
        collection
    }

    pub fn choose(&self, collection: &Collection, environment: &str) {
        let environment = (!environment.is_empty()).then(|| path(environment));
        let chosen = self
            .shell
            .environment_select(collection.id.clone(), environment);
        chosen.unwrap();
    }

    /// Comme sur un partage réseau : plus personne n'annonce ce qui change. Les relectures déjà demandées finissent d'abord.
    pub fn unwatch(&self, collection: &Collection) {
        let space = self.shell.space(&collection.id).unwrap();
        drop(space.watcher.lock().unwrap().take());
        self.until(|| !space.is_rereading());
        self.shell.reread(&space);
    }

    /// Une valeur au coffre, là où elle est déclarée.
    pub fn fill(&self, doc: &Doc, target: &str, name: &str, value: &str) {
        let to = VariableTarget(Some(path(target)));
        let (name, value) = (name.to_owned(), value.to_owned());
        let saved = self
            .shell
            .variable_save(doc.id.clone(), to, name, value, true, None);
        saved.unwrap();
    }

    pub fn preview(&self, doc: &Doc, environment: Option<&str>) -> Result<Preview, Failure> {
        let revision = self.shell.doc_read(doc.id.clone()).unwrap().revision;
        self.shell
            .request_preview(doc.id.clone(), revision, environment.map(path), Vec::new())
    }

    pub fn shoot(&self, doc: &Doc, shot: Shot) -> Result<Exchange, Failure> {
        let revision = self.shell.doc_read(doc.id.clone()).unwrap().revision;
        block_on(Arc::clone(&self.shell).request_send(
            doc.id.clone(),
            revision,
            shot.environment,
            shot.send,
            shot.confirmed,
            shot.insecure,
            shot.allow_missing,
            shot.scripts,
            shot.answers,
        ))
    }

    pub fn send(&self, doc: &Doc) -> Result<Exchange, Failure> {
        self.shoot(doc, Shot::default())
    }

    pub fn send_in(&self, doc: &Doc, environment: &str) -> Result<Exchange, Failure> {
        let environment = Some(path(environment));
        self.shoot(
            doc,
            Shot {
                environment,
                ..Shot::default()
            },
        )
    }

    pub fn fetch_token(
        &self,
        doc: &Doc,
        environment: Option<&str>,
        send: SendId,
    ) -> Result<Token, Failure> {
        self.fetch_token_confirmed(doc, environment, send, Vec::new())
    }

    pub fn fetch_token_confirmed(
        &self,
        doc: &Doc,
        environment: Option<&str>,
        send: SendId,
        confirmed: Vec<Write>,
    ) -> Result<Token, Failure> {
        let (id, environment) = (doc.id.clone(), environment.map(path));
        let revision = self.shell.doc_read(id.clone()).unwrap().revision;
        let shell = Arc::clone(&self.shell);
        block_on(shell.token_fetch(id, revision, environment, send, confirmed))
    }

    /// Choix durable, pour le serveur que l'aperçu montre en ce moment.
    pub fn verify_tls(&self, doc: &Doc, verify: bool) -> Result<(), Failure> {
        let id = doc.id.clone();
        let revision = self.shell.doc_read(id.clone()).unwrap().revision;
        self.shell.doc_verify_tls(id, revision, verify)
    }

    /// Le certificat est-il contrôlé partout pour cette requête ?
    pub fn is_checked(&self, doc: &Doc) -> bool {
        let space = self.shell.place(&doc.id).unwrap();
        let mut inside = space.lock();
        let doc = self.shell.opened(&mut inside, &doc.id).unwrap();
        doc.unchecked.is_empty()
    }

    pub fn token(&self, doc: &Doc) -> Token {
        self.shell.token_read(doc.id.clone()).unwrap()
    }

    /// Attend que cet envoi en soit à cette phase.
    pub fn wait_phase(&self, send: &SendId, wanted: Phase) {
        self.wait(|event| match event {
            AppEvent::SendProgress {
                send: own, phase, ..
            } if own == send && *phase == wanted => Some(()),
            _ => None,
        });
    }
}

/// Requête qui part vers cette adresse. `more` : champs de `http`, indentés de deux espaces.
pub fn request(method: &str, url: &str, more: &str) -> String {
    format!("info:\n  name: r\n  type: http\nhttp:\n  method: {method}\n  url: \"{url}\"\n{more}")
}
