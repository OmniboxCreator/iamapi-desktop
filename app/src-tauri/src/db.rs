//! `iamapi.sqlite` : session, collections connues, documents et brouillons (docs/06, section 6).
//!
//! WAL et `synchronous=FULL` : une écriture rendue survit à `kill -9` et à une coupure de courant.
//!
//! **Une ligne illisible n'emporte pas les autres** : la base entière est copiée à côté, et cette ligne seule disparaît. Une
//! collection ne perd que ses choix : sans elle, plus rien ne montrerait ses brouillons.
//!
//! **Tout ou rien** : les lignes données ensemble s'écrivent dans une seule transaction, avec celles qui ont été refusées avant. La
//! base montre ainsi toujours un moment par lequel l'application est passée, où que tombe l'arrêt.
//!
//! **Une écriture refusée est retenue** : [`Db::catch_up`] la refait, effacements compris.
//!
//! **Aucune valeur en clair d'un champ sensible n'y entre** : l'appelant donne un contenu déjà masqué.

use crate::api::{CollectionId, Content, DocId, DocKind, Failure};
use crate::gestures::Begun;
use crate::shell::hold;
use iamapi_core::run::{SCRIPTS, TOKEN};
use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params_from_iter};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

const FILE: &str = "iamapi.sqlite";

/// À augmenter avec le schéma, en convertissant l'ancien.
const VERSION: i32 = 2;

const SCHEMA: &str = "
    CREATE TABLE note (name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
    CREATE TABLE collection (
        root TEXT PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        rank INTEGER,
        choices TEXT NOT NULL
    ) STRICT;
    CREATE TABLE document (
        id TEXT PRIMARY KEY,
        root TEXT,
        path TEXT,
        kind TEXT NOT NULL,
        name TEXT NOT NULL,
        as_text INTEGER NOT NULL,
        revision INTEGER NOT NULL,
        draft TEXT,
        unchecked TEXT NOT NULL
    ) STRICT;
    PRAGMA user_version = 2;
";

/// Le premier schéma ne disait pas pour quel serveur un certificat n'était pas contrôlé : il l'est de nouveau.
const FROM_1: &str = "
    ALTER TABLE document DROP COLUMN verify_tls;
    ALTER TABLE document ADD COLUMN unchecked TEXT NOT NULL DEFAULT '[]';
    PRAGMA user_version = 2;
";

pub struct Db {
    connection: Mutex<Connection>,
    file: PathBuf,
    /// Écritures refusées, la dernière de chaque ligne.
    owed: Mutex<BTreeMap<Line, Change>>,
}

/// Hôte et port.
pub type Server = (String, u16);

/// Table, puis clé.
type Line = (&'static str, String);

/// Une ligne à écrire, ou à effacer. Ses valeurs sont prêtes : une fois retenue, elle ne peut plus être refusée que par SQLite,
/// et n'empêche donc pas les autres de passer.
pub struct Change {
    line: Line,
    query: &'static str,
    values: Vec<Value>,
}

/// Collection déjà ouverte sur ce poste. La clé est son dossier : deux clones du même dépôt ont le même UUID et ne
/// partagent pas leurs brouillons.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionRow {
    pub root: PathBuf,
    pub id: CollectionId,
    /// Moment de son ouverture, en millisecondes : range l'arbre. `None` : fermée, ses choix restent.
    pub rank: Option<i64>,
    pub choices: Choices,
}

/// Choix de l'utilisateur pour une collection, sur ce poste.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// UUID lu la dernière fois : reconnaît un dossier déplacé.
    pub uuid: Option<uuid::Uuid>,
    /// Numéro du dossier sur son disque, le même s'il est renommé (`data::identity`).
    pub folder: Option<String>,
    /// Son chemin réel, liens et lecteurs réseau suivis : celui sous lequel sont les fichiers permis.
    pub real: Option<PathBuf>,
    /// `None` : jamais choisi. Vide : aucun, et c'est voulu.
    pub environment: Option<String>,
    pub protected: Vec<String>,
    pub allowed_files: Vec<PathBuf>,
    /// Certificats client et clés de signature d'ailleurs : jamais joints à un corps.
    pub allowed_certificates: Vec<PathBuf>,
    /// `hôte:port` des proxys écrits par la collection et acceptés.
    pub allowed_proxies: Vec<String>,
    /// `schéma://hôte` auxquels la session ouverte sur ce poste peut s'authentifier.
    pub allowed_sessions: Vec<String>,
    /// Serveurs où peut aller le jeton OAuth 2.0.
    pub allowed_token_servers: Vec<String>,
    /// Serveurs où les scripts de la collection peuvent parler : ils lisent ses secrets, et les envoient où ils veulent parmi ceux-là.
    pub allowed_script_servers: Vec<String>,
    /// Profils AWS de ce poste, et `schéma://hôte:port` pour lequel chacun peut signer.
    pub allowed_profiles: Vec<(String, String)>,
    /// Requête, et serveur dont elle ne contrôle pas le certificat : un environnement, ou un `git pull`, peut la mener ailleurs.
    pub unchecked: Vec<(String, Server)>,
    /// Un geste écrit dans la collection : coupé là, il y laisserait des fichiers temporaires.
    pub in_gesture: bool,
    /// Ce qu'il change de place.
    pub begun: Option<Begun>,
    /// Ce qu'il jette ensemble, avec sa nature.
    pub thrown: Vec<(DocKind, String)>,
    /// Ce que le coffre garde à la place de ces éléments n'est pas à eux.
    pub spares_secrets: bool,
    /// Identité de ce dossier, puis celle d'avant, dont les secrets attendent une réponse.
    pub renewed: Option<(uuid::Uuid, uuid::Uuid)>,
    /// Identités sous lesquelles l'utilisateur a refusé de reprendre ces secrets.
    pub kept_apart: Vec<uuid::Uuid>,
}

impl Choices {
    /// Serveurs acceptés pour ce qui n'a pas de nom au coffre, par portée de [`iamapi_core::run::Delivery`].
    pub fn unnamed_servers(&self) -> HashMap<&'static str, Vec<String>> {
        HashMap::from([
            (SCRIPTS, self.allowed_script_servers.clone()),
            (TOKEN, self.allowed_token_servers.clone()),
        ])
    }

    /// Ce qui est à la personne, et que le premier dossier venu obtiendrait avec l'identifiant écrit dans le dépôt : un dossier reconnu à
    /// lui seul redemande tout.
    pub fn forget_personal(&mut self) {
        self.allowed_sessions.clear();
        self.allowed_script_servers.clear();
        self.allowed_token_servers.clear();
        self.allowed_files.clear();
        self.allowed_proxies.clear();
        self.unchecked.clear();
        self.allowed_profiles.clear();
        self.allowed_certificates.clear();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DocumentRow {
    pub id: DocId,
    /// `None` : hors de toute collection.
    pub root: Option<PathBuf>,
    /// `None` : jamais enregistré.
    pub path: Option<String>,
    pub kind: DocKind,
    pub name: String,
    pub as_text: bool,
    /// Serveurs dont le certificat n'est pas contrôlé.
    pub unchecked: Vec<Server>,
    pub revision: u32,
    pub draft: Option<SavedDraft>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDraft {
    /// Empreinte du fichier de départ. `None` : il n'y en avait pas.
    pub base: Option<String>,
    pub content: Content,
    /// Empreinte de chaque valeur masquée qui vient du fichier, par pointeur : dit s'il porte encore la même.
    pub marks: BTreeMap<String, String>,
    /// Contenu d'un fichier disparu que personne n'a modifié.
    #[serde(default)]
    pub is_untouched: bool,
    /// Nom que le coffre connaît à chaque variable secrète, dans l'ordre du contenu. Vide : le même que dans ce contenu.
    #[serde(default)]
    pub known_as: Vec<Option<String>>,
}

pub enum Unusable {
    /// Écrit par une version plus récente : ne rien y toucher.
    Newer,
    /// Le contenu est en cause : le mettre de côté peut aider.
    Damaged,
    /// Disque plein, droits, panne : mettre le fichier de côté n'y changerait rien.
    Denied,
}

impl From<rusqlite::Error> for Unusable {
    fn from(error: rusqlite::Error) -> Self {
        use ErrorCode::{DatabaseCorrupt, NotADatabase, Unknown};
        match error.sqlite_error_code() {
            // `Unknown` : table ou colonne absente. Sans code : valeur d'un autre type.
            None | Some(DatabaseCorrupt | NotADatabase | Unknown) => Self::Damaged,
            Some(_) => Self::Denied,
        }
    }
}

impl From<io::Error> for Unusable {
    fn from(_: io::Error) -> Self {
        Self::Denied
    }
}

/// Ce qui était gardé à la fermeture précédente.
pub struct Saved {
    pub collections: Vec<CollectionRow>,
    pub documents: Vec<DocumentRow>,
    /// Ce qui n'a pas pu être relu, et reste dans un fichier voisin : tout, ou quelques lignes.
    pub failure: Option<Failure>,
}

impl Db {
    /// Un fichier illisible est mis de côté sous un nom voisin, et l'application repart de zéro.
    pub fn open(dir: &Path) -> Result<(Self, Saved), Unusable> {
        let file = dir.join(FILE);
        match Self::read(&file) {
            Err(Unusable::Damaged) => {
                set_aside(&file)?;
                let (db, saved) = Self::read(&file)?;
                let failure = Some(Failure::ui("ui.storage"));
                Ok((db, Saved { failure, ..saved }))
            }
            read => read,
        }
    }

    fn read(file: &Path) -> Result<(Self, Saved), Unusable> {
        // Avant SQLite, qui le créerait lisible par tous. Ses deux voisins (`-wal`, `-shm`) prennent les mêmes droits.
        drop(crate::data::open_private(file)?);
        let connection = Connection::open(file)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        // Avec `scrub` : un brouillon effacé ne reste lisible ni dans une page libre, ni dans le journal.
        connection.pragma_update(None, "secure_delete", "ON")?;
        let version: i32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            VERSION => {}
            0 => connection.execute_batch(&format!("BEGIN; {SCHEMA} COMMIT;"))?,
            1 => connection.execute_batch(&format!("BEGIN; {FROM_1} COMMIT;"))?,
            _ => return Err(Unusable::Newer),
        }
        let (collections, lost) = all(&connection, "collection", "rank", collection)?;
        let (documents, others) = all(&connection, "document", "rowid", document)?;
        let damaged = [
            ("UPDATE collection SET choices = '{}'", lost),
            ("DELETE FROM document", others),
        ];
        let is_partial = damaged.iter().any(|(_, rows)| !rows.is_empty());
        let failure = is_partial.then(|| Failure::ui("ui.storage_partial"));
        // Copie impossible, faute de place : ces lignes restent où elles sont, et seront signalées de nouveau.
        if is_partial && copy_aside(&connection, file).is_ok() {
            for (repair, rows) in damaged {
                let query = format!("{repair} WHERE rowid = ?1");
                for row in rows {
                    connection.execute(&query, [row])?;
                }
            }
        }
        let saved = Saved {
            collections,
            documents,
            failure,
        };
        let db = Self {
            connection: Mutex::new(connection),
            file: file.to_owned(),
            owed: Mutex::default(),
        };
        Ok((db, saved))
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        hold(&self.connection)
    }

    /// Garde ces lignes, toutes ou aucune. La plus récente l'emporte : une ancienne, refusée, ne la défera pas.
    pub fn keep(
        &self,
        changes: impl IntoIterator<Item = rusqlite::Result<Change>>,
    ) -> rusqlite::Result<()> {
        let changes = changes.into_iter().collect::<rusqlite::Result<Vec<_>>>()?;
        let mut owed = hold(&self.owed);
        owed.extend(
            changes
                .into_iter()
                .map(|change| (change.line.clone(), change)),
        );
        if owed.is_empty() {
            return Ok(());
        }
        let is_erased = self.write(owed.values())?;
        owed.clear();
        if is_erased {
            self.scrub();
        }
        Ok(())
    }

    /// Refait ce qui a été refusé. Faux : c'est encore refusé.
    pub fn catch_up(&self) -> bool {
        self.keep([]).is_ok()
    }

    /// Rend vrai si un brouillon a été effacé.
    fn write<'a>(&self, changes: impl Iterator<Item = &'a Change>) -> rusqlite::Result<bool> {
        let mut connection = self.lock();
        let whole = connection.transaction()?;
        let mut is_erased = false;
        for change in changes {
            is_erased |= change.write(&whole)?;
        }
        whole.commit()?;
        // Sous Linux, un fichier effacé reste ouvert : y écrire réussirait, sans rien garder.
        match self.file.exists() {
            true => Ok(is_erased),
            false => Err(rusqlite::Error::InvalidPath(self.file.clone())),
        }
    }

    /// Retire du journal de SQLite ce qui a été effacé : il ne se vide sinon qu'une fois plein.
    pub fn scrub(&self) {
        // Refusé, il le sera au prochain effacement ou à la fermeture.
        let _ = self
            .lock()
            .pragma(None, "wal_checkpoint", "TRUNCATE", |_| Ok(()));
    }

    /// `None` : absente ou illisible.
    pub fn note<T: DeserializeOwned>(&self, name: &str) -> rusqlite::Result<Option<T>> {
        let query = "SELECT value FROM note WHERE name = ?1";
        let text: Option<String> = {
            let connection = self.lock();
            let found = connection.query_row(query, [name], |row| row.get(0));
            found.optional()?
        };
        text.map(|text| serde_json::from_str(&text).map_err(unreadable))
            .transpose()
    }

    pub fn set_note(&self, name: &str, value: &impl Serialize) -> rusqlite::Result<()> {
        self.keep([Change::note(name, value)])
    }
}

impl Change {
    fn new(line: Line, query: &'static str, values: impl Into<Vec<Value>>) -> Self {
        let values = values.into();
        Self {
            line,
            query,
            values,
        }
    }

    pub fn note(name: &str, value: &impl Serialize) -> rusqlite::Result<Self> {
        let query =
            "INSERT INTO note VALUES (?1, ?2) ON CONFLICT DO UPDATE SET value = excluded.value";
        let values = [name.to_owned().into(), written(value)?];
        Ok(Self::new(("note", name.to_owned()), query, values))
    }

    pub fn collection(row: &CollectionRow) -> rusqlite::Result<Self> {
        let query = "INSERT INTO collection VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT (root) DO UPDATE SET id = excluded.id, rank = excluded.rank, choices = excluded.choices";
        let root = text(&row.root);
        let values = [
            root.clone().into(),
            row.id.0.clone().into(),
            row.rank.into(),
            written(&row.choices)?,
        ];
        Ok(Self::new(("collection", root), query, values))
    }

    pub fn no_collection(root: &Path) -> Self {
        let (query, root) = ("DELETE FROM collection WHERE root = ?1", text(root));
        Self::new(("collection", root.clone()), query, [root.into()])
    }

    pub fn document(row: &DocumentRow) -> rusqlite::Result<Self> {
        let query = "INSERT INTO document VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT (id) DO UPDATE SET root = excluded.root, path = excluded.path, kind = excluded.kind,
            name = excluded.name, as_text = excluded.as_text, revision = excluded.revision,
            draft = excluded.draft, unchecked = excluded.unchecked";
        let values = [
            row.id.0.clone().into(),
            row.root.as_deref().map(text).into(),
            row.path.clone().into(),
            written(&row.kind)?,
            row.name.clone().into(),
            row.as_text.into(),
            row.revision.into(),
            row.draft.as_ref().map(written).transpose()?.into(),
            written(&row.unchecked)?,
        ];
        Ok(Self::new(("document", row.id.0.clone()), query, values))
    }

    pub fn no_document(id: &DocId) -> Self {
        let query = "DELETE FROM document WHERE id = ?1";
        Self::new(("document", id.0.clone()), query, [id.0.clone().into()])
    }

    /// Rend vrai si un brouillon a été effacé.
    fn write(&self, connection: &Connection) -> rusqlite::Result<bool> {
        let (table, key) = &self.line;
        let has_draft = || match *table {
            "document" => has_draft(connection, key),
            _ => Ok(false),
        };
        let had_draft = has_draft()?;
        connection.execute(self.query, params_from_iter(&self.values))?;
        Ok(had_draft && !has_draft()?)
    }
}

fn has_draft(connection: &Connection, id: &str) -> rusqlite::Result<bool> {
    let query = "SELECT draft IS NOT NULL FROM document WHERE id = ?1";
    let found = connection.query_row(query, [id], |row| row.get(0));
    Ok(found.optional()?.unwrap_or(false))
}

fn written(value: &impl Serialize) -> rusqlite::Result<Value> {
    let text = serde_json::to_string(value).map_err(unreadable)?;
    Ok(text.into())
}

/// Lignes d'une table, et le rang de celles dont le contenu est illisible : `read` rend alors, s'il le peut, ce qui s'en lit
/// encore. Une table d'une autre forme est une erreur.
fn all<T>(
    connection: &Connection,
    table: &str,
    order: &str,
    read: fn(&Row, is_damaged: bool) -> rusqlite::Result<T>,
) -> rusqlite::Result<(Vec<T>, Vec<i64>)> {
    let query = format!("SELECT rowid, * FROM {table} ORDER BY {order}");
    let mut query = connection.prepare(&query)?;
    let mut rows = query.query([])?;
    let (mut found, mut damaged) = (Vec::new(), Vec::new());
    while let Some(row) = rows.next()? {
        match read(row, false) {
            Err(rusqlite::Error::ToSqlConversionFailure(_)) => {
                damaged.push(row.get("rowid")?);
                found.extend(read(row, true).ok());
            }
            one => found.push(one?),
        }
    }
    Ok((found, damaged))
}

fn collection(row: &Row, is_damaged: bool) -> rusqlite::Result<CollectionRow> {
    Ok(CollectionRow {
        root: row.get::<_, String>("root")?.into(),
        id: CollectionId(row.get("id")?),
        rank: row.get("rank")?,
        choices: match is_damaged {
            true => Choices::default(),
            false => json(row, "choices")?,
        },
    })
}

fn document(row: &Row, _: bool) -> rusqlite::Result<DocumentRow> {
    let draft: Option<String> = row.get("draft")?;
    let draft = draft.map(|text| deep(&text).map_err(unreadable));
    Ok(DocumentRow {
        id: DocId(row.get("id")?),
        root: row.get::<_, Option<String>>("root")?.map(PathBuf::from),
        path: row.get("path")?,
        kind: json(row, "kind")?,
        name: row.get("name")?,
        as_text: row.get("as_text")?,
        unchecked: json(row, "unchecked")?,
        revision: row.get("revision")?,
        draft: draft.transpose()?,
    })
}

/// Un fichier YAML a jusqu'à 128 niveaux, ce que `serde_json` écrit mais ne relit pas. Seuls nos propres textes passent ici :
/// leur profondeur est bornée.
fn deep<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    let mut reader = serde_json::Deserializer::from_str(text);
    reader.disable_recursion_limit();
    let value = T::deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

fn json<T: DeserializeOwned>(row: &Row, name: &str) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(name)?).map_err(unreadable)
}

fn unreadable(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(error.into())
}

/// `collection_open` a refusé un nom qui n'est pas en Unicode.
fn text(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

fn aside_name() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or_default().as_secs();
    format!("iamapi.illisible-{now}.sqlite")
}

fn copy_aside(connection: &Connection, file: &Path) -> Result<(), Unusable> {
    let aside = file.with_file_name(aside_name());
    drop(crate::data::open_private(&aside)?);
    let copied = connection.execute("VACUUM INTO ?1", [text(&aside)]);
    copied.inspect_err(|_| drop(fs::remove_file(&aside)))?;
    Ok(())
}

/// Le journal suit sa base : sans lui, les dernières écritures seraient perdues, et la base neuve le relirait.
fn set_aside(file: &Path) -> io::Result<()> {
    let aside = aside_name();
    for end in ["", "-wal", "-shm"] {
        let from = file.with_file_name(format!("{FILE}{end}"));
        match fs::rename(from, file.with_file_name(format!("{aside}{end}"))) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}
