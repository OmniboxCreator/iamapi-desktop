//! Fichiers joints.
//!
//! Une collection peut venir d'un inconnu : elle ne doit pas pouvoir envoyer `~/.ssh/id_rsa`. Seul un
//! fichier ordinaire du dossier de la collection, liens suivis, est accepté. Un fichier d'ailleurs demande
//! l'accord de l'utilisateur ([`Defaults::allowed_files`]), un fichier caché aussi : `.git/config` garde
//! souvent un jeton, `.env` des mots de passe. Le dossier de données d'IamApi, lui, n'est jamais envoyé.
//!
//! Les certificats client et les clés de signature suivent les mêmes règles, avec des accords à part : voir [`Purpose`].

use super::values::Values;
use super::{Defaults, FileRef};
use crate::error::{Code, Error, Result};
use crate::files::{self, PORTABLE, data_dir};
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

/// Au moins autant que Linux (40) et Windows (63) : au-delà, le système refuse de lui-même.
const MAX_LINKS: usize = 64;

/// Ce que la requête fait du fichier. Un accord ne vaut que pour l'un des deux.
#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Sending,
    Certificate,
}

impl Purpose {
    fn allowed(self, defaults: &Defaults) -> &[PathBuf] {
        match self {
            Self::Sending => &defaults.allowed_files,
            Self::Certificate => &defaults.allowed_certificates,
        }
    }

    fn outside(self) -> Code {
        match self {
            Self::Sending => Code::RequestFileOutside,
            Self::Certificate => Code::RequestCertificateOutside,
        }
    }
}

/// Fichier et son nom à annoncer. Les deux séparateurs, `/` et `\`, sont acceptés partout.
pub(super) fn open(
    template: &str,
    purpose: Purpose,
    defaults: &Defaults,
    values: &mut Values,
) -> Result<(FileRef, String)> {
    let field = values.render(template)?;
    let written = field.text.trim().replace('\\', "/");
    let shown = field.is_secret.then_some(template);
    let file = match locate(&written, shown, purpose, defaults) {
        // Rien à contrôler sans la vraie valeur : un chemin vide ne s'ouvre pas, même si
        // l'utilisateur envoie quand même.
        Err(_) if !field.is_complete => FileRef {
            path: PathBuf::new(),
            size: 0,
        },
        found => found?,
    };
    if field.is_secret {
        // `net` cite ce chemin-ci, que le secret n'écrit pas ainsi.
        values.hide_text(&files::shown(&file.path));
    }
    let name = Path::new(&written).file_name().unwrap_or_default();
    Ok((file, name.to_string_lossy().into_owned()))
}

/// `shown` : ce que l'erreur cite à la place du chemin, s'il vient d'un secret.
fn locate(
    written: &str,
    shown: Option<&str>,
    purpose: Purpose,
    defaults: &Defaults,
) -> Result<FileRef> {
    let allowed = purpose.allowed(defaults);
    let refused = |code, path: &str| {
        let path = shown.unwrap_or(path).to_owned();
        Error::new(code, [("path", path)])
    };
    let outside = |path: &Path| refused(purpose.outside(), &files::shown(path));
    let path = follow(written, &defaults.root, allowed).map_err(|blocked| match blocked {
        Blocked::Share(share) => outside(&share),
        Blocked::Links => refused(Code::RequestFileMissing, written),
    })?;
    let missing = |cause| refused(Code::RequestFileMissing, written).caused_by(cause);
    let path = fs::canonicalize(path).map_err(missing)?;
    if is_ours(&path) {
        return Err(refused(Code::RequestFileData, &files::shown(&path)));
    }
    let root = fs::canonicalize(&defaults.root).ok();
    let inside = root.and_then(|root| path.strip_prefix(root).ok());
    let is_shared = inside.is_some_and(|path| !is_hidden(path));
    // L'accord vaut pour ce chemin réel, sans le relire sur le disque : un lien mis depuis à sa place mènerait à un autre fichier.
    let mut allowed = allowed.iter();
    if !is_shared && !allowed.any(|file| files::plain(file) == files::plain(&path)) {
        return Err(outside(&path));
    }
    let metadata = fs::metadata(&path).map_err(missing)?;
    if !metadata.is_file() {
        return Err(refused(Code::RequestFileKind, written));
    }
    Ok(FileRef {
        path,
        size: metadata.len(),
    })
}

fn is_hidden(path: &Path) -> bool {
    let mut names = path.components().map(|part| part.as_os_str());
    names.any(|name| name.as_encoded_bytes().starts_with(b"."))
}

/// Dossier de données : celui de ce programme, ou celui d'une application portable, d'où qu'elle soit lancée.
fn is_ours(path: &Path) -> bool {
    let mut names = path.components().map(|part| part.as_os_str());
    let data = data_dir().and_then(|dir| fs::canonicalize(dir).ok());
    names.any(|name| name.eq_ignore_ascii_case(PORTABLE))
        || data.is_some_and(|data| path.starts_with(data))
}

enum Blocked {
    /// Partage réseau sans accord, que l'ouverture ferait joindre.
    Share(PathBuf),
    Links,
}

/// Le même fichier, sans aucun lien sous le dossier de la collection. C'est ce chemin qu'il faut ouvrir :
/// le système pourrait lire autrement celui qui est écrit, et ouvrir un fichier qui n'est pas contrôlé.
///
/// Sous Windows, ouvrir `//serveur/partage` envoie à ce serveur une preuve du mot de passe de la
/// session : ne pas y toucher sans accord. Les liens sont donc lus un à un, sans être suivis.
fn follow(
    written: &str,
    root: &Path,
    allowed: &[PathBuf],
) -> std::result::Result<PathBuf, Blocked> {
    let is_allowed = |target: &Path| {
        let mut files = allowed.iter();
        is_inside(target, root) || files.any(|file| share(file) == share(target))
    };
    let mut from = root.to_owned();
    let mut target = PathBuf::from(written);
    for links in 0..MAX_LINKS {
        if is_network(&target) && !is_allowed(&target) {
            return Err(Blocked::Share(target));
        }
        // `lien/..` est le dossier du lien, comme dans Bruno (`path.join`). Dans la cible d'un lien, Linux
        // suit d'abord `lien` ; Windows, jamais.
        if links == 0 || cfg!(windows) {
            target = without_detours(&target);
        }
        let mut parts = target.components();
        let mut link = loop {
            let Some(part) = parts.next() else {
                return Ok(from);
            };
            from.push(part);
            // Windows lit `racine/sous/..` comme `racine`, qui peut être un lien.
            if !matches!(part, Component::Normal(_)) {
                continue;
            }
            if let Ok(link) = fs::read_link(&from) {
                break link;
            }
            // Rien n'existe au-delà : l'ouverture dira pourquoi.
            if fs::symlink_metadata(&from).is_err() {
                return Ok(from);
            }
        };
        link.extend(parts);
        from.pop();
        target = link;
    }
    Err(Blocked::Links)
}

/// Retire chaque `dossier/..`, d'après l'écriture seule.
fn without_detours(path: &Path) -> PathBuf {
    let mut kept = PathBuf::new();
    for part in path.components() {
        let last = kept.components().next_back();
        if part == Component::ParentDir && matches!(last, Some(Component::Normal(_))) {
            kept.pop();
        } else {
            kept.push(part);
        }
    }
    kept
}

/// `//serveur/…`, avec les deux séparateurs, ou `/??/UNC/serveur/…`, que Windows lit de même s'il n'y a
/// pas de lecteur devant. `\\?\C:\…` commence comme eux, mais reste local.
fn is_network(path: &Path) -> bool {
    let is_local = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_))
    );
    let start = path.as_os_str().as_encoded_bytes().get(..2);
    let is_double = start.is_some_and(|start| start.iter().all(|byte| b"/\\".contains(byte)));
    (is_double || path.starts_with("/??")) && !is_local
}

/// Forme commune aux écritures d'un partage, pour comparer deux chemins sans les ouvrir. Windows ne distingue
/// pas les majuscules, et rend `\\?\UNC\serveur\…` pour `\\serveur\…`. Se tromper est sans danger : le fichier
/// réel est comparé ensuite.
fn share(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let short = path
        .strip_prefix("//?/unc/")
        .or(path.strip_prefix("/??/unc/"));
    short.map_or_else(|| path.clone(), |short| format!("//{short}"))
}

/// D'après l'écriture seule. Un chemin qui remonte par `..` n'est pas accepté ainsi.
fn is_inside(path: &Path, dir: &Path) -> bool {
    let is_direct = path.components().all(|part| part.as_os_str() != "..");
    is_direct && !dir.as_os_str().is_empty() && path.starts_with(dir)
}
