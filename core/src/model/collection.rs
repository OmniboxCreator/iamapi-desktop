//! Fichiers de collection, de dossier et d'environnement.

use super::*;

record! {
    /// Fichier `opencollection.yml`.
    pub struct OpenCollection {
        /// Version du format.
        opencollection: Option<Text> = "opencollection",
        info: CollectionInfo = "info",
        config: CollectionConfig = "config",
        /// Contenu d'une collection en un seul fichier. Chaque élément se lit à la demande, avec
        /// [`Request::from_value`] ou [`Folder::from_value`] : la lecture n'est donc pas récursive.
        items: Vec<Masked<Value>> = "items",
        request: RequestDefaults = "request",
        docs: Option<Description> = "docs",
        bundled: Option<bool> = "bundled",
        extensions: Masked<Map<String, Value>> = "extensions",
    }
}

record! {
    pub struct CollectionInfo {
        name: Option<Text> = "name",
        summary: Option<Text> = "summary",
        version: Option<Text> = "version",
        authors: Vec<Author> = "authors",
    }
}

record! {
    pub struct Author {
        name: Option<Text> = "name",
        email: Option<Text> = "email",
        url: Option<Text> = "url",
    }
}

record! {
    pub struct CollectionConfig {
        environments: Vec<Environment> = "environments",
        protobuf: Protobuf = "protobuf",
        proxy: Option<Proxy> = "proxy",
        client_certificates: Vec<ClientCertificate> = "clientCertificates",
    }
}

record! {
    pub struct Protobuf {
        proto_files: Vec<ProtoFile> = "protoFiles",
        import_paths: Vec<ImportPath> = "importPaths",
    }
}

record! {
    pub struct ProtoFile {
        kind: Option<ProtoFileKind> = "type",
        path: Text = "path",
    }
}

choice! {
    pub enum ProtoFileKind { File = "file" }
}

record! {
    pub struct ImportPath {
        path: Text = "path",
        disabled: bool = "disabled",
    }
}

record! {
    pub struct Proxy {
        inherit: Option<bool> = "inherit",
        config: ProxyConfig = "config",
        disabled: bool = "disabled",
    }
}

record! {
    pub struct ProxyConfig {
        protocol: Option<Text> = "protocol",
        hostname: Option<Text> = "hostname",
        /// Nombre, `{{variable}}`, ou vide sans port : à contrôler après la substitution.
        port: Option<Text> = "port",
        auth: Option<ProxyAuth> = "auth",
        bypass_proxy: Option<Text> = "bypassProxy",
    }
}

record! {
    pub struct ProxyAuth {
        username: Option<Text> = "username",
        password: Option<Text> = "password",
        disabled: bool = "disabled",
    }
}

record! {
    pub struct ClientCertificate {
        domain: Text = "domain",
        kind: Option<CertificateKind> = "type",
        certificate_file_path: Option<Text> = "certificateFilePath",
        private_key_file_path: Option<Text> = "privateKeyFilePath",
        pkcs12_file_path: Option<Text> = "pkcs12FilePath",
        passphrase: Option<Text> = "passphrase",
        disabled: bool = "disabled",
    }
}

choice! {
    pub enum CertificateKind { Pem = "pem", Pkcs12 = "pkcs12" }
}

record! {
    /// Fichier `folder.yml`.
    pub struct Folder {
        info: Info = "info",
        /// Voir [`OpenCollection::items`].
        items: Vec<Masked<Value>> = "items",
        request: RequestDefaults = "request",
        docs: Option<Description> = "docs",
    }
}

record! {
    /// Fichier `environments/<nom>.yml`.
    pub struct Environment {
        name: Option<Text> = "name",
        /// Environnements parents. Le format n'en prévoit qu'un, Bruno en accepte plusieurs.
        extends: TextList = "extends",
        color: Option<Text> = "color",
        description: Option<Description> = "description",
        variables: Vec<Variable> = "variables",
        external_secrets: Option<ExternalSecrets> = "externalSecrets",
        client_certificates: Vec<ClientCertificate> = "clientCertificates",
        dot_env_file_path: Option<Text> = "dotEnvFilePath",
    }
    finish = description_last
}

/// Dans un environnement, Bruno écrit `disabled` avant `description`, à l'inverse des requêtes.
fn description_last(_: &Environment, object: &mut Map<String, Value>) {
    let variables = object.get_mut("variables").and_then(Value::as_array_mut);
    for variable in variables.into_iter().flatten() {
        if let Some(variable) = variable.as_object_mut() {
            node::move_last(variable, &["description"]);
        }
    }
}

impl OpenCollection {
    pub fn from_value(value: &Value) -> Parsed<Self> {
        Reader::parse(value)
    }

    pub fn to_value(&self) -> Value {
        self.write()
    }
}

impl Folder {
    pub fn from_value(value: &Value) -> Parsed<Self> {
        Reader::parse(value)
    }

    pub fn to_value(&self) -> Value {
        Self {
            info: self.info.with_kind("folder"),
            ..self.clone()
        }
        .write()
    }
}

impl Environment {
    pub fn from_value(value: &Value) -> Parsed<Self> {
        Reader::parse(value)
    }

    pub fn to_value(&self) -> Value {
        self.write()
    }
}
