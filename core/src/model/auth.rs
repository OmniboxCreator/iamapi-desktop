//! Authentifications.

use super::*;

tagged! {
    /// `Unknown` ne vaut pas « aucune authentification » : l'envoi doit le refuser.
    pub enum Auth {
        [Inherit = "inherit", None = "none"]
        Basic(Credentials) = "basic",
        Bearer(Bearer) = "bearer",
        ApiKey(ApiKey) = "apikey",
        Digest(Credentials) = "digest",
        Wsse(Credentials) = "wsse",
        Ntlm(Ntlm) = "ntlm",
        AwsV4(AwsV4) = "awsv4",
        OAuth1(Box<OAuth1>) = "oauth1",
        OAuth2(Box<OAuth2>) = "oauth2",
        EdgeGrid(EdgeGrid) = "akamai-edgegrid",
    }
}

record! {
    pub struct Credentials {
        username: Option<Text> = "username",
        password: Option<Text> = "password",
    }
}

record! {
    pub struct Bearer {
        token: Option<Text> = "token",
    }
}

record! {
    pub struct ApiKey {
        key: Option<Text> = "key",
        value: Option<Text> = "value",
        placement: Option<Placement> = "placement",
    }
}

choice! {
    /// Partie de la requête qui reçoit un paramètre. `body` n'a de sens que pour OAuth.
    pub enum Placement {
        Header = "header",
        Query = "query",
        Body = "body",
    }
}

record! {
    pub struct Ntlm {
        username: Option<Text> = "username",
        password: Option<Text> = "password",
        domain: Option<Text> = "domain",
    }
}

record! {
    pub struct AwsV4 {
        access_key_id: Option<Text> = "accessKeyId",
        secret_access_key: Option<Text> = "secretAccessKey",
        session_token: Option<Text> = "sessionToken",
        service: Option<Text> = "service",
        region: Option<Text> = "region",
        profile_name: Option<Text> = "profileName",
    }
}

record! {
    pub struct OAuth1 {
        consumer_key: Option<Text> = "consumerKey",
        consumer_secret: Option<Text> = "consumerSecret",
        access_token: Option<Text> = "accessToken",
        access_token_secret: Option<Text> = "accessTokenSecret",
        callback_url: Option<Text> = "callbackUrl",
        verifier: Option<Text> = "verifier",
        signature_method: Option<SignatureMethod> = "signatureMethod",
        private_key: Option<PrivateKey> = "privateKey",
        timestamp: Option<Text> = "timestamp",
        nonce: Option<Text> = "nonce",
        version: Option<Text> = "version",
        realm: Option<Text> = "realm",
        placement: Option<Placement> = "placement",
        include_body_hash: Option<bool> = "includeBodyHash",
    }
}

choice! {
    pub enum SignatureMethod {
        HmacSha1 = "HMAC-SHA1",
        HmacSha256 = "HMAC-SHA256",
        HmacSha512 = "HMAC-SHA512",
        RsaSha1 = "RSA-SHA1",
        RsaSha256 = "RSA-SHA256",
        RsaSha512 = "RSA-SHA512",
        Plaintext = "PLAINTEXT",
    }
}

record! {
    pub struct PrivateKey {
        kind: Option<PrivateKeyKind> = "type",
        /// Chemin ou texte PEM, selon le type.
        value: Text = "value",
    }
}

choice! {
    pub enum PrivateKeyKind { File = "file", Text = "text" }
}

record! {
    /// Absent du schéma officiel (0.16.1), mais écrit ainsi par Bruno 4.4.0.
    pub struct EdgeGrid {
        access_token: Option<Text> = "accessToken",
        client_token: Option<Text> = "clientToken",
        client_secret: Option<Text> = "clientSecret",
        nonce: Option<Text> = "nonce",
        timestamp: Option<Text> = "timestamp",
        /// Adresse pour laquelle signer, si ce n'est pas celle de la requête.
        base_url: Option<Text> = "baseURL",
        /// Noms séparés par des virgules.
        headers_to_sign: Option<Text> = "headersToSign",
        /// Octets du corps compris dans la signature, au plus.
        max_body_size: Option<u32> = "maxBodySize",
    }
}

record! {
    /// Tous les parcours réunis : chacun n'utilise qu'une partie des champs.
    pub struct OAuth2 {
        flow: Option<OAuth2Flow> = "flow",
        authorization_url: Option<Text> = "authorizationUrl",
        access_token_url: Option<Text> = "accessTokenUrl",
        refresh_token_url: Option<Text> = "refreshTokenUrl",
        callback_url: Option<Text> = "callbackUrl",
        credentials: ClientCredentials = "credentials",
        resource_owner: Credentials = "resourceOwner",
        scope: Option<Text> = "scope",
        state: Option<Text> = "state",
        additional_parameters: AdditionalParameters = "additionalParameters",
        pkce: Option<Pkce> = "pkce",
        token_config: TokenConfig = "tokenConfig",
        settings: TokenSettings = "settings",
    }
    finish = scope_after_parameters
}

/// Pour ce seul parcours, Bruno écrit `scope` et `state` après `additionalParameters`.
fn scope_after_parameters(auth: &OAuth2, object: &mut Map<String, Value>) {
    if auth.flow == Some(OAuth2Flow::AuthorizationCode) {
        node::move_last(
            object,
            &["scope", "state", "pkce", "tokenConfig", "settings"],
        );
    }
}

choice! {
    pub enum OAuth2Flow {
        ClientCredentials = "client_credentials",
        Password = "resource_owner_password_credentials",
        AuthorizationCode = "authorization_code",
        Implicit = "implicit",
    }
}

record! {
    pub struct ClientCredentials {
        client_id: Option<Text> = "clientId",
        client_secret: Option<Text> = "clientSecret",
        placement: Option<ClientPlacement> = "placement",
    }
}

choice! {
    pub enum ClientPlacement {
        BasicAuthHeader = "basic_auth_header",
        Body = "body",
    }
}

record! {
    pub struct AdditionalParameters {
        authorization_request: Vec<AdditionalParameter> = "authorizationRequest",
        access_token_request: Vec<AdditionalParameter> = "accessTokenRequest",
        refresh_token_request: Vec<AdditionalParameter> = "refreshTokenRequest",
    }
}

record! {
    pub struct AdditionalParameter {
        name: Text = "name",
        placement: Option<Placement> = "placement",
        value: Text = "value",
    }
}

record! {
    pub struct Pkce {
        method: Option<PkceMethod> = "method",
        disabled: bool = "disabled",
    }
}

choice! {
    pub enum PkceMethod { S256 = "S256", Plain = "plain" }
}

record! {
    pub struct TokenConfig {
        id: Option<Text> = "id",
        placement: TokenPlacement = "placement",
        source: Option<TokenSource> = "source",
    }
}

record! {
    /// Un seul des deux : préfixe de l'en-tête `Authorization`, ou nom du paramètre d'URL.
    pub struct TokenPlacement {
        header: Option<Text> = "header",
        query: Option<Text> = "query",
    }
}

choice! {
    pub enum TokenSource {
        AccessToken = "access_token",
        IdToken = "id_token",
    }
}

record! {
    pub struct TokenSettings {
        auto_fetch_token: Option<bool> = "autoFetchToken",
        auto_refresh_token: Option<bool> = "autoRefreshToken",
    }
}
