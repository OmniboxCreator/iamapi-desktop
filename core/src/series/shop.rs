//! Une vraie collection, dans un dossier temporaire.

use crate::error::{Code, Result};
use crate::run::Source;
use crate::store::{Collection, RelPath};
use crate::vault::Secret;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use tempfile::TempDir;

pub struct Shop {
    /// Effacé avec elle. Seul un essai de liens le lit, et Windows n'en a pas.
    #[cfg_attr(windows, expect(dead_code))]
    pub dir: TempDir,
    pub collection: Collection,
    /// Brouillons de l'application : ils passent avant les fichiers.
    pub drafts: HashMap<&'static str, Value>,
}

impl Source for Shop {
    fn document(&self, path: &RelPath) -> Result<Option<Value>> {
        if let Some(draft) = self.drafts.get(path.as_str()) {
            return Ok(Some(draft.clone()));
        }
        match self.collection.read(path) {
            Ok(file) => Ok(Some(file.value)),
            Err(error) if error.code == Code::StoreMissing => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn secret(&self, _: &str, _: &str) -> Result<Option<Secret>> {
        Ok(None)
    }
}

impl Shop {
    pub fn new(files: &[(&str, String)]) -> Self {
        let dir = TempDir::new().unwrap();
        let collection = Collection::init(dir.path(), "Boutique").unwrap();
        for (path, text) in files {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        Self {
            dir,
            collection,
            drafts: HashMap::new(),
        }
    }
}
