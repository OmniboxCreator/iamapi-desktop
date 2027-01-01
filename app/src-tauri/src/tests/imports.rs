//! Importer, annuler, réimporter, et ce qui reste d'un arrêt au milieu (F-IMP 01, 02, 03 et 11, D-IMP-01).

use super::bench::*;
use crate::api::*;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const SENTINEL: &str = "sentinelle-7f3a9c";

pub(super) fn path(path: &str) -> RelPath {
    RelPath(path.to_owned())
}

fn postman(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/postman")
        .join(name)
}

/// Collection Postman dont chaque requête, un dossier et la collection portent un secret en clair.
pub(super) fn shop() -> Value {
    let request = |name: &str, secret: &str| {
        let auth = json!({ "type": "bearer", "bearer": [{ "key": "token", "value": format!("{SENTINEL}-{secret}") }] });
        json!({ "name": name, "request": { "method": "GET", "url": format!("https://exemple.test/{secret}"), "auth": auth } })
    };
    let variable =
        json!([{ "key": "jeton", "value": format!("{SENTINEL}-collection"), "type": "secret" }]);
    json!({
        "info": { "name": "Achats", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "variable": variable,
        "item": [
            { "name": "Clients", "item": [request("Lister", "lister"), request("Créer", "créer")] },
            { "name": "Stock", "item": [request("Compter", "compter")] },
            request("État", "état"),
        ],
    })
}

impl Bench {
    /// Choisit ce fichier dans le dialogue du système.
    pub(super) fn pick(
        &self,
        content: &Value,
        to: Option<&Collection>,
        parent: &str,
    ) -> ImportPlan {
        let file = self.path("export.json");
        fs::write(&file, content.to_string()).unwrap();
        self.pick_file(&file, to, parent)
    }

    pub(super) fn pick_file(
        &self,
        file: &Path,
        to: Option<&Collection>,
        parent: &str,
    ) -> ImportPlan {
        self.desk.files.lock().unwrap().push(file.to_owned());
        let to = to.map(|collection| collection.id.clone());
        self.shell.import_pick(to, path(parent)).unwrap().unwrap()
    }

    /// Écrit l'import, dans un nouveau dossier s'il crée sa collection.
    pub(super) fn apply(&self, plan: &ImportPlan) -> Result<Option<ImportResult>, Failure> {
        let parent = self.path("ici");
        fs::create_dir_all(&parent).unwrap();
        self.desk.folders.lock().unwrap().push_back(parent);
        let result = self.shell.import_apply(plan.id.clone());
        self.desk.folders.lock().unwrap().clear();
        result
    }

    pub(super) fn collection(&self, id: &CollectionId) -> Collection {
        let space = self.shell.space(id).unwrap();
        let inside = space.lock();
        space.describe(&inside)
    }

    /// Portées et valeurs au coffre pour cette collection.
    pub(super) fn values(&self, collection: &Collection) -> Vec<(String, String)> {
        self.until(|| self.is_settled());
        let kept = self.kept(collection).into_iter();
        let value = |scope: &str, name: &str| self.secret(collection, scope, name).unwrap();
        let mut found: Vec<_> = kept
            .map(|(scope, name)| (scope.clone(), value(&scope, &name)))
            .collect();
        found.sort();
        found
    }

    /// Aucun secret d'un import n'attend plus à part.
    pub(super) fn waits_for_nothing(&self) -> bool {
        let owner = self.shell.own_owner().unwrap();
        let names = self.shell.vault(|vault| vault.names(&owner)).unwrap();
        !names.iter().any(|(scope, _)| scope.starts_with("import/"))
    }
}

pub(super) fn expected(scopes: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut all: Vec<_> = scopes
        .iter()
        .map(|(scope, value)| ((*scope).to_owned(), format!("{SENTINEL}-{value}")))
        .collect();
    all.sort();
    all
}

pub(super) fn in_folder(folder: &str) -> Vec<(String, String)> {
    let at = |kind: &str, path: &str| format!("{kind}/{folder}{path}");
    let request = |path| at("request", path);
    let all = [
        (at("folder", ""), "collection"),
        (request("/Clients/Lister.yml"), "lister"),
        (request("/Clients/Créer.yml"), "créer"),
        (request("/Stock/Compter.yml"), "compter"),
        (request("/État.yml"), "état"),
    ];
    expected(&all.each_ref().map(|(scope, value)| (&**scope, *value)))
}

pub(super) fn new_collection() -> Vec<(String, String)> {
    expected(&[
        ("collection", "collection"),
        ("request/Clients/Lister.yml", "lister"),
        ("request/Clients/Créer.yml", "créer"),
        ("request/Stock/Compter.yml", "compter"),
        ("request/État.yml", "état"),
    ])
}

/// Aucune valeur, ni dans un fichier, ni dans ce que la webview reçoit.
pub(super) fn check_secrecy(bench: &Bench, told: &impl std::fmt::Debug) {
    let own = bench.path("export.json");
    let mut holding = bench.holding(SENTINEL);
    holding.retain(|file| *file != own);
    assert_eq!(holding, [] as [PathBuf; 0]);
    assert!(!format!("{told:?}").contains(SENTINEL), "{told:?}");
    assert!(!format!("{:?}", bench.events()).contains(SENTINEL));
}

#[test]
fn a_postman_collection_becomes_a_new_one_and_leaves_without_a_trace() {
    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    assert_eq!((plan.name.as_str(), plan.requests), ("Achats", 4));
    assert_eq!(plan.secrets.len(), 5);
    assert!(!bench.path("ici").exists(), "rien n'est écrit pour un plan");

    let result = bench.apply(&plan).unwrap().unwrap();
    assert_eq!(result.lines, plan.lines);
    let collection = bench.collection(&result.collection);
    assert_eq!(
        (&*collection.name, &collection.state),
        ("Achats", &CollectionState::Ready)
    );
    assert_eq!(bench.values(&collection), new_collection());
    assert!(bench.waits_for_nothing());
    check_secrecy(&bench, &(&plan, &result));
    let doc = bench.doc(&collection, "Clients/Lister.yml");
    // À l'ouverture, un autre fil demande encore au coffre à qui elle est.
    let space = bench.shell.space(&collection.id).unwrap();
    space.lock().owner = None;
    drop(space);

    // Le plan a servi : il ne s'écrit pas deux fois.
    assert_eq!(bench.apply(&plan).unwrap_err().code, "import.gone");

    let kept = bench.shell.import_undo(plan.id.clone()).unwrap();
    assert_eq!(kept, []);
    assert!(!bench.path("ici/Achats").exists());
    assert!(bench.path("corbeille/Achats/opencollection.yml").exists());
    assert!(bench.shell.space(&result.collection).is_err(), "fermée");
    assert_eq!(
        bench.shell.doc_read(doc.id).unwrap_err().code,
        "ui.doc_gone"
    );
    assert_eq!(
        bench.shell.import_undo(plan.id).unwrap_err().code,
        "import.gone"
    );
    let bench = bench.restarted();
    assert_eq!(bench.startup.collections, []);
    // Remise à sa place avec son identité, elle ne retrouve aucun secret.
    rename(&bench.path("corbeille/Achats"), &bench.path("ici/Achats"));
    let back = bench.open(&bench.path("ici/Achats"));
    assert_eq!(bench.kept(&back), []);
}

/// Réimportée dans une collection qui existe : tout dans un dossier au nom choisi, et l'annuler ne retire que lui.
#[test]
fn into_an_existing_collection_everything_goes_into_one_folder() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let before = files(&bench.path("boutique"));
    let first = bench.pick(&shop(), None, "");
    let to = Some(collection.id.clone());
    let place = |plan: &ImportPlan, name: &str| {
        let (plan, name) = (plan.id.clone(), name.to_owned());
        bench
            .shell
            .import_place(plan, to.clone(), path("Verbes"), name)
    };
    let refused = place(&first, "  ").unwrap_err();
    assert_eq!(refused.code, "store.blank_name");
    let plan = place(&first, "Achats d'été").unwrap();
    assert_ne!(plan.id, first.id);
    assert_eq!(
        place(&first, "x").unwrap_err().code,
        "import.gone",
        "l'ancien plan ne s'applique plus"
    );
    assert_eq!(bench.apply(&first).unwrap_err().code, "import.gone");
    assert_eq!(files(&bench.path("boutique")), before);

    let result = bench.apply(&plan).unwrap().unwrap();
    assert_eq!(result.collection, collection.id);
    let top = "Verbes/Achats d'été";
    assert_eq!(result.lines[0].target, Some(path(top)));
    assert!(
        bench
            .tree(&collection)
            .contains(&format!("{top}/Clients/Créer.yml"))
    );
    assert_eq!(bench.values(&collection), in_folder(top));
    check_secrecy(&bench, &(&plan, &result));

    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    let mut after = files(&bench.path("boutique"));
    after.retain(|file| !file.ends_with("iamapi.json") && !file.ends_with(".gitignore"));
    assert_eq!(
        after, before,
        "`iamapi.json` et `.gitignore` restent : ils sont à la collection"
    );
    assert!(bench.path("corbeille/Achats d'été/folder.yml").exists());
    assert_eq!(bench.values(&collection), []);
}

/// Modifié sur le disque ou en brouillon, ajouté : cela reste, et le reste part par dossiers entiers.
#[test]
fn undoing_keeps_what_was_changed_since() {
    let bench = Bench::new();
    let plan = bench.pick(&shop(), None, "");
    let result = bench.apply(&plan).unwrap().unwrap();
    let collection = bench.collection(&result.collection);
    bench.until(|| bench.is_settled());
    let root = bench.path("ici/Achats");
    let doc = bench.doc(&collection, "Clients/Lister.yml");
    bench.edit(&doc, |value| value["http"]["url"] = "/brouillon".into());
    // À l'ouverture, un autre fil demande encore au coffre à qui elle est : ses secrets partent quand même.
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| space.lock().owner.take().is_some());
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref").unwrap();
    fs::write(
        root.join("Stock/Note.yml"),
        "info:\n  name: Note\n  type: http\n",
    )
    .unwrap();

    let mut kept = bench.shell.import_undo(plan.id).unwrap();
    bench.shell.attach(&space);
    kept.sort();
    assert_eq!(
        kept,
        [".git", "Clients/Lister.yml", "Stock/Note.yml"].map(path)
    );
    let mut left = bench.tree(&collection);
    left.sort();
    assert_eq!(
        left,
        ["Clients", "Clients/Lister.yml", "Stock", "Stock/Note.yml"]
    );
    assert!(root.join("opencollection.yml").exists() && root.join("Clients/folder.yml").exists());
    let mut bin: Vec<_> = fs::read_dir(bench.path("corbeille"))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    bin.sort_by_key(fs::DirEntry::path);
    assert_eq!(bin.len(), 3, "Créer, Compter et État : un élément chacun");
    // Le brouillon et le secret de ce qui reste sont intacts ; ceux de la collection aussi.
    let now = bench.shell.doc_read(doc.id).unwrap();
    assert_eq!(now.state, DocState::Draft);
    let secrets = [
        ("collection", "collection"),
        ("request/Clients/Lister.yml", "lister"),
    ];
    assert_eq!(bench.values(&collection), expected(&secrets));
}

/// Déplacer ou renuméroter n'est pas modifier : l'annulation retrouve ce qui a changé de place. Renommer, si.
#[test]
fn undoing_follows_what_was_moved_and_keeps_what_was_renamed() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let before = files(&bench.path("boutique"));
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    let id = || collection.id.clone();
    let shell = &bench.shell;
    shell
        .item_move(id(), path("Achats/Clients"), path("Verbes"), None)
        .unwrap();
    shell
        .item_rename(id(), path("Achats/État.yml"), "Santé".to_owned())
        .unwrap();
    assert_eq!(
        shell.import_undo(plan.id).unwrap(),
        [path("Achats/Santé.yml")]
    );
    let added: Vec<_> = files(&bench.path("boutique"))
        .into_iter()
        .filter(|file| !before.contains(file))
        .collect();
    let root = bench.path("boutique");
    let left = [
        ".gitignore",
        "Achats/Santé.yml",
        "Achats/folder.yml",
        "iamapi.json",
    ];
    let left = left.map(|file| root.join(file));
    assert_eq!(added, left);
}

/// Un geste sur un voisin récrit le rang d'un fichier de l'import, ou le sien : personne n'y a touché pour autant.
#[test]
fn a_file_our_gestures_renumbered_is_not_a_changed_one() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.apply(&plan).unwrap().unwrap();
    let file = bench.path("minimale/Achats/Clients/Créer.yml");
    let before = fs::read_to_string(&file).unwrap();
    bench
        .shell
        .item_move(
            collection.id.clone(),
            path("Achats/Clients/Créer.yml"),
            path("Achats/Clients"),
            None,
        )
        .unwrap();
    assert_ne!(fs::read_to_string(&file).unwrap(), before);
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert!(!bench.path("minimale/Achats").exists());
}

/// Un collègue a mis un élément du même nom juste avant : rien n'est remplacé, et rien ne reste de l'essai.
#[test]
fn a_name_taken_in_the_meantime_refuses_the_import_whole() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let before = files(&bench.path("minimale"));
    let plan = bench.pick(&shop(), Some(&collection), "");
    fs::create_dir(bench.path("minimale/Achats")).unwrap();
    assert_eq!(bench.apply(&plan).unwrap_err().code, "store.write");
    assert!(
        fs::read_dir(bench.path("minimale/Achats"))
            .unwrap()
            .next()
            .is_none()
    );
    bench.until(|| bench.is_settled());
    assert!(bench.waits_for_nothing());
    assert_eq!(
        files(&bench.path("minimale")),
        before,
        "ni fichier, ni identité dans son dépôt"
    );
    // Le plan refait pour la même destination donne un autre nom.
    let again = bench.shell.import_place(
        plan.id,
        Some(collection.id.clone()),
        path(""),
        "Achats".to_owned(),
    );
    let plan = again.unwrap();
    assert!(plan.lines[0].renamed);
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(bench.values(&collection), in_folder("Achats (2)"));
}

/// Coffre fermé, copie sans réponse, dossier déjà pris, SQLite qui refuse : rien n'est écrit, et le même plan sert ensuite.
#[test]
fn a_refusal_comes_before_the_first_file_and_the_plan_stays_valid() {
    let bench = Bench::with(Ring::absent());
    let plan = bench.pick(&shop(), None, "");
    assert_eq!(bench.apply(&plan).unwrap_err().code, "secrets.no_key");
    bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    let base = bench.sqlite();
    refuse(&base, &["note"]);
    // La seconde fois, c'est ce que SQLite doit déjà qui refuse : le dire de même, car rien n'est importé.
    for _ in 0..2 {
        assert_eq!(bench.apply(&plan).unwrap_err().code, "ui.gesture_refused");
    }
    accept(&base);
    bench.until(|| bench.shell.db.catch_up());
    fs::create_dir_all(bench.path("ici/Achats")).unwrap();
    assert_eq!(bench.apply(&plan).unwrap_err().code, "store.exists");
    fs::remove_dir(bench.path("ici/Achats")).unwrap();
    assert_eq!(files(&bench.path("ici")), [] as [PathBuf; 0]);
    // Le dialogue refermé sans choix n'est pas un refus.
    assert_eq!(bench.shell.import_apply(plan.id.clone()), Ok(None));
    let result = bench.apply(&plan).unwrap().unwrap();
    assert_eq!(
        bench.values(&bench.collection(&result.collection)),
        new_collection()
    );
}

/// Fermée depuis le plan, ou rouverte sous le même nom : ce qui s'y écrirait ne se verrait plus, et ne s'annulerait plus.
#[test]
fn a_collection_closed_since_the_plan_receives_nothing() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let root = bench.path("minimale");
    let before = files(&root);
    let plan = bench.pick(&shop(), Some(&collection), "");
    bench.shell.collection_close(collection.id.clone()).unwrap();
    assert_eq!(bench.apply(&plan).unwrap_err().code, "ui.internal");
    let again = bench.open(&root);
    assert_eq!(bench.apply(&plan).unwrap_err().code, "ui.internal");
    assert_eq!(files(&root), before);
    assert!(bench.waits_for_nothing());
    let (plan, name) = (plan.id, "Achats".to_owned());
    let plan = bench
        .shell
        .import_place(plan, Some(again.id), path(""), name)
        .unwrap();
    bench.apply(&plan).unwrap().unwrap();
}

#[test]
fn a_copy_without_an_answer_refuses_the_secrets_of_an_import() {
    let bench = Bench::new();
    let original = bench.open_fixture("minimale");
    let doc = bench.doc(&original, "Bonjour.yml");
    bench.save_secret(&doc, "j", "x").unwrap();
    copy(&bench.path("minimale"), &bench.path("copie"));
    let twin = bench.open(&bench.path("copie"));
    let copied = |heard: &Collection| matches!(heard.state, CollectionState::Copied { .. });
    bench.wait_collection(|heard| heard.id == twin.id && copied(heard));
    let plan = bench.pick(&shop(), Some(&twin), "");
    assert_eq!(bench.apply(&plan).unwrap_err().code, "secrets.copy");
    assert!(!bench.path("copie/Achats").exists());
    bench
        .shell
        .collection_identify(twin.id.clone(), CopyAnswer::Copy)
        .unwrap();
    bench.apply(&plan).unwrap().unwrap();
    assert_eq!(bench.values(&twin), in_folder("Achats"));
}

/// F-IMP-03 : un environnement va parmi les siens, sous un nom que le menu ne confond avec aucun autre.
#[test]
fn a_postman_environment_joins_the_others() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let file = postman("recette.postman_environment.json");
    let plan = bench.pick_file(&file, Some(&collection), "Verbes");
    assert_eq!(plan.kind, ImportKind::PostmanEnvironment);
    let to = plan.lines[0].target.clone().unwrap();
    let named = |name: &str| {
        let environments = bench.collection(&collection.id).environments;
        environments
            .into_iter()
            .filter(|one| one.name == name)
            .count()
    };
    bench.apply(&plan).unwrap().unwrap();
    let name =
        to.0.strip_prefix("environments/")
            .unwrap()
            .strip_suffix(".yml")
            .unwrap();
    assert_eq!(named(name), 1);
    let kept = bench.values(&collection);
    assert_eq!(kept.len(), plan.secrets.len());
    assert_eq!(bench.shell.import_undo(plan.id).unwrap(), []);
    assert_eq!((named(name), bench.values(&collection).len()), (0, 0));
}
