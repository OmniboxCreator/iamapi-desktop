//! Adresse à montrer dans l'arbre et le menu d'environnement : celle du fichier, sans les identifiants qu'elle porte.
//!
//! shortcut: des noms de paramètres reconnus ici ; prendre ceux de F-SEC-04 (phase 3) quand il les cherchera partout.

use iamapi_core::sensitive;
use serde_json::json;
use std::iter::repeat_n;

const MASK: &str = "•••";

/// `store` abrège au-delà, et ajoute « … ».
const MAX_WHOLE: usize = 255;

/// Où que ce soit dans le nom : `access_token`, `X-Amz-Signature`, `clientSecret`, `PHPSESSID`.
const PARTS: [&str; 16] = [
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "apikey",
    "accesskey",
    "credential",
    "signature",
    "authorization",
    "bearer",
    "cookie",
    "session",
    "sessid",
    "jwt",
];

/// Un mot entier seulement : `sort_key`, mais pas `monkey` ; `auth`, mais pas `author`.
const WORDS: [&str; 6] = ["key", "pwd", "pass", "auth", "sig", "sid"];

/// Écrits d'un seul tenant : une clé si ce qui précède dit laquelle.
const KEYS: [&str; 10] = [
    "auth",
    "private",
    "client",
    "subscription",
    "shared",
    "master",
    "account",
    "app",
    "user",
    "encryption",
];

/// Compte et mot de passe de l'adresse, et valeur des paramètres dont le nom est sensible. Une référence `{{jeton}}` reste :
/// elle ne montre rien.
pub fn shown(address: &str) -> String {
    let signs = without_names(address);
    let is_scheme = |start: &usize| !signs[..*start].contains(['/', '?', '#']);
    let start = signs.find("://").filter(is_scheme).map_or(0, |at| at + 3);
    let end = |from: usize, signs_at: &[char]| {
        let found = signs[from..].find(signs_at);
        found.map_or(signs.len(), |at| from + at)
    };
    let path = end(start, &['/', '?', '#']);
    let params = end(path, &['?', '#']);
    // Coupée avant le `@`, elle ne dit plus où finit le mot de passe.
    let is_cut = path == address.len() && address.chars().count() > MAX_WHOLE;
    let server = match signs[start..path].rfind('@') {
        Some(at) => format!("{MASK}{}", &address[start + at..path]),
        None if is_cut => MASK.to_owned(),
        None => address[start..path].to_owned(),
    };
    let mut shown = format!("{}{server}{}", &address[..start], &address[path..params]);
    let mut from = params;
    for piece in signs[params..].split_inclusive(['?', '&', '#', ';']) {
        shown += &param(&address[from..from + piece.len()]);
        from += piece.len();
    }
    shown
}

/// Même longueur, chaque `{{…}}` effacé : le nom d'une variable, comme `{{?Compte}}`, peut contenir les signes qui découpent une
/// adresse.
fn without_names(address: &str) -> String {
    let mut signs = String::with_capacity(address.len());
    let mut rest = address;
    while let Some((before, name)) = rest.split_once("{{")
        && let Some((name, after)) = name.split_once("}}")
    {
        signs += before;
        signs.extend(repeat_n('\0', name.len() + "{{}}".len()));
        rest = after;
    }
    signs + rest
}

/// `nom=valeur`, et le signe qui le sépare du suivant.
fn param(text: &str) -> String {
    let end = text.trim_end_matches(['?', '&', '#', ';']).len();
    match text[..end].split_once('=') {
        Some((name, value)) if is_sensitive(name) && is_clear(value) => {
            format!("{name}={MASK}{}", &text[end..])
        }
        _ => text.to_owned(),
    }
}

fn is_sensitive(name: &str) -> bool {
    // `clientKey` en a deux, comme `client_key`.
    let mut spaced = String::with_capacity(name.len());
    let mut was_small = false;
    for c in name.chars() {
        if was_small && c.is_uppercase() {
            spaced.push(' ');
        }
        was_small = c.is_lowercase() || c.is_numeric();
        spaced.extend(if c.is_alphanumeric() {
            c.to_lowercase().next()
        } else {
            Some(' ')
        });
    }
    let joined = spaced.replace(' ', "");
    let is_key = |word: &str| KEYS.contains(&word.strip_suffix("key").unwrap_or_default());
    PARTS.iter().any(|part| joined.contains(part))
        || spaced
            .split(' ')
            .any(|word| WORDS.contains(&word) || is_key(word))
}

/// Même règle que pour un champ sensible : ce qui reste une fois les `{{…}}` retirés.
fn is_clear(value: &str) -> bool {
    !sensitive::in_clear(&json!({ "auth": { "type": "bearer", "token": value } })).is_empty()
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn credentials_and_sensitive_parameters_are_masked_and_the_rest_is_untouched() {
        let cases = [
            ("https://moi:s3cret@h.test/a", "https://•••@h.test/a"),
            ("moi:p@ss@h.test:8080/a@b", "•••@h.test:8080/a@b"),
            (
                "{{host}}/a?page=1&api_key=abc&sort=z",
                "{{host}}/a?page=1&api_key=•••&sort=z",
            ),
            (
                "/a?X-Amz-Signature=f00#access_token=eyJ",
                "/a?X-Amz-Signature=•••#access_token=•••",
            ),
            (
                "/a?clientSecret=x;Key=y;pwd=z",
                "/a?clientSecret=•••;Key=•••;pwd=•••",
            ),
            // Rien à cacher.
            (
                "{{host}}/a?token={{jeton}}&key=",
                "{{host}}/a?token={{jeton}}&key=",
            ),
            (
                "/a?author=Zola&monkey=1&x=a=b&keyboard=fr&authors=2",
                "/a?author=Zola&monkey=1&x=a=b&keyboard=fr&authors=2",
            ),
            (
                "{{host}}/go?to=http://x.test/@me",
                "{{host}}/go?to=http://x.test/@me",
            ),
            ("", ""),
        ];
        for (written, expected) in cases {
            assert_eq!(shown(written), expected);
        }
    }

    /// `{{?Compte}}` se demande à l'envoi (F-VAR-10) : ce « ? » n'est pas le début des paramètres.
    #[test]
    fn the_name_of_a_variable_does_not_cut_the_address() {
        for name in ["?Compte", "a/b", "a#b", "été&co"] {
            let account = format!("https://{{{{{name}}}}}:s3cret@h.test/a?page=1");
            assert_eq!(shown(&account), "https://•••@h.test/a?page=1");
            let host = format!("https://{{{{{name}}}}}/a?token=s3cret");
            assert_eq!(shown(&host), host.replace("s3cret", "•••"));
            let param = format!("/a?token=s3cret{{{{{name}}}}}&page=1");
            assert_eq!(shown(&param), "/a?token=•••&page=1");
        }
        assert_eq!(
            shown("https://moi:s3{{cret@h.test/a"),
            "https://•••@h.test/a"
        );
    }

    #[test]
    fn a_sensitive_name_is_known_however_it_is_written() {
        let names = [
            "Authorization",
            "proxy-authorization",
            "bearer",
            "cookie",
            "sessionid",
            "sessionId",
            "JSESSIONID",
            "PHPSESSID",
            "connect.sid",
            "privateKey",
            "private_key",
            "clientKey",
            "client-key",
            "subscriptionKey",
            "subscription-key",
            "authkey",
            "APIKey",
            "passphrase",
            "userPwd",
            "oAuth",
        ];
        for name in names {
            let masked = format!("/a?{name}=•••&page=1");
            assert_eq!(shown(&format!("/a?{name}=s3cret&page=1")), masked);
        }
    }

    /// `store` coupe à 255 caractères : le `@` qui dirait que c'est un mot de passe peut manquer.
    #[test]
    fn an_address_cut_inside_its_password_shows_nothing_of_it() {
        let cut = format!("https://moi:{}…", "s3cret".repeat(41));
        assert_eq!(shown(&cut[..]).chars().count(), 11, "{}", shown(&cut));
        let path = format!("https://h.test/{}…", "a".repeat(240));
        assert_eq!(shown(&path), path);
    }
}
