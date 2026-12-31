//! Lecture d'un en-tête `Set-Cookie` (RFC 6265bis, section 5), aussi tolérante que celle des navigateurs.

use super::{CookieKey, MAX_SIZE, SameSite, Stored, site};
use std::ops::RangeInclusive;
use std::time::{Duration, SystemTime};
use time::{Date, Month};
use url::{Host, Url};
use zeroize::Zeroizing;

/// Un attribut plus long est ignoré.
const MAX_ATTRIBUTE: usize = 1024;
/// Durée de vie maximale recommandée : 400 jours.
const MAX_AGE: Duration = Duration::from_secs(400 * 24 * 60 * 60);

/// Un attribut répété vaut par sa dernière occurrence.
#[derive(Default)]
pub(super) struct SetCookie {
    name: String,
    value: Zeroizing<Vec<u8>>,
    /// Sans le point qui le précède ; vide s'il manque.
    domain: Vec<u8>,
    /// `None` : pas d'attribut. Illisible, il est vide.
    path: Option<String>,
    expires: Option<SystemTime>,
    /// L'emporte sur `expires`.
    max_age: Option<SystemTime>,
    secure: bool,
    http_only: bool,
    same_site: Option<SameSite>,
}

/// Seule la tabulation est admise dans un cookie.
pub(super) fn is_control(byte: u8) -> bool {
    byte.is_ascii_control() && byte != b'\t'
}

impl SetCookie {
    /// `None` : ligne à ignorer en entier.
    pub fn parse(line: &[u8], now: SystemTime) -> Option<Self> {
        if line.iter().any(|byte| is_control(*byte)) {
            return None;
        }
        let mut pieces = line.split(|&byte| byte == b';');
        // Sans « = », tout est la valeur d'un cookie sans nom.
        let pair = pieces.next()?;
        let (name, value) = split(pair).unwrap_or((b"", pair.trim_ascii()));
        let is_empty = name.is_empty() && value.is_empty();
        if is_empty || name.len() + value.len() > MAX_SIZE {
            return None;
        }
        let mut cookie = Self {
            // Hors UTF-8, l'interface ne pourrait pas le désigner. Une valeur, elle, garde ses octets.
            name: str::from_utf8(name).ok()?.to_owned(),
            value: Zeroizing::new(value.to_vec()),
            ..Self::default()
        };
        for piece in pieces {
            let (name, value) = split(piece).unwrap_or((piece.trim_ascii(), b""));
            if value.len() <= MAX_ATTRIBUTE {
                cookie.read(&name.to_ascii_lowercase(), value, now);
            }
        }
        Some(cookie)
    }

    fn read(&mut self, name: &[u8], value: &[u8], now: SystemTime) {
        match name {
            b"expires" => {
                let at = date(value).map(|at| at.min(now + MAX_AGE));
                self.expires = at.or(self.expires);
            }
            b"max-age" => self.max_age = max_age(value, now).or(self.max_age),
            b"domain" => {
                let domain = value.strip_prefix(b".").unwrap_or(value);
                self.domain = domain.to_ascii_lowercase();
            }
            b"path" => {
                let is_readable = value.starts_with(b"/");
                let path = String::from_utf8_lossy(if is_readable { value } else { b"" });
                self.path = Some(path.into_owned());
            }
            b"secure" => self.secure = true,
            b"httponly" => self.http_only = true,
            b"samesite" => {
                self.same_site = match &*value.to_ascii_lowercase() {
                    b"strict" => Some(SameSite::Strict),
                    b"lax" => Some(SameSite::Lax),
                    b"none" => Some(SameSite::None),
                    _ => None,
                }
            }
            _ => {}
        }
    }

    /// Cookie à ranger, si ce serveur a le droit de le poser.
    pub fn accept(self, url: &Url) -> Option<Stored> {
        if self.secure && !site::is_secure(url) {
            return None;
        }
        let has_path = self.path.is_some();
        let path = self.path.filter(|path| !path.is_empty());
        let domain = domain(str::from_utf8(&self.domain).ok()?, &url.host()?)?;
        let cookie = Stored {
            owner: site::owner(&domain),
            key: CookieKey {
                domain,
                path: path.unwrap_or_else(|| site::default_path(url.path()).to_owned()),
                name: self.name,
            },
            value: self.value,
            expires_at: self.max_age.or(self.expires),
            secure: self.secure,
            http_only: self.http_only,
            same_site: self.same_site,
            created: 0,
            used: 0,
        };
        cookie.check(has_path).ok()?;
        Some(cookie)
    }
}

/// Domaine à retenir, précédé d'un point s'il vaut aussi pour les sous-domaines. `None` : ce serveur n'a
/// pas à poser de cookie pour celui-là.
pub(super) fn domain(wanted: &str, host: &Host<&str>) -> Option<String> {
    let own = host.to_string();
    let is_name = matches!(host, Host::Domain(_));
    let is_public = site::is_public_suffix(wanted);
    if wanted.is_empty() || (wanted == own && (is_public || !is_name)) {
        return Some(own);
    }
    let wide = format!(".{wanted}");
    (is_name && !is_public && site::covers(&wide, host)).then_some(wide)
}

fn split(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = text.iter().position(|&byte| byte == b'=')?;
    Some((text[..at].trim_ascii(), text[at + 1..].trim_ascii()))
}

fn max_age(value: &[u8], now: SystemTime) -> Option<SystemTime> {
    let digits = value.strip_prefix(b"-").unwrap_or(value);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let is_past = digits.len() < value.len() || digits.iter().all(|&digit| digit == b'0');
    if is_past {
        return Some(SystemTime::UNIX_EPOCH);
    }
    // Trop grand pour un nombre : au-delà de la durée maximale, donc.
    let seconds = str::from_utf8(digits).ok()?.parse().unwrap_or(u64::MAX);
    Some(now + Duration::from_secs(seconds).min(MAX_AGE))
}

/// Date d'un cookie (RFC 6265, section 5.1.1) : heure, jour, mois et année, dans l'ordre où ils viennent.
fn date(text: &[u8]) -> Option<SystemTime> {
    let is_separator =
        |byte: &u8| matches!(byte, b'\t' | b' '..=b'/' | b';'..=b'@' | b'['..=b'`' | b'{'..=b'~');
    let (mut clock, mut day, mut month, mut year) = (None, None, None, None);
    for token in text.split(is_separator).filter(|token| !token.is_empty()) {
        if clock.is_none()
            && let Some(found) = time_of_day(token)
        {
            clock = Some(found);
        } else if day.is_none()
            && let Some(found) = number(token, 1..=2)
        {
            day = Some(found);
        } else if month.is_none()
            && let Some(found) = month_of(token)
        {
            month = Some(found);
        } else if year.is_none()
            && let Some(found) = number(token, 2..=4)
        {
            year = Some(found);
        }
    }
    let year = match year? {
        year @ 0..=69 => 2000 + year,
        year @ 70..=99 => 1900 + year,
        // Le calendrier de la norme commence là.
        100..=1600 => return None,
        year => year,
    };
    let day = u8::try_from(day?).ok()?;
    let date = Date::from_calendar_date(year.into(), month?, day).ok()?;
    let [hour, minute, second] = clock?;
    let at = date.with_hms(hour, minute, second).ok()?;
    Some(at.assume_utc().into())
}

fn time_of_day(token: &[u8]) -> Option<[u8; 3]> {
    let mut fields = token.splitn(3, |&byte| byte == b':');
    let mut field = || fields.next();
    let (hour, minute, second) = (field()?, field()?, field()?);
    let is_whole = |field: &[u8]| field.iter().all(u8::is_ascii_digit);
    if !is_whole(hour) || !is_whole(minute) {
        return None;
    }
    let read = |field| number(field, 1..=2).and_then(|number| u8::try_from(number).ok());
    Some([read(hour)?, read(minute)?, read(second)?])
}

/// Nombre en tête du texte, s'il a autant de chiffres que permis. La suite est ignorée.
fn number(token: &[u8], lengths: RangeInclusive<usize>) -> Option<u16> {
    let digits = token
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if !lengths.contains(&digits) {
        return None;
    }
    str::from_utf8(&token[..digits]).ok()?.parse().ok()
}

fn month_of(token: &[u8]) -> Option<Month> {
    const NAMES: [&[u8]; 12] = [
        b"jan", b"feb", b"mar", b"apr", b"may", b"jun", b"jul", b"aug", b"sep", b"oct", b"nov",
        b"dec",
    ];
    let start = token.get(..3)?;
    let rank = NAMES
        .iter()
        .position(|name| start.eq_ignore_ascii_case(name))?;
    Month::try_from(u8::try_from(rank + 1).ok()?).ok()
}
