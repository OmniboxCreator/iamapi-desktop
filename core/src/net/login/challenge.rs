//! Lecture de `WWW-Authenticate` et de `Proxy-Authenticate` (RFC 9110, section 11.6). Tout y vient d'un serveur peut-être
//! hostile : rien n'est copié avant d'avoir été mesuré, et ce qui ne se lit pas est ignoré.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use http::HeaderMap;

/// Défis lus au plus, tous en-têtes réunis. Un serveur en propose quatre ou cinq.
const MAX_OFFERS: usize = 32;
/// Un défi, en octets. Un jeton Kerberos ou SPNEGO va jusqu'à 64 Kio ; un défi Digest en fait quelques centaines.
const MAX_BYTES: usize = 64 * 1024;

/// Une méthode proposée.
#[derive(Debug, PartialEq, Eq)]
pub struct Offer<'a> {
    pub scheme: &'a [u8],
    /// Suite d'une négociation commencée, en base64.
    pub token: Option<&'a [u8]>,
    pub params: Vec<(&'a [u8], Vec<u8>)>,
}

impl<'a> Offer<'a> {
    pub fn is(&self, scheme: &str) -> bool {
        self.scheme.eq_ignore_ascii_case(scheme.as_bytes())
    }

    /// Répété, le premier l'emporte.
    pub fn param(&self, name: &str) -> Option<&[u8]> {
        let mut params = self.params.iter();
        let found = params.find(|(one, _)| one.eq_ignore_ascii_case(name.as_bytes()));
        found.map(|(_, value)| &**value)
    }

    /// `None` : absent ou illisible.
    pub fn decoded(&self) -> Option<Vec<u8>> {
        BASE64_STANDARD.decode(self.token?).ok()
    }
}

/// Un en-tête peut porter plusieurs défis, et un défi plusieurs paramètres, séparés par les mêmes virgules.
pub fn offers<'a>(headers: &'a HeaderMap, name: &str) -> Vec<Offer<'a>> {
    let mut offers = Vec::new();
    for value in headers.get_all(name) {
        let mut last: Option<Offer> = None;
        for item in items(value.as_bytes()) {
            match (param(item), &mut last) {
                (Some(param), Some(offer)) => offer.params.push(param),
                // Paramètre d'aucun défi.
                (Some(_), None) => {}
                (None, _) => {
                    offers.extend(last.take());
                    last = scheme(item);
                }
            }
            if offers.len() >= MAX_OFFERS {
                return offers;
            }
        }
        offers.extend(last);
    }
    offers
}

/// Paramètre d'un en-tête sans nom de méthode, comme `Authentication-Info`.
pub fn param_of(headers: &HeaderMap, header: &str, name: &str) -> Option<Vec<u8>> {
    let values = headers.get_all(header).iter();
    let mut params = values.flat_map(|value| items(value.as_bytes()).filter_map(param));
    let found = params.find(|(one, _)| one.eq_ignore_ascii_case(name.as_bytes()));
    found.map(|(_, value)| value)
}

/// Coupe aux virgules, sauf entre guillemets. Un morceau démesuré est laissé de côté.
fn items(value: &[u8]) -> impl Iterator<Item = &[u8]> {
    let (mut is_quoted, mut is_escaped) = (false, false);
    let items = value.split(move |&byte| {
        let is_plain = !std::mem::take(&mut is_escaped);
        match byte {
            b'\\' if is_quoted => is_escaped = is_plain,
            b'"' if is_plain => is_quoted = !is_quoted,
            _ => {}
        }
        byte == b',' && !is_quoted
    });
    items
        .map(<[u8]>::trim_ascii)
        .filter(|item| !item.is_empty() && item.len() <= MAX_BYTES)
}

/// `nom=valeur` ou `nom="valeur"`. `None` : c'est le début d'un défi.
fn param(item: &[u8]) -> Option<(&[u8], Vec<u8>)> {
    let equals = item.iter().position(|&byte| byte == b'=')?;
    let (name, value) = (item[..equals].trim_ascii_end(), &item[equals + 1..]);
    let is_name = !name.is_empty() && name.iter().all(|&byte| is_token(byte));
    is_name.then(|| (name, unquoted(value.trim_ascii_start())))
}

/// Premier morceau d'un défi : son nom, puis rien, un jeton, ou son premier paramètre.
fn scheme(item: &[u8]) -> Option<Offer<'_>> {
    let end = item.iter().position(|&byte| byte == b' ' || byte == b'\t');
    let (scheme, rest) = item.split_at(end.unwrap_or(item.len()));
    if !scheme.iter().all(|&byte| is_token(byte)) {
        return None;
    }
    let rest = rest.trim_ascii_start();
    let mut offer = Offer {
        scheme,
        token: None,
        params: Vec::new(),
    };
    if is_token68(rest) {
        offer.token = Some(rest);
    } else {
        offer.params.extend(param(rest));
    }
    Some(offer)
}

fn unquoted(value: &[u8]) -> Vec<u8> {
    let Some(quoted) = value.strip_prefix(b"\"") else {
        return value.to_vec();
    };
    let mut text = Vec::with_capacity(quoted.len());
    let mut bytes = quoted.iter().copied();
    while let Some(byte) = bytes.next() {
        match byte {
            b'"' => break,
            b'\\' => text.extend(bytes.next()),
            _ => text.push(byte),
        }
    }
    text
}

fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Forme d'un jeton : `=` seulement à la fin.
fn is_token68(text: &[u8]) -> bool {
    let end = text.iter().rposition(|&byte| byte != b'=');
    let body = &text[..end.map_or(0, |end| end + 1)];
    let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || b"-._~+/".contains(byte);
    !body.is_empty() && body.iter().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;

    fn read(values: &[&[u8]]) -> Vec<String> {
        let mut headers = HeaderMap::new();
        for value in values {
            let value = HeaderValue::from_bytes(value).unwrap();
            headers.append("www-authenticate", value);
        }
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let shown = |offer: Offer| {
            let params = offer.params.iter();
            let params = params.map(|(name, value)| format!(" {}=<{}>", text(name), text(value)));
            let params: String = params.collect();
            let token = offer.token.map(|token| format!(" [{}]", text(token)));
            format!(
                "{}{}{params}",
                text(offer.scheme),
                token.unwrap_or_default()
            )
        };
        offers(&headers, "www-authenticate")
            .into_iter()
            .map(shown)
            .collect()
    }

    #[test]
    fn several_challenges_are_told_apart_on_one_line_or_on_many() {
        let all = b"Digest realm=\"a, \\\"b\\\"\", nonce = \"n==\",qop=\"auth, auth-int\", Basic realm=x, NTLM, \
                    Negotiate YII/+a-b==, NTLM";
        let expected = [
            "Digest realm=<a, \"b\"> nonce=<n==> qop=<auth, auth-int>",
            "Basic realm=<x>",
            "NTLM",
            "Negotiate [YII/+a-b==]",
            "NTLM",
        ];
        assert_eq!(read(&[all]), expected);
        assert_eq!(
            read(&[b"negotiate", b"", b"nTLM  TlRM="]),
            ["negotiate", "nTLM [TlRM=]"]
        );
    }

    /// Ni panique, ni défi inventé.
    #[test]
    fn a_hostile_header_gives_only_what_can_be_read() {
        assert_eq!(
            read(&[b"realm=\"x\", Digest realm=\"jamais ferm\xc3\xa9, NTLM"]),
            ["Digest realm=<jamais fermé, NTLM>"]
        );
        assert_eq!(
            read(&[b",,, ,", b"\"", b"=", b"Digest \\, NTLM", b"a\"b"]),
            ["Digest", "NTLM"]
        );
        assert_eq!(read(&[b"Digest realm=\"a\\"]), ["Digest realm=<a>"]);
        let many = vec!["NTLM"; 10_000].join(",");
        assert_eq!(read(&[many.as_bytes()]).len(), MAX_OFFERS);
        let long = format!("Negotiate {}, NTLM", "A".repeat(MAX_BYTES));
        assert_eq!(read(&[long.as_bytes()]), ["NTLM"]);
    }
}
