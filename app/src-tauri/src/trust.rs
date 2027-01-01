//! Les scripts d'une collection : l'accord de les jouer, donné jusqu'à la fermeture de l'application, et ce qu'ils ont écrit.
//!
//! - **Rust demande et retient.** La question est posée par le système, jamais par la webview, qui montre seulement
//!   [`ScriptAccess`].
//! - **L'accord porte sur ce que l'utilisateur connaît.** Un script déjà joué que l'application n'a pas changé elle-même, après un
//!   `git pull` par exemple, repose la question. Un module de la collection aussi. Un dossier remplacé par un autre perd l'accord.
//! - **Où ils parlent est un autre accord**, serveur par serveur, retenu avec la collection ([`crate::sending::consent`]).

use crate::agreements::{accepted, listed};
use crate::api::*;
use crate::collections::{MANIFEST, Space, still};
use crate::data;
use crate::document::Document;
use crate::reading::{Outgoing, Place, Reading};
use crate::shell::{Shell, hold};
use iamapi_core::run::{Context, Rewrite, Session};
use iamapi_core::store::{Hash, RelPath as StorePath};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, MutexGuard};
use uuid::Uuid;

/// Rien n'en va sur le disque.
#[derive(Default)]
pub struct Trust {
    grant: Option<Grant>,
    /// Une par environnement : le jeton de recette ne part jamais en production.
    sessions: HashMap<Option<RelPath>, Session>,
    /// Clés du `.env` que l'utilisateur laisse lire (`None`), et serveurs où chacune peut partir.
    dotenv: HashSet<(String, Option<String>)>,
    /// Serveurs du jeton OAuth 2.0 tirés d'un secret : sur le disque, ils le montreraient.
    pub token_servers: Vec<String>,
}

struct Grant {
    id: Uuid,
    modules: bool,
    /// Numéro du dossier sur son disque.
    folder: Option<String>,
    /// Identité de la collection. `None` : elle n'en avait pas encore.
    uuid: Option<Uuid>,
    /// Scripts déjà joués, par fichier, tels qu'écrits.
    seen: HashMap<String, String>,
    /// Modules de la collection déjà joués.
    loaded: HashMap<StorePath, Hash>,
    /// Secrets que ses scripts peuvent changer au coffre, par portée et nom.
    secrets: HashSet<Place>,
}

/// L'accord en cours, tel qu'un envoi le retient : un autre donné entre-temps n'est plus le sien.
#[derive(Clone, Copy)]
pub struct Granted {
    pub id: Uuid,
    pub modules: bool,
}

impl Trust {
    pub fn access(&self) -> ScriptAccess {
        match &self.grant {
            None => ScriptAccess::Off,
            Some(grant) if grant.modules => ScriptAccess::Modules,
            Some(_) => ScriptAccess::On,
        }
    }

    /// Ce que les scripts ont écrit sous cet environnement. `None` : cet accord n'est plus.
    pub fn session(&mut self, grant: Uuid, environment: &Option<RelPath>) -> Option<&mut Session> {
        let holds = self.holds(grant);
        holds.then(|| self.sessions.entry(environment.clone()).or_default())
    }

    /// Cet accord est-il encore en cours ?
    pub fn holds(&self, grant: Uuid) -> bool {
        self.grant.as_ref().is_some_and(|own| own.id == grant)
    }

    /// Ces modules viennent de jouer sous cet accord : l'utilisateur les a permis tels quels.
    pub fn played(&mut self, grant: Uuid, modules: &HashMap<StorePath, Hash>) {
        if let Some(own) = self.grant.as_mut().filter(|own| own.id == grant) {
            let modules = modules.iter();
            own.loaded
                .extend(modules.map(|(path, hash)| (path.clone(), *hash)));
        }
    }

    fn forget(&mut self) {
        self.grant = None;
        self.sessions.clear();
    }

    /// Des scripts connus viennent d'être changés dans l'application : l'utilisateur les a sous les yeux.
    pub fn edited(&mut self, file: String, before: &str, after: String) {
        if let Some(grant) = &mut self.grant
            && grant.seen.get(&file).is_some_and(|seen| seen == before)
        {
            grant.seen.insert(file, after);
        }
    }

    pub fn allows_dotenv(&self, key: &str, server: Option<&str>) -> bool {
        let one = (key.to_owned(), server.map(str::to_owned));
        self.dotenv.contains(&one)
    }

    pub fn allow_dotenv(&mut self, key: &str, server: Option<&str>) {
        self.dotenv
            .insert((key.to_owned(), server.map(str::to_owned)));
    }
}

/// Fichier d'un document et ses scripts, tels qu'écrits. `None` : jamais enregistré, ou sans scripts possibles.
pub fn scripts_of(doc: &Document) -> Option<(String, String)> {
    let path = doc.path.as_ref()?;
    let file = match doc.kind {
        DocKind::Request => path.clone(),
        DocKind::Folder => path.join("folder.yml").ok()?,
        DocKind::Collection => StorePath::new(MANIFEST).ok()?,
        DocKind::Environment => return None,
    };
    Some((file.to_string(), written(&*doc.value()?)))
}

fn written(file: &Value) -> String {
    let scripts = ["/runtime/scripts", "/request/scripts"];
    let found = scripts.iter().filter_map(|at| file.pointer(at));
    found.map(Value::to_string).collect()
}

impl Space {
    pub fn trust(&self) -> MutexGuard<'_, Trust> {
        hold(&self.trust)
    }

    /// Ce que les scripts des envois précédents ont écrit sous cet environnement.
    pub fn session(&self, environment: Option<&Environment>) -> Session {
        let trust = self.trust();
        let place = environment.map(|environment| environment.path.clone());
        let session = trust.sessions.get(&place);
        let session = session.filter(|_| trust.grant.is_some());
        session.cloned().unwrap_or_default()
    }

    /// Le rend à la requête : l'aperçu montre alors ce qui partira.
    pub fn resume(&self, context: &mut Context, environment: Option<&Environment>) {
        context.resume(&self.session(environment));
    }
}

impl Shell {
    pub fn scripts_allow(&self, collection: CollectionId, modules: bool) -> Result<bool, Failure> {
        let space = self.space(&collection)?;
        let uuid = self.ready(&space)?.store()?.id()?;
        let folder = space.root.as_deref().and_then(data::identity);
        let question = match modules {
            true => "ui.scripts.modules_question",
            false => "ui.scripts.question",
        };
        if !self.agree_in(&space, question, &[])? {
            return Ok(false);
        }
        {
            let mut trust = space.trust();
            let grant = trust.grant.get_or_insert_with(|| Grant {
                id: Uuid::new_v4(),
                modules: false,
                folder,
                uuid,
                seen: HashMap::new(),
                loaded: HashMap::new(),
                secrets: HashSet::new(),
            });
            grant.modules |= modules;
        }
        self.tell_agreement(&space, true);
        Ok(true)
    }

    /// `modules` : la lecture des fichiers seule. Sinon tout, et ce que les scripts ont écrit.
    pub fn scripts_forget(&self, collection: CollectionId, modules: bool) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        {
            let mut trust = space.trust();
            match trust.grant.as_mut().filter(|_| modules) {
                Some(grant) => grant.modules = false,
                None => trust.forget(),
            }
        }
        self.tell_agreement(&space, true);
        Ok(())
    }

    /// L'accord en cours, contrôlé : ce dossier est-il encore celui pour lequel il a été donné ?
    pub(crate) fn granted(&self, space: &Space) -> Result<Option<Granted>, Failure> {
        if space.id.is_none() || matches!(space.trust().access(), ScriptAccess::Off) {
            return Ok(None);
        }
        let uuid = self.ready(space)?.store()?.id()?;
        let folder = space.root.as_deref().and_then(data::identity);
        let mut trust = space.trust();
        let Some(grant) = &mut trust.grant else {
            return Ok(None);
        };
        // Son premier secret lui donne une identité : c'est toujours elle.
        let is_same = grant.folder == folder && (grant.uuid.is_none() || grant.uuid == uuid);
        if is_same {
            grant.uuid = uuid;
            let (id, modules) = (grant.id, grant.modules);
            return Ok(Some(Granted { id, modules }));
        }
        trust.forget();
        drop(trust);
        self.tell_agreement(space, true);
        Err(Failure::ui("ui.doc_stale"))
    }

    /// Les scripts qui vont jouer sont-ils ceux que l'utilisateur connaît ? Sinon, le lui demander.
    pub(crate) fn agree_changed(&self, space: &Space, outgoing: &Outgoing) -> Result<(), Failure> {
        let mut files = vec![(StorePath::new(MANIFEST)?, None)];
        if let Some(path) = &outgoing.subject.path {
            let mut folder = path.parent();
            while !folder.as_str().is_empty() {
                files.push((folder.join("folder.yml")?, None));
                folder = folder.parent();
            }
            files.push((path.clone(), Some(written(&outgoing.subject.value))));
        }
        let mut found = Vec::new();
        for (file, own) in files {
            let text = match own {
                Some(text) => text,
                None => self
                    .parent(space, &file)?
                    .map(|file| written(&file))
                    .unwrap_or_default(),
            };
            found.push((file.to_string(), text));
        }
        let modules = self.changed_modules(space)?;
        let mut changed: Vec<_> = {
            let trust = space.trust();
            let seen = trust.grant.as_ref().map(|grant| &grant.seen);
            let is_new = |(file, text): &&(String, String)| {
                let known = seen.and_then(|seen| seen.get(file));
                // Vidé, un script n'a plus rien à faire accepter.
                known.is_some_and(|known| known != text) && !text.is_empty()
            };
            found
                .iter()
                .filter(is_new)
                .map(|(file, _)| file.clone())
                .collect()
        };
        changed.extend(modules.iter().map(|(path, _)| path.to_string()));
        if !changed.is_empty() {
            let files = listed(changed);
            if !self.agree_in(space, "ui.scripts.changed_question", &[("files", &files)])? {
                return Err(Failure::ui("ui.cancelled"));
            }
        }
        if let Some(grant) = &mut space.trust().grant {
            grant.seen.extend(found);
            grant.loaded.extend(modules);
        }
        Ok(())
    }

    /// Modules déjà joués, dont le fichier n'est plus le même. Disparu, il n'a rien à faire accepter.
    fn changed_modules(&self, space: &Space) -> Result<Vec<(StorePath, Hash)>, Failure> {
        let loaded = {
            let trust = space.trust();
            let grant = trust.grant.as_ref().filter(|grant| grant.modules);
            grant.map(|grant| grant.loaded.clone()).unwrap_or_default()
        };
        if loaded.is_empty() {
            return Ok(Vec::new());
        }
        let store = Arc::clone(self.ready(space)?.store()?);
        let now = loaded.into_iter().filter_map(|(path, known)| {
            let (_, hash) = store.read_text(&path).ok()?;
            (hash != known).then_some((path, hash))
        });
        Ok(now.collect())
    }

    /// Serveur où des scripts parlent, envoient une requête qu'ils ont préparée, ou d'où leur page veut un fichier : `question` le dit.
    /// Demandé une fois, puis retenu avec la collection, hors du dépôt.
    pub(crate) fn agree_script_server(
        &self,
        space: &Space,
        question: &str,
        server: &str,
    ) -> Result<bool, Failure> {
        // Deux envois à la fois posent la question une seule fois.
        let _turn = hold(&space.asking);
        if accepted(&self.ready(space)?.choices.allowed_script_servers, server) {
            return Ok(true);
        }
        if !self.agree_in(space, question, &[("server", server)])? {
            return Ok(false);
        }
        let mut inside = self.ready(space)?;
        let servers = &mut inside.choices.allowed_script_servers;
        if !accepted(servers, server) {
            servers.push(server.to_owned());
        }
        self.keep_collection(space, &inside);
        Ok(true)
    }

    /// Un script change un secret. Faux : l'utilisateur ne le veut pas. Une question par secret, tant que dure l'accord `granted` ; la
    /// valeur d'avant est perdue.
    pub(crate) fn rewrite_secret(
        &self,
        space: &Space,
        (doc, granted): (&DocId, Uuid),
        Rewrite { scope, name, value }: Rewrite,
    ) -> Result<bool, Failure> {
        // Une requête jamais enregistrée a sa propre place : l'accord ne vaut pas pour une autre.
        let place = (Reading::new(self, space, doc).scope(&scope), name);
        if !self.agree_secret(space, granted, &place)? {
            return Ok(false);
        }
        {
            let _unmoved = still(&space.moving);
            let owner = self.owner_to_fill(space)?;
            let trusted = self.ready(space)?.choices.allowed_script_servers.clone();
            let known = self.vault(|vault| vault.names(&owner))?;
            let place = Reading::new(self, space, doc).aim(place, |place| known.contains(place));
            self.vault(|vault| match value {
                Some(value) => vault.rewrite(&owner, place, value, &trusted),
                None => vault.delete(&owner, &place.0, &place.1),
            })?;
        }
        self.tell_agreement(space, false);
        Ok(true)
    }

    fn agree_secret(&self, space: &Space, granted: Uuid, place: &Place) -> Result<bool, Failure> {
        // Deux envois à la fois posent la question une seule fois.
        let _turn = hold(&space.asking);
        let is_known = {
            let trust = space.trust();
            match trust.grant.as_ref().filter(|own| own.id == granted) {
                Some(own) => own.secrets.contains(place),
                None => return Ok(false),
            }
        };
        let about = [("secret", &*place.1)];
        if !is_known && !self.agree_in(space, "ui.scripts.secret_question", &about)? {
            return Ok(false);
        }
        // Retiré pendant la question, l'accord des scripts emporte celui-ci.
        let mut trust = space.trust();
        let grant = trust.grant.as_mut().filter(|own| own.id == granted);
        Ok(grant.is_some_and(|own| {
            own.secrets.insert(place.clone());
            true
        }))
    }
}
