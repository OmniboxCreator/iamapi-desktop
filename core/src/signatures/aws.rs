//! AWS Signature v4, dans les en-têtes.
//! <https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_sigv-create-signed-request.html>

use super::{Message, Moment, encoded, hex, one_spaced, pairs, path_and_query, profile};
use crate::error::{Code, Error, Result};
use crate::model::AwsV4;
use crate::net::Endpoint;
use crate::request::oauth2::AUTHORIZATION;
use crate::request::signing::{
    AllowedProfile, AwsFiles, X_AMZ_DATE, X_AMZ_HASH, X_AMZ_TOKEN, aws_scope, is_s3, present,
};
use crate::request::{Header, HeaderOrigin, url};
use crate::vault::{MASK, Secret};
use aws_lc_rs::digest::{Digest, SHA256, digest};
use aws_lc_rs::hmac::{self, HMAC_SHA256, Key};
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

const ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// En-têtes qu'un intermédiaire ou HTTP/2 peut retirer ou changer en route : signés, ils feraient refuser la requête. Les
/// sept premiers sont ceux que Bruno laisse aussi de côté.
const UNSIGNED: [&str; 15] = [
    "authorization",
    "connection",
    "expect",
    "presigned-expires",
    "range",
    "user-agent",
    "x-amzn-trace-id",
    "accept-encoding",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Clés d'un compte ou d'un rôle.
pub(super) struct Keys {
    pub id: String,
    pub secret: Secret,
    pub token: Option<Secret>,
}

pub(super) async fn sign(
    config: &AwsV4,
    files: &AwsFiles,
    message: &mut Message<'_>,
    body: Option<Digest>,
    moment: &Moment,
) -> Result<()> {
    let keys = keys(config, files, message).await?;
    let (_, authority, _) = url::split(&message.url);
    let (service, region) = aws_scope(config, authority)?;
    let is_s3 = is_s3(&service);
    // Ce que l'utilisateur a écrit lui-même l'emporte, comme dans Bruno.
    let given = |name| message.written(name).map(str::to_owned);
    let (date, hash, token) = (given(X_AMZ_DATE), given(X_AMZ_HASH), given(X_AMZ_TOKEN));
    if let Some(value) = keys.token.filter(|_| token.is_none()) {
        message.set(X_AMZ_TOKEN, value.expose().to_owned(), true);
    }
    let date = date.unwrap_or_else(|| {
        let date = format!("{}T{}Z", moment.day(), moment.clock().replace(':', ""));
        message.set(X_AMZ_DATE, date.clone(), false);
        date
    });
    let hash = hash.unwrap_or_else(|| {
        let hash = hex(body.unwrap_or_else(|| digest(&SHA256, b"")).as_ref());
        if is_s3 {
            message.set(X_AMZ_HASH, hash.clone(), false);
        }
        hash
    });
    let day = date.get(..8).unwrap_or(&date);
    let parts = [day, &region, &service, "aws4_request"];
    let scope = parts.join("/");
    let (canonical, signed) = canonical(message, is_s3, &hash);
    let canonical = hex(digest(&SHA256, canonical.as_bytes()).as_ref());
    let text = format!("{ALGORITHM}\n{date}\n{scope}\n{canonical}");
    let signature = signature(&keys.secret, parts, &text);
    let id = keys.id;
    let value = format!(
        "{ALGORITHM} Credential={id}/{scope}, SignedHeaders={signed}, Signature={signature}"
    );
    message.authenticate(AUTHORIZATION, value, &signature);
    Ok(())
}

/// Les clés d'un profil n'ont jamais été confiées à la collection, et c'est elle qui choisit ce qui est signé (D-SEC-07) :
/// rien n'en est lu sans accord. Il en faut un pour le serveur joint, qui reçoit la signature, et un pour celui que nomme un
/// en-tête `Host` écrit à la main, chez qui elle vaut.
pub(super) fn agreed(
    config: &AwsV4,
    allowed: &[AllowedProfile],
    is_host_secret: bool,
    message: &Message,
) -> Result<()> {
    let wanted = unagreed(
        config,
        allowed,
        is_host_secret,
        &message.url,
        &message.headers,
    )?;
    let Some(AllowedProfile { name, host }) = wanted else {
        return Ok(());
    };
    let params = [("name", name), ("host", host)];
    Err(Error::new(Code::SignaturesAwsUnconfirmed, params))
}

/// Premier accord qui manque à cet envoi. Son hôte est masqué s'il vient d'un secret.
pub(super) fn unagreed(
    config: &AwsV4,
    allowed: &[AllowedProfile],
    is_host_secret: bool,
    url: &str,
    headers: &[Header],
) -> Result<Option<AllowedProfile>> {
    let Some(name) = present(&config.profile_name) else {
        return Ok(None);
    };
    let joined = Endpoint::parse(url)?.0;
    let scheme = if joined.tls { "https" } else { "http" };
    let mut hosts = vec![(joined, is_host_secret)];
    for header in headers.iter().filter(|header| header.is("Host")) {
        let named = Endpoint::parse(&format!("{scheme}://{}", header.value));
        let refused = |_| Error::new(Code::NetHeaderValue, [("name", "Host".to_owned())]);
        hosts.push((named.map_err(refused)?.0, header.sensitive));
    }
    for (host, is_secret) in hosts {
        // Le schéma compte : accepté en TLS, un serveur ne l'est pas en clair.
        let is_host = |one: &str| Endpoint::parse(one).is_ok_and(|(one, _)| one == host);
        let is_ours = |one: &AllowedProfile| one.name == name && is_host(&one.host);
        if !allowed.iter().any(is_ours) {
            // Remis en forme, un hôte tiré d'un secret ne serait pas reconnu par le masquage.
            let host = match is_secret {
                true => MASK.to_owned(),
                false => format!("{scheme}://{}", host.authority()),
            };
            let name = name.to_owned();
            return Ok(Some(AllowedProfile { name, host }));
        }
    }
    Ok(None)
}

/// Clés de la requête, ou du profil qu'elle nomme : personne n'a encore vu celles-ci, elles sont à masquer.
async fn keys(config: &AwsV4, files: &AwsFiles, message: &mut Message<'_>) -> Result<Keys> {
    let Some(profile) = present(&config.profile_name) else {
        return Ok(Keys {
            id: present(&config.access_key_id).unwrap_or_default().into(),
            secret: Secret::new(present(&config.secret_access_key).unwrap_or_default()),
            token: present(&config.session_token).map(Secret::new),
        });
    };
    let keys = profile::keys(files, profile).await?;
    message.hide(keys.secret.expose());
    let token = keys.token.iter();
    token.for_each(|token| message.hide(token.expose()));
    Ok(keys)
}

/// La clé se déduit du secret, une étape par partie de la portée.
fn signature(secret: &Secret, scope: [&str; 4], text: &str) -> String {
    let [day, region, service, end] = scope;
    let start = Secret::new(format!("AWS4{}", secret.expose()));
    let first = hmac(start.expose().as_bytes(), day);
    let rest = [region, service, end, text].into_iter();
    hex(rest
        .fold(first, |key, part| hmac(key.as_ref(), part))
        .as_ref())
}

fn hmac(key: &[u8], data: &str) -> hmac::Tag {
    hmac::sign(&Key::new(HMAC_SHA256, key), data.as_bytes())
}

/// Requête canonique, et noms des en-têtes signés.
pub(super) fn canonical(message: &Message, is_s3: bool, hash: &str) -> (String, String) {
    let (_, _, target) = url::split(&message.url);
    let (path, query) = path_and_query(target);
    let mut query: Vec<_> = pairs(query).collect();
    if is_s3 {
        // S3 ne lit que la première valeur d'un nom répété : c'est la règle d'aws4, la bibliothèque de Bruno, dont les
        // essais interrogent le vrai service (`test/slow.js`).
        let mut seen = HashSet::new();
        query.retain(|(name, _)| seen.insert(name.clone()));
    }
    query.sort_unstable();
    let query = query.iter().map(|(name, value)| format!("{name}={value}"));
    let query = query.collect::<Vec<_>>().join("&");
    let headers = headers(message);
    let names = headers.keys().cloned().collect::<Vec<_>>().join(";");
    let lines = headers
        .iter()
        .map(|(name, values)| format!("{name}:{}\n", values.join(",")));
    let lines: String = lines.collect();
    let (method, path) = (message.method, canonical_path(path, is_s3));
    (
        format!("{method}\n{path}\n{query}\n{lines}\n{names}\n{hash}"),
        names,
    )
}

/// S3 : chemin décodé puis encodé une fois. Les autres : réduit, puis encodé tel qu'il part, donc une seconde fois.
fn canonical_path(path: &str, is_s3: bool) -> String {
    if is_s3 {
        let path = path.replace('+', " ");
        return encoded(&Cow::from(percent_decode_str(&path))).replace("%2F", "/");
    }
    let mut kept = Vec::new();
    for piece in path.split('/') {
        match piece {
            "" | "." => {}
            ".." => drop(kept.pop()),
            piece => kept.push(encoded(piece.as_bytes())),
        }
    }
    let end = if path.ends_with('/') && !kept.is_empty() {
        "/"
    } else {
        ""
    };
    format!("/{}{end}", kept.join("/"))
}

/// Tout ce que l'utilisateur envoie est signé, comme dans Bruno, sauf ce qui peut changer en route.
fn headers(message: &Message) -> BTreeMap<String, Vec<String>> {
    let is_signed = |header: &&Header| {
        let is_from_jar = header.is("Cookie") && header.origin == HeaderOrigin::Automatic;
        // Certains intermédiaires retirent l'annonce d'un corps vide.
        let is_empty_length = header.is("Content-Length") && header.value == "0";
        !is_from_jar && !is_empty_length && !UNSIGNED.iter().any(|name| header.is(name))
    };
    let mut headers: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for header in message.headers.iter().filter(is_signed) {
        let values = headers.entry(header.name.to_ascii_lowercase());
        values.or_default().push(one_spaced(&header.value));
    }
    headers
}
