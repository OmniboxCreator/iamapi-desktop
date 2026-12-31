//! Le bocal seul, avec une horloge choisie par le test. Son emploi à chaque étape d'un envoi :
//! `net::tests::cookies`.

mod edited;
mod received;
mod scripted;
mod sent;

use super::*;
use std::time::Duration;

/// 1er janvier 2026.
fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600)
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

/// Bocal rempli par ces réponses : adresse, puis `Set-Cookie`.
fn filled(received: &[(&str, &str)]) -> Jar {
    let jar = Jar::default();
    for (from, set_cookie) in received {
        jar.receive_at(&url(from), set_cookie.as_bytes(), now());
    }
    jar
}

fn sent_at(jar: &Jar, to: &str, context: SiteContext, now: SystemTime) -> String {
    let line = jar.line_at(&url(to), context, now);
    line.map_or_else(String::new, |line| {
        String::from_utf8(line.to_vec()).unwrap()
    })
}

fn sent(jar: &Jar, to: &str) -> String {
    sent_at(jar, to, SiteContext::Same, now())
}

/// Ce que rend `set_cookie`, reçu puis renvoyé à la même adresse.
fn echo(from: &str, set_cookie: &str) -> String {
    sent(&filled(&[(from, set_cookie)]), from)
}
