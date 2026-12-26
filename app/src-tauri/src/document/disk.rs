//! Contenu d'un fichier, tel qu'il a été lu.

use super::object;
use crate::api::Failure;
use crate::values::print;
use iamapi_core::store::Hash;
use iamapi_core::yaml;
use serde_json::Value;
use std::sync::Arc;

/// Contenu d'un fichier.
#[derive(Clone)]
pub struct Disk {
    pub(super) print: String,
    /// Celle que `store` lui donne. `None` : il ne vient pas de lui.
    pub(super) hash: Option<Hash>,
    /// `None` : il n'est pas en UTF-8.
    pub(super) text: Option<String>,
    pub(super) value: Result<Arc<Value>, Failure>,
}

impl Disk {
    pub fn of(text: String) -> Self {
        let value = yaml::parse(&text).map_err(Failure::from).and_then(object);
        Self {
            print: print(&text, value.as_ref().ok()),
            hash: None,
            value: value.map(Arc::new),
            text: Some(text),
        }
    }

    pub fn read(text: String, hash: Hash) -> Self {
        Self {
            hash: Some(hash),
            ..Self::of(text)
        }
    }

    /// Fichier que `store` n'a pas pu décoder.
    pub fn undecodable(failure: Failure) -> Self {
        Self {
            print: format!("{failure:?}"),
            hash: None,
            text: None,
            value: Err(failure),
        }
    }

    pub fn value(&self) -> Result<&Value, &Failure> {
        self.value.as_deref()
    }

    pub fn print(&self) -> &str {
        &self.print
    }
}
