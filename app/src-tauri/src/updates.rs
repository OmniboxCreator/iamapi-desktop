use crate::{api::Failure, shell::Shell};
use std::sync::Arc;

// Même format X.Y.Z que scripts/version.py, y compris pour les préversions.
fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut result = [0; 3];
    for number in &mut result {
        let part = parts.next()?;
        *number = part.parse().ok()?;
        if number.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(result)
}

fn newer(published: &str, installed: &str) -> Result<Option<String>, Failure> {
    let invalid = || Failure::ui("ui.settings.update_failed");
    let available =
        version(published).ok_or_else(invalid)? > version(installed).ok_or_else(invalid)?;
    Ok(available.then(|| published.to_owned()))
}

impl Shell {
    pub async fn update_check(self: Arc<Self>) -> Result<Option<String>, Failure> {
        let latest = iamapi_core::net::published_version()
            .await
            .ok_or_else(|| Failure::ui("ui.settings.update_failed"))?;
        newer(&latest, env!("CARGO_PKG_VERSION"))
    }

    pub fn releases_open(&self) -> Result<(), Failure> {
        self.host
            .browse("https://github.com/OmniboxCreator/iamapi-desktop/releases");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_three_numbers_and_never_uses_remote_links() {
        assert_eq!(newer("0.10.0", "0.9.9").unwrap().as_deref(), Some("0.10.0"));
        for old in ["0.9.9", "0.10.0"] {
            assert_eq!(newer(old, "0.10.0").unwrap(), None);
        }
        for bad in [
            "",
            "1.2",
            "1.02.0",
            "1.2.3.4",
            "+1.2.3",
            "1.2.3/evil",
            "99999999999.0.0",
        ] {
            assert!(newer(bad, "0.1.0").is_err());
        }
    }
}
