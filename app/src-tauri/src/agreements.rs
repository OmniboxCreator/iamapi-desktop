//! Ce que l'utilisateur permet à une collection, qu'un collègue a pu écrire : joindre un fichier d'ailleurs, passer par un proxy,
//! envoyer un secret à un serveur. La question est posée par le système, jamais par la webview, et l'accord ne vaut que pour ce qu'elle cite.

use crate::api::*;
use crate::collections::{Space, still};
use crate::documents::find;
use crate::gestures::real;
use crate::given;
use crate::reading::{Cited, Outgoing, Part, Place, Reading};
use crate::sending::refuse_proxy;
use crate::shell::{Shell, hold};
use crate::shown::redactor;
use iamapi_core::error::{Code, Result as CoreResult};
use iamapi_core::model::{OpenCollection, Request};
use iamapi_core::net::{covers, session_wanted};
use iamapi_core::request::{self, Chain, Defaults, ManualProxy, Proxy, Resolved, Signing};
use iamapi_core::request::{AllowedProfile, profile_wanted};
use iamapi_core::run::{Delivery, SCRIPTS, TOKEN};
use iamapi_core::vars::Scopes;
use iamapi_core::vault::Owner;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use url::Host;

impl Shell {
    /// Chaque fichier choisi est permis, lui seul : le choisir dans le dialogue du système est déjà un accord. `certificate` : il ne
    /// vaut que pour présenter un certificat ou sa clé, jamais pour les joindre.
    pub fn files_pick(
        &self,
        doc: DocId,
        many: bool,
        certificate: bool,
    ) -> Result<Vec<String>, Failure> {
        let space = self.place(&doc)?;
        let title = match certificate {
            true => "ui.settings.certificate_pick",
            false => "ui.files.pick",
        };
        let picked = self.host.pick_files(&self.say(title), many);
        let root = space.root.clone().unwrap_or_default();
        let mut written = Vec::new();
        for file in picked {
            match check_file(&file, &root) {
                Err(error) if error.code == Code::RequestFileOutside => {
                    self.allow_file(&space, &doc, real(&file), certificate)?;
                }
                checked => checked?,
            }
            written.push(relative(&file, &root));
        }
        Ok(written)
    }

    pub fn files_allow(&self, doc: DocId, revision: u32) -> Result<bool, Failure> {
        let space = self.place(&doc)?;
        let refusal = match self.outgoing(&space, &doc, &Cited::at(revision), Part::Whole) {
            // Déjà permis : un second clic, par exemple.
            Ok(_) => return Ok(true),
            Err(refusal) => refusal,
        };
        let is_certificate = refusal.code == Code::RequestCertificateOutside.as_str();
        let is_outside = is_certificate || refusal.code == Code::RequestFileOutside.as_str();
        let path = refusal.params.get("path").filter(|_| is_outside);
        // Tiré d'un secret, ce chemin n'est pas cité : on n'accepte pas ce qu'on ne voit pas.
        let Some(path) = path.filter(|path| !path.contains("{{")) else {
            return Err(refusal);
        };
        // Rien n'est tenu pendant la question, ni touché avant sa réponse : ce peut être un partage réseau.
        let question = if is_certificate {
            "ui.certificate.question"
        } else {
            "ui.files.question"
        };
        if !self.agree(&space, &doc, question, &[("path", path)])? {
            return Ok(false);
        }
        // Celui que la question citait, à la lettre : le relire suivrait un lien mis pendant la réponse.
        self.allow_file(&space, &doc, path.into(), is_certificate)?;
        Ok(true)
    }

    pub fn proxy_allow(&self, doc: DocId, revision: u32) -> Result<bool, Failure> {
        let space = self.place(&doc)?;
        // Le même pour une demande de jeton, que ni l'adresse ni le corps n'empêchent.
        let outgoing = self.outgoing(&space, &doc, &Cited::at(revision), Part::Auth)?;
        let Err(refusal) = refuse_proxy(&outgoing) else {
            return Ok(true);
        };
        let Proxy::Manual(proxy) = &outgoing.prepared.resolved.proxy else {
            return Ok(true);
        };
        let name = shown_proxy(proxy);
        // Une variable manque à son nom. Ailleurs, elle ne change pas ce que l'on accepte.
        if name.contains("{{") {
            outgoing.refuse_missing()?;
        }
        if refusal.params.get("proxy") != Some(&name) {
            return Err(refusal);
        }
        if !self.agree(&space, &doc, "ui.proxy.question", &[("proxy", &name)])? {
            return Ok(false);
        }
        let mut inside = space.lock();
        let allowed = &mut inside.choices.allowed_proxies;
        if !allowed.contains(&name) {
            allowed.push(name);
        }
        self.keep_collection(&space, &inside);
        drop(inside);
        self.tell_agreement(&space, false);
        Ok(true)
    }

    /// Accords de cette collection, serveur par serveur : ceux de [`given`], puis ceux de chaque secret. Un serveur tiré d'un secret
    /// se montre masqué, comme partout.
    pub fn secret_servers(&self, collection: CollectionId) -> Result<Vec<AllowedServer>, Failure> {
        let rows = self.allowed_servers(&*self.space(&collection)?)?;
        Ok(rows.into_iter().map(|(_, shown)| shown).collect())
    }

    /// `rank` et `shown` : la ligne telle que l'écran la montre. Si elle a changé depuis, rien n'est retiré.
    pub fn server_revoke(
        &self,
        collection: CollectionId,
        rank: u32,
        shown: AllowedServer,
    ) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let mut rows = self.allowed_servers(&space)?.into_iter();
        let found = rows.nth(rank as usize).filter(|(_, own)| *own == shown);
        let (server, AllowedServer { scope, name, .. }) =
            found.ok_or_else(|| Failure::ui("ui.doc_stale"))?;
        let row = (scope, name, server);
        if self.withdraw(&space, &row)? {
            return Ok(());
        }
        let (scope, name, server) = row;
        if let Some(owner) = self.reader(&space)? {
            self.vault(|vault| vault.revoke(&owner, &(scope, name), &server))?;
        }
        Ok(())
    }

    /// Chaque serveur en clair, et sa ligne.
    fn allowed_servers(&self, space: &Space) -> Result<Vec<(String, AllowedServer)>, Failure> {
        let mut rows = given::rows(&self.ready(space)?.choices);
        let first = rows.len();
        let mut secrets = Vec::new();
        // Sans coffre, aucun secret : inutile d'en demander un pour montrer le reste.
        let owner = match self.vault_file().exists() {
            true => self.reader(space)?,
            false => None,
        };
        if let Some(owner) = owner {
            for ((scope, name), servers) in self.vault(|vault| vault.servers(&owner))? {
                let own = servers.into_iter();
                rows.extend(own.map(|server| (scope.clone(), name.clone(), server)));
            }
            let kept = self.vault(|vault| vault.all(&owner))?;
            secrets.extend(kept.into_iter().map(|(_, _, value)| value));
        }
        rows[first..].sort();
        let redactor = redactor(secrets);
        let shown = rows.into_iter().map(|(scope, name, server)| {
            let masked = redactor.redact(&server).into_owned();
            let server_shown = AllowedServer {
                scope,
                name,
                server: masked,
            };
            (server, server_shown)
        });
        Ok(shown.collect())
    }

    pub fn files_forget(
        &self,
        collection: CollectionId,
        file: u32,
        certificate: bool,
    ) -> Result<(), Failure> {
        let space = self.space(&collection)?;
        let mut inside = self.ready(&space)?;
        let files = if certificate {
            &mut inside.choices.allowed_certificates
        } else {
            &mut inside.choices.allowed_files
        };
        if (file as usize) < files.len() {
            files.remove(file as usize);
        }
        self.keep_collection(&space, &inside);
        drop(inside);
        self.tell_agreement(&space, true);
        Ok(())
    }

    /// Chaque clé du `.env`, puis chaque serveur où elle partirait, une fois jusqu'à la fermeture de l'application. Ni le fichier ni ses
    /// valeurs ne passent par la webview.
    pub(crate) fn agree_dotenv(
        &self,
        space: &Space,
        outgoing: &mut Outgoing,
    ) -> Result<(), Failure> {
        let names = outgoing.prepared.dotenv_names();
        let names: Vec<_> = names.map(str::to_owned).collect();
        if !names.is_empty() && space.root.is_some() {
            self.agree_dotenv_keys(space, &names)?;
            let store = self.ready(space)?.store()?.clone();
            outgoing.context.read_dotenv(&store, &names)?;
            outgoing.prepare_again()?;
        }
        let redactor = outgoing.prepared.redactor();
        for target in outgoing.context.deliveries(&outgoing.prepared) {
            if target.scope != ".env" {
                continue;
            }
            let (key, server) = (&*target.name, &*target.server);
            if space.trust().allows_dotenv(key, Some(server)) {
                continue;
            }
            let shown = redactor.redact(server);
            let about = [("key", key), ("server", &*shown)];
            if shown != server || !self.agree_in(space, "ui.dotenv.send", &about)? {
                return Err(Failure::ui("ui.server_refused").with("server", shown.into_owned()));
            }
            space.trust().allow_dotenv(key, Some(server));
        }
        Ok(())
    }

    /// Clés que des scripts nomment. Absente du fichier, une clé reste inconnue du script : c'est à lui de s'en passer.
    pub(crate) fn agree_dotenv_of_scripts(
        &self,
        space: &Space,
        outgoing: &mut Outgoing,
    ) -> Result<(), Failure> {
        let store = self.ready(space)?.store()?.clone();
        let names = outgoing.context.dotenv_of_scripts(&store)?;
        if names.is_empty() {
            return Ok(());
        }
        self.agree_dotenv_keys(space, &names)?;
        outgoing.context.read_dotenv(&store, &names)?;
        Ok(())
    }

    fn agree_dotenv_keys(&self, space: &Space, names: &[String]) -> Result<(), Failure> {
        for key in names {
            if space.trust().allows_dotenv(key, None) {
                continue;
            }
            if !self.agree_in(space, "ui.dotenv.read", &[("key", key)])? {
                return Err(Failure::ui("ui.cancelled"));
            }
            space.trust().allow_dotenv(key, None);
        }
        Ok(())
    }

    /// Ce que des scripts ont préparé après avoir reçu un secret : chaque serveur qui le recevrait, comme pour leurs propres envois.
    fn agree_prepared(&self, space: &Space, outgoing: &Outgoing) -> Result<(), Failure> {
        let deliveries = outgoing.context.deliveries(&outgoing.prepared);
        for one in deliveries.iter().filter(|one| one.scope == SCRIPTS) {
            let shown = outgoing
                .prepared
                .redactor()
                .redact(&one.server)
                .into_owned();
            // Tiré d'un secret, il ne se montre ni ne se retient.
            let is_seen = shown == one.server;
            let question = "ui.scripts.request_question";
            if !is_seen || !self.agree_script_server(space, question, &one.server)? {
                let refused = Failure::ui("ui.scripts.server_refused");
                return Err(refused.with("server", shown));
            }
        }
        Ok(())
    }

    /// Un secret ne part que vers un serveur accepté pour lui (D-SEC-07) : un `git pull` change l'adresse, pas le coffre. La question
    /// est posée ici, pendant l'envoi, et le coffre retient l'accord.
    ///
    /// Posée à chaque envoi, elle se validerait sans être lue. Passent donc sans elle : le tout premier serveur d'une collection, et
    /// un secret encore jamais parti, s'il va à un serveur qu'elle emploie déjà. Une valeur que l'utilisateur vient de taper suit
    /// les accords de la place où elle sera rangée ; sans place encore, elle n'en a aucun. Hors d'une collection, il a écrit l'adresse
    /// comme le secret.
    pub(crate) fn agree_servers(
        &self,
        space: &Space,
        doc: &DocId,
        outgoing: &mut Outgoing,
    ) -> Result<(), Failure> {
        let mut deliveries = outgoing.context.deliveries(&outgoing.prepared);
        if space.root.is_none() || deliveries.is_empty() {
            return Ok(());
        }
        self.agree_prepared(space, outgoing)?;
        deliveries.retain(|one| one.scope != SCRIPTS && one.scope != TOKEN);
        // Sans identité, elle n'a aucun secret au coffre : il reste ce que ses scripts ont préparé.
        let owner = self.reader(space)?;
        let mut rules = self.server_rules(owner.as_ref())?;
        let reading = Reading::new(self, space, doc);
        let place = |one: &Delivery, known: &HashMap<Place, _>| {
            reading.place(&one.scope, &one.name, |place| known.contains_key(place))
        };
        let placed = deliveries.iter();
        let placed = placed.filter_map(|one| Some((place(one, &rules.known)?, one.server.clone())));
        let placed: Vec<_> = placed.collect();
        let is_rewritten = |one: &&Delivery| {
            let place = place(one, &rules.known);
            place.is_some_and(|place| rules.scripted.contains(&place))
        };
        let rewritten = deliveries.iter().filter(is_rewritten);
        let rewritten = rewritten.map(|one| (one.scope.clone(), one.name.clone()));
        let rewritten: HashSet<_> = rewritten.collect();
        let mut agreed =
            self.agree_rewritten(space, (outgoing, &rewritten), &placed, &mut rules)?;
        let Rules {
            mut known, revoked, ..
        } = rules;
        let (new, asked) = unaccepted(placed, &known, &revoked);
        agreed.extend(new.iter().cloned());
        self.agree_asked(space, doc, (outgoing, &rewritten), &asked)?;
        self.agree_token(space, (outgoing, &rewritten), &asked)?;
        if let Some(owner) = owner.filter(|_| !agreed.is_empty()) {
            self.vault(|vault| vault.accept(&owner, &agreed))?;
        }
        for (place, server) in new {
            known.entry(place).or_default().push(server);
        }
        let unnamed = self.ready(space)?.choices.unnamed_servers();
        let accepted = |one: Option<&Delivery>| {
            let servers = unnamed.get(&*one?.scope).cloned();
            servers.or_else(|| known.get(&place(one?, &known)?).cloned())
        };
        let Outgoing {
            context, prepared, ..
        } = outgoing;
        context.let_secrets_follow(prepared, |one| accepted(one).unwrap_or_default());
        Ok(())
    }

    /// Une question par serveur, qui nomme les secrets, et le jeton OAuth 2.0 s'il y va aussi.
    fn agree_asked(
        &self,
        space: &Space,
        doc: &DocId,
        (outgoing, rewritten): (&Outgoing, &HashSet<Place>),
        asked: &[(String, String)],
    ) -> Result<(), Failure> {
        let tokens = token_servers(outgoing);
        for (server, names) in asked {
            let shown = shown_server(outgoing, rewritten, server)?;
            let names = match tokens.contains(server) {
                true => format!("{names}, {}", self.say("ui.server.token")),
                false => names.clone(),
            };
            let place = self.explained(&shown, server);
            let about = [("server", &*place), ("secrets", &*names)];
            if !self.agree(space, doc, "ui.server.question", &about)? {
                return Err(Failure::ui("ui.server_refused").with("server", shown));
            }
        }
        Ok(())
    }

    /// Le jeton OAuth 2.0 n'a pas de place au coffre : ses serveurs se retiennent avec la collection. Même le premier se demande : le
    /// navigateur a pu l'obtenir sans rien montrer, et la collection choisit quel secret figure à côté. `asked` : ceux que l'utilisateur
    /// vient d'accepter, jeton nommé.
    fn agree_token(
        &self,
        space: &Space,
        (outgoing, rewritten): (&Outgoing, &HashSet<Place>),
        asked: &[(String, String)],
    ) -> Result<(), Failure> {
        for server in token_servers(outgoing) {
            // Deux envois à la fois posent la question une seule fois.
            let _turn = hold(&space.asking);
            let is_listed = accepted(&self.ready(space)?.choices.allowed_token_servers, &server);
            if is_listed || accepted(&space.trust().token_servers, &server) {
                continue;
            }
            let shown = shown_server(outgoing, rewritten, &server)?;
            let is_told = asked.iter().any(|(one, _)| *one == server);
            let place = self.explained(&shown, &server);
            if !is_told && !self.agree_in(space, "ui.token.question", &[("server", &place)])? {
                return Err(Failure::ui("ui.token.server_refused").with("server", shown));
            }
            // Tiré d'un secret, il ne s'écrit pas en clair sur le disque : l'accord dure jusqu'à la fermeture.
            if shown == server {
                let mut inside = self.ready(space)?;
                inside.choices.allowed_token_servers.push(server);
                self.keep_collection(space, &inside);
            } else {
                space.trust().token_servers.push(server);
            }
        }
        Ok(())
    }

    /// Masquée, une adresse dit d'où elle vient : un import a pu apporter ce secret, que personne n'a alors tapé.
    fn explained(&self, shown: &str, server: &str) -> String {
        match shown == server {
            true => shown.to_owned(),
            false => format!("{shown}\n{}", self.say("ui.server.hidden")),
        }
    }

    /// Secrets dont un script a écrit la valeur, prise peut-être dans un autre : leur serveur s'accepte pour tous les scripts, et sa
    /// question le dit. Tiré d'un autre secret, il se montre masqué : la question ordinaire reste, à chaque nouvelle valeur.
    fn agree_rewritten(
        &self,
        space: &Space,
        (outgoing, rewritten): (&Outgoing, &HashSet<Place>),
        placed: &[Agreed],
        rules: &mut Rules,
    ) -> Result<Vec<Agreed>, Failure> {
        let mut agreed = Vec::new();
        for (place, server) in placed {
            let servers = rules.known.entry(place.clone()).or_default();
            let is_asked = rules.scripted.contains(place) && !accepted(servers, server);
            if !is_asked || shown_server(outgoing, rewritten, server)? != *server {
                continue;
            }
            let question = "ui.scripts.request_question";
            if !self.agree_script_server(space, question, server)? {
                let refused = Failure::ui("ui.scripts.server_refused");
                return Err(refused.with("server", server));
            }
            servers.push(server.clone());
            agreed.push((place.clone(), server.clone()));
        }
        Ok(agreed)
    }

    fn server_rules(&self, owner: Option<&Owner>) -> Result<Rules, Failure> {
        let rules = match owner {
            Some(owner) => self.vault(|vault| vault.server_rules(owner))?,
            None => Default::default(),
        };
        let mut found = Rules::default();
        for one in rules {
            if one.was_revoked {
                found.revoked.insert(one.place.clone());
            }
            if one.is_scripted {
                found.scripted.insert(one.place.clone());
            }
            found.known.insert(one.place, one.servers);
        }
        Ok(found)
    }

    /// La session ouverte sur ce poste ne va qu'aux adresses acceptées : la collection choisit l'adresse. Demandé à l'envoi,
    /// avant tout contact, puis retenu.
    pub(crate) fn agree_session(
        &self,
        space: &Space,
        doc: &DocId,
        outgoing: &mut Outgoing,
    ) -> Result<(), Failure> {
        while let Some(origin) = session_wanted(&outgoing.prepared.resolved) {
            // Un port tiré d'un secret ne se montre ni ne s'enregistre : l'envoi le refusera, masqué.
            if outgoing.prepared.redactor().redact(&origin) != origin {
                break;
            }
            self.agree_origin(space, doc, &origin)?;
            allow_origin(&mut outgoing.prepared.resolved, origin);
        }
        Ok(())
    }

    /// Aussi pour le proxy que choisit un script des réglages : lui n'est connu qu'une fois l'envoi parti.
    pub(crate) fn agree_origin(
        &self,
        space: &Space,
        doc: &DocId,
        origin: &str,
    ) -> Result<(), Failure> {
        // Acceptée par une autre requête depuis que celle-ci a été lue.
        let choices = self.ready(space)?.choices.allowed_sessions.clone();
        let about = [("origin", origin)];
        if !choices.iter().any(|one| one == origin)
            && !self.agree(space, doc, "ui.session.question", &about)?
        {
            return Err(Failure::ui("ui.session_refused").with("origin", origin));
        }
        self.allow_session(space, doc, origin)
    }

    /// Les clés d'un profil AWS du poste ne signent que pour les serveurs acceptés : la collection choisit l'adresse.
    pub(crate) fn agree_profile(
        &self,
        space: &Space,
        doc: &DocId,
        outgoing: &mut Outgoing,
    ) -> Result<(), Failure> {
        while let Some(wanted) = profile_wanted(&outgoing.prepared.resolved) {
            // Comme pour la session : un port tiré d'un secret ne se montre pas, l'envoi le refusera.
            if outgoing.prepared.redactor().redact(&wanted.host) != wanted.host {
                break;
            }
            let about = [("profile", &*wanted.name), ("host", &*wanted.host)];
            let one = (wanted.name.clone(), wanted.host.clone());
            let is_known = self.ready(space)?.choices.allowed_profiles.contains(&one);
            if !is_known && !self.agree(space, doc, "ui.profile.question", &about)? {
                return Err(Failure::ui("ui.profile_refused")
                    .with("profile", wanted.name)
                    .with("host", wanted.host));
            }
            self.allow_profile(space, doc, &wanted)?;
            if let Some(Signing::AwsV4 { allowed, .. }) = &mut outgoing.prepared.resolved.signing {
                allowed.push(wanted);
            }
        }
        Ok(())
    }

    fn allow_profile(
        &self,
        space: &Space,
        doc: &DocId,
        wanted: &AllowedProfile,
    ) -> Result<(), Failure> {
        let _unmoved = still(&space.moving);
        let mut inside = self.ready(space)?;
        let kept: &mut Vec<(String, String)> = match space.root {
            Some(_) => &mut inside.choices.allowed_profiles,
            None => &mut self.opened(&mut inside, doc)?.allowed_profiles,
        };
        let one = (wanted.name.clone(), wanted.host.clone());
        if !kept.contains(&one) {
            kept.push(one);
        }
        self.keep_collection(space, &inside);
        Ok(())
    }

    /// Rangé comme un fichier permis : par la collection, sinon par le seul document.
    fn allow_session(&self, space: &Space, doc: &DocId, origin: &str) -> Result<(), Failure> {
        let _unmoved = still(&space.moving);
        let mut inside = self.ready(space)?;
        let kept: &mut Vec<String> = match space.root {
            Some(_) => &mut inside.choices.allowed_sessions,
            None => &mut self.opened(&mut inside, doc)?.allowed_sessions,
        };
        if !kept.iter().any(|one| one == origin) {
            kept.push(origin.to_owned());
        }
        self.keep_collection(space, &inside);
        Ok(())
    }

    /// Question du système. `about` : ce sur quoi porte l'accord.
    fn agree(
        &self,
        space: &Space,
        doc: &DocId,
        question: &str,
        about: &[(&'static str, &str)],
    ) -> Result<bool, Failure> {
        let name = {
            let mut inside = self.ready(space)?;
            match space.root {
                Some(_) => find(&inside, "").map(|(_, name)| name),
                None => Some(self.opened(&mut inside, doc)?.name.clone()),
            }
        };
        Ok(self.confirm_for(&name.unwrap_or_default(), question, about))
    }

    /// La même, pour une collection.
    pub(crate) fn agree_in(
        &self,
        space: &Space,
        question: &str,
        about: &[(&'static str, &str)],
    ) -> Result<bool, Failure> {
        let name = self.ready(space)?.collection_name().to_owned();
        Ok(self.confirm_for(&name, question, about))
    }

    pub(crate) fn confirm_for(
        &self,
        name: &str,
        question: &str,
        about: &[(&'static str, &str)],
    ) -> bool {
        let name = ("name", name);
        let about = about.iter().map(|(key, text)| {
            // Plusieurs lignes, rendues sûres une à une par qui les réunit : voir `listed`.
            let is_list = matches!(*key, "files" | "write" | "requests");
            (
                *key,
                if is_list {
                    (*text).to_owned()
                } else {
                    legible(text)
                },
            )
        });
        let name = (name.0, legible(name.1));
        let params: BTreeMap<_, _> = about.chain([name]).collect();
        let question = self.say_with(question, &params);
        let [yes, no] = ["ui.agree", "ui.action.cancel"].map(|key| self.say(key));
        self.host.confirm(&question, &yes, &no)
    }

    /// Une collection garde ses accords ; un document qui n'en a pas garde les siens, en mémoire. `file` : chemin réel, liens suivis.
    fn allow_file(
        &self,
        space: &Space,
        doc: &DocId,
        file: PathBuf,
        is_certificate: bool,
    ) -> Result<(), Failure> {
        let _unmoved = still(&space.moving);
        let mut inside = self.ready(space)?;
        let (files, certificates) = match space.root {
            Some(_) => {
                let choices = &mut inside.choices;
                (
                    &mut choices.allowed_files,
                    &mut choices.allowed_certificates,
                )
            }
            None => {
                let doc = self.opened(&mut inside, doc)?;
                (&mut doc.allowed_files, &mut doc.allowed_certificates)
            }
        };
        let files = if is_certificate { certificates } else { files };
        if !files.contains(&file) {
            files.push(file);
        }
        self.keep_collection(space, &inside);
        drop(inside);
        self.tell_agreement(space, true);
        Ok(())
    }

    pub(crate) fn tell_agreement(&self, space: &Space, is_shown: bool) {
        let Some(id) = space.id.clone() else { return };
        if is_shown {
            let collection = space.describe(&space.lock());
            self.emit(AppEvent::CollectionChanged { collection });
        }
        self.emit(AppEvent::VariablesChanged { collection: id });
    }
}

/// Ces accords couvrent-ils ce serveur ?
pub(crate) fn accepted(servers: &[String], server: &str) -> bool {
    servers.iter().any(|one| covers(one, server))
}

/// Ce que le coffre dit des secrets d'une collection.
#[derive(Default)]
struct Rules {
    /// Serveurs acceptés pour chacun.
    known: HashMap<Place, Vec<String>>,
    /// Ceux dont un accord a été retiré.
    revoked: HashSet<Place>,
    /// Ceux qu'un script a écrits.
    scripted: HashSet<Place>,
}

/// Un secret, et un serveur où il peut partir.
type Agreed = (Place, String);

/// La session peut aller à cette origine, pour cet envoi.
pub fn allow_origin(resolved: &mut Resolved, origin: String) {
    // La demande de jeton garde sa propre copie des réglages.
    if let Some(grant) = &mut resolved.grant {
        grant.settings.allowed_sessions.push(origin.clone());
    }
    resolved.settings.allowed_sessions.push(origin);
}

/// Un serveur tel que sa question le montre. Composé d'un secret qu'un script a récrit, il ne se demande pas.
fn shown_server(
    outgoing: &Outgoing,
    rewritten: &HashSet<Place>,
    server: &str,
) -> Result<String, Failure> {
    let (context, prepared) = (&outgoing.context, &outgoing.prepared);
    context
        .shown_server(prepared, server, rewritten)
        .ok_or_else(|| {
            let masked = prepared.redactor().redact(server).into_owned();
            Failure::ui("ui.scripts.server_refused").with("server", masked)
        })
}

fn token_servers(outgoing: &Outgoing) -> Vec<String> {
    let deliveries = outgoing.context.deliveries(&outgoing.prepared).into_iter();
    let tokens = deliveries.filter(|one| one.scope == TOKEN);
    tokens.map(|one| one.server).collect()
}

/// Ce que le coffre retiendra une fois l'accord donné, et chaque question à poser : un serveur, et les noms de secrets. Tous y sont, en
/// plusieurs questions s'il le faut : une liste coupée en cacherait un derrière dix autres.
fn unaccepted(
    placed: Vec<Agreed>,
    known: &HashMap<Place, Vec<String>>,
    revoked: &HashSet<Place>,
) -> (Vec<Agreed>, Vec<(String, String)>) {
    const SHOWN: usize = 10;
    // Un accord retiré laisse la liste vide : la collection n'est pas neuve pour autant.
    let is_first = revoked.is_empty() && known.values().all(Vec::is_empty);
    let is_in = accepted;
    let is_employed = |server: &str| known.values().any(|servers| is_in(servers, server));
    let (mut new, mut asked) = (Vec::new(), BTreeMap::<String, Vec<String>>::new());
    for (place, server) in placed {
        let own = known.get(&place).map(Vec::as_slice).unwrap_or_default();
        if is_in(own, &server) {
            continue;
        }
        if revoked.contains(&place) || !own.is_empty() || !is_first && !is_employed(&server) {
            asked
                .entry(server.clone())
                .or_default()
                .push(place.1.clone());
        }
        new.push((place, server));
    }
    let questions = asked.iter().flat_map(|(server, names)| {
        let parts = names.chunks(SHOWN);
        parts.map(|names| (server.clone(), names.join(", ")))
    });
    (new, questions.collect())
}

/// `hôte:port`, tel qu'il sera joint : en minuscules et en punycode. C'est le nom sous lequel un proxy se montre, se demande et se
/// retient. Illisible, il reste tel quel : `net` le refusera.
pub fn shown_proxy(proxy: &ManualProxy) -> String {
    let ManualProxy { host, port, .. } = proxy;
    let joined = host
        .parse()
        .map(Host::Ipv6)
        .or_else(|_| Host::parse(host))
        .map(|joined| joined.to_string());
    let is_written = host.contains("{{");
    match joined.ok().filter(|_| !is_written) {
        Some(joined) => format!("{joined}:{port}"),
        None => format!("{host}:{port}"),
    }
}

/// Ce que `request` dirait de ce fichier, joint seul.
fn check_file(file: &Path, root: &Path) -> CoreResult<()> {
    let entry = json!({ "filePath": file.to_string_lossy(), "selected": true });
    let body = json!({ "type": "file", "data": [entry] });
    let request =
        json!({ "info": { "type": "http" }, "http": { "url": "http://localhost", "body": body } });
    let chain = Chain {
        collection: &OpenCollection::default(),
        folders: &[],
        request: &Request::from_value(&request).value,
    };
    let defaults = Defaults {
        root: root.to_owned(),
        allowed_files: Vec::new(),
        allowed_certificates: Vec::new(),
        allowed_sessions: Vec::new(),
        timeout: None,
        follow_redirects: false,
        max_redirects: 0,
        verify_tls: true,
        proxy: Proxy::Off,
    };
    request::resolve(&chain, &Scopes::default(), &defaults).map(drop)
}

/// Chemin à écrire dans la requête : depuis le dossier de la collection s'il y est, pour qu'il vaille chez un collègue.
fn relative(file: &Path, root: &Path) -> String {
    let has_root = !root.as_os_str().is_empty();
    let inside = file.strip_prefix(root).map(Path::to_owned);
    let inside = inside.or_else(|_| real(file).strip_prefix(real(root)).map(Path::to_owned));
    match inside.ok().filter(|_| has_root) {
        Some(inside) => {
            let names = inside.components().map(|name| name.as_os_str());
            let names: Vec<_> = names.map(|name| name.to_string_lossy()).collect();
            names.join("/")
        }
        None => file.to_string_lossy().into_owned(),
    }
}

/// Une question qui cite plusieurs choses, une par ligne.
pub(crate) fn listed(lines: impl IntoIterator<Item = String>) -> String {
    let lines = lines.into_iter().map(|line| legible(&line));
    lines.collect::<Vec<_>>().join("\n")
}

/// Un nom écrit par n'importe qui ne doit ni couper la question, ni y retourner le sens de lecture.
fn legible(text: &str) -> String {
    let is_hidden = |c: char| {
        let is_direction = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        c.is_control() || is_direction
    };
    text.replace(is_hidden, "\u{fffd}")
}
