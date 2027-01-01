//! Accords qu'une collection garde sur ce poste sans qu'un secret y soit nommé. Montrés et retirés avec ceux des secrets, que garde
//! le coffre ([`Shell::secret_servers`]).

use crate::api::Failure;
use crate::collections::Space;
use crate::db::{Change, Choices, Server};
use crate::shell::Shell;
use iamapi_core::run::{SCRIPTS, TOKEN};

// Comme `SCRIPTS` : aucune portée du coffre ne s'appelle ainsi.
const PROXY: &str = "proxy";
const SESSION: &str = "session";
const PROFILE: &str = "profile";
const UNCHECKED: &str = "unchecked";

/// Portée, nom, serveur : voir [`crate::api::AllowedServer`].
pub type Row = (String, String, String);

pub fn rows(choices: &Choices) -> Vec<Row> {
    let unnamed = [
        (SCRIPTS, &choices.allowed_script_servers),
        (PROXY, &choices.allowed_proxies),
        (SESSION, &choices.allowed_sessions),
        (TOKEN, &choices.allowed_token_servers),
    ];
    let unnamed = unnamed.into_iter().flat_map(|(scope, servers)| {
        let servers = servers.iter();
        servers.map(move |server| (scope.to_owned(), String::new(), server.clone()))
    });
    let profiles = choices.allowed_profiles.iter();
    let profiles =
        profiles.map(|(name, server)| (PROFILE.to_owned(), name.clone(), server.clone()));
    let unchecked = choices.unchecked.iter();
    let unchecked =
        unchecked.map(|(path, server)| (UNCHECKED.to_owned(), path.clone(), shown(server)));
    unnamed.chain(profiles).chain(unchecked).collect()
}

fn shown((host, port): &Server) -> String {
    format!("{host}:{port}")
}

impl Shell {
    /// Retire cet accord. Faux : c'est celui d'un secret.
    pub(crate) fn withdraw(&self, space: &Space, row: &Row) -> Result<bool, Failure> {
        let (scope, name, server) = row;
        let mut inside = self.ready(space)?;
        let choices = &mut inside.choices;
        match &**scope {
            SCRIPTS => choices.allowed_script_servers.retain(|one| one != server),
            PROXY => choices.allowed_proxies.retain(|one| one != server),
            TOKEN => choices.allowed_token_servers.retain(|one| one != server),
            SESSION => choices.allowed_sessions.retain(|one| one != server),
            PROFILE => choices
                .allowed_profiles
                .retain(|(own, one)| (own, one) != (name, server)),
            UNCHECKED => choices
                .unchecked
                .retain(|(path, one)| (path, &shown(one)) != (name, server)),
            _ => return Ok(false),
        }
        if scope == UNCHECKED {
            // Son document garde aussi ce choix, ouvert ou pas encore relu.
            let inside = &mut *inside;
            let mut lines = Vec::new();
            for doc in inside.docs.values_mut() {
                if doc.path.as_ref().is_some_and(|path| path.as_str() == name) {
                    doc.unchecked.retain(|one| shown(one) != *server);
                    lines.push(self.line_of(space, doc));
                }
            }
            for row in inside.waiting.values_mut() {
                if row.path.as_ref() == Some(name) {
                    row.unchecked.retain(|one| shown(one) != *server);
                    lines.push(Change::document(row));
                }
            }
            self.keep(lines);
        }
        self.keep_collection(space, &inside);
        drop(inside);
        self.tell_agreement(space, false);
        Ok(true)
    }
}
