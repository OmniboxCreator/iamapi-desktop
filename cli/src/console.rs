//! Sortie d'erreur : tout ce que la commande dit d'elle-même.

use iamapi_core::error::{Code, Error};
use iamapi_core::i18n::{Lang, message};
use iamapi_core::net::{ClientAuth, Event, ProxySource, TlsInfo};
use iamapi_core::vault::{Redactor, Secret};
use std::io::{self, IsTerminal, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub struct Console {
    lang: Lang,
    /// Requête d'une série, et son itération, devant chaque ligne. Vide : une requête seule, ou la série elle-même.
    label: String,
    hidden: Mutex<Hidden>,
    /// Requêtes que des scripts ont appelées, en cours l'une dans l'autre : chaque ligne dit de laquelle elle vient.
    called: Mutex<Vec<String>>,
}

/// Voir [`Console::under`].
pub struct Under<'c>(&'c Console);

impl Drop for Under<'_> {
    fn drop(&mut self) {
        self.0.called().pop();
    }
}

/// Change pendant l'envoi, à chaque cookie reçu.
#[derive(Default)]
struct Hidden {
    /// Chacun une fois.
    secrets: Vec<Secret>,
    /// Construit au premier texte à montrer. Il coûte cher, et bloque Ctrl+C : un serveur qui redirige le ferait refaire à
    /// chaque étape.
    redactor: Option<Redactor>,
}

impl Console {
    pub fn new(lang: Lang) -> Self {
        Self {
            lang,
            label: String::new(),
            hidden: Mutex::default(),
            called: Mutex::default(),
        }
    }

    /// Celle d'une requête de la série : d'autres peuvent jouer en même temps. Elle ne masque que ce que son envoi connaît, comme s'il
    /// était seul : les cookies de dix mille autres rendraient chaque ligne interminable.
    pub fn of_request(&self, label: String) -> Self {
        Self {
            label,
            ..Self::new(self.lang)
        }
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Masque désormais aussi ces secrets.
    pub fn hide(&self, secrets: &[Secret]) {
        let hidden = &mut *self.hidden();
        let known = hidden.secrets.len();
        hidden.secrets.extend_from_slice(secrets);
        let order = |one: &Secret, other: &Secret| one.expose().cmp(other.expose());
        hidden.secrets.sort_unstable_by(order);
        hidden.secrets.dedup();
        if hidden.secrets.len() > known {
            hidden.redactor = None;
        }
    }

    fn hidden(&self) -> MutexGuard<'_, Hidden> {
        self.hidden.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ce texte, sans secret.
    pub fn masked(&self, text: &str) -> String {
        self.masking(|redactor| redactor.redact(text).into_owned())
    }

    pub fn masking<T>(&self, work: impl FnOnce(&Redactor) -> T) -> T {
        let Hidden { secrets, redactor } = &mut *self.hidden();
        work(redactor.get_or_insert_with(|| Redactor::new(&*secrets)))
    }

    /// Adresse d'un serveur, telle que la configuration l'écrit, sans secret ni paramètres : l'un d'eux peut être une clé.
    /// Un secret coupé, ou normalisé, ne se reconnaît plus : elle est masquée entière avant d'être coupée.
    pub fn server(&self, written: &str) -> String {
        let written = written.trim();
        let end = written.find(['?', '#']).unwrap_or(written.len());
        let shown = self.masked(&written[..end]);
        match self.masked(written).starts_with(&shown) {
            true => shown,
            false => "•••".to_owned(),
        }
    }

    pub fn text(&self, error: &Error) -> String {
        message(self.lang, error)
    }

    /// Texte d'une erreur ou d'un avertissement, sur une ligne. Seul le mode d'emploi en a plusieurs : il ne
    /// cite que le nom de la commande, donc rien qui vienne d'un serveur.
    pub fn tell(&self, error: &Error) {
        let text = self.text(error);
        match error.code {
            Code::CliUsage => text.lines().for_each(|line| self.say(line)),
            _ => self.say(&text),
        }
    }

    pub fn say(&self, line: &str) {
        let line = format!("{}{}{line}", self.label, self.place());
        let mut errors = io::stderr();
        let has_marks = !cfg!(windows) || !errors.is_terminal();
        // Une sortie d'erreur fermée n'empêche pas d'envoyer.
        let _ = writeln!(errors, "{}", drawn(self.clean(&line), has_marks));
    }

    /// Chemin des requêtes appelées en cours : `auth/login › `. Vide : aucune.
    pub fn place(&self) -> String {
        let called = self.called();
        called.iter().map(|one| format!("{one} › ")).collect()
    }

    /// Jusqu'à l'abandon de ce qu'elle rend, chaque ligne est celle de la requête `name`.
    pub fn under(&self, name: &str) -> Under<'_> {
        self.called().push(name.to_owned());
        Under(self)
    }

    fn called(&self) -> MutexGuard<'_, Vec<String>> {
        self.called.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Une ligne, sans secret. Un serveur choisit ses en-têtes et les noms de son certificat : une séquence
    /// d'échappement y commanderait le terminal, un saut de ligne y ferait passer son texte pour le nôtre.
    pub fn clean(&self, line: &str) -> String {
        let mut shown = String::new();
        for c in self.masked(line).chars() {
            match is_hidden(c) {
                true => shown.extend(c.escape_unicode()),
                false => shown.push(c),
            }
        }
        shown
    }

    /// En-têtes envoyés et reçus. `address` : ce qui se montre de celle de cette étape, si l'événement ne la donne pas.
    pub fn show(&self, event: Event, address: &str) {
        match event {
            Event::Request {
                method,
                url,
                headers,
            } => {
                let address = url.as_ref().map_or(address, |url| url.expose());
                self.say(&format!("> {method} {address}"));
                self.headers('>', headers);
            }
            Event::Response {
                version,
                status,
                reason,
                headers,
                ..
            } => {
                self.say(&format!("< {}", status_line(version, status, &reason)));
                self.headers('<', headers);
            }
            Event::Connected {
                proxy,
                source: Some(source),
                ..
            } => self.tell(&route(proxy, source)),
            Event::Secured(TlsInfo {
                client: ClientAuth::Sent(identity),
                ..
            }) => {
                let subject = ("subject", identity.subject);
                let print = ("fingerprint", identity.fingerprint);
                self.tell(&Error::new(Code::CliClientCertificate, [subject, print]));
            }
            Event::Login { is_proxy, used } => {
                let code = match is_proxy {
                    true => Code::CliLoginProxy,
                    false => Code::CliLogin,
                };
                let protocol = ("protocol", used.protocol.to_owned());
                self.tell(&Error::new(code, [protocol]));
            }
            _ => {}
        }
    }

    fn headers(&self, side: char, headers: Vec<(String, Option<String>)>) {
        for (name, value) in headers {
            let value = value.as_deref().unwrap_or("•••");
            self.say(&format!("{side} {name}: {value}"));
        }
    }
}

/// Proxy employé et ce qui l'a choisi. Sans proxy, seul un script a pu le décider.
fn route(proxy: Option<String>, source: ProxySource) -> Error {
    let Some(proxy) = proxy else {
        return match source {
            ProxySource::Detected => Error::new(Code::CliDirectDetected, []),
            _ => Error::new(Code::CliDirectScript, []),
        };
    };
    let code = match source {
        ProxySource::Chosen => Code::CliProxyChosen,
        ProxySource::Environment => Code::CliProxyEnvironment,
        ProxySource::System => Code::CliProxySystem,
        ProxySource::Script => Code::CliProxyScript,
        ProxySource::Detected => Code::CliProxyDetected,
    };
    Error::new(code, [("proxy", proxy)])
}

/// Les polices de la console de Windows n'ont ni ✓ ni ✗ : une réussite et un échec y seraient le même carré. Elles ont ces deux-ci.
fn drawn(line: String, has_marks: bool) -> String {
    match has_marks {
        true => line,
        false => line.replace('✓', "√").replace('✗', "×"),
    }
}

/// Ce caractère commande le terminal, ne se voit pas, ou change le sens ou la coupure de la ligne : un serveur ferait
/// lire autre chose que ce qu'il a envoyé.
fn is_hidden(c: char) -> bool {
    let is_format = matches!(
        c,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}'
    );
    is_format || c.is_control() && c != '\t'
}

/// HTTP/2 ne transmet pas de raison.
pub fn status_line(version: &str, status: u16, reason: &str) -> String {
    format!("{version} {status} {reason}").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_route_says_what_chose_it() {
        let proxy = || Some("proxy.test:3128".to_owned());
        for (proxy, source, expected) in [
            (proxy(), ProxySource::Chosen, "cli.proxy_chosen"),
            (proxy(), ProxySource::Environment, "cli.proxy_environment"),
            (proxy(), ProxySource::System, "cli.proxy_system"),
            (proxy(), ProxySource::Script, "cli.proxy_script"),
            (proxy(), ProxySource::Detected, "cli.proxy_detected"),
            (None, ProxySource::Script, "cli.direct_script"),
            (None, ProxySource::Detected, "cli.direct_detected"),
        ] {
            let told = route(proxy.clone(), source);
            assert_eq!(told.code.as_str(), expected);
            assert_eq!(told.params.get("proxy"), proxy.as_ref());
        }
    }

    /// Préparer le masquage coûte jusqu'à une seconde et demie : ni sans rien à montrer, ni pour un cookie déjà connu.
    #[test]
    fn hiding_is_prepared_only_for_a_new_secret_to_mask() {
        let console = Console::new(Lang::Fr);
        let is_ready = || console.hidden().redactor.is_some();
        let [one, other] = ["session-1", "session-2"].map(Secret::new);
        console.hide(&[other.clone(), one.clone(), other.clone()]);
        assert!(!is_ready());
        assert_eq!(console.masked("session-1 session-2"), "••• •••");

        console.hide(&[one, other]);
        assert!(is_ready());
        console.hide(&[Secret::new("session-3")]);
        assert!(!is_ready());
        assert_eq!(console.masked("session-1 session-3"), "••• •••");
    }

    #[test]
    fn a_success_and_a_failure_differ_even_without_their_marks() {
        let line = || "✓ bon · ✗ faux".to_owned();
        assert_eq!(drawn(line(), true), line());
        assert_eq!(drawn(line(), false), "√ bon · × faux");
    }

    #[test]
    fn a_line_stays_one_line_without_secret_nor_control() {
        let console = Console::new(Lang::Fr);
        console.hide(&[Secret::new("s3cr3t")]);
        let hostile = "CN=a\nEnvoi annulé.\r\u{1b}[2J\u{9b}\tb s3cr3t";
        let shown = console.clean(hostile);
        let expected = r"CN=a\u{a}Envoi annulé.\u{d}\u{1b}[2J\u{9b}".to_owned() + "\tb •••";
        assert_eq!(shown, expected);

        // Sens d'écriture inversé, signes invisibles, sauts de ligne d'Unicode. Un accent, une espace insécable ou
        // un caractère d'une autre écriture se voient.
        let hostile = "a\u{202e}b\u{2066}c\u{200b}d\u{2028}e\u{feff} é\u{a0}: \u{202f}שלום 👍";
        let expected = r"a\u{202e}b\u{2066}c\u{200b}d\u{2028}e\u{feff} é".to_owned()
            + "\u{a0}: \u{202f}שלום 👍";
        assert_eq!(console.clean(hostile), expected);
    }
}
