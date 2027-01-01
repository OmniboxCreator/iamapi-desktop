//! La requête désignée par l'utilisateur, sa collection et le coffre. Rien ne s'y écrit, sauf un secret que des scripts changent avec
//! l'accord de la ligne de commande ([`Reopening::rewrite`]).

use crate::consent::hold;
use iamapi_core::error::{Code, Error, Result};
use iamapi_core::external::Account;
use iamapi_core::files::{VAULT, data_dir};
use iamapi_core::model::Request;
use iamapi_core::run::{Rewrite, Source};
use iamapi_core::store::{Collection, Kind, Node, RelPath, Tree, holds};
use iamapi_core::vault::{Attachment, Owner, STATION, Secret, SystemKeyring, Vault};
use iamapi_core::yaml;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const COLLECTION: &str = "opencollection.yml";
const ENVIRONMENTS: &str = "environments";

pub struct Files {
    /// `None` : fichier isolé.
    pub collection: Option<Collection>,
    /// Dossier réel de la collection, vide pour un fichier isolé.
    pub root: PathBuf,
    /// Son fichier principal, tel que l'utilisateur le désigne.
    pub manifest: PathBuf,
    /// Fichier isolé, tel que l'utilisateur le désigne.
    alone: Option<PathBuf>,
    /// `None` : fichier isolé, ou la collection elle-même.
    pub path: Option<RelPath>,
    pub request: Value,
    pub environment: Option<RelPath>,
    /// Par un script ou une série : le terminal n'est plus à nous pour demander une phrase de passe.
    pub is_called: bool,
    strongbox: Arc<Mutex<Strongbox>>,
    /// Accès de cette collection. `None` : rien à y lire.
    access: OnceLock<Option<Opened>>,
}

/// Le coffre de ce poste, commun à toutes les requêtes d'une commande : refaire sa clé demande une fraction de seconde.
#[derive(Default)]
struct Strongbox {
    passphrase: Option<Secret>,
    /// Ouvert au premier secret : une requête qui n'en déclare aucun n'y touche pas. Il relit son fichier à chaque accès.
    vault: Option<Arc<Vault>>,
}

/// De quoi rouvrir la même collection pour les requêtes d'une série et pour celles que des scripts appellent, sans redemander la phrase
/// de passe.
pub struct Reopening {
    /// `None` : fichier isolé.
    root: Option<PathBuf>,
    alone: Option<PathBuf>,
    environment: Option<RelPath>,
    strongbox: Arc<Mutex<Strongbox>>,
}

impl Reopening {
    /// Une requête de la série.
    pub fn item(&self, path: &RelPath) -> Result<Files> {
        let Some(alone) = &self.alone else {
            return self.open(path);
        };
        let mut files = Files::alone(alone, ("path", path.to_string()))?;
        files.is_called = true;
        Ok(files)
    }

    pub fn open(&self, file: &RelPath) -> Result<Files> {
        let shown = ("path", file.to_string());
        let Some(root) = &self.root else {
            return Err(Error::new(Code::StoreMissing, [shown]));
        };
        let mut files = Files::in_collection(&root.join(file.as_str()), root, shown)?;
        files.environment.clone_from(&self.environment);
        files.strongbox = Arc::clone(&self.strongbox);
        files.is_called = true;
        Ok(files)
    }

    /// Une collection sans identité, ou qui en a changé, passe d'abord par l'application : y ranger un secret ici lui ferait oublier de
    /// proposer les anciens.
    pub fn rewrite(&self, secret: Rewrite, trusted: &[String]) -> Result<()> {
        let unidentified = || Error::new(Code::CliUnidentified, []);
        let (Some(root), Some(folder)) = (&self.root, data_dir()) else {
            return Err(unidentified());
        };
        let id = Collection::open(root)?.id()?.ok_or_else(unidentified)?;
        let shown = ("path", root.display().to_string());
        let root = fs::canonicalize(root).map_err(|error| unreadable(error, shown))?;
        let passphrase = hold(&self.strongbox).passphrase.clone();
        let mut vault = open_vault(&folder, passphrase.as_ref())?;
        let (owner, is_renewed) = owner_of(vault.peek(id, &root, |known| holds(known, id))?)?;
        if is_renewed {
            return Err(Error::new(Code::CliRenewed, []));
        }
        let Rewrite { scope, name, value } = secret;
        match value {
            Some(value) => vault.rewrite(&owner, (scope, name), value, trusted),
            None => vault.delete(&owner, &scope, &name),
        }
    }
}

fn open_vault(folder: &Path, passphrase: Option<&Secret>) -> Result<Vault> {
    let file = folder.join(VAULT);
    match passphrase {
        Some(passphrase) => Vault::open_with_passphrase(&file, passphrase.clone()),
        None => Vault::open(&file, Box::new(SystemKeyring::default())),
    }
}

/// Et si ce dossier a des secrets sous une autre identité.
fn owner_of(attachment: Attachment) -> Result<(Owner, bool)> {
    match attachment {
        Attachment::Known(owner) | Attachment::New(owner) | Attachment::Moved { owner, .. } => {
            Ok((owner, false))
        }
        Attachment::Renewed { owner, .. } => Ok((owner, true)),
        Attachment::Copy(_) => Err(Error::new(Code::SecretsCopy, [])),
    }
}

struct Opened {
    vault: Arc<Vault>,
    owner: Owner,
    /// Ce dossier a des secrets sous une autre identité.
    is_renewed: bool,
}

impl Files {
    pub fn open(file: &Path, environment: Option<&str>) -> Result<Self> {
        let shown = || ("path", file.display().to_string());
        let named = named(file).map_err(|error| unreadable(error, shown()))?;
        let mut files = match collection_of(&named) {
            Some(root) => Self::in_collection(&named, root, shown())?,
            None => Self::alone(&named, shown())?,
        };
        let request = Request::from_value(&files.request).value;
        if matches!(request.kind(), "" | "folder") {
            return Err(Error::new(Code::RunFile, [shown()]));
        }
        if let Some(name) = environment {
            files.choose(&files.tree()?, name)?;
        }
        Ok(files)
    }

    /// Ce que joue une série : sa collection, et la place de chaque chemin dans celle-ci. Vide : la collection entière. Hors de toute
    /// collection, une seule requête.
    pub fn open_series(files: &[PathBuf]) -> Result<(Self, Vec<RelPath>)> {
        let mut found: Option<(&PathBuf, Self)> = None;
        let mut paths = Vec::new();
        for file in files {
            let shown = ("path", file.display().to_string());
            let named = named(file).map_err(|error| unreadable(error, shown.clone()))?;
            let is_root = fs::symlink_metadata(named.join(COLLECTION)).is_ok();
            let root = if is_root {
                Some(&*named)
            } else {
                collection_of(&named)
            };
            let Some(root) = root else {
                if files.len() > 1 || named.is_dir() {
                    return Err(Error::new(Code::CliNoCollection, [shown]));
                }
                let alone = Self::open(file, None)?;
                let path = alone
                    .name()
                    .ok_or_else(|| Error::new(Code::RunFile, [shown]))?;
                return Ok((alone, vec![path]));
            };
            let (collection, place) = opened(root, &shown)?;
            paths.push(relative(&on_disk(names_in(&named, root), root))?);
            let (first, known) = found.get_or_insert_with(|| {
                let files = Self {
                    collection: Some(collection),
                    root: place.clone(),
                    manifest: root.join(COLLECTION),
                    ..Self::empty()
                };
                (file, files)
            });
            if known.root != place {
                let other = ("other", first.display().to_string());
                return Err(Error::new(Code::CliCollections, [shown, other]));
            }
        }
        let (_, files) = found.ok_or_else(|| Error::new(Code::CliNoFile, []))?;
        Ok((files, paths))
    }

    fn in_collection(file: &Path, root: &Path, shown: (&'static str, String)) -> Result<Self> {
        let (collection, place) = opened(root, &shown)?;
        let names = names_in(file, root);
        // D'abord : `store` refuse un lien qui sort de la collection, et la suite le suivrait.
        let request = relative(&names).and_then(|path| collection.read(&path));
        let request = request.map_err(|mut error| {
            // Le chemin que l'utilisateur a écrit, pas celui de la collection.
            if let Some(path) = error.params.get_mut("path") {
                path.clone_from(&shown.1);
            }
            error
        })?;
        Ok(Self {
            collection: Some(collection),
            root: place,
            manifest: root.join(COLLECTION),
            path: Some(relative(&on_disk(names, root))?),
            request: request.value,
            ..Self::empty()
        })
    }

    fn empty() -> Self {
        Self {
            collection: None,
            root: PathBuf::new(),
            manifest: PathBuf::new(),
            alone: None,
            path: None,
            request: Value::Null,
            environment: None,
            is_called: false,
            strongbox: Arc::default(),
            access: OnceLock::new(),
        }
    }

    /// Fichier hors de toute collection. S'il est un lien vers une requête d'une collection, elle partirait sans rien
    /// de ce dont elle hérite, ou avec des secrets auxquels celui qui a posé le lien n'a pas droit.
    fn alone(file: &Path, shown: (&'static str, String)) -> Result<Self> {
        let failed = |error| unreadable(error, shown.clone());
        let real = fs::canonicalize(file).map_err(failed)?;
        if collection_of(&real).is_some() {
            let target = ("target", real.display().to_string());
            return Err(Error::new(Code::CliLink, [shown, target]));
        }
        if !real.is_file() {
            return Err(Error::new(Code::StoreKind, [shown]));
        }
        Ok(Self {
            alone: Some(file.to_owned()),
            request: read(&real).map_err(failed)??,
            ..Self::empty()
        })
    }

    /// Nom d'un fichier isolé, pour la pile de ses scripts et sa ligne dans une série.
    pub fn name(&self) -> Option<RelPath> {
        let name = self.alone.as_ref()?.file_name()?;
        RelPath::new(&name.to_string_lossy()).ok()
    }

    /// L'arbre de la collection. Un fichier isolé y est seul.
    pub fn tree(&self) -> Result<Tree> {
        if let Some(collection) = &self.collection {
            return collection.tree();
        }
        let path = self.name().unwrap_or_default();
        let kind = Kind::Request {
            protocol: String::new(),
            method: String::new(),
            address: String::new(),
        };
        let name = path.as_str().to_owned();
        let only = Node {
            path,
            name: String::new(),
            kind,
            seq: None,
            error: None,
        };
        Ok(Tree {
            name,
            error: None,
            items: vec![only],
            environments: Vec::new(),
        })
    }

    /// Prend l'environnement de ce nom. Cherché dans l'arbre et non sur le disque : sous Windows, `recette` ouvrirait
    /// `Recette.yml` sans retrouver ses secrets.
    pub fn choose(&mut self, tree: &Tree, name: &str) -> Result<()> {
        let mut environments = tree.environments.iter();
        let found = environments.find(|environment| environment.name == name);
        let absent = || Error::new(Code::RunEnvironment, [("name", name.to_owned())]);
        self.environment = Some(found.ok_or_else(absent)?.path.clone());
        Ok(())
    }

    pub fn reopening(&self) -> Reopening {
        let root = self.collection.as_ref().and(self.manifest.parent());
        Reopening {
            root: root.map(Path::to_owned),
            alone: self.alone.clone(),
            environment: self.environment.clone(),
            strongbox: Arc::clone(&self.strongbox),
        }
    }

    /// Le coffre attend-il une phrase de passe ? `is_station` : même si cette collection n'y a rien.
    pub fn is_locked(&self, is_station: bool) -> bool {
        let opened = match data_dir().filter(|_| is_station) {
            Some(folder) => self.vault(&folder).map(drop),
            None => self.access().map(drop),
        };
        opened.is_err_and(|error| error.code == Code::SecretsPassphraseRequired)
    }

    /// Réponse à `secrets.passphrase_required`.
    pub fn unlock(&mut self, passphrase: Secret) {
        *hold(&self.strongbox) = Strongbox {
            passphrase: Some(passphrase),
            vault: None,
        };
        self.access = OnceLock::new();
    }

    /// Le coffre s'est ouvert : plus rien ne demandera sa phrase de passe.
    pub fn is_open(&self) -> bool {
        hold(&self.strongbox).vault.is_some()
    }

    /// Un secret qui manque est peut-être rangé sous l'ancienne identité de ce dossier. Il n'est pas repris d'office :
    /// une autre collection a pu prendre la place de la première.
    pub fn is_renewed(&self) -> bool {
        let opened = self.access.get().and_then(Option::as_ref);
        opened.is_some_and(|opened| opened.is_renewed)
    }

    /// Serveurs où l'application a déjà envoyé chaque secret, avec l'accord de l'utilisateur. La commande n'en ajoute aucun.
    pub fn servers(&self) -> Result<HashMap<(String, String), Vec<String>>> {
        match self.access.get() {
            Some(Some(Opened { vault, owner, .. })) => {
                Ok(vault.servers(owner)?.into_iter().collect())
            }
            // Aucun secret n'y a été lu.
            _ => Ok(HashMap::new()),
        }
    }

    /// Ni le fichier, ni la clé ne sont créés, et un déplacement n'est pas retenu : c'est à l'application.
    fn access(&self) -> Result<Option<Opened>> {
        let id = self.collection.as_ref().map(Collection::id).transpose()?;
        let (Some(id), Some(folder)) = (id.flatten(), data_dir()) else {
            return Ok(None);
        };
        let vault = self.vault(&folder)?;
        let attachment = vault.peek(id, &self.root, |known| holds(known, id))?;
        let (owner, is_renewed) = owner_of(attachment)?;
        Ok(Some(Opened {
            vault,
            owner,
            is_renewed,
        }))
    }

    fn vault(&self, folder: &Path) -> Result<Arc<Vault>> {
        let mut strongbox = hold(&self.strongbox);
        if let Some(vault) = &strongbox.vault {
            return Ok(Arc::clone(vault));
        }
        let vault = Arc::new(open_vault(folder, strongbox.passphrase.as_ref())?);
        strongbox.vault = Some(Arc::clone(&vault));
        Ok(vault)
    }

    /// Ce que le coffre de ce poste garde pour se connecter à ce coffre externe. Il n'est à aucune collection.
    pub fn credential(&self, folder: &Path, account: &Account) -> Result<Option<Secret>> {
        let Some(name) = account.credential() else {
            return Ok(None);
        };
        let vault = self.vault(folder)?;
        match vault.peek(STATION, folder, |_| Err(io::ErrorKind::NotFound.into()))? {
            Attachment::Known(owner)
            | Attachment::New(owner)
            | Attachment::Renewed { owner, .. }
            | Attachment::Moved { owner, .. } => vault.get(&owner, &account.scope(), name),
            // Dossier de données déplacé : l'application le reconnaîtra à sa prochaine ouverture.
            Attachment::Copy(_) => Ok(None),
        }
    }
}

impl Source for Files {
    fn document(&self, path: &RelPath) -> Result<Option<Value>> {
        let Some(collection) = &self.collection else {
            let is_own = self.name().is_some_and(|own| own == *path);
            return Ok(is_own.then(|| self.request.clone()));
        };
        // Windows ouvrirait `Recette.yml` pour `extends: recette`, sans en retrouver les secrets.
        if path.parent().as_str() == ENVIRONMENTS
            && written(&self.root.join(path.as_str())).is_some_and(|name| name != path.name())
        {
            return Ok(None);
        }
        match collection.read(path) {
            Ok(snapshot) => Ok(Some(snapshot.value)),
            Err(error) if error.code == Code::StoreMissing => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn secret(&self, scope: &str, name: &str) -> Result<Option<Secret>> {
        let opened = match self.access.get() {
            Some(opened) => opened,
            None => {
                let opened = self.access()?;
                self.access.get_or_init(|| opened)
            }
        };
        match opened {
            Some(Opened { vault, owner, .. }) => vault.get(owner, scope, name),
            None => Ok(None),
        }
    }
}

fn unreadable(error: io::Error, path: (&'static str, String)) -> Error {
    let code = match error.kind() {
        io::ErrorKind::NotFound => Code::StoreMissing,
        _ => Code::StoreRead,
    };
    Error::new(code, [path]).caused_by(error)
}

/// Une collection, et son dossier réel.
fn opened(root: &Path, shown: &(&'static str, String)) -> Result<(Collection, PathBuf)> {
    let collection = Collection::open(root)?;
    let real = |dir: &Path| fs::canonicalize(dir).map_err(|error| unreadable(error, shown.clone()));
    let place = real(root)?;
    // Une collection dans une autre est permise, pas un lien de l'une à l'autre : `store` ne le suivrait pas.
    if let Some(outer) = collection_of(root)
        && !place.starts_with(real(outer)?)
    {
        return Err(Error::new(Code::StoreOutside, [shown.clone()]));
    }
    Ok((collection, place))
}

/// Noms de ce chemin depuis la racine de la collection.
fn names_in(file: &Path, root: &Path) -> Vec<String> {
    let names = file.strip_prefix(root).unwrap_or(file).components();
    let names = names.map(|name| name.as_os_str().to_string_lossy().into_owned());
    names.collect()
}

fn relative(names: &[String]) -> Result<RelPath> {
    let mut names = names.iter();
    names.try_fold(RelPath::default(), |path, name| path.join(name))
}

/// Les mêmes, tels que le disque les écrit.
fn on_disk(names: Vec<String>, root: &Path) -> Vec<String> {
    let mut element = root.to_owned();
    let names = names.into_iter().map(|name| {
        element.push(&name);
        written(&element).unwrap_or(name)
    });
    names.collect()
}

/// Contenu d'un fichier hors de toute collection. L'analyseur refuse un texte trop long : inutile de le lire en
/// entier.
fn read(file: &Path) -> io::Result<Result<Value>> {
    let mut text = String::new();
    let limit = yaml::MAX_BYTES as u64 + 1;
    File::open(file)?.take(limit).read_to_string(&mut text)?;
    Ok(yaml::parse(&text))
}

/// Chemin absolu, sans `..`. Les liens restent : un dossier lié hérite de ceux sous lesquels l'arbre le montre.
fn named(file: &Path) -> io::Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in std::path::absolute(file)?.components() {
        if part == Component::ParentDir {
            // Après un lien, le système part du dossier où il mène. Windows, lui, a déjà retiré les `..`.
            path = fs::canonicalize(path)?;
            path.pop();
        } else {
            path.push(part);
        }
    }
    Ok(path)
}

/// Dossier de la collection la plus proche. Son fichier peut être un lien : `Collection::open` le contrôle.
///
/// Hors de toute collection, un lien vers la racine de l'une d'elles est suivi, avec ses secrets : bien des gens rangent ainsi leurs
/// projets sur un autre disque. Un secret n'en part que vers un serveur accepté pour lui.
fn collection_of(file: &Path) -> Option<&Path> {
    let is_root = |dir: &&Path| fs::symlink_metadata(dir.join(COLLECTION)).is_ok();
    file.ancestors().skip(1).find(is_root)
}

/// Nom que le disque donne à cet élément. Windows en accepte d'autres, d'une autre casse ou abrégés, sous lesquels le
/// coffre ne connaît aucun secret.
fn written(place: &Path) -> Option<String> {
    let name = place.file_name()?;
    if fs::read_link(place).is_err() {
        let real = fs::canonicalize(place).ok()?;
        return Some(real.file_name()?.to_string_lossy().into_owned());
    }
    // Un lien garde son nom : c'est lui que l'arbre montre.
    let letters = |name: &OsStr| name.to_string_lossy().to_lowercase();
    let entries = fs::read_dir(place.parent()?).ok()?.flatten();
    let same = entries.map(|entry| entry.file_name());
    let same: Vec<_> = same
        .filter(|found| letters(found) == letters(name))
        .collect();
    let found = same.iter().find(|found| *found == name).or(same.first())?;
    Some(found.to_string_lossy().into_owned())
}
