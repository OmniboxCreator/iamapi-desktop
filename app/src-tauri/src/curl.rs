//! Une commande curl collée devient un document neuf (docs/06, section 3) : jamais la requête affichée, et rien ne part de
//! soi-même.

use crate::api::*;
use crate::collections::Space;
use crate::reading::server_of;
use crate::secrets::scope;
use crate::shell::Shell;
use iamapi_core::convert;
use iamapi_core::vault::Secret;
use iamapi_core::yaml;
use serde_json::Value;

impl Shell {
    pub fn curl_open(
        &self,
        text: String,
        collection: Option<CollectionId>,
    ) -> Result<CurlImport, Failure> {
        if text.len() > yaml::MAX_BYTES {
            let max = (yaml::MAX_BYTES >> 20).to_string();
            return Err(Failure::ui("ui.curl.too_large").with("mib", max));
        }
        let curl = convert::curl(&text).ok_or_else(|| Failure::ui("ui.curl.no_address"))?;
        // Gardé avant ses secrets : coupé entre les deux, ce document sans onglet s'oublie au démarrage, et eux avec.
        let doc = self.doc_new(collection)?;
        let space = self.place(&doc.id)?;
        let request = match self.keep_all(&space, &doc.id, &curl.secrets) {
            Ok(()) => curl.request,
            // Coffre fermé : elles restent en mémoire, derrière un repère. Envoyer marche, enregistrer demandera le coffre.
            Err(_) => with_values(curl.request, &curl.secrets),
        };
        let mut inside = space.lock();
        let open = self.opened(&mut inside, &doc.id)?;
        // `-k` vaut pour le serveur de cette commande, pas pour celui qu'une autre adresse, ou un environnement, donnerait ensuite.
        let server = request["http"]["url"].as_str().and_then(server_of);
        open.unchecked.extend(server.filter(|_| curl.insecure));
        open.receive(doc.revision + 1, None, Content::Value { value: request });
        self.keep_document(&space, open);
        Ok(CurlImport {
            doc: open.doc(space.id.clone()),
            lines: vec![(&curl.line).into()],
        })
    }

    fn keep_all(
        &self,
        space: &Space,
        id: &DocId,
        secrets: &[(String, Secret)],
    ) -> Result<(), Failure> {
        if secrets.is_empty() {
            return Ok(());
        }
        let owner = self.owner_to_fill(space)?;
        let scope = scope(DocKind::Request, None, id);
        let secrets = secrets.iter();
        let secrets = secrets.map(|(name, value)| ((scope.clone(), name.clone()), value.clone()));
        self.vault(|vault| vault.set_all(&owner, secrets))
    }
}

/// Chaque valeur dans sa déclaration, le seul endroit où elle se cache, à l'écran comme dans SQLite.
fn with_values(mut request: Value, secrets: &[(String, Secret)]) -> Value {
    let variables = request.pointer_mut("/runtime/variables");
    let variables = variables
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten();
    for variable in variables {
        let own = secrets.iter().find(|(name, _)| variable["name"] == *name);
        if let Some((_, value)) = own {
            variable["value"] = value.expose().into();
        }
    }
    request
}
