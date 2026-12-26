//! Variables et secrets externes.

use super::*;

/// Variable d'un environnement, d'une collection, d'un dossier ou d'une requête.
#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: Text,
    pub content: VariableContent,
    pub description: Option<Description>,
    pub disabled: bool,
}

/// Un secret n'a pas de place pour une valeur : elle ne peut donc pas être écrite dans un fichier.
#[derive(Clone, Debug, PartialEq)]
pub enum VariableContent {
    Value(Selectable<VariableValue>),
    /// Valeur dans le coffre ; le type éventuel est celui à lui donner.
    Secret(Option<ValueType>),
}

/// Valeur telle qu'écrite dans le fichier. Sans type, c'est un texte.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariableValue {
    pub kind: Option<ValueType>,
    pub data: Text,
}

choice! {
    pub enum ValueType {
        String = "string",
        Number = "number",
        Boolean = "boolean",
        Null = "null",
        Object = "object",
    }
}

impl Node for Variable {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let object = reader.object(value)?;
        // `secret` illisible : mieux vaut masquer une valeur banale que montrer un secret.
        let secret = reader
            .field::<Option<bool>>(object, "secret")
            .unwrap_or_else(|| object.get("secret").is_some_and(|secret| !secret.is_null()));
        let written = object.get("value").unwrap_or(&Value::Null);
        if secret && !written.is_null() && written.as_str() != Some("") {
            reader.issue_at(&["value"], Code::ModelSecretValue);
        }
        let content = if secret {
            VariableContent::Secret(reader.field(object, "type"))
        } else {
            VariableContent::Value(reader.field(object, "value"))
        };
        Some(Self {
            name: reader.field(object, "name"),
            content,
            description: reader.field(object, "description"),
            disabled: reader.field(object, "disabled"),
        })
    }

    fn write(&self) -> Value {
        let mut object = Map::new();
        match &self.content {
            VariableContent::Value(value) => {
                node::put(&mut object, "name", &self.name);
                node::put(&mut object, "value", value);
            }
            VariableContent::Secret(kind) => {
                node::put(&mut object, "secret", &true);
                node::put(&mut object, "name", &self.name);
                node::put(&mut object, "type", kind);
            }
        }
        node::put(&mut object, "description", &self.description);
        node::put(&mut object, "disabled", &self.disabled);
        Value::Object(object)
    }
}

impl Content for VariableValue {
    const KEY: &'static str = "value";
}

impl Node for VariableValue {
    fn read(value: &Value, reader: &mut Reader) -> Option<Self> {
        let Some(object) = value.as_object() else {
            return Text::read(value, reader).map(|data| Self { kind: None, data });
        };
        reader.tag(object)?;
        Some(Self {
            kind: reader.field(object, "type"),
            data: reader.field(object, "data"),
        })
    }

    fn write(&self) -> Value {
        match self.kind {
            None => self.data.write(),
            Some(kind) => {
                let mut object = Map::new();
                node::put(&mut object, "type", &kind);
                node::put(&mut object, "data", &self.data);
                Value::Object(object)
            }
        }
    }
}

record! {
    /// Secrets lus dans un coffre d'entreprise.
    pub struct ExternalSecrets {
        provider: Option<SecretProvider> = "type",
        variables: Vec<ExternalSecret> = "variables",
    }
}

choice! {
    pub enum SecretProvider {
        HashicorpVaultCloud = "hashicorp-vault-cloud",
        HashicorpVaultServer = "hashicorp-vault-server",
        AwsSecretsManager = "aws-secrets-manager",
        AzureKeyVault = "azure-key-vault",
        GcpSecretsManager = "gcp-secrets-manager",
        OnePassword = "one-password",
    }
}

record! {
    /// L'emplacement est porté par le champ propre au fournisseur.
    pub struct ExternalSecret {
        name: Text = "name",
        /// HashiCorp Vault.
        path: Option<Text> = "path",
        /// AWS.
        secret_name: Option<Text> = "secretName",
        /// Azure.
        vault_name: Option<Text> = "vaultName",
        /// Google Cloud.
        project_id: Option<Text> = "projectId",
        /// 1Password.
        secret_reference: Option<Text> = "secretReference",
        description: Option<Description> = "description",
        disabled: bool = "disabled",
    }
}
