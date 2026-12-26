//! WSSE UsernameToken, dans l'en-tête `X-WSSE`, comme Bruno 4.4.0 l'écrit : nonce en hexadécimal, haché tel quel ;
//! `PasswordDigest` est le base64 du condensé écrit en hexadécimal, et non du condensé lui-même.

use super::{Message, Moment, hex};
use crate::model::Credentials;
use crate::request::signing::X_WSSE;
use aws_lc_rs::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

pub(super) fn sign(config: &Credentials, message: &mut Message, moment: &Moment) {
    let user = config.username.as_deref().unwrap_or_default();
    let password = config.password.as_deref().unwrap_or_default();
    let (year, month, day) = moment.time.to_calendar_date();
    let created = format!(
        "{year:04}-{:02}-{day:02}T{}.{:03}Z",
        u8::from(month),
        moment.clock(),
        moment.time.millisecond()
    );
    let nonce = moment.nonce();
    let hash = digest(
        &SHA1_FOR_LEGACY_USE_ONLY,
        format!("{nonce}{created}{password}").as_bytes(),
    );
    let proof = STANDARD.encode(hex(hash.as_ref()));
    let value = format!(
        "UsernameToken Username=\"{user}\", PasswordDigest=\"{proof}\", Nonce=\"{nonce}\", Created=\"{created}\""
    );
    message.authenticate(X_WSSE, value, &proof);
}
