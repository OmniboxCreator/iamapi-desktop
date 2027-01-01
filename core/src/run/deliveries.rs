//! Ce que l'utilisateur doit avoir accepté avant un envoi : chaque secret du coffre, et chaque serveur qui le recevrait (D-SEC-07).

use super::{Context, Prepared, ScopeKind, scope};
use crate::net;
use crate::request::{self, Recipient};
use crate::store::RelPath;
use crate::vars::Origin;
use crate::vault::Redactor;
use std::collections::HashSet;

/// Place d'un envoi que des scripts ont préparé, ou choisi, après avoir reçu un secret. Aucun nom : ils ont pu mettre n'importe lequel n'importe où.
pub const SCRIPTS: &str = "scripts";
/// Place du jeton OAuth 2.0 ([`Recipient::is_token`]). Aucun nom non plus, et un accord à lui : celui d'un secret de la même requête ne vaut
/// pas pour lui.
pub const TOKEN: &str = "token";

/// Un secret du coffre, à la place que [`super::Source::secret`] lui connaît, et un serveur qui le recevrait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub scope: String,
    pub name: String,
    /// Voir [`Recipient::server`].
    pub server: String,
}

impl Context {
    /// Une valeur que l'appelant a lui-même donnée ([`Context::define`]) n'y est pas : elle n'est pas au coffre. Un secret externe y
    /// est, sous l'environnement qui le déclare.
    pub fn deliveries(&self, prepared: &Prepared) -> Vec<Delivery> {
        let recipients = prepared.resolved.recipients.iter();
        let deliveries = recipients.filter_map(|one| self.delivery(one));
        let mut found = Vec::new();
        for one in deliveries {
            // Plusieurs variables des scripts vont souvent au même serveur : c'est un seul accord.
            if one.scope != SCRIPTS || !found.contains(&one) {
                found.push(one);
            }
        }
        found
    }

    /// Ce serveur tel que sa question le montre : seul y est masqué ce que l'utilisateur garde secret. La collection, un script ou une
    /// ligne de données ont choisi le reste, qui se lit donc, même s'il ressemble à un secret : on accepterait sinon une adresse que
    /// personne ne voit. `rewritten` : portées et noms des secrets dont un script a changé la valeur au coffre. `None` : l'un d'eux
    /// compose cette adresse, qui ne peut ni se montrer ni se demander.
    pub fn shown_server(
        &self,
        prepared: &Prepared,
        server: &str,
        rewritten: &HashSet<(String, String)>,
    ) -> Option<String> {
        let (mut held, mut changed) = (Vec::new(), Vec::new());
        // Les seuls qui y vont : cité pour un proxy ou un certificat, un secret ne compose pas cette adresse.
        let recipients = prepared.resolved.recipients.iter();
        let recipients = recipients.filter(|one| one.server == server && !one.name.is_empty());
        for Recipient { name, origin, .. } in recipients {
            if self.row.contains(name) || self.scopes.is_scripted(name) {
                continue;
            }
            let secrets = self.scopes.render(&format!("{{{{{name}}}}}")).ok()?.secrets;
            let forms = secrets.iter();
            let forms = forms.flat_map(|secret| request::host_forms(secret.expose(), server));
            let place = self.scope_of(origin).map(|scope| (scope, name.clone()));
            match place.is_some_and(|place| rewritten.contains(&place)) {
                true => changed.extend(forms),
                false => held.extend(forms),
            }
        }
        let is_whole = Redactor::new(&changed).redact(server) == *server;
        is_whole.then(|| Redactor::new(&held).redact(server).into_owned())
    }

    fn delivery(&self, one: &Recipient) -> Option<Delivery> {
        if one.by_script || one.is_token {
            return Some(Delivery {
                scope: if one.is_token { TOKEN } else { SCRIPTS }.to_owned(),
                name: String::new(),
                server: one.server.clone(),
            });
        }
        Some(Delivery {
            scope: if self.scopes.dotenv.contains_key(&one.name) {
                ".env".to_owned()
            } else {
                self.scope_of(&one.origin)?
            },
            name: one.name.clone(),
            server: one.server.clone(),
        })
    }

    /// Laisse une redirection emmener le corps et les en-têtes qui portent des secrets vers les serveurs acceptés pour chacun d'eux.
    /// `accepted` : ceux que l'utilisateur a acceptés pour ce secret, `None` s'il a lui-même donné sa valeur.
    pub fn let_secrets_follow(
        &self,
        prepared: &mut Prepared,
        accepted: impl Fn(Option<&Delivery>) -> Vec<String>,
    ) {
        let resolved = &mut prepared.resolved;
        let common = |is_carried: fn(&Recipient) -> bool| {
            let carried = resolved.recipients.iter().filter(|one| is_carried(one));
            net::common(carried.map(|one| accepted(self.delivery(one).as_ref())))
        };
        let of_body = common(|one| one.is_in_body);
        let of_headers = common(|one| one.is_in_headers);
        if let Some(servers) = &mut resolved.body_servers {
            *servers = of_body;
        }
        if let Some(servers) = &mut resolved.header_servers {
            *servers = of_headers;
        }
    }

    fn scope_of(&self, origin: &Origin) -> Option<String> {
        Some(match origin {
            Origin::Runtime | Origin::Global => return None,
            Origin::Request => self.own_scope.clone(),
            Origin::Folder(folder) => scope(ScopeKind::Folder, &folder.path),
            Origin::Environment(file) => scope(ScopeKind::Environment, &file.path),
            Origin::Collection => scope(ScopeKind::Collection, &RelPath::default()),
        })
    }
}
