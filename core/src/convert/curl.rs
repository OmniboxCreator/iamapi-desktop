//! Commande curl collée : la même requête, à l'octet près.
//!
//! - **Ce que curl fait est refait** : méthode déduite, `Content-Type` par défaut, corps assemblé, `..` retirés de l'adresse,
//!   redirections suivies seulement si la commande le demande.
//! - **Rien n'est lu ni exécuté** : ni fichier (`-d @corps.json`, `-b cookies.txt`, `-K`), ni variable, ni `$(…)`.
//! - **Une option sans équivalent est signalée**, jamais une erreur.
//!
//! Faits établis avec curl 8.14.1 : `fixtures/curl` garde ce qu'il envoie, un essai le compare à ce que nous envoyons.

mod body;
mod options;
mod target;
#[cfg(test)]
mod tests;
mod words;

use super::import::hide::{Hider, MAX_SECRETS, is_telling};
use super::import::{ImportLine, ImportStatus, Notes, shown};
use super::postman::{
    after_scheme, cite, credentials, entry, note_dynamic, param, placeholders, split_query,
};
use crate::error::Code;
use crate::model::{
    Auth, AwsV4, Bearer, Body, Credentials, Details, Entry, Http, Ntlm, ParamKind, Request,
    Selectable, Setting, Settings, Text,
};
use crate::request::NEGOTIATE;
use crate::vars::next_placeholder;
use crate::vault::Secret;
use crate::yaml;
use body::Data;
use options::Arg;
use serde_json::{Value, json};
use std::collections::HashSet;
use target::Target;

/// Variable qui vaut `{{`. Ces deux accolades, dans une commande, sont du texte : écrites telles quelles, elles
/// désigneraient une variable. Une valeur n'est jamais relue, donc la référence à celle-ci suffit.
const BRACES: &str = "accolades";

/// Requête d'une commande curl. Pas de `Debug` : elle porte des secrets.
pub struct Curl {
    /// Requête au format de la collection, sans nom.
    pub request: Value,
    /// Valeurs des variables secrètes que la requête déclare.
    pub secrets: Vec<(String, Secret)>,
    /// `-k` : certificat non contrôlé. Jamais écrit dans un fichier, c'est à ce poste d'en décider.
    pub insecure: bool,
    /// `-x` : une requête ne porte pas de proxy. Il ne sert qu'une fois accepté, comme tout proxy d'une collection.
    pub proxy: Option<CurlProxy>,
    /// Ce qui n'a pas suivi.
    pub line: ImportLine,
}

/// Proxy lu dans une commande.
pub struct CurlProxy {
    /// Champ `config.proxy` d'une collection.
    pub value: Value,
    /// Variable secrète qu'il cite, à déclarer avec lui.
    pub password: Option<(String, Secret)>,
}

/// Première commande curl de `text`, copiée d'un navigateur, d'une documentation ou d'un terminal. `None` : il n'y en a pas,
/// elle n'a pas d'adresse, ou elle dépasse ce que peut faire une requête : [`yaml::MAX_BYTES`], ou [`MAX_SECRETS`].
pub fn curl(text: &str) -> Option<Curl> {
    if text.len() > yaml::MAX_BYTES {
        return None;
    }
    let line = words::read(text)?;
    let mut read = Read {
        replaced: line.command.replaced,
        ..Read::default()
    };
    if line.has_rest {
        read.notes.add(Code::ImportCurlRest, []);
    }
    if line.is_lossy {
        read.notes.add(Code::ImportCurlBytes, []);
    }
    let args = options::read(line.command.words);
    args.into_iter().for_each(|arg| read.arg(arg));
    read.finish()
}

/// Options lues. La dernière d'un même nom l'emporte, comme dans curl.
#[derive(Default)]
struct Read {
    addresses: Vec<String>,
    /// Mots qui n'en sont peut-être pas.
    doubtful: Vec<String>,
    method: Option<String>,
    headers: Vec<String>,
    data: Data,
    is_get: bool,
    is_head: bool,
    upload: Option<String>,
    /// Paramètres de `--url-query`.
    query: Vec<String>,
    user: Option<String>,
    scheme: Scheme,
    bearer: Option<String>,
    cookies: Vec<String>,
    agent: Option<String>,
    referer: Option<String>,
    is_following: bool,
    is_trusting: bool,
    max_redirects: Option<u32>,
    timeout: Option<u32>,
    is_insecure: bool,
    is_as_is: bool,
    has_no_pattern: bool,
    proxy: target::Proxy,
    /// Ce que le terminal aurait remplacé.
    replaced: Vec<String>,
    notes: Notes,
}

#[derive(Default)]
enum Scheme {
    #[default]
    Basic,
    Digest,
    Ntlm,
    Negotiate,
    Aws(String),
}

/// Affichage, progression, et ce que nous faisons déjà.
const SILENT: [&str; 15] = [
    "silent",
    "show-error",
    "verbose",
    "show-headers",
    "include",
    "progress-bar",
    "no-progress-meter",
    "no-buffer",
    "styled-output",
    "fail",
    "fail-early",
    "fail-with-body",
    "disable",
    "compressed",
    "http2",
];

/// Versions de HTTP.
const VERSIONS: [&str; 6] = [
    "http0.9",
    "http1.0",
    "http1.1",
    "http2-prior-knowledge",
    "http3",
    "http3-only",
];

impl Read {
    fn arg(&mut self, arg: Arg) {
        match arg {
            Arg::Address(address) => self.addresses.push(address),
            Arg::Doubtful(word) => self.doubtful.push(word),
            Arg::Unknown { name, .. } => self.no_equivalent(&name),
            Arg::Option {
                known,
                value,
                is_off,
            } => {
                let is_read = match known.has_value {
                    true => self.valued(known.name, value),
                    false => self.switch(known.name, !is_off),
                };
                if !is_read {
                    self.no_equivalent(&format!("--{}", known.name));
                }
            }
        }
    }

    fn no_equivalent(&mut self, option: &str) {
        self.notes.name(Code::ImportCurlOption, "option", option);
    }

    fn switch(&mut self, name: &str, is_on: bool) -> bool {
        match name {
            "get" => self.is_get = is_on,
            "head" => self.is_head = is_on,
            "insecure" => self.is_insecure = is_on,
            "location" => self.is_following = is_on,
            "location-trusted" => (self.is_following, self.is_trusting) = (is_on, is_on),
            "path-as-is" => self.is_as_is = is_on,
            "globoff" => self.has_no_pattern = is_on,
            "basic" => self.scheme = Scheme::Basic,
            "digest" if is_on => self.scheme = Scheme::Digest,
            "ntlm" if is_on => self.scheme = Scheme::Ntlm,
            "negotiate" if is_on => self.scheme = Scheme::Negotiate,
            _ if VERSIONS.contains(&name) => {
                let option = format!("--{name}");
                self.notes.name(Code::ImportCurlVersion, "option", &option);
            }
            _ => return SILENT.contains(&name) || !is_on,
        }
        true
    }

    /// Faux : option sans équivalent. Sa valeur n'est jamais citée, elle peut porter un secret.
    fn valued(&mut self, name: &str, value: String) -> bool {
        match name {
            "url" => self.addresses.push(value),
            "request" => self.method = Some(value),
            "header" if value.starts_with('@') => self.no_equivalent("--header @"),
            "header" => self.headers.push(value),
            "url-query" => self.query.push(value),
            "upload-file" => self.upload = Some(value),
            "user" => self.user = Some(value),
            "aws-sigv4" => self.scheme = Scheme::Aws(value),
            "oauth2-bearer" => self.bearer = Some(value),
            // Sans `=`, c'est un fichier à lire.
            "cookie" if value.contains('=') => self.cookies.push(value),
            "cookie" if value.is_empty() => {}
            "cookie" => self.no_equivalent("--cookie @"),
            "user-agent" => self.agent = Some(value),
            "referer" => self.referer = Some(value),
            "max-redirs" => self.max_redirects = value.parse().ok(),
            "max-time" => match value.parse::<f64>() {
                Ok(seconds) => self.timeout = Some((seconds * 1_000.0) as u32),
                Err(_) => return false,
            },
            _ => {
                return self.proxy.option(name, &value)
                    || self.data.option(name, value, &mut self.notes);
            }
        }
        true
    }
}

impl Read {
    fn finish(mut self) -> Option<Curl> {
        let address = self.address()?;
        let mut target = target::read(
            &address,
            self.has_no_pattern,
            self.is_as_is,
            &mut self.notes,
        );
        let mut headers = self.written_headers();
        let auth = self.auth(target.account.take(), headers.settles("Authorization"));
        self.add_headers(&mut headers);
        let is_written = self.method.as_ref().is_some_and(|one| !one.is_empty());
        let method = self.method();
        let body = self.body(&mut target, &mut headers);
        let is_plain = body.is_none() && matches!(method.as_str(), "GET" | "HEAD");
        if self.is_following && is_written && !is_plain {
            self.notes.add(Code::ImportCurlRedirect, []);
        }
        let params = split_query(target.parts().1).into_iter();
        let http = Http {
            method: Some(method.into()),
            url: Some(target.url.as_str().into()),
            headers: headers.sent,
            params: params.map(|line| param(line, ParamKind::Query)).collect(),
            body: body.map(Selectable::One).unwrap_or_default(),
            auth,
        };
        let request = Request {
            details: Details::Http(http),
            settings: self.settings(headers.omitted),
            ..Request::default()
        };
        self.sealed(&request, target.is_template)
    }

    fn method(&mut self) -> String {
        let deduced = match () {
            () if self.is_head => "HEAD",
            () if self.upload.is_some() => "PUT",
            () if !self.is_get && !self.data.is_empty() => "POST",
            () => "GET",
        };
        let written = self.method.take().filter(|method| !method.is_empty());
        let method = written.unwrap_or_else(|| deduced.to_owned());
        if method.bytes().any(|byte| byte.is_ascii_lowercase()) {
            // Elle partira en majuscules, comme de Bruno.
            self.no_equivalent(&format!("--request {}", shown(&method, 20)));
        }
        method
    }

    /// Corps. Ajoute aussi son type aux en-têtes, et à l'adresse ce qui doit y aller.
    fn body(&mut self, target: &mut Target, headers: &mut Headers) -> Option<Body> {
        let mut query = Vec::new();
        let sent = match &self.upload {
            Some(file) => self.data.upload(file, target, &mut self.notes),
            None if self.is_get => {
                query.extend(self.data.take_query(&mut self.notes));
                None
            }
            None => self.data.body(&headers.sent, &mut self.notes),
        };
        match query.is_empty() {
            true => query = split_url_query(&self.query),
            // curl oublie alors `--url-query`.
            false if !self.query.is_empty() => self.no_equivalent("--url-query"),
            false => {}
        }
        target.add_query(&query);
        let (body, announced) = sent?;
        match announced {
            _ if headers.has("Content-Type") => {}
            Some(announced) if !headers.omits("Content-Type") => {
                headers.sent.push(entry("Content-Type", announced));
            }
            // Le nôtre s'ajouterait ; pour `-T`, curl n'en annonce pas.
            None if self.upload.is_some() => headers.omitted.push("Content-Type".to_owned()),
            _ => {}
        }
        Some(body)
    }

    fn address(&mut self) -> Option<String> {
        let mut addresses = std::mem::take(&mut self.addresses);
        addresses.retain(|address| !address.trim().is_empty());
        if addresses.is_empty() {
            addresses = std::mem::take(&mut self.doubtful);
            // curl refuse une adresse qui a des blancs.
            addresses.retain(|word| !word.is_empty() && !word.contains(char::is_whitespace));
        }
        if addresses.len() > 1 {
            self.notes.add(Code::ImportCurlAddresses, []);
        }
        // Des guillemets perdus en route laissent des morceaux d'option parmi les adresses.
        let full = addresses.iter().position(|one| after_scheme(one) > 0);
        (!addresses.is_empty()).then(|| addresses.swap_remove(full.unwrap_or(0)))
    }

    /// Lignes de `-H`. `Nom:` retire l'en-tête que curl ajouterait, `Nom;` en envoie un vide, une ligne sans l'un ni l'autre ne
    /// part pas.
    fn written_headers(&mut self) -> Headers {
        let mut headers = Headers::default();
        for line in std::mem::take(&mut self.headers) {
            match line.split_once(':') {
                Some((name, value)) if value.trim().is_empty() => match name.trim() {
                    name if is(name, "Host") => self.no_equivalent("--header Host:"),
                    // Seul curl l'ajoute.
                    name if is(name, "Expect") => {}
                    name => headers.omitted.push(name.to_owned()),
                },
                Some((name, value)) => headers.sent.push(entry(name.trim(), value.trim())),
                None => match line.trim_end().strip_suffix(';') {
                    Some(name) if !name.contains(';') => headers.sent.push(entry(name.trim(), "")),
                    _ => self.no_equivalent("--header"),
                },
            }
        }
        headers
    }

    /// En-têtes des options `-A`, `-e`, `-b` et `--json`. Celui écrit par `-H` l'emporte.
    fn add_headers(&mut self, headers: &mut Headers) {
        let referer = self
            .referer
            .take()
            .map(|referer| match referer.split_once(";auto") {
                Some((referer, _)) => {
                    self.no_equivalent("--referer ;auto");
                    referer.to_owned()
                }
                None => referer,
            });
        if self.agent.as_deref() == Some("") {
            headers.omitted.push("User-Agent".to_owned());
        }
        let json = self.data.is_json().then(|| body::JSON.to_owned());
        let cookies = (!self.cookies.is_empty()).then(|| self.cookies.join(";"));
        for (name, value) in [
            ("User-Agent", self.agent.take()),
            ("Referer", referer),
            ("Cookie", cookies),
            ("Content-Type", json.clone()),
            ("Accept", json),
        ] {
            let value = value.filter(|value| !value.is_empty());
            if let Some(value) = value.filter(|_| !headers.settles(name)) {
                headers.sent.push(entry(name, value.trim()));
            }
        }
    }

    /// `account` : identifiants écrits dans l'adresse. `None` : aucune authentification, même si la collection en a une.
    /// `is_settled` : `-H` écrit déjà `Authorization`, ou le retire.
    fn auth(&mut self, account: Option<Credentials>, is_settled: bool) -> Option<Auth> {
        let given = self.user.take().map(|user| match user.split_once(':') {
            Some((name, password)) => credentials(name.to_owned(), password.to_owned()),
            // curl demande alors le mot de passe : il reste à saisir.
            None => Credentials {
                username: Some(user.into()),
                password: None,
            },
        });
        let bearer = self.bearer.take();
        // `-u` passe avant l'adresse.
        let account = given.or(account);
        if is_settled {
            // curl ne fait alors pas le sien.
            for (option, is_given) in [
                ("--user", account.is_some()),
                ("--oauth2-bearer", bearer.is_some()),
            ] {
                if is_given {
                    self.no_equivalent(option);
                }
            }
            return None;
        }
        let bearer = bearer.map(|token| {
            Auth::Bearer(Bearer {
                token: Some(token.into()),
            })
        });
        if bearer.is_some() && account.is_some() {
            // Le jeton l'emporte.
            self.no_equivalent("--user");
        }
        match (&self.scheme, account) {
            (Scheme::Basic, account) => bearer.or(account.map(Auth::Basic)),
            _ if bearer.is_some() => bearer,
            (_, None) => None,
            (Scheme::Aws(place), Some(account)) => Some(Auth::AwsV4(aws(place, account))),
            (Scheme::Digest, Some(account)) => Some(Auth::Digest(account)),
            (Scheme::Ntlm, Some(account)) => Some(Auth::Ntlm(ntlm(account))),
            (Scheme::Negotiate, Some(account)) => Some(Auth::Ntlm(negotiate(account))),
        }
    }

    fn settings(&self, omitted: Vec<String>) -> Settings {
        Settings {
            // L'adresse d'une commande est déjà encodée (F-REQ-13).
            encode_url: Some(Setting::Value(false)),
            timeout: self.timeout.map(Setting::Value),
            follow_redirects: Some(Setting::Value(self.is_following)),
            max_redirects: self
                .max_redirects
                .filter(|_| self.is_following)
                .map(Setting::Value),
            forward_authorization_header: Some(Setting::Value(self.is_trusting)),
            omit_headers: omitted.into_iter().map(Into::into).collect(),
            ..Settings::default()
        }
    }

    /// Met à l'abri les accolades, puis les secrets. `is_template` : l'adresse porte des `{{…}}`, que curl refuserait ; la
    /// commande vient d'un outil comme celui-ci, et ce sont des variables.
    fn sealed(mut self, request: &Request, is_template: bool) -> Option<Curl> {
        let mut value = request.to_value();
        let mut taken = HashSet::from([BRACES.to_owned()]);
        let mut variables = Vec::new();
        if is_template {
            cite(&value, &mut taken);
            note_variables(&value, &mut self.notes);
        } else if escape_braces(&mut value) {
            variables.push(json!({ "name": BRACES, "value": "{{" }));
        }
        let mut hider = Hider::new(&taken);
        hider.document(&mut value);
        if hider.found.len() > MAX_SECRETS {
            return None;
        }
        let secret = |name: &str| json!({ "secret": true, "name": name });
        // `-u nom` : curl demande le mot de passe. Déclaré sans valeur, il sera demandé ici aussi.
        let mut asked = None;
        if let Some(auth) = value
            .pointer_mut("/http/auth")
            .and_then(Value::as_object_mut)
            && auth.contains_key("username")
            && !auth.contains_key("password")
        {
            let name = hider.free_name("password");
            auth.insert("password".to_owned(), format!("{{{{{name}}}}}").into());
            asked = Some(secret(&name));
        }
        let secrets = hider.found;
        variables.extend(secrets.iter().map(|(name, _)| secret(name)));
        variables.extend(asked);
        if let Some(file) = value.as_object_mut().filter(|_| !variables.is_empty()) {
            // Après `info` et `http`, comme Bruno.
            file.shift_insert(2, "runtime".to_owned(), json!({ "variables": variables }));
        }
        let proxy = self.proxy.finish(&mut self.notes);
        Some(Curl {
            line: line(self.notes, &self.replaced, &value, &secrets),
            request: value,
            secrets,
            insecure: self.is_insecure,
            proxy,
        })
    }
}

/// Ce qui n'a pas suivi. `replaced` : ce que le terminal aurait remplacé ; `value`, `secrets` : ce que la commande est devenue.
fn line(
    mut notes: Notes,
    replaced: &[String],
    value: &Value,
    secrets: &[(String, Secret)],
) -> ImportLine {
    let mut reasons = Notes::default();
    let shown = value.to_string();
    for name in replaced {
        reasons.name(
            Code::ImportCurlShell,
            "name",
            citable(name, &shown, secrets),
        );
    }
    reasons.list.append(&mut notes.list);
    ImportLine {
        source: "curl".to_owned(),
        request: true,
        status: match reasons.list.is_empty() {
            true => ImportStatus::Converted,
            false => ImportStatus::Degraded,
        },
        target: None,
        renamed: false,
        reasons: reasons.list,
    }
}

/// De quoi montrer une variable du terminal. Dans `Pa$suite`, ce peut être un morceau de mot de passe : son nom ne se cite que si
/// la requête le montre déjà, ou si un secret n'est rien d'autre que lui, écrit comme tout le monde (`$API_TOKEN`).
fn citable<'n>(name: &'n str, shown: &str, secrets: &[(String, Secret)]) -> &'n str {
    let own = name.trim_matches(['$', '%']);
    let own = own.split_once(':').map_or(own, |(_, own)| own);
    let is_usual = is_telling(own) && !own.contains(|c: char| c.is_ascii_lowercase());
    let is_whole = secrets.iter().any(|(_, secret)| secret.expose() == name);
    match name.starts_with('%') {
        // `$(…)` ne cite rien.
        _ if name.contains('…') || shown.contains(name) || is_usual && is_whole => name,
        true => "%…%",
        false => "$…",
    }
}

#[derive(Default)]
struct Headers {
    sent: Vec<Entry>,
    /// Automatiques, à ne pas envoyer.
    omitted: Vec<String>,
}

impl Headers {
    fn has(&self, name: &str) -> bool {
        self.sent.iter().any(|one| is(&one.name, name))
    }

    fn omits(&self, name: &str) -> bool {
        self.omitted.iter().any(|one| is(one, name))
    }

    /// `-H` l'écrit ou le retire : curl ne l'ajoute pas.
    fn settles(&self, name: &str) -> bool {
        self.has(name) || self.omits(name)
    }
}

fn is(name: &str, known: &str) -> bool {
    name.eq_ignore_ascii_case(known)
}

fn split_url_query(options: &[String]) -> Vec<String> {
    let encoded = |option: &String| match option.strip_prefix('+') {
        Some(raw) => raw.to_owned(),
        None => body::url_encoded(option).unwrap_or_default(),
    };
    options.iter().map(encoded).collect()
}

/// `DOMAINE\nom`, ou `DOMAINE/nom`.
fn ntlm(account: Credentials) -> Ntlm {
    let user = account.username.as_deref().unwrap_or_default();
    let (domain, name) = match user.split_once(['\\', '/']) {
        Some((domain, name)) => (Some(domain.into()), name),
        None => (None, user),
    };
    Ntlm {
        username: Some(name.into()),
        password: account.password,
        domain,
    }
}

/// `-u :` : la session ouverte, qui s'écrit sans nom.
fn negotiate(account: Credentials) -> Ntlm {
    let written = |field: Option<Text>| field.filter(|text| !text.is_empty());
    Ntlm {
        username: written(account.username),
        password: written(account.password),
        domain: Some(NEGOTIATE.into()),
    }
}

/// `aws:amz:region:service`. Région et service absents se déduisent de l'hôte.
fn aws(place: &str, account: Credentials) -> AwsV4 {
    let mut places = place.split(':').skip(2).filter(|place| !place.is_empty());
    AwsV4 {
        access_key_id: account.username,
        secret_access_key: account.password,
        region: places.next().map(Into::into),
        service: places.next().map(Into::into),
        ..AwsV4::default()
    }
}

/// Dit chaque variable que cite un modèle : écrit par n'importe qui, il peut viser un secret de la collection où il est collé.
fn note_variables(value: &Value, notes: &mut Notes) {
    placeholders(value, &mut |name| {
        if !name.starts_with('$') {
            notes.name(Code::ImportVariable, "name", &format!("{{{{{name}}}}}"));
        }
    });
    note_dynamic(value, notes);
}

/// Écrit chaque `{{` d'un texte par une référence à [`BRACES`], s'il y désignerait une variable.
fn escape_braces(value: &mut Value) -> bool {
    match value {
        Value::String(text) if next_placeholder(text).is_some() => {
            *text = text.replace("{{", &format!("{{{{{BRACES}}}}}"));
            true
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |is, item| escape_braces(item) | is),
        Value::Object(fields) => {
            let fields = fields.values_mut();
            fields.fold(false, |is, field| escape_braces(field) | is)
        }
        _ => false,
    }
}
