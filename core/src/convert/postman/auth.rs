//! Authentifications. Au format 2.1, une liste de `{ key, value }` ; au format 2.0, un objet.

use super::request::credentials;
use super::text;
use crate::convert::import::Notes;
use crate::error::Code;
use crate::model::{
    AdditionalParameter, AdditionalParameters, ApiKey, Auth, AwsV4, Bearer, ClientCredentials,
    ClientPlacement, EdgeGrid, Ntlm, OAuth1, OAuth2, OAuth2Flow, Pkce, PkceMethod, Placement,
    PrivateKey, PrivateKeyKind, SignatureMethod, Text, TokenConfig, TokenPlacement, TokenSource,
};
use serde_json::Value;
use std::cell::RefCell;

/// Noms à montrer.
const NAMES: [(&str, &str); 5] = [
    ("hawk", "Hawk"),
    ("jwt", "JWT"),
    ("asap", "ASAP"),
    ("digest", "Digest"),
    ("ntlm", "NTLM"),
];

/// Champs que Postman range là sans que l'envoi en dépende : l'état de son écran.
const IDLE: [&str; 7] = [
    "showPassword",
    "saveHelperData",
    "tokenName",
    "tokenType",
    "useBrowser",
    "client_authentication",
    "type",
];

/// Champs du type choisi, et ceux qui ont été lus.
struct Fields<'a> {
    fields: Vec<(&'a str, &'a Value)>,
    read: RefCell<Vec<&'static str>>,
}

impl<'a> Fields<'a> {
    fn new(source: &'a Value) -> Self {
        let fields = match source {
            Value::Array(list) => list
                .iter()
                .filter_map(|field| Some((field["key"].as_str()?, &field["value"])))
                .collect(),
            Value::Object(fields) => fields.iter().map(|(key, value)| (&**key, value)).collect(),
            _ => Vec::new(),
        };
        Self {
            fields,
            read: RefCell::default(),
        }
    }

    fn value(&self, name: &'static str) -> &'a Value {
        self.read.borrow_mut().push(name);
        let field = self.fields.iter().find(|(key, _)| *key == name);
        field.map_or(&Value::Null, |(_, value)| *value)
    }

    fn text(&self, name: &'static str) -> String {
        text(self.value(name))
    }

    /// `None` si le champ est vide.
    fn some(&self, name: &'static str) -> Option<Text> {
        Some(self.text(name))
            .filter(|text| !text.is_empty())
            .map(Into::into)
    }

    fn is_on(&self, name: &'static str) -> bool {
        super::is_true(self.value(name))
    }

    /// Signale les champs remplis que personne n'a lus.
    fn note_rest(&self, notes: &mut Notes) {
        let read = self.read.borrow();
        for (name, value) in &self.fields {
            let is_known = read.contains(name) || IDLE.contains(name);
            if !is_known && **value != false && !matches!(text(value).as_str(), "" | "[]") {
                notes.name(Code::ImportSetting, "name", name);
            }
        }
    }
}

/// `None` : aucune authentification, voulue comme telle, ou que nous ne savons pas reprendre.
pub(super) fn read(source: &Value, notes: &mut Notes) -> Option<Auth> {
    let kind = text(&source["type"]);
    let written = &source[kind.as_str()];
    if !written.is_array() && !written.is_object() && !written.is_null() {
        notes.name(Code::ImportUnreadable, "name", "auth");
    }
    let fields = Fields::new(written);
    let auth = match kind.as_str() {
        "noauth" => return None,
        "basic" => Auth::Basic(credentials(
            fields.text("username"),
            fields.text("password"),
        )),
        "bearer" => Auth::Bearer(Bearer {
            token: Some(fields.text("token").into()),
        }),
        "apikey" => Auth::ApiKey(api_key(&fields)),
        "oauth2" => oauth2(&fields),
        "digest" => Auth::Digest(credentials(
            fields.text("username"),
            fields.text("password"),
        )),
        "ntlm" => Auth::Ntlm(Ntlm {
            username: fields.some("username"),
            password: fields.some("password"),
            domain: fields.some("domain"),
        }),
        "awsv4" => Auth::AwsV4(AwsV4 {
            access_key_id: fields.some("accessKey"),
            secret_access_key: fields.some("secretKey"),
            session_token: fields.some("sessionToken"),
            service: fields.some("service"),
            region: fields.some("region"),
            profile_name: None,
        }),
        "oauth1" => Auth::OAuth1(Box::new(oauth1(&fields))),
        "edgegrid" => Auth::EdgeGrid(edgegrid(&fields)),
        _ => {
            notes.name(Code::ImportAuth, "type", shown(&kind));
            return None;
        }
    };
    fields.note_rest(notes);
    Some(auth)
}

/// Hors du schéma officiel, mais Bruno 4.4.0 le lit ainsi.
fn edgegrid(fields: &Fields) -> EdgeGrid {
    EdgeGrid {
        access_token: fields.some("accessToken"),
        client_token: fields.some("clientToken"),
        client_secret: fields.some("clientSecret"),
        nonce: fields.some("nonce"),
        timestamp: fields.some("timestamp"),
        base_url: fields.some("baseURL"),
        headers_to_sign: fields.some("headersToSign"),
        max_body_size: None,
    }
}

fn shown(kind: &str) -> &str {
    let known = NAMES.iter().find(|(known, _)| *known == kind);
    known.map_or(if kind.is_empty() { "?" } else { kind }, |(_, name)| name)
}

fn api_key(fields: &Fields) -> ApiKey {
    ApiKey {
        // Sans nom, Postman n'envoie rien ; ici, l'envoi demandera ce nom.
        key: Some(fields.text("key").into()),
        value: Some(fields.text("value").into()),
        placement: Some(match fields.text("in").as_str() {
            "query" => Placement::Query,
            _ => Placement::Header,
        }),
    }
}

fn oauth1(fields: &Fields) -> OAuth1 {
    let method = fields.text("signatureMethod");
    let methods = [
        SignatureMethod::HmacSha1,
        SignatureMethod::HmacSha256,
        SignatureMethod::HmacSha512,
        SignatureMethod::RsaSha1,
        SignatureMethod::RsaSha256,
        SignatureMethod::RsaSha512,
        SignatureMethod::Plaintext,
    ];
    OAuth1 {
        consumer_key: fields.some("consumerKey"),
        consumer_secret: fields.some("consumerSecret"),
        access_token: fields.some("token"),
        access_token_secret: fields.some("tokenSecret"),
        callback_url: fields.some("callback"),
        verifier: fields.some("verifier"),
        signature_method: methods.into_iter().find(|one| one.as_str() == method),
        private_key: fields.some("privateKey").map(|value| PrivateKey {
            kind: Some(PrivateKeyKind::Text),
            value,
        }),
        timestamp: fields.some("timestamp"),
        nonce: fields.some("nonce"),
        version: fields.some("version"),
        realm: fields.some("realm"),
        placement: Some(match fields.is_on("addParamsToHeader") {
            true => Placement::Header,
            false => Placement::Query,
        }),
        include_body_hash: Some(fields.is_on("includeBodyHash")).filter(|is_on| *is_on),
    }
}

fn oauth2(fields: &Fields) -> Auth {
    let grant = fields.text("grant_type");
    let is_query = fields.text("addTokenTo") == "queryParams";
    let prefix = match fields.value("headerPrefix") {
        Value::Null => "Bearer".to_owned(),
        // Vide exprès : le jeton part seul.
        prefix => text(prefix),
    };
    let flow = flow(&grant);
    // Rien pour en demander un : Postman envoie le jeton qu'on y a collé.
    let has_server = ["authUrl", "accessTokenUrl"].map(|name| fields.some(name).is_some());
    if has_server == [false, false] {
        let token = fields.text("accessToken");
        if !token.is_empty() {
            return pasted(token, is_query, &prefix);
        }
    }
    // Sinon, celui déjà obtenu ne suit pas : `note_rest` le dit.
    let is_code = flow == OAuth2Flow::AuthorizationCode;
    let (header, query) = match is_query {
        true => (None, Some("access_token".into())),
        false => (Some(prefix.trim().into()), None),
    };
    Auth::OAuth2(Box::new(OAuth2 {
        flow: Some(flow),
        authorization_url: fields.some("authUrl"),
        access_token_url: fields.some("accessTokenUrl"),
        refresh_token_url: fields.some("refreshTokenUrl"),
        callback_url: fields.some("redirect_uri"),
        credentials: ClientCredentials {
            client_id: fields.some("clientId"),
            client_secret: fields.some("clientSecret"),
            placement: Some(match fields.text("client_authentication").as_str() {
                "body" => ClientPlacement::Body,
                _ => ClientPlacement::BasicAuthHeader,
            }),
        },
        resource_owner: match flow {
            OAuth2Flow::Password => credentials(fields.text("username"), fields.text("password")),
            _ => Default::default(),
        },
        scope: fields.some("scope"),
        state: fields.some("state"),
        additional_parameters: parameters(fields),
        pkce: is_code.then(|| pkce(fields, grant == "authorization_code_with_pkce")),
        token_config: TokenConfig {
            id: None,
            placement: TokenPlacement { header, query },
            source: Some(TokenSource::AccessToken),
        },
        ..OAuth2::default()
    }))
}

/// Absent ou inconnu : code d'autorisation.
fn flow(grant: &str) -> OAuth2Flow {
    match grant {
        "client_credentials" => OAuth2Flow::ClientCredentials,
        "password_credentials" => OAuth2Flow::Password,
        "implicit" => OAuth2Flow::Implicit,
        _ => OAuth2Flow::AuthorizationCode,
    }
}

/// Jeton envoyé tel quel.
fn pasted(token: String, is_query: bool, prefix: &str) -> Auth {
    let key = |name: &str, value: String, placement| {
        Auth::ApiKey(ApiKey {
            key: Some(name.into()),
            value: Some(value.into()),
            placement: Some(placement),
        })
    };
    match (is_query, prefix.trim()) {
        (true, _) => key("access_token", token, Placement::Query),
        (false, "Bearer") => Auth::Bearer(Bearer {
            token: Some(token.into()),
        }),
        (false, prefix) => {
            let value = format!("{prefix} {token}").trim_start().to_owned();
            key("Authorization", value, Placement::Header)
        }
    }
}

fn pkce(fields: &Fields, is_on: bool) -> Pkce {
    let method = fields.text("challengeAlgorithm");
    Pkce {
        method: is_on.then_some(match method.as_str() {
            "plain" => PkceMethod::Plain,
            _ => PkceMethod::S256,
        }),
        disabled: !is_on,
    }
}

/// Paramètres ajoutés à chaque demande.
fn parameters(fields: &Fields) -> AdditionalParameters {
    let list = |name| {
        let list = fields.value(name).as_array().into_iter().flatten();
        let active = list.filter(|one| one["enabled"] != false && !text(&one["key"]).is_empty());
        let parameter = |one: &Value| AdditionalParameter {
            name: text(&one["key"]).into(),
            placement: Some(match one["send_as"].as_str() {
                Some("request_header") => Placement::Header,
                Some("request_body") => Placement::Body,
                _ => Placement::Query,
            }),
            value: text(&one["value"]).into(),
        };
        active.map(parameter).collect::<Vec<_>>()
    };
    let mut token = list("tokenRequestParams");
    for name in ["audience", "resource"] {
        token.extend(fields.some(name).map(|value| AdditionalParameter {
            name: name.into(),
            placement: Some(Placement::Body),
            value,
        }));
    }
    AdditionalParameters {
        authorization_request: list("authRequestParams"),
        access_token_request: token,
        refresh_token_request: list("refreshRequestParams"),
    }
}
