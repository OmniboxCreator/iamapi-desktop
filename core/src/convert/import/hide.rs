//! Valeurs sensibles d'un document importé : chacune quitte le fichier pour une variable secrète.
//!
//! Quatre règles, de la plus sûre à la plus large :
//! 1. les champs de [`crate::sensitive`], seule liste des champs sensibles d'un fichier ;
//! 2. la valeur de tout couple nom et valeur dont le **nom parle** : en-tête, paramètre, champ de formulaire, variable ;
//! 3. dans n'importe quel texte, corps et documentation compris : le mot de passe d'une adresse (`schéma://nom:mot@hôte`), et
//!    où qu'ils soient, les couples `nom=valeur`, `nom: "valeur"` et `nom: Bearer valeur` dont le nom parle, champs d'un corps
//!    `multipart/form-data` compris ;
//! 4. une valeur trouvée par ces règles, partout ailleurs dans le même fichier, même encodée, dès [`MIN_SOUGHT`] octets.
//!
//! **Où la règle s'arrête.** Seul le nom décide. N'est pas reconnue, sauf par la règle 4 : une clé sous un nom banal
//! (`X-Client: 51c0ffee`), ou seule au milieu d'une phrase ; `nom: valeur` sans guillemets, comme en YAML ; un nom en plusieurs
//! mots (`mot de passe=…`) ; un élément XML ; un couple encodé dans la valeur d'un autre. Au milieu d'une ligne, une valeur sans
//! guillemets finit au premier blanc, guillemet, `;`, `<` ou `>`. `nom:mot@hôte` sans schéma n'est lu qu'au début de l'adresse
//! d'une requête. `key` ne parle que dans une adresse. La règle 4 ne va pas d'un fichier à l'autre, et laisse un réglage de cookie
//! ([`is_plain`]) là où il se répète. F-SEC-04 (phase 3) examinera les valeurs.
//!
//! Une valeur du coffre est littérale. Un champ qui mêle texte et `{{variable}}` garde donc ses références, et chacun de ses
//! morceaux en clair devient un secret : ce qui part ne change pas d'un octet.

mod passages;

use crate::convert::KEPT;
use crate::convert::postman::{after_scheme, without_names};
use crate::sensitive;
use crate::vars::next_placeholder;
use crate::vault::{MASK, Redactor, Secret};
use passages::replace;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;

/// Caractères gardés d'un nom de variable.
const MAX_NAME: usize = 40;

/// En deçà, une valeur est trop banale pour être cherchée partout.
const MIN_SOUGHT: usize = 8;

/// Valeurs sensibles d'un import. Chacune prend 2 Kio le temps de le lire, et un corps écrit pour nuire en porterait un demi-million.
pub(in crate::convert) const MAX_SECRETS: usize = 50_000;

/// En-têtes dont [`crate::sensitive`] connaît la forme, et ce qui y est public. Ailleurs, ces noms parlent comme d'autres.
const KNOWN_HEADERS: [&str; 3] = ["Authorization", "Proxy-Authorization", "Cookie"];

/// Champs dont le format fixe les valeurs, noms et scripts : aucune variable n'y est lue.
const FIXED: [&str; 11] = [
    "info",
    "name",
    "type",
    "method",
    "flow",
    "placement",
    "source",
    "signatureMethod",
    "pkce",
    "settings",
    "scripts",
];

/// Dernier mot d'un nom qui parle.
const WORDS: [&str; 19] = [
    "pwd",
    "creds",
    "iplanetdirectorypro",
    "mdp",
    "session",
    "sid",
    "pass",
    "jwt",
    "sig",
    "signature",
    "credential",
    "credentials",
    "jeton",
    "cookie",
    "authorization",
    "auth",
    "bearer",
    "csrf",
    "xsrf",
];
/// Fin de ce mot, seul ou collé à d'autres : `access_token`, `accesstoken`, `JSESSIONID`.
const ENDINGS: [&str; 15] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "motdepasse",
    "secret",
    "token",
    "apikey",
    "accesskey",
    "secretkey",
    "privatekey",
    "authkey",
    "appkey",
    "sessionid",
    "sessid",
];
/// Deux derniers mots, quand le dernier seul ne dit rien.
const PAIRS: [(&str, &str); 21] = [
    ("signing", "key"),
    ("encryption", "key"),
    ("account", "key"),
    ("token", "id"),
    ("secret", "id"),
    ("code", "verifier"),
    ("client", "assertion"),
    ("api", "key"),
    ("application", "key"),
    ("functions", "key"),
    ("access", "key"),
    ("private", "key"),
    ("secret", "key"),
    ("auth", "key"),
    ("subscription", "key"),
    ("app", "key"),
    ("shared", "key"),
    ("master", "key"),
    ("session", "id"),
    ("cle", "api"),
    ("de", "passe"),
];
/// Jetons qui n'ouvrent rien : la suite d'une liste.
const HARMLESS: [&str; 3] = ["page", "continuation", "cursor"];

/// Mots qui parlent même suivis d'un autre : `mdp_admin`. Les autres de [`WORDS`] sont trop courants : `auth_mode`, `session_max`.
const ANYWHERE: [&str; 4] = ["pwd", "mdp", "jwt", "jeton"];
/// Après un mot qui parle, ceux-ci disent que la valeur n'est pas le secret, mais une chose à son sujet : `token_type`, `secret_name`.
const ABOUT: [&str; 65] = [
    "alg",
    "algorithm",
    "at",
    "audience",
    "count",
    "date",
    "description",
    "domain",
    "duration",
    "email",
    "enabled",
    "endpoint",
    "exp",
    "expiration",
    "expire",
    "expired",
    "expires",
    "expiry",
    "field",
    "file",
    "format",
    "header",
    "hint",
    "host",
    "id",
    "in",
    "interval",
    "issuer",
    "label",
    "length",
    "lifetime",
    "limit",
    "location",
    "max",
    "method",
    "min",
    "mode",
    "name",
    "on",
    "param",
    "parameter",
    "path",
    "placement",
    "policy",
    "prefix",
    "provider",
    "realm",
    "required",
    "scope",
    "scopes",
    "server",
    "size",
    "state",
    "status",
    "suffix",
    "time",
    "timeout",
    "timestamp",
    "ttl",
    "type",
    "uri",
    "url",
    "usage",
    "username",
    "version",
];

/// Une valeur mise sous ce nom est-elle un secret ? Son dernier mot le dit, ou un mot sûr suivi d'une précision : `token_prod`,
/// `API_KEY_DEV`, `password_admin`.
pub fn is_telling(name: &str) -> bool {
    let words = words(name);
    let Some(last) = words.last().map(String::as_str) else {
        return false;
    };
    let is_about = ABOUT.contains(&last);
    let is_followed = |end: usize| tells(&words[..end], &ANYWHERE);
    tells(&words, &WORDS) || !is_about && (1..words.len()).any(is_followed)
}

/// Le dernier de ces mots parle-t-il ? `alone` : ceux qui le font seuls.
fn tells(words: &[String], alone: &[&str]) -> bool {
    let Some((last, before)) = words.split_last() else {
        return false;
    };
    let before = before.last().map(String::as_str).unwrap_or_default();
    let is_ending = ENDINGS.iter().any(|ending| last.ends_with(ending));
    if is_ending && last == "token" && HARMLESS.contains(&before) {
        return false;
    }
    is_ending || alone.contains(&last.as_str()) || PAIRS.contains(&(before, last.as_str()))
}

/// Mots d'un nom, en minuscules : `X-Api-Key`, `api_key2`, `apiKey` et `api%5Bkey%5D` donnent `api`, `key`.
fn words(name: &str) -> Vec<String> {
    let name = percent_decode_str(name).decode_utf8_lossy();
    let mut words = vec![String::new()];
    let mut was_lower = false;
    for c in name.chars() {
        let starts = c.is_uppercase() && was_lower;
        was_lower = c.is_lowercase() || c.is_numeric();
        if starts || !c.is_alphanumeric() {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphanumeric()) {
            word.extend(c.to_lowercase());
        }
    }
    let digits = |word: String| {
        word.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned()
    };
    let words = words.into_iter().map(digits);
    words.filter(|word| !word.is_empty()).collect()
}

/// Secrets d'un document, sortis de son contenu.
pub(in crate::convert) struct Hider<'t> {
    /// Noms que la source emploie ou déclare, et ceux donnés aux niveaux au-dessus : en reprendre un donnerait à l'un la
    /// valeur de l'autre.
    ///
    /// Ceux de la destination ne comptent pas : l'import y devient un dossier, qui passe avant ses environnements. Un
    /// environnement importé ensuite, lui, passe avant la collection : son plan le dit (`import.shadows`).
    taken: &'t HashSet<String>,
    /// Variable de chaque valeur : une seule par document.
    names: HashMap<String, String>,
    next: HashMap<String, u32>,
    /// Noms qui valent un secret, donnés ici ou repris de la source.
    given: HashSet<String>,
    /// Hôtes des adresses du document.
    pub hosts: HashSet<String>,
    /// Plus de [`MAX_SECRETS`] : la recherche s'est arrêtée là, et ce document ne doit pas servir.
    pub found: Vec<(String, Secret)>,
    /// Variables secrètes que ses scripts lisent, sans valeur dans la source.
    pub vault: BTreeSet<String>,
}

impl<'t> Hider<'t> {
    pub fn new(taken: &'t HashSet<String>) -> Self {
        Self {
            taken,
            names: HashMap::new(),
            next: HashMap::new(),
            given: HashSet::new(),
            hosts: HashSet::new(),
            found: Vec::new(),
            vault: BTreeSet::new(),
        }
    }

    /// Remplace tout ce qui est sensible dans `value`, un objet du format.
    pub fn document(&mut self, value: &mut Value) {
        for pointer in sensitive::in_clear(value) {
            let (hint, is_header) = hint(value, &pointer);
            if let Some(Value::String(text)) = value.pointer_mut(&pointer) {
                *text = match is_header {
                    true => self.credential(&hint, text),
                    false => self.text(&hint, text),
                };
            }
        }
        for auth in ["/http/auth", "/graphql/auth", "/request/auth"] {
            let auth = value.pointer_mut(auth).and_then(Value::as_object_mut);
            let Some(auth) = auth.filter(|auth| auth.get("password") == Some(&"".into())) else {
                continue;
            };
            // Sans mot de passe, le nom en tient lieu : c'est une clé (`-u sk_live_…:`).
            if let Some(Value::String(name)) = auth.get_mut("username") {
                *name = self.text("token", name);
            }
        }
        self.walk(value, false);
        let mut found = std::mem::take(&mut self.found);
        if let Some(sought) = Sought::new(&found, &self.hosts) {
            self.repeated(value, &sought);
        }
        found.append(&mut self.found);
        self.found = found;
    }

    /// `text` où chaque morceau hors des `{{…}}` est devenu une variable secrète. Des blancs seuls restent.
    pub fn text(&mut self, hint: &str, text: &str) -> String {
        outside(text, |clear| match clear.trim().is_empty() {
            true => clear.to_owned(),
            false => self.reference(hint, clear),
        })
    }

    /// Cache dans tout le document ce qui y a déjà été reconnu ailleurs.
    fn repeated(&mut self, value: &mut Value, sought: &Sought) {
        match value {
            Value::Array(items) => items
                .iter_mut()
                .for_each(|item| self.repeated(item, sought)),
            Value::Object(fields) => {
                let fields = fields.iter_mut();
                let free = fields.filter(|(key, _)| !FIXED.contains(&key.as_str()));
                free.for_each(|(_, field)| self.repeated(field, sought));
            }
            Value::String(text) if sought.is_in(text) => {
                let hidden = sought.replace(text, |hint, value| self.reference(hint, value));
                *text = self.readable(hidden, text);
            }
            _ => {}
        }
    }

    /// Textes d'un script, chacun avec le nom sous lequel il est écrit quand ce nom parle. Rend ceux qui changent.
    pub fn literals(&mut self, literals: &[(Option<String>, &str)]) -> Vec<Option<String>> {
        let mut found = std::mem::take(&mut self.found);
        let sought = Sought::new(&found, &self.hosts);
        let hidden = literals
            .iter()
            .map(|(hint, text)| {
                let mut hidden = match hint {
                    Some(hint) => self.credential(hint, text),
                    None => (*text).to_owned(),
                };
                self.passages(&mut hidden, after_scheme(text) > 0);
                if let Some(sought) = sought.as_ref().filter(|sought| sought.is_in(&hidden)) {
                    let all = sought.replace(&hidden, |hint, value| self.reference(hint, value));
                    hidden = self.readable(all, &hidden);
                }
                (hidden != *text).then_some(hidden)
            })
            .collect();
        found.append(&mut self.found);
        self.found = found;
        hidden
    }

    /// Déclare cette variable secrète. `is_stable` : ce nom vaut `value` partout où ce document est lu. Il en tient alors lieu là
    /// où elle se répète.
    pub fn declare(&mut self, name: &str, value: &str, is_stable: bool) {
        if self.found.len() > MAX_SECRETS {
            return;
        }
        if is_stable {
            let known = self.names.entry(value.to_owned());
            known.or_insert_with(|| name.to_owned());
            self.given.insert(name.to_owned());
        }
        self.found.push((name.to_owned(), Secret::new(value)));
    }

    fn reference(&mut self, hint: &str, value: &str) -> String {
        if let Some(name) = self.names.get(value) {
            return format!("{{{{{name}}}}}");
        }
        let name = self.free_name(hint);
        self.declare(&name, value, true);
        format!("{{{{{name}}}}}")
    }

    /// Nom de variable tiré de ce champ, que rien n'emploie.
    pub fn free_name(&mut self, hint: &str) -> String {
        let base = variable_name(hint);
        let next = self.next.entry(base.clone()).or_insert(1);
        loop {
            let name = match *next {
                1 => base.clone(),
                n => format!("{base}_{n}"),
            };
            *next += 1;
            if !self.taken.contains(&name) {
                return name;
            }
        }
    }

    /// `Bearer abc` : seul le jeton est secret.
    pub fn credential(&mut self, hint: &str, text: &str) -> String {
        let (scheme, rest) = text.split_at(text.find(char::is_whitespace).unwrap_or(0));
        let token = rest.trim_start();
        match sensitive::is_scheme(scheme) {
            true => {
                let kept = &text[..text.len() - token.len()];
                kept.to_owned() + &self.text(hint, token)
            }
            false => self.text(hint, text),
        }
    }

    /// `is_header` : `value` est un en-tête, ou leur liste.
    fn walk(&mut self, value: &mut Value, is_header: bool) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|item| self.walk(item, is_header)),
            Value::Object(fields) => {
                let is_query = fields.get("type") == Some(&"query".into());
                let is_sorted = |name: &str| {
                    let mut known = KNOWN_HEADERS.iter();
                    is_header && known.any(|known| name.trim().eq_ignore_ascii_case(known))
                };
                let name = fields.get("name").and_then(Value::as_str);
                let name = name.filter(|name| {
                    is_telling(name) && !is_sorted(name) || is_query && *name == "key"
                });
                let name = name.map(str::to_owned);
                if let (Some(name), Some(Value::String(text))) = (name, fields.get_mut("value")) {
                    *text = self.credential(&name, text);
                }
                for (key, field) in fields {
                    match (key.as_str(), field) {
                        // Un nom ne peut pas citer de variable : celui d'une requête est masqué à part.
                        ("info" | "name", _) => {}
                        // Du code : `token = pm.response…` n'y est pas un secret. Voir [`Self::literals`].
                        ("scripts", _) => {}
                        (key, Value::String(url)) if is_address(key, url) => {
                            self.hosts.insert(host(url).to_owned());
                            self.passages(url, true)
                        }
                        (key, field) => self.walk(field, matches!(key, "headers" | "metadata")),
                    }
                }
            }
            Value::String(text) => self.passages(text, false),
            _ => {}
        }
    }

    /// Cache les passages sensibles d'un texte quelconque.
    fn passages(&mut self, text: &mut String, is_address: bool) {
        let hidden = replace(text, is_address, |hint, value| self.credential(hint, value));
        if let Some(hidden) = hidden {
            *text = self.readable(hidden, text);
        }
    }

    /// `hidden`, s'il se relit : les variables de `text`, dans l'ordre, et des noms donnés ici. Une accolade jointe à une
    /// référence en change le nom, comme `{` devant `{{token}}` : tout le texte est alors caché.
    fn readable(&mut self, hidden: String, text: &str) -> String {
        let mut own = names(text).peekable();
        let is_known = |name: &str| own.next_if_eq(&name).is_some() || self.given.contains(name);
        let is_read = names(&hidden).all(is_known) && own.next().is_none();
        match is_read {
            true => hidden,
            false => self.text("secret", text),
        }
    }
}

/// Une adresse a ses propres fins : un blanc y est dans une valeur.
fn is_address(key: &str, text: &str) -> bool {
    key.to_ascii_lowercase().ends_with("url") || key == "value" && after_scheme(text) > 0
}

/// Hôte d'une adresse, sans son port.
fn host(url: &str) -> &str {
    let rest = &url[after_scheme(url)..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let server = authority.rsplit('@').next().unwrap_or_default();
    server.split(':').next().unwrap_or_default()
}

/// Noms que citent les `{{…}}` d'un texte.
fn names(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (_, name, after) = next_placeholder(text)?;
        text = after;
        Some(name)
    })
}

/// Valeurs reconnues dans un document, à chercher dans le reste.
struct Sought<'s> {
    redactor: Redactor,
    /// Nom de la variable de chacune.
    names: HashMap<&'s str, &'s str>,
}

impl<'s> Sought<'s> {
    /// `None` : aucune ne vaut d'être cherchée. Un mot de passe qui s'écrit comme l'hôte se lit dans l'adresse, quoi qu'on fasse.
    fn new(secrets: &'s [(String, Secret)], hosts: &HashSet<String>) -> Option<Self> {
        let is_banal = |text: &str, is_setting: bool| {
            let mut words = ENDINGS.iter();
            text.len() < MIN_SOUGHT
                || words.any(|word| text.eq_ignore_ascii_case(word))
                || (is_setting || hosts.contains(text)) && is_plain(text)
        };
        let mut names = HashMap::new();
        for (name, secret) in secrets {
            for (text, is_setting) in pieces(secret.expose()) {
                if !is_banal(text, is_setting) {
                    names.entry(text).or_insert(name.as_str());
                }
            }
        }
        let texts: Vec<_> = names.keys().map(|text| Secret::new(*text)).collect();
        (!texts.is_empty()).then(|| Self {
            redactor: Redactor::new(&texts),
            names,
        })
    }

    fn is_in(&self, text: &str) -> bool {
        matches!(self.redactor.redact(text), std::borrow::Cow::Owned(_))
    }

    /// Remplace chacune hors des `{{…}}`, sous l'écriture où elle se trouve.
    fn replace(&self, text: &str, mut by: impl FnMut(&str, &str) -> String) -> String {
        let mask = without_names(text);
        let mut marked = Vec::new();
        let mut marking = self.redactor.mark(mask.as_bytes(), KEPT);
        // Lire en mémoire n'échoue pas.
        let _ = marking.read_to_end(&mut marked);
        let mut replaced = String::new();
        let mut at = 0;
        // Un morceau sur deux est entre deux marques.
        for (rank, part) in marked.split(|byte| KEPT.contains(byte)).enumerate() {
            let end = at + part.len();
            // Si une marque coupait un caractère, tout se cacherait.
            let Some(part) = text.get(at..end) else {
                return by("secret", text);
            };
            match rank % 2 == 1 && !part.is_empty() {
                true => {
                    let name = self.names.get(part).copied();
                    replaced.push_str(&by(name.unwrap_or("secret"), part));
                }
                false => replaced.push_str(part),
            }
            at = end;
        }
        replaced
    }
}

/// Ce qu'on recopierait d'un secret : lui-même, un jeton sans son type, la valeur d'un cookie. Et si, d'après son nom, ce n'est
/// peut-être qu'un réglage. Un couple entier n'y est pas : caché dans une adresse, il en emporterait le nom du paramètre.
fn pieces(secret: &str) -> Vec<(&str, bool)> {
    let token = secret.split_once(char::is_whitespace);
    let token = token.filter(|(first, _)| sensitive::is_scheme(first));
    let cookies = secret.split(';').filter_map(|pair| pair.split_once('='));
    let mut pieces = vec![(secret, secret.contains('='))];
    pieces.extend(token.map(|(_, token)| (token.trim(), false)));
    pieces.extend(cookies.map(|(name, value)| (value.trim(), !is_telling(name))));
    pieces
}

/// Des mots et de petits nombres, comme `europe-west1` ou `Europe/Paris` : une clé tirée au hasard ne s'écrit pas ainsi.
pub(in crate::convert) fn is_plain(text: &str) -> bool {
    let text = percent_decode_str(text).decode_utf8_lossy();
    text.split(|c: char| !c.is_alphanumeric()).all(|block| {
        let word = block.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = block.len() - word.len();
        // `fr-FR`, `GMT`.
        let is_word = word.len() <= 3 || word.chars().skip(1).all(char::is_lowercase);
        let max_digits = if word.is_empty() { 4 } else { 2 };
        word.chars().all(char::is_alphabetic) && is_word && digits <= max_digits
    })
}

/// `text`, où `by` a refait chaque morceau hors des `{{…}}`.
fn outside(text: &str, mut by: impl FnMut(&str) -> String) -> String {
    let mut done = String::new();
    let mut rest = text;
    while let Some((before, _, after)) = next_placeholder(rest) {
        done.push_str(&by(before));
        done.push_str(&rest[before.len()..rest.len() - after.len()]);
        rest = after;
    }
    done + &by(rest)
}

/// De quoi montrer un nom ou un rapport sans ses passages sensibles.
#[derive(Default)]
pub(in crate::convert) struct Mask(Option<Redactor>);

impl Mask {
    /// `secrets` : ceux du même document.
    pub fn new(secrets: &[(String, Secret)]) -> Self {
        let all = secrets.iter().map(|(_, secret)| secret);
        Self((!secrets.is_empty()).then(|| Redactor::new(all)))
    }

    pub fn apply(&self, text: &str) -> String {
        // D'abord : un passage ne montrerait pas le bout qui dépasse du sien.
        let text = match &self.0 {
            Some(redactor) => redactor.redact(text),
            None => text.into(),
        };
        let hidden = replace(&text, after_scheme(&text) > 0, |_, value| {
            match has_clear(value) {
                true => MASK.to_owned(),
                false => value.to_owned(),
            }
        });
        hidden.unwrap_or_else(|| text.into_owned())
    }
}

fn has_clear(text: &str) -> bool {
    let mut rest = text;
    while let Some((before, _, after)) = next_placeholder(rest) {
        if !before.trim().is_empty() {
            return true;
        }
        rest = after;
    }
    !rest.trim().is_empty()
}

/// Nom de la variable tirée de ce champ, et si c'est la valeur d'un en-tête.
fn hint(value: &Value, pointer: &str) -> (String, bool) {
    let (parent, field) = pointer.rsplit_once('/').unwrap_or_default();
    let parent = value.pointer(parent).unwrap_or(&Value::Null);
    if field != "value" {
        return (field.to_owned(), false);
    }
    // Celle d'une clé d'API porte le nom de cette clé.
    if let Some(key) = parent["key"].as_str() {
        return (key.to_owned(), false);
    }
    match parent["name"].as_str() {
        Some(name) if name.to_ascii_lowercase().ends_with("authorization") => {
            ("token".to_owned(), true)
        }
        Some(name) => (name.to_owned(), true),
        None => ("private_key".to_owned(), false),
    }
}

fn variable_name(hint: &str) -> String {
    let name = words(hint).join("_");
    match name.char_indices().nth(MAX_NAME) {
        _ if name.is_empty() => "secret".to_owned(),
        Some((end, _)) => name[..end].to_owned(),
        None => name,
    }
}
