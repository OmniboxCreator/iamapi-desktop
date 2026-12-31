use super::headers::{self, Automatic};
use super::{Grant, Login, ProxyMethod, Recipient, Signing};
use crate::error::Result;
pub use crate::vars::{Missing, Place};
use crate::vars::{Origin, Use};
use crate::vault::Secret;
use std::borrow::Cow;
use std::path::PathBuf;
use std::time::Duration;
use url::Url;

/// Ce qui part sur le réseau, sans ajout ni réordonnancement ultérieur : `Host`, `Content-Type`,
/// `Content-Length` et les autres en-têtes automatiques y sont déjà.
///
/// Pas de `Debug`, ici ni dans les types qui suivent : l'URL, les en-têtes et le corps portent des
/// secrets en clair.
#[derive(Clone)]
pub struct Resolved {
    pub method: String,
    /// Schéma compris. Les octets du chemin et de la requête partent tels quels.
    pub url: String,
    pub headers: Vec<Header>,
    pub body: Body,
    /// Authentification appliquée et niveau qui la définit.
    pub auth: Option<AppliedAuth>,
    /// Jeton OAuth 2.0 encore à demander, voir `oauth`. Présent, il arrête l'envoi : la requête partirait
    /// sans son authentification.
    pub grant: Option<Grant>,
    /// Signature que `net` calcule à l'envoi, et de nouveau après une redirection vers la même origine. Elle complète alors
    /// les en-têtes d'origine `Auth`, qui n'en portent que le nom de la méthode ou rien, ou bien l'adresse ou le corps :
    /// `Content-Length` est vide, dans ce dernier cas.
    pub signing: Option<Signing>,
    /// Authentification que `net` mène à l'envoi, en réponse au défi du serveur. `Authorization` n'en annonce que la méthode.
    pub login: Option<Login>,
    pub proxy: Proxy,
    /// Certificats client de l'environnement, puis de la collection. `net` en choisit un pour chaque hôte.
    pub certificates: Vec<ClientCertificate>,
    pub settings: Settings,
    /// Variables sans valeur. Non vide : l'envoi est refusé, sauf demande expresse.
    pub missing: Vec<Missing>,
    /// Toutes les valeurs sensibles employées, pour le masquage.
    pub secrets: Vec<Secret>,
    /// Variables employées, chacune une fois, et leur provenance.
    pub uses: Vec<Use>,
    /// Secrets, et serveurs qui les recevraient. Rien ici ne les refuse : l'appelant les compare aux accords que garde le coffre
    /// ([`crate::run::Context::deliveries`]).
    pub recipients: Vec<Recipient>,
    /// Le corps porte un secret : une redirection ne l'emmène que vers ces serveurs ([`crate::net::covers`]). Vide après la
    /// résolution : c'est l'appelant qui y met ceux que l'utilisateur a acceptés pour tous ses secrets. `None` : il n'en porte pas.
    pub body_servers: Option<Vec<String>>,
    /// De même pour les en-têtes, authentification comprise, quand [`Settings::forward_auth`] les garde.
    pub header_servers: Option<Vec<String>>,
    /// Elle porte un secret, où qu'elle aille, ce poste compris.
    pub has_secret: bool,
}

#[derive(Clone)]
pub struct Header {
    pub name: String,
    pub value: String,
    pub origin: HeaderOrigin,
    /// Authentification, cookie ou valeur tirée d'un secret : retiré quand l'origine change (D-SEC-07).
    pub sensitive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderOrigin {
    /// Écrit par l'utilisateur, à ce niveau.
    Written(Origin),
    /// Déduit du corps, de l'authentification, ou ajouté d'office.
    Body,
    Auth,
    Automatic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedAuth {
    /// Type tel qu'écrit dans le fichier : `basic`, `bearer`, `awsv4`…
    pub kind: &'static str,
    pub origin: Origin,
}

#[derive(Clone)]
pub enum Body {
    Empty,
    Bytes(Vec<u8>),
    File(FileRef),
    Multipart { boundary: String, parts: Vec<Part> },
}

/// Fichier lu en flux à l'envoi. Sa taille, relevée à la résolution, donne `Content-Length`.
#[derive(Clone, PartialEq, Eq)]
pub struct FileRef {
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone)]
pub struct Part {
    pub name: String,
    pub content: PartContent,
    pub content_type: Option<String>,
}

#[derive(Clone)]
pub enum PartContent {
    Text(String),
    File { file: FileRef, file_name: String },
}

/// Morceau d'un corps, dans l'ordre d'envoi.
#[derive(Clone)]
pub enum Chunk {
    Bytes(Vec<u8>),
    File(FileRef),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Durée totale. `None` : sans limite.
    pub timeout: Option<Duration>,
    /// Nombre maximal de redirections suivies. `None` : ne pas suivre.
    pub redirects: Option<u32>,
    /// Garde les en-têtes sensibles même si l'origine change. Choix explicite de l'utilisateur.
    pub forward_auth: bool,
    pub verify_tls: bool,
    /// Seul hôte et seul port dont le certificat n'est pas contrôlé, en plus de `verify_tls` : ceux que
    /// cite une erreur `net.tls_*`. Vide après la résolution : c'est l'appelant qui le demande.
    pub insecure: Option<(String, u16)>,
    /// `https://hôte:port` des serveurs, et des proxys saisis ([`Proxy::Manual`]), que l'utilisateur laisse demander la session ouverte
    /// sur ce poste : le schéma et l'hôte que cite `login.session_unconfirmed`. Une collection reçue choisit l'adresse et la méthode :
    /// elle ne doit pas suffire, ni pouvoir passer de `https` à `http` après l'accord. Sans schéma, une entrée ne vaut pour personne.
    /// L'appelant y met aussi le proxy que l'utilisateur a lui-même réglé.
    pub allowed_sessions: Vec<String>,
}

#[derive(Clone)]
pub enum Proxy {
    Off,
    /// Réglages du système ou variables d'environnement, lus par `net` pour chaque hôte.
    System,
    /// Script de configuration (PAC) choisi par l'utilisateur : adresse `http`, `https` ou `file:`, ou chemin. Jamais par une collection :
    /// le format OpenCollection n'a pas ce champ, et Bruno ne le range que dans ses préférences.
    Script(String),
    Manual(ManualProxy),
}

#[derive(Clone)]
pub struct ManualProxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub credentials: Option<(String, Secret)>,
    pub method: ProxyMethod,
    /// Hôte tiré d'un secret : aucune erreur, aucune question ne le cite.
    pub is_host_secret: bool,
    /// Hôtes joints sans proxy.
    pub bypass: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyKind {
    Http,
    /// Proxy HTTP joint lui-même en TLS.
    Https,
    Socks4,
    Socks5,
}

/// Certificat à présenter aux serveurs, ou proxys HTTPS, que son domaine couvre, et seulement s'ils le demandent.
#[derive(Clone)]
pub struct ClientCertificate {
    /// `hôte`, ou un motif où `*` vaut tout texte (`*.interne.example`), suivi au besoin de `:port`.
    pub domain: String,
    /// Erreur : ce que [`super::resolve`] a refusé, un fichier hors de la collection par exemple. Elle n'arrête
    /// l'envoi que si ce certificat doit servir.
    pub files: Result<CertificateFiles>,
    /// Vide : aucune.
    pub passphrase: Secret,
}

/// Chemins absolus.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CertificateFiles {
    /// Le certificat, avec ses intermédiaires, et sa clé, dans le même fichier ou dans un autre.
    Pem {
        certificate: PathBuf,
        key: PathBuf,
    },
    Pkcs12(PathBuf),
}

impl Resolved {
    /// Demande que l'application fait d'elle-même, d'un jeton ou d'un secret : les en-têtes automatiques de toute requête, et
    /// rien qui vienne de la collection.
    pub(crate) fn own(
        (method, url): (&str, &Url),
        headers: Vec<Header>,
        (body, content_type): (Body, Option<&str>),
        proxy: &Proxy,
        settings: Settings,
    ) -> Self {
        let port = url.port().map(|port| format!(":{port}"));
        let host = url.host_str().unwrap_or_default().to_owned() + &port.unwrap_or_default();
        let automatic = |name, value| Header::automatic(name, value, HeaderOrigin::Automatic);
        let content_type = content_type.map(|kind| automatic("Content-Type", kind.to_owned()));
        let added = Automatic {
            method,
            host: automatic("Host", host),
            body: &body,
            content_type,
            omitted: Vec::new(),
        };
        Self {
            method: method.to_owned(),
            url: url.as_str().to_owned(),
            headers: headers::complete(headers, added),
            body,
            auth: None,
            grant: None,
            signing: None,
            login: None,
            proxy: proxy.clone(),
            certificates: Vec::new(),
            settings,
            missing: Vec::new(),
            secrets: Vec::new(),
            uses: Vec::new(),
            recipients: Vec::new(),
            body_servers: None,
            header_servers: None,
            has_secret: false,
        }
    }
}

/// Morceau emprunté au corps : le mesurer ne copie pas son contenu.
enum Piece<'a> {
    Bytes(Cow<'a, [u8]>),
    File(&'a FileRef),
}

impl Body {
    /// Octets exacts du corps, dans l'ordre d'envoi.
    pub fn chunks(&self) -> Vec<Chunk> {
        let pieces = self.pieces().into_iter();
        pieces
            .map(|piece| match piece {
                Piece::Bytes(bytes) => Chunk::Bytes(bytes.into_owned()),
                Piece::File(file) => Chunk::File(file.clone()),
            })
            .collect()
    }

    pub fn len(&self) -> u64 {
        let size = |piece: &Piece| match piece {
            Piece::Bytes(bytes) => bytes.len() as u64,
            Piece::File(file) => file.size,
        };
        self.pieces().iter().map(size).sum()
    }

    /// `Content-Length`, l'aperçu et l'envoi partent de cette seule liste.
    fn pieces(&self) -> Vec<Piece<'_>> {
        match self {
            Self::Empty => Vec::new(),
            Self::Bytes(bytes) => vec![Piece::Bytes(bytes.into())],
            Self::File(file) => vec![Piece::File(file)],
            Self::Multipart { boundary, parts } => multipart(boundary, parts),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn multipart<'a>(boundary: &str, parts: &'a [Part]) -> Vec<Piece<'a>> {
    let mut pieces = Vec::with_capacity(parts.len() * 3 + 1);
    for part in parts {
        pieces.push(Piece::Bytes(part_head(boundary, part).into_bytes().into()));
        pieces.push(match &part.content {
            PartContent::Text(text) => Piece::Bytes(text.as_bytes().into()),
            PartContent::File { file, .. } => Piece::File(file),
        });
        pieces.push(Piece::Bytes(b"\r\n".into()));
    }
    let end = format!("--{boundary}--\r\n");
    pieces.push(Piece::Bytes(end.into_bytes().into()));
    pieces
}

fn part_head(boundary: &str, part: &Part) -> String {
    let mut head = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"",
        quoted(&part.name)
    );
    if let PartContent::File { file_name, .. } = &part.content {
        head.push_str(&format!("; filename=\"{}\"", quoted(file_name)));
    }
    if let Some(content_type) = &part.content_type {
        head.push_str(&format!("\r\nContent-Type: {}", one_line(content_type)));
    }
    head.push_str("\r\n\r\n");
    head
}

/// Échappement des navigateurs (HTML, « multipart/form-data ») : un guillemet ou un saut de ligne
/// ne peut pas ajouter d'en-tête à la partie.
fn quoted(text: &str) -> String {
    text.replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(body: &Body) -> String {
        body.chunks().iter().fold(String::new(), |text, chunk| {
            text + &match chunk {
                Chunk::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                Chunk::File(file) => format!("<{}>", file.path.display()),
            }
        })
    }

    #[test]
    fn multipart_body_has_exact_framing_and_length() {
        let file = FileRef {
            path: "a.png".into(),
            size: 5,
        };
        let part = |name: &str, content, content_type: Option<&str>| Part {
            name: name.into(),
            content,
            content_type: content_type.map(Into::into),
        };
        let body = Body::Multipart {
            boundary: "B".into(),
            parts: vec![
                part("nom", PartContent::Text("Ada".into()), None),
                part(
                    "photo",
                    PartContent::File {
                        file,
                        file_name: "a.png".into(),
                    },
                    Some("image/png"),
                ),
            ],
        };

        let text = text_of(&body);

        assert_eq!(
            text,
            "--B\r\nContent-Disposition: form-data; name=\"nom\"\r\n\r\nAda\r\n\
             --B\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"a.png\"\r\n\
             Content-Type: image/png\r\n\r\n<a.png>\r\n--B--\r\n"
        );
        assert_eq!(body.len(), (text.len() - "<a.png>".len()) as u64 + 5);
    }

    #[test]
    fn hostile_part_name_cannot_add_a_header() {
        let file = FileRef {
            path: "a.png".into(),
            size: 0,
        };
        let body = Body::Multipart {
            boundary: "B".into(),
            parts: vec![Part {
                name: "a\"\r\nX-Pirate: 1".into(),
                content: PartContent::File {
                    file,
                    file_name: "é\"\r\nX-Pirate: 3".into(),
                },
                content_type: Some("text/plain\r\nX-Pirate: 2".into()),
            }],
        };

        let text = text_of(&body);

        assert!(text.contains("; name=\"a%22%0D%0AX-Pirate: 1\""));
        assert!(text.contains("; filename=\"é%22%0D%0AX-Pirate: 3\""));
        assert!(!text.contains("\r\nX-Pirate"));
    }

    /// `Content-Length` est calculé à chaque aperçu : copier 100 Mio pour les compter se verrait.
    #[test]
    fn measuring_a_body_copies_no_content() {
        let text = Part {
            name: "a".into(),
            content: PartContent::Text("contenu".into()),
            content_type: None,
        };
        let multipart = Body::Multipart {
            boundary: "B".into(),
            parts: vec![text],
        };
        for body in [Body::Bytes(b"contenu".to_vec()), multipart] {
            let pieces = body.pieces();
            let mut borrowed = pieces.iter().filter_map(|piece| match piece {
                Piece::Bytes(Cow::Borrowed(bytes)) => Some(*bytes),
                _ => None,
            });
            assert!(borrowed.any(|bytes| bytes == b"contenu"));
        }
    }

    #[test]
    fn empty_and_raw_bodies_report_their_length() {
        assert!(Body::Empty.is_empty());
        assert_eq!(Body::Bytes(b"abc".to_vec()).len(), 3);
        let file = FileRef {
            path: "gros".into(),
            size: 9,
        };
        assert_eq!(Body::File(file).len(), 9);
    }
}
