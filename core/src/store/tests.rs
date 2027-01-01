//! Chaque test travaille dans son propre dossier temporaire.

use super::path::reach;
use super::*;
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

mod bruno;
mod bulk;
mod corpus;
mod create;
mod gesture;
mod gesture_links;
mod identity;
mod ignore;
mod kill;
mod linked_neighbours;
mod links;
mod names;
mod open;
mod order;
mod path;
mod rank;
mod rewatch;
mod save;
mod session;
mod session_of_gestures;
mod tree;
mod undo;
mod watch;
#[cfg(windows)]
mod windows;

const REQUEST: &str = "info:\n  name: Liste\n  type: http\n  seq: 1000\n\nhttp:\n  method: GET # lecture\n  url: http://127.0.0.1:9/a\n";

/// Dossier d'une collection.
struct Bench {
    dir: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self::with(&[("opencollection.yml", "info:\n  name: Essai\n")])
    }

    fn with(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::Builder::new().prefix("essai-").tempdir().unwrap();
        let bench = Self { dir };
        for (path, text) in files {
            bench.write(path, text);
        }
        bench
    }

    /// Une collection et sa requête `a.yml`.
    fn request() -> Self {
        let bench = Self::new();
        bench.write("a.yml", REQUEST);
        bench
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).unwrap()
    }

    fn open(&self) -> Collection {
        Collection::open(self.dir.path()).unwrap()
    }

    /// Comme [`Self::files`], sans entrer dans les dossiers, dont certains bouclent.
    fn files_here(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let entries = fs::read_dir(self.dir.path()).unwrap();
        let paths = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file());
        let mut files: Vec<_> = paths
            .map(|path| (path.clone(), fs::read(&path).unwrap()))
            .collect();
        files.sort();
        files
    }

    /// Chaque fichier, son contenu et sa date.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut files = Vec::new();
        let mut folders = vec![self.dir.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let date = fs::metadata(&path).unwrap().modified().unwrap();
                    files.push((path.clone(), fs::read(&path).unwrap(), date));
                }
            }
        }
        files.sort();
        files
    }
}

fn set_readonly(path: &Path, is_readonly: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(is_readonly);
    fs::set_permissions(path, permissions).unwrap();
}

/// Dossier de la collection, tel que les fonctions internes le demandent.
fn root(bench: &Bench) -> Root {
    reach(bench.dir.path(), Ok).unwrap()
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn code<T>(result: Result<T>) -> Code {
    match result {
        Ok(_) => panic!("une erreur était attendue"),
        Err(error) => error.code,
    }
}

fn written<T>(saved: Result<Saved<T>>) -> T {
    match saved {
        Ok(Saved::Written(now)) => now,
        Ok(Saved::Unchanged) => panic!("rien n'a été écrit"),
        Ok(Saved::Conflict { .. }) => panic!("conflit"),
        Err(error) => panic!("{error}"),
    }
}

/// Relance ce programme de test sur un seul test, qui joue alors le rôle `role` dans le dossier `dir`.
fn child(test: &str, role: &str, dir: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture", "--include-ignored"]);
    command
        .env("IAMAPI_TEST_ROLE", role)
        .env("IAMAPI_TEST_DIR", dir);
    command
}

/// Dossier confié à ce processus s'il a été lancé par [`child`] avec ce rôle.
fn child_dir(role: &str) -> Option<PathBuf> {
    let is_mine = std::env::var("IAMAPI_TEST_ROLE").is_ok_and(|given| given == role);
    is_mine.then(|| std::env::var_os("IAMAPI_TEST_DIR").unwrap().into())
}
