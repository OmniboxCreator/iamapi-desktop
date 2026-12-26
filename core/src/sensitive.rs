//! Champs sensibles d'un fichier de collection : les trouver, les masquer, les remettre (docs/06, section 4).
//!
//! **C'est la seule liste.** Un champ hors de `auth`, `headers`, `variables` et `clientCertificates` est public : il
//! s'affiche, et s'enregistre dans la collection comme dans les brouillons. Dans ces quatre blocs, seul ce qui est nommé
//! ici est public. Les tests parcourent les types de [`crate::model`] et refusent un champ que personne n'a classé.
//!
//! La recherche suit les noms du format à toute profondeur : elle vaut pour une requête, un dossier, une collection, un
//! environnement, un exemple. Une forme inattendue (objet au lieu d'une liste, texte au lieu d'un objet, champ resté d'un
//! autre type, nom illisible) est cachée, pas montrée : un fichier que le modèle ne sait pas lire ne livre pas ses secrets.

use serde_json::Value;
use std::collections::HashSet;

#[cfg(test)]
mod tests;

/// Champs publics de chaque type d'authentification, par leur chemin depuis `auth`. Tout autre champ est sensible, et tous
/// ceux d'un type absent d'ici. `*` : n'importe quel nom ou rang. Seule une valeur simple est publique : un objet là où un
/// texte est attendu livre les siennes une par une.
const AUTH: [(&str, &[&str]); 10] = [
    ("basic", &["username"]),
    ("bearer", &[]),
    ("apikey", &["key", "placement"]),
    ("digest", &["username"]),
    ("wsse", &["username"]),
    ("ntlm", &["username", "domain"]),
    (
        "awsv4",
        &["accessKeyId", "service", "region", "profileName"],
    ),
    (
        "oauth1",
        &[
            "consumerKey",
            "callbackUrl",
            "verifier",
            "signatureMethod",
            "privateKey/type",
            "timestamp",
            "nonce",
            "version",
            "realm",
            "placement",
            "includeBodyHash",
        ],
    ),
    (
        "oauth2",
        &[
            "flow",
            "authorizationUrl",
            "accessTokenUrl",
            "refreshTokenUrl",
            "callbackUrl",
            "credentials/clientId",
            "credentials/placement",
            "resourceOwner/username",
            "scope",
            "state",
            // Valeurs libres, dont le nom décide : F-SEC-04 (phase 3) les examinera.
            "additionalParameters/*/*/*",
            "pkce/method",
            "pkce/disabled",
            "tokenConfig/id",
            "tokenConfig/placement/header",
            "tokenConfig/placement/query",
            "tokenConfig/source",
            "settings/autoFetchToken",
            "settings/autoRefreshToken",
        ],
    ),
    (
        "akamai-edgegrid",
        &[
            "nonce",
            "timestamp",
            "baseURL",
            "headersToSign",
            "maxBodySize",
        ],
    ),
];

/// Écrites sans objet, elles ne portent aucune valeur.
const NO_AUTH: [&str; 2] = ["inherit", "none"];

/// Le proxy n'a pas de type d'authentification.
const PROXY: [&str; 2] = ["username", "disabled"];

const CERTIFICATES: [&str; 6] = [
    "*/domain",
    "*/type",
    "*/certificateFilePath",
    "*/privateKeyFilePath",
    "*/pkcs12FilePath",
    "*/disabled",
];

/// D'un en-tête, sans sa valeur : son nom décide.
const HEADER: [&str; 5] = [
    "name",
    "description",
    "description/content",
    "description/type",
    "disabled",
];

/// D'une variable, sans sa valeur. `enabled` : écrit par d'anciens Bruno.
const VARIABLE: [&str; 12] = [
    "name",
    "secret",
    "type",
    "description",
    "description/content",
    "description/type",
    "disabled",
    "enabled",
    "value/type",
    "value/*/title",
    "value/*/selected",
    "value/*/value/type",
];

/// Valeur d'une variable ordinaire, seule, typée ou à variantes ; ou l'endroit où un coffre d'entreprise la range.
const VALUE: [&str; 9] = [
    "value",
    "value/data",
    "value/*/value",
    "value/*/value/data",
    "path",
    "secretName",
    "vaultName",
    "projectId",
    "secretReference",
];

/// Mots tolérés devant `{{jeton}}` dans un en-tête : ils ne sont pas le secret.
const SCHEMES: [&str; 4] = ["Basic", "Bearer", "Digest", "Token"];

/// En deçà, un morceau de valeur est trop banal pour être cherché partout.
const MIN_PIECE: usize = 8;

const MARK: &str = "{{$masked:";
const END: &str = "}}";

/// Pointeurs JSON des champs sensibles qui portent une valeur en clair : ce qui reste, blancs mis à part, une fois
/// les `{{…}}` retirés.
pub fn in_clear(value: &Value) -> Vec<String> {
    let mut clear = Finder::default();
    clear.any(value);
    clear.found
}

/// Copie où chaque valeur en clair d'un champ sensible devient `{{$masked:<pointeur>}}`. [`unmask`] la remet.
///
/// Un repère que le fichier portait déjà ne désigne plus que son propre champ : une collection reçue ne peut pas faire
/// recopier un secret ailleurs.
pub fn mask(value: &Value) -> Value {
    let mut masked = value.clone();
    Finder::default().marks(&mut masked, &mut own);
    for pointer in in_clear(value) {
        if let Some(field) = masked.pointer_mut(&pointer) {
            *field = format!("{MARK}{pointer}{END}").into();
        }
    }
    masked
}

/// Remet dans `value` les valeurs que [`mask`] a retirées, où que leurs repères aient été déplacés depuis.
/// `original` rend la valeur de départ, d'après son pointeur.
///
/// Rend aussi les champs dont la valeur est perdue : ils gardent un repère, à faire ressaisir et jamais à écrire. Un
/// champ devenu public est dans ce cas, car la valeur y serait montrée ; et un fichier reçu qui contient lui-même un repère.
pub fn unmask(value: &Value, original: impl Fn(&str) -> Option<Value>) -> (Value, Vec<String>) {
    // Un texte quelconque à la place de chaque repère : la recherche dit alors quels champs sont encore sensibles.
    let mut probe = value.clone();
    let mut has_marks = false;
    Finder::default().marks(&mut probe, &mut |_, text| {
        has_marks = true;
        *text = "x".into();
    });
    if !has_marks {
        return (probe, Vec::new());
    }
    let sensitive: HashSet<_> = in_clear(&probe).into_iter().collect();
    let mut whole = value.clone();
    let mut lost = Vec::new();
    Finder::default().marks(&mut whole, &mut |path, text| {
        let shown = text.as_str().filter(|_| sensitive.contains(path));
        match shown.and_then(|text| restored(text, &original)) {
            Some(restored) => *text = restored,
            None => {
                own(path, text);
                lost.push(path.to_owned());
            }
        }
    });
    (whole, lost)
}

/// `secret` d'une variable. Illisible, il compte comme vrai, ainsi que dans `model`.
pub fn is_secret(variable: &Value) -> bool {
    !matches!(variable["secret"], Value::Null | Value::Bool(false))
}

/// Ce qu'on copierait seul d'une valeur sensible : un jeton sans son type, un cookie sans ses voisins, puis sans son nom.
pub fn pieces(text: &str) -> Vec<&str> {
    let token = text.trim().split_once(char::is_whitespace);
    let token = token.filter(|(first, _)| is_scheme(first));
    let cookies = text.split(';').filter_map(|pair| {
        let (_, value) = pair.split_once('=')?;
        Some([pair.trim(), value.trim()])
    });
    let pieces = token.map(|(_, token)| token.trim()).into_iter();
    let pieces = pieces.chain(cookies.flatten());
    pieces.filter(|piece| piece.len() >= MIN_PIECE).collect()
}

/// Le champ désigné par `pointer` est-il sensible, même vide ou absent de `value` ? Pour décider où va une valeur
/// avant de l'y écrire.
pub fn is_sensitive(value: &Value, pointer: &str) -> bool {
    let mut probe = value.clone();
    let Some((parent, name)) = pointer.rsplit_once('/') else {
        return false;
    };
    match probe.pointer_mut(parent) {
        Some(Value::Object(fields)) => fields.insert(unescaped(name), "x".into()),
        _ => return false,
    };
    in_clear(&probe).iter().any(|field| field == pointer)
}

#[derive(Default)]
struct Finder {
    path: String,
    found: Vec<String>,
}

impl Finder {
    fn any(&mut self, value: &Value) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields {
                    self.at(name, |finder| finder.named(name, field));
                }
            }
            Value::Array(_) => self.each(value, Self::any),
            _ => {}
        }
    }

    fn named(&mut self, name: &str, value: &Value) {
        match name {
            "auth" if self.path.ends_with("/proxy/config/auth") => {
                self.texts(value, &PROXY, is_clear)
            }
            "auth" => self.auth(value),
            "headers" | "metadata" => self.headers(value),
            // Celles d'une requête GraphQL : un texte de son corps.
            "variables" if self.path.ends_with("/body/variables") => self.any(value),
            "variables" => self.variables(value),
            "clientCertificates" => self.texts(value, &CERTIFICATES, is_clear),
            _ => self.any(value),
        }
    }

    fn auth(&mut self, auth: &Value) {
        if NO_AUTH.iter().any(|kind| auth == kind) {
            return;
        }
        let known = AUTH.iter().find(|(kind, _)| auth["type"] == *kind);
        let (kind, public) = known.copied().unwrap_or_default();
        let mut public = [&["type"][..], public].concat();
        // Un chemin de fichier, pas la clé.
        if kind == "oauth1" && auth["privateKey"]["type"] == "file" {
            public.push("privateKey/value");
        }
        self.texts(auth, &public, is_clear);
    }

    /// Liste de `{ name, value }`, ou un seul. Sans nom lisible, ce peut être `Authorization` : tout se cache.
    fn headers(&mut self, value: &Value) {
        if value.is_array() {
            return self.each(value, Self::headers);
        }
        let credential = match &value["name"] {
            Value::String(name) => credential(name),
            Value::Number(_) | Value::Bool(_) => None,
            _ => return self.texts(value, &[], is_clear),
        };
        match credential {
            Some(is_clear) => self.texts(value, &HEADER, is_clear),
            None => self.texts(value, &[&HEADER[..], &["value"]].concat(), is_clear),
        }
    }

    /// Liste de variables, une seule, ou un objet dont chaque champ en est une.
    fn variables(&mut self, value: &Value) {
        match value {
            Value::Array(_) => self.each(value, Self::variables),
            Value::Object(fields) => {
                let is_one = ["name", "secret", "value"].map(|name| fields.contains_key(name));
                if !is_one.contains(&true) {
                    for (name, field) in fields {
                        self.at(name, |finder| finder.variables(field));
                    }
                } else if is_secret(value) {
                    self.texts(value, &VARIABLE, is_clear);
                } else {
                    self.texts(value, &[&VARIABLE[..], &VALUE].concat(), is_clear);
                }
            }
            _ => self.texts(value, &[], is_clear),
        }
    }

    /// Toutes les valeurs simples de `value`, sauf celles dont le chemin est dans `public`.
    fn texts(&mut self, value: &Value, public: &[&str], is_clear: fn(&str) -> bool) {
        let clear = match value {
            _ if public.contains(&"") && !value.is_object() && !value.is_array() => false,
            Value::Null => false,
            Value::String(text) => is_clear(text),
            // Écrits sans guillemets, ils valent leur texte.
            Value::Number(_) | Value::Bool(_) => true,
            Value::Array(_) => {
                let public = within(public, "*");
                return self.each(value, |finder, item| finder.texts(item, &public, is_clear));
            }
            Value::Object(fields) => {
                for (name, field) in fields {
                    let public = within(public, name);
                    self.at(name, |finder| finder.texts(field, &public, is_clear));
                }
                false
            }
        };
        if clear {
            self.found.push(self.path.clone());
        }
    }

    fn each(&mut self, value: &Value, mut visit: impl FnMut(&mut Self, &Value)) {
        for (rank, item) in value.as_array().into_iter().flatten().enumerate() {
            self.at(&rank.to_string(), |finder| visit(finder, item));
        }
    }

    /// Passe sur chaque texte qui contient un repère, avec son pointeur.
    fn marks(&mut self, value: &mut Value, visit: &mut impl FnMut(&str, &mut Value)) {
        match value {
            Value::Array(items) => {
                for (rank, item) in items.iter_mut().enumerate() {
                    self.at(&rank.to_string(), |finder| finder.marks(item, visit));
                }
            }
            Value::Object(fields) => {
                for (name, field) in fields {
                    self.at(name, |finder| finder.marks(field, visit));
                }
            }
            _ if value.as_str().is_some_and(|text| text.contains(MARK)) => visit(&self.path, value),
            _ => {}
        }
    }

    fn at(&mut self, name: &str, visit: impl FnOnce(&mut Self)) {
        let end = self.path.len();
        self.path.push('/');
        self.path
            .push_str(&name.replace('~', "~0").replace('/', "~1"));
        visit(self);
        self.path.truncate(end);
    }
}

/// Ce qui reste des chemins `public` une fois entré dans le champ `name`. Vide : ce champ lui-même.
fn within<'a>(public: &[&'a str], name: &str) -> Vec<&'a str> {
    let further = public.iter().filter(|path| !path.is_empty());
    let entered = further.filter_map(|path| {
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        (first == name || first == "*").then_some(rest)
    });
    entered.collect()
}

/// Règle d'un en-tête qui porte des identifiants. `None` : un autre.
fn credential(name: &str) -> Option<fn(&str) -> bool> {
    let is = |known: &str| name.trim().eq_ignore_ascii_case(known);
    if is("Authorization") || is("Proxy-Authorization") {
        return Some(is_clear_credential);
    }
    is("Cookie").then_some(is_clear_cookie)
}

/// Mot qui annonce un jeton dans un en-tête : `Bearer`, `Basic`…
pub(crate) fn is_scheme(word: &str) -> bool {
    let mut schemes = SCHEMES.iter();
    schemes.any(|scheme| word.eq_ignore_ascii_case(scheme))
}

fn is_clear(text: &str) -> bool {
    !written(text).trim().is_empty()
}

/// « Bearer {{jeton}} » ne montre rien.
fn is_clear_credential(text: &str) -> bool {
    let rest = written(text);
    let (first, value) = rest
        .trim()
        .split_once(char::is_whitespace)
        .unwrap_or((rest.trim(), ""));
    !value.trim().is_empty() || !first.is_empty() && !is_scheme(first)
}

/// Le nom d'un cookie n'est pas secret, sa valeur l'est.
fn is_clear_cookie(text: &str) -> bool {
    let rest = written(text);
    let values = rest
        .split(';')
        .map(|pair| pair.split_once('=').map_or(pair, |(_, value)| value));
    values.into_iter().any(|value| !value.trim().is_empty())
}

/// Ce qui est écrit dans un champ, sans ses `{{…}}`.
fn written(text: &str) -> String {
    let mut rest = text;
    let mut written = String::new();
    while let Some(start) = rest.find("{{") {
        let inside = &rest[start + 2..];
        let end = inside
            .find(['{', '}'])
            .filter(|end| inside[*end..].starts_with(END));
        let (kept, next) = match end {
            Some(end) => (start, &inside[end + END.len()..]),
            // Pas une référence : l'accolade est du texte.
            None => (start + 1, &rest[start + 1..]),
        };
        written.push_str(&rest[..kept]);
        rest = next;
    }
    written + rest
}

/// Texte où chaque repère a repris sa valeur. Seul dans son champ, il rend aussi un nombre tel quel.
fn restored(text: &str, original: &impl Fn(&str) -> Option<Value>) -> Option<Value> {
    let value = |pointer: &str| {
        original(pointer).filter(|value| match value {
            Value::String(text) => !text.contains(MARK),
            Value::Number(_) | Value::Bool(_) => true,
            _ => false,
        })
    };
    let alone = text
        .strip_prefix(MARK)
        .and_then(|text| text.strip_suffix(END));
    if let Some(found) = alone.and_then(value) {
        return Some(found);
    }
    let text_of = |pointer: &str| match value(pointer)? {
        Value::String(text) => Some(text),
        other => Some(other.to_string()),
    };
    replaced(text, text_of).map(Value::from)
}

/// Ramène les repères d'un texte à son propre champ : leur pointeur pourrait désigner demain la valeur d'une autre ligne.
fn own(path: &str, text: &mut Value) {
    let mark = |_: &str| Some(format!("{MARK}{path}{END}"));
    if let Some(own) = text.as_str().and_then(|text| replaced(text, mark)) {
        *text = own.into();
    }
}

/// Remplace chaque repère du texte. `None` si l'un d'eux n'a rien à prendre.
fn replaced(text: &str, by: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut parts = text.split(MARK);
    let mut whole = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (pointer, after) = part.split_once(END)?;
        whole.push_str(&by(pointer)?);
        whole.push_str(after);
    }
    Some(whole)
}

fn unescaped(name: &str) -> String {
    name.replace("~1", "/").replace("~0", "~")
}
