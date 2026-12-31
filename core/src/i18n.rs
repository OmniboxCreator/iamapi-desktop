//! Textes des erreurs, en français et en anglais.
//!
//! Les catalogues `locales/*.json` sont communs avec l'interface. Un texte cite ses paramètres
//! entre accolades : `{path}`. Une accolade à afficher se double : `{{{{{name}}}}}` donne `{{host}}`.

use crate::error::Error;
use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::sync::LazyLock;

type Catalog = BTreeMap<String, String>;

static FR: LazyLock<Catalog> = LazyLock::new(|| parse(include_str!("../../locales/fr.json")));
static EN: LazyLock<Catalog> = LazyLock::new(|| parse(include_str!("../../locales/en.json")));

/// Un catalogue ou un texte mal formé est une faute de construction, que les tests refusent. S'il
/// passait malgré tout, `message` rendrait la forme technique de l'erreur.
fn parse(text: &str) -> Catalog {
    serde_json::from_str(text).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    /// Langue du système, ou l'anglais si elle n'est ni connue ni traduite.
    pub fn system() -> Self {
        sys_locale::get_locale().map_or(Self::En, |locale| Self::from_locale(&locale))
    }

    /// Accepte `fr`, `fr-FR` et `fr_FR.UTF-8`.
    pub fn from_locale(locale: &str) -> Self {
        let language = locale
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        if language.eq_ignore_ascii_case("fr") {
            Self::Fr
        } else {
            Self::En
        }
    }

    fn catalog(self) -> &'static Catalog {
        match self {
            Self::Fr => &FR,
            Self::En => &EN,
        }
    }
}

/// Texte d'une erreur, pour l'utilisateur.
pub fn message(lang: Lang, error: &Error) -> String {
    text(lang, error.code.as_str(), &error.params).unwrap_or_else(|| error.to_string())
}

/// Texte d'une clé du catalogue, `ui.…` comprises. `None` si elle est inconnue ou qu'un paramètre manque.
pub fn text<K: Borrow<str> + Ord>(
    lang: Lang,
    key: &str,
    params: &BTreeMap<K, String>,
) -> Option<String> {
    fill(lang.catalog().get(key)?, params)
}

/// Remplace les `{param}` en une seule passe : une valeur qui contient `{…}` n'est pas relue.
/// `None` si une accolade est orpheline ou un paramètre inconnu.
fn fill<K: Borrow<str> + Ord>(text: &str, params: &BTreeMap<K, String>) -> Option<String> {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        filled.push_str(&rest[..at]);
        let (brace, tail) = rest[at..].split_at(1);
        rest = if let Some(after) = tail.strip_prefix(brace) {
            filled.push_str(brace);
            after
        } else {
            let (name, after) = tail.split_once('}').filter(|_| brace == "{")?;
            filled.push_str(params.get(name)?);
            after
        };
    }
    Some(filled + rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Code;
    use std::collections::BTreeSet;

    #[test]
    fn both_catalogs_have_the_same_keys() {
        let keys = |lang: Lang| lang.catalog().keys().collect::<BTreeSet<_>>();
        assert!(!keys(Lang::Fr).is_empty(), "catalogue illisible");
        assert_eq!(keys(Lang::Fr), keys(Lang::En));
    }

    /// Passe par `fill` : un découpage propre au test laisserait passer un texte que `fill` rend mal.
    #[test]
    fn every_code_has_a_text_using_exactly_its_params() {
        for lang in [Lang::Fr, Lang::En] {
            for code in Code::ALL {
                let key = code.as_str();
                let text = lang.catalog().get(key);
                let text = text.unwrap_or_else(|| panic!("{key} absent de {lang:?}"));
                let params = code
                    .params()
                    .iter()
                    .map(|name| (*name, format!("<{name}>")));
                let params = params.collect();
                let filled = fill(text, &params);
                let filled = filled.unwrap_or_else(|| panic!("{key} mal formé en {lang:?}"));
                assert!(!filled.trim().is_empty(), "{key} vide en {lang:?}");
                for value in params.values() {
                    assert!(filled.contains(value), "{key} en {lang:?} : {value} absent");
                }
            }
        }
    }

    #[test]
    fn message_is_translated_and_filled() {
        let error = Error::new(Code::ModelText, [("path", "/http/url".to_owned())]);
        assert_eq!(
            message(Lang::Fr, &error),
            "/http/url : un texte est attendu."
        );
        assert_eq!(message(Lang::En, &error), "/http/url: text expected.");
    }

    #[test]
    fn a_param_value_is_never_read_as_a_placeholder() {
        let params = [
            ("path", "{choices}".to_owned()),
            ("choices", "a, b".to_owned()),
        ];
        let error = Error::new(Code::ModelChoice, params);
        assert!(message(Lang::En, &error).starts_with("{choices}: "));
    }

    #[test]
    fn doubled_braces_are_shown_once() {
        let params = BTreeMap::from([("name", "host".to_owned())]);
        let filled = |text| fill(text, &params);
        assert_eq!(
            filled("{{{{{name}}}}} : absente").as_deref(),
            Some("{{host}} : absente")
        );
        assert_eq!(filled("{{name}}").as_deref(), Some("{name}"));
    }

    #[test]
    fn a_malformed_text_is_refused_rather_than_losing_a_param() {
        let params = BTreeMap::from([("name", "host".to_owned())]);
        for text in ["a { b", "a } b", "{nom}", "{name", "{{name}", "{}"] {
            assert_eq!(fill(text, &params), None, "{text}");
        }
    }

    #[test]
    fn language_follows_the_locale_and_falls_back_to_english() {
        for locale in ["fr", "fr-FR", "fr_CA.UTF-8", "FR", "fr@euro"] {
            assert_eq!(Lang::from_locale(locale), Lang::Fr, "{locale}");
        }
        for locale in ["", "C", "en-US", "de_DE.UTF-8", "frr-DE", "é"] {
            assert_eq!(Lang::from_locale(locale), Lang::En, "{locale}");
        }
    }
}
