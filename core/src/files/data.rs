//! Dossier de données de l'utilisateur : coffre, réglages, brouillons. Le même pour l'application et la
//! commande.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Dossier voisin de l'exécutable. S'il existe, il remplace celui de l'utilisateur : c'est le mode portable.
pub(crate) const PORTABLE: &str = "iamapi-data";

/// Fichier du coffre, dans ce dossier.
pub const VAULT: &str = "coffre.bin";

/// `None` si le système ne dit pas où est le dossier de l'utilisateur. Rien n'est créé.
///
/// Sous Windows, `%LOCALAPPDATA%` et non `%APPDATA%` : le coffre ne s'ouvre que sur ce poste, il ne doit pas
/// suivre un profil itinérant.
pub fn data_dir() -> Option<PathBuf> {
    let executable = env::current_exe().ok();
    choose(executable.as_deref(), |name| env::var_os(name))
}

fn choose(
    executable: Option<&Path>,
    variable: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let portable = executable.and_then(|path| Some(path.parent()?.join(PORTABLE)));
    if let Some(portable) = portable.filter(|dir| dir.is_dir()) {
        return Some(portable);
    }
    // Un chemin relatif dépendrait du dossier courant : la norme XDG demande de l'ignorer.
    let folder = |name| {
        variable(name)
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
    };
    if cfg!(windows) {
        return Some(folder("LOCALAPPDATA")?.join("IamApi"));
    }
    let user = folder("XDG_DATA_HOME").or_else(|| Some(folder("HOME")?.join(".local/share")));
    Some(user?.join("iamapi"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_next_to_the_program_replaces_the_one_of_the_user() {
        let home = tempfile::tempdir().unwrap();
        let program = home.path().join("iamapi.exe");
        let variable = |_: &str| Some(OsString::from(home.path()));
        let own = |portable: bool| {
            let found = choose(Some(&program), variable).unwrap();
            assert_eq!(found == home.path().join(PORTABLE), portable, "{found:?}");
        };
        own(false);
        // Un fichier de ce nom n'est pas un dossier de données.
        std::fs::write(home.path().join(PORTABLE), "").unwrap();
        own(false);
        std::fs::remove_file(home.path().join(PORTABLE)).unwrap();
        std::fs::create_dir(home.path().join(PORTABLE)).unwrap();
        own(true);
    }

    #[test]
    fn the_folder_of_the_user_follows_the_system() {
        let root = if cfg!(windows) { "C:\\u" } else { "/u" };
        let with = |known: &[(&str, &str)]| {
            let known: Vec<_> = known
                .iter()
                .map(|(name, dir)| (*name, dir.to_string()))
                .collect();
            choose(None, |name| {
                let found = known.iter().find(|(known, _)| *known == name);
                found.map(|(_, dir)| OsString::from(dir))
            })
        };
        assert_eq!(with(&[]), None);
        if cfg!(windows) {
            let expected = Path::new(root).join("IamApi");
            assert_eq!(
                with(&[("LOCALAPPDATA", root), ("HOME", root)]),
                Some(expected)
            );
            return;
        }
        let default = Path::new(root).join(".local/share/iamapi");
        assert_eq!(with(&[("HOME", root)]), Some(default.clone()));
        assert_eq!(
            with(&[("HOME", root), ("XDG_DATA_HOME", "ici")]),
            Some(default)
        );
        let chosen = with(&[("HOME", root), ("XDG_DATA_HOME", "/d")]);
        assert_eq!(chosen, Some("/d/iamapi".into()));
    }
}
