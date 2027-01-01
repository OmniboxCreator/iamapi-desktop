//! Où va le corps de la réponse : la sortie standard, ou le fichier de `--output`.

use iamapi_core::error::{Code, Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Fichier ouvert avant l'envoi : perdre la réponse d'un POST pour une faute de frappe ou un fichier protégé serait
/// dommage. Son ancien contenu reste jusqu'à ce que la réponse arrive.
pub struct Output {
    file: File,
    /// Fichier créé pour cet envoi, liens suivis.
    created: Option<PathBuf>,
}

impl Output {
    pub fn open(path: &Path) -> Result<Self> {
        let is_new = fs::metadata(path).is_err();
        let mut options = OpenOptions::new();
        let opened = options.write(true).create(true).truncate(false).open(path);
        let refused = |error: io::Error| {
            let path = ("path", path.display().to_string());
            Error::new(Code::StoreWrite, [path]).caused_by(error)
        };
        let file = opened.map_err(refused)?;
        // D'un lien rompu, seule la cible est nouvelle.
        let created = is_new.then(|| fs::canonicalize(path).ok()).flatten();
        Ok(Self { file, created })
    }

    /// Un rapport, à la place de ce qu'il y avait.
    pub fn write(&self, text: &str, path: &Path) -> Result<()> {
        let mut file = &self.file;
        let mut write = || {
            empty(file)?;
            file.write_all(text.as_bytes())
        };
        write().map_err(|error| {
            let path = ("path", path.display().to_string());
            Error::new(Code::StoreWrite, [path]).caused_by(error)
        })
    }

    /// Rien n'y est arrivé : ne pas laisser un fichier vide, ou incomplet, qui passerait pour une réponse.
    pub fn abandon(self) {
        if let Some(created) = self.created {
            drop(self.file);
            let _ = fs::remove_file(created);
        }
    }
}

/// `/dev/null` ou un tube n'ont rien à vider. Ni `NUL`, dont Windows refuse même de dire ce qu'il est.
fn empty(file: &File) -> io::Result<()> {
    match file.metadata() {
        Ok(about) if about.is_file() => file.set_len(0),
        Ok(_) => Ok(()),
        Err(_) => file.set_len(0).or(Ok(())),
    }
}

/// Le corps, octet pour octet. Dans un autre fil : la sortie peut se bloquer, et Ctrl+C doit rester possible.
pub async fn deliver(body: &Path, output: Option<&Output>) -> Result<()> {
    let body = body.to_owned();
    let output = output.map(|output| output.file.try_clone()).transpose();
    let copy = move || -> io::Result<()> {
        let mut body = File::open(body)?;
        if let Some(mut output) = output? {
            empty(&output)?;
            io::copy(&mut body, &mut output)?;
            return Ok(());
        }
        let mut output = io::stdout().lock();
        io::copy(&mut body, &mut output)?;
        output.flush()
    };
    let copied = tokio::task::spawn_blocking(copy).await;
    let Err(error) = copied.unwrap_or_else(|error| Err(io::Error::other(error))) else {
        return Ok(());
    };
    let code = match error.kind() {
        // Le programme suivant a lu ce qu'il voulait : `iamapi run … | head`.
        ErrorKind::BrokenPipe => return Ok(()),
        // Refus de la bibliothèque standard, sur une console de Windows seulement.
        ErrorKind::InvalidData => Code::CliConsole,
        _ => Code::CliOutput,
    };
    Err(Error::new(code, []).caused_by(error))
}
