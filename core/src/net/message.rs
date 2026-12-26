//! Tête de la requête : ce que donne `Resolved` part tel quel, sans ajout ni réordonnancement.

use super::endpoint::Endpoint;
use super::login::Token;
use super::upload::Upload;
use crate::error::{Code, Error, Result};
use crate::request::{Header, HeaderOrigin};
use http::uri::PathAndQuery;
use http::{HeaderName, HeaderValue};
use zeroize::Zeroizing;

/// Portent une authentification, même si `Resolved` ne les a pas marqués.
const CREDENTIALS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

/// En-têtes que hyper doit voir pour mener un échange HTTP/1.1, avec `Transfer-Encoding` si le corps
/// est découpé. `Content-Length` lui est caché : il se fie à la taille réelle du corps, et
/// l'utilisateur peut en déclarer une autre.
const FRAMING: [&str; 2] = ["connection", "upgrade"];
const TRANSFER_ENCODING: &str = "transfer-encoding";

pub(super) struct Message {
    pub method: String,
    pub target: String,
    pub headers: Vec<Header>,
    /// Octets à envoyer à la place d'une valeur de `headers`, par nom d'en-tête : un cookie rendu au serveur peut ne pas être du
    /// texte, et un message d'authentification n'est à montrer nulle part.
    pub exact: Vec<(&'static str, Zeroizing<Vec<u8>>)>,
}

impl Message {
    /// Octets envoyés.
    fn bytes<'a>(&'a self, header: &'a Header) -> &'a [u8] {
        let mut exact = self.exact.iter();
        let exact = exact.find(|(name, _)| header.name.eq_ignore_ascii_case(name));
        exact.map_or(header.value.as_bytes(), |(_, bytes)| bytes)
    }

    /// Pose un message d'authentification à la place annoncée. Ce qui s'en montre n'est que sa méthode ; sans message, il n'y a
    /// rien à annoncer.
    pub fn authenticate(&mut self, name: &'static str, token: Option<Token>) {
        let is_ours = |header: &Header| header.origin == HeaderOrigin::Auth && header.is(name);
        let Some(token) = token else {
            self.headers.retain(|header| !is_ours(header));
            return;
        };
        let method = token.value.split(|&byte| byte == b' ').next();
        let method = String::from_utf8_lossy(method.unwrap_or_default()).into_owned();
        if !self.headers.iter().any(is_ours) {
            self.headers.push(Header {
                sensitive: true,
                ..Header::automatic(name, method, HeaderOrigin::Auth)
            });
        }
        self.exact.push((name, token.value));
    }

    /// La tête annonce-t-elle un corps découpé ? hyper découpe dès qu'il voit `Transfer-Encoding`,
    /// même sans « chunked » à la fin : il ne doit alors pas le voir, et le corps part brut.
    pub fn is_chunked(&self) -> bool {
        let mut headers = self.headers.iter().rev();
        headers
            .find(|header| header.name.eq_ignore_ascii_case(TRANSFER_ENCODING))
            .is_some_and(|last| ends_chunked(&last.value))
    }

    /// Refuse seulement ce qui casserait le découpage du message. À appeler avant tout envoi.
    pub fn check(&self) -> Result<()> {
        if !is_token(&self.method) {
            return Err(Error::new(Code::NetMethod, []));
        }
        let forbidden = |byte: u8| byte <= b' ' || byte == 0x7f;
        if let Some(at) = self.target.bytes().position(forbidden) {
            return Err(bad_target(at));
        }
        for (index, header) in self.headers.iter().enumerate() {
            if !is_token(&header.name) {
                // Le nom refusé n'est pas cité : une ligne entière a pu être collée à sa place.
                let position = (index + 1).to_string();
                return Err(Error::new(Code::NetHeaderName, [("position", position)]));
            }
            if header.value.contains(['\r', '\n', '\0']) {
                return Err(bad_value(&header.name));
            }
        }
        Ok(())
    }

    /// Tête HTTP/1.1 exacte.
    pub fn encode_head(&self) -> Vec<u8> {
        let mut head = format!("{} {} HTTP/1.1\r\n", self.method, self.target).into_bytes();
        for header in &self.headers {
            for piece in [header.name.as_bytes(), b": ", self.bytes(header), b"\r\n"] {
                head.extend_from_slice(piece);
            }
        }
        head.extend_from_slice(b"\r\n");
        head
    }

    /// Ce que hyper doit savoir pour mener l'échange HTTP/1.1 ; sa tête sera remplacée par la nôtre.
    pub fn into_h1(self, upload: Upload) -> Result<http::Request<Upload>> {
        let mut request = http::Request::new(upload);
        *request.method_mut() = self.http_method()?;
        let is_chunked = self.is_chunked();
        for Header { name, value, .. } in &self.headers {
            let is_coding = name.eq_ignore_ascii_case(TRANSFER_ENCODING);
            if is_one_of(name, &FRAMING) || (is_coding && is_chunked) {
                let (name, value) = pair(name, value.as_bytes())?;
                request.headers_mut().append(name, value);
            }
        }
        Ok(request)
    }

    /// HTTP/2 : le protocole impose des noms en minuscules et `:authority` au lieu de `Host`. Il
    /// interdit `Connection`, `Upgrade` et `Transfer-Encoding` : hyper les retire.
    pub fn into_h2(self, endpoint: &Endpoint, upload: Upload) -> Result<http::Request<Upload>> {
        let mut authority = endpoint.host_header();
        let mut request = http::Request::new(upload);
        *request.method_mut() = self.http_method()?;
        *request.version_mut() = http::Version::HTTP_2;
        for header in &self.headers {
            if header.name.eq_ignore_ascii_case("host") {
                authority.clone_from(&header.value);
            } else {
                let (name, value) = pair(&header.name, self.bytes(header))?;
                request.headers_mut().append(name, value);
            }
        }
        *request.uri_mut() = http::Uri::builder()
            .scheme(if endpoint.tls { "https" } else { "http" })
            .authority(authority)
            .path_and_query(h2_target(&self.target)?)
            .build()
            .map_err(|_| bad_value("Host"))?;
        Ok(request)
    }

    fn http_method(&self) -> Result<http::Method> {
        self.method
            .parse()
            .map_err(|_| Error::new(Code::NetMethod, []))
    }
}

/// `http::Uri` refuse quelques caractères et coupe à `#` : l'envoi est alors refusé, jamais modifié.
fn h2_target(target: &str) -> Result<PathAndQuery> {
    let parse = |text: &[u8]| {
        let parsed = PathAndQuery::try_from(text).ok();
        parsed.filter(|parsed| parsed.as_str().as_bytes() == text)
    };
    let bytes = target.as_bytes();
    parse(bytes).ok_or_else(|| {
        let refused = (1..=bytes.len()).find(|&end| parse(&bytes[..end]).is_none());
        bad_target(refused.unwrap_or(1) - 1)
    })
}

/// Le nom a déjà passé `check` : seul un nom de plus de 64 Kio serait encore refusé.
fn pair(name: &str, value: &[u8]) -> Result<(HeaderName, HeaderValue)> {
    let parsed = HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad_value(name))?;
    let value = HeaderValue::from_bytes(value).map_err(|_| bad_value(name))?;
    Ok((parsed, value))
}

/// Ni montré dans un événement, ni transmis à une autre origine.
pub(super) fn is_sensitive(header: &Header) -> bool {
    header.sensitive || is_one_of(&header.name, &CREDENTIALS)
}

pub(super) fn is_one_of(name: &str, list: &[&str]) -> bool {
    list.iter().any(|known| name.eq_ignore_ascii_case(known))
}

/// `chunked` n'a d'effet qu'en dernier (RFC 9112, section 6.1).
pub(super) fn ends_chunked(transfer_encoding: &str) -> bool {
    let last = transfer_encoding.rsplit(',').next().unwrap_or_default();
    last.trim().eq_ignore_ascii_case("chunked")
}

fn is_token(text: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !text.is_empty() && text.bytes().all(allowed)
}

fn bad_target(at: usize) -> Error {
    Error::new(Code::NetTarget, [("position", (at + 1).to_string())])
}

fn bad_value(name: &str) -> Error {
    Error::new(Code::NetHeaderValue, [("name", name.to_owned())])
}
