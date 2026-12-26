//! Authentifications qui répondent au défi d'un serveur ou d'un proxy : Digest, NTLM et Negotiate (F-AUTH-12, F-AUTH-13,
//! F-AUTH-20, F-NET-12). Configuration prête à servir ; `net::login` mène l'échange.
//!
//! **Negotiate n'existe pas dans OpenCollection.** Bruno 4.4.0 ouvre un type inconnu comme « aucune authentification » et l'efface à
//! l'enregistrement ; il efface aussi tout champ en plus. Il garde en revanche la valeur des champs qu'il connaît (son code
//! exécuté, pour une requête, un dossier et une collection). Negotiate s'écrit donc `type: ntlm` avec `domain: "negotiate:"` : un
//! deux-points ne peut figurer dans un nom de domaine. Bruno tente alors NTLM avec un domaine faux, et échoue.
//!
//! Le proxy d'une collection n'a pas de domaine : la méthode y précède le nom, `ntlm:ATELIER\ada`. Un compte Windows n'a pas de
//! deux-points, et un nom Basic non plus (RFC 7617, section 2).
//!
//! L'une et l'autre se lisent une fois les variables remplacées : une méthode venue d'une variable passerait sinon pour un nom, et le
//! compte partirait en clair, en Basic.

use super::oauth2::AUTHORIZATION;
use super::signing::{announced, missing};
use super::values::{Field, Values};
use super::{Header, ProxyKind, headers, text};
use crate::error::Result;
use crate::model::{Credentials, Ntlm};
use crate::vault::Secret;

/// Domaine qui, dans une authentification `ntlm`, demande Negotiate.
pub(crate) const NEGOTIATE: &str = "negotiate:";

/// Pas de `Debug` : le compte porte son mot de passe.
#[derive(Clone)]
pub struct Login {
    pub method: LoginMethod,
    /// `ATELIER\ada`, `ada@atelier.example` ou `ada`, et son mot de passe. `None` : session Windows ouverte ou ticket Kerberos de ce
    /// poste, que seul un serveur de [`super::Settings::allowed_sessions`] reçoit.
    pub account: Option<(String, Secret)>,
    /// L'hôte de l'adresse vient d'un secret : une erreur ne le cite pas.
    pub is_host_secret: bool,
}

/// Nom et mot de passe.
type Account = (String, Secret);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginMethod {
    Digest,
    Ntlm,
    /// Kerberos ; sous Windows, NTLM si le système n'obtient pas de ticket.
    Negotiate,
}

/// Comment s'authentifier auprès d'un proxy HTTP. SOCKS a sa propre façon, et n'en tient pas compte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyMethod {
    /// Le compte, d'emblée. Sans compte, rien.
    #[default]
    Basic,
    /// Sans compte, NTLM et Negotiate emploient la session ouverte.
    Login(LoginMethod),
    /// La session ouverte, si le proxy demande Negotiate ou, sous Windows, NTLM : ce que font les navigateurs.
    Session,
}

impl LoginMethod {
    const ALL: [Self; 3] = [Self::Digest, Self::Ntlm, Self::Negotiate];

    /// Nom du schéma HTTP.
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Digest => "Digest",
            Self::Ntlm => "NTLM",
            Self::Negotiate => "Negotiate",
        }
    }

    /// Tel qu'il se lit dans un fichier, et dans [`super::AppliedAuth::kind`].
    pub fn kind(self) -> &'static str {
        match self {
            Self::Digest => "digest",
            Self::Ntlm => "ntlm",
            Self::Negotiate => "negotiate",
        }
    }

    /// Méthode placée devant un nom de compte, et ce nom.
    fn before(user: &str) -> Option<(Self, &str)> {
        let (kind, name) = user.split_once(':')?;
        let mut all = Self::ALL.into_iter();
        let method = all.find(|method| kind.trim().eq_ignore_ascii_case(method.kind()))?;
        Some((method, name))
    }
}

pub(super) fn digest(config: &Credentials, values: &mut Values) -> Result<Login> {
    let written = (text(&config.username), text(&config.password));
    let account = account(written, values)?.ok_or_else(|| missing("username"))?;
    Ok(login(LoginMethod::Digest, Some(account)))
}

/// Sans nom écrit, c'est la session ouverte. Un nom qu'une variable laisse vide est en revanche une erreur : la session ne remplace
/// pas en silence le compte attendu.
pub(super) fn ntlm(config: &Ntlm, values: &mut Values) -> Result<Login> {
    let domain = values.render(text(&config.domain))?.text;
    let method = match domain.trim().eq_ignore_ascii_case(NEGOTIATE) {
        true => LoginMethod::Negotiate,
        false => LoginMethod::Ntlm,
    };
    let written = (text(&config.username), text(&config.password));
    let mut account = account(written, values)?;
    if let Some((user, _)) = &mut account
        && method == LoginMethod::Ntlm
        && !user.contains('\\')
    {
        let domain = headers::value(&domain, AUTHORIZATION)?;
        if !domain.is_empty() {
            *user = format!("{domain}\\{user}");
        }
    }
    Ok(login(method, account))
}

fn login(method: LoginMethod, account: Option<Account>) -> Login {
    Login {
        method,
        account,
        is_host_secret: false,
    }
}

/// Royaume que nomme un compte : `ATELIER\ada` ou `ada@atelier.example`.
pub(super) fn realm(user: &str) -> Option<&str> {
    let before = user.split_once('\\').map(|(realm, _)| realm);
    let realm = before.or_else(|| Some(user.rsplit_once('@')?.1));
    realm.map(str::trim).filter(|realm| !realm.is_empty())
}

/// Tiré d'un secret, le royaume se cache aussi tel que les accords l'écrivent, en majuscules. `shown` : ce que le fichier montre du nom.
fn hide_realm(user: &str, shown: &str, values: &mut Values) {
    if let Some(realm) = realm(user).filter(|name| realm(shown) != Some(name)) {
        values.hide_text(&realm.to_uppercase());
    }
}

/// `None` : ni nom ni mot de passe écrits.
fn account((user, password): (&str, &str), values: &mut Values) -> Result<Option<Account>> {
    if user.trim().is_empty() && password.trim().is_empty() {
        return Ok(None);
    }
    let written = user;
    let user = values.render(user)?;
    if user.is_secret {
        // Écrit dans le fichier, le royaume se montre : c'est lui qu'il faut juger.
        let shown = values.without_secrets(written)?;
        hide_realm(&user.text, &shown, values);
    }
    typed((&user.text, user.is_complete), password, values).map(Some)
}

/// `user` : variables remplacées, toutes si `is_complete`.
fn typed(
    (user, is_complete): (&str, bool),
    password: &str,
    values: &mut Values,
) -> Result<Account> {
    let name = headers::value(user, AUTHORIZATION)?;
    // `ATELIER\` : le domaine est là, pas le compte.
    let own = name.rsplit_once('\\').map_or(&*name, |(_, own)| own);
    if is_complete && own.trim().is_empty() {
        return Err(missing("username"));
    }
    let password = values.render_sensitive(password)?;
    Ok((name, Secret::new(password.text)))
}

/// Méthode et compte du proxy d'une collection. `user` : le nom écrit, variables remplacées. `password` : tel qu'écrit.
pub(super) fn proxy(
    kind: ProxyKind,
    user: &Field,
    password: &str,
    values: &mut Values,
) -> Result<Option<(LoginMethod, Option<Account>)>> {
    let is_http = matches!(kind, ProxyKind::Http | ProxyKind::Https);
    let Some((method, name)) = LoginMethod::before(&user.text).filter(|_| is_http) else {
        return Ok(None);
    };
    // La session : rien n'était attendu après la méthode, ni nom ni mot de passe. Une variable vide, elle, tient la place d'un nom.
    let is_bare = |text: &str| text.trim().is_empty();
    let is_expected = user.has_blank || method == LoginMethod::Digest;
    if is_bare(name) && is_bare(password) && !is_expected {
        return Ok(Some((method, None)));
    }
    if user.is_secret {
        hide_realm(name, "", values);
    }
    let account = typed((name, user.is_complete), password, values)?;
    Ok(Some((method, Some(account))))
}

impl Login {
    /// En-tête `Authorization`, à la place qu'il prendra. Il n'en porte que le nom de la méthode, ici comme après l'envoi.
    pub(super) fn header(&self) -> Header {
        announced(AUTHORIZATION, self.method.scheme(), true)
    }
}
