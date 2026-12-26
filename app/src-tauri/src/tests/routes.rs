//! Les secrets d'un élément le suivent, coffre ouvert, fermé ou en panne (D-SEC-05).

use super::bench::*;
use crate::api::*;
use crate::routes::rerouted;
use iamapi_core::store::{self, Collection as Store};
use iamapi_core::vault::{Attachment, Secret, SystemKeyring, Vault as CoreVault};
use std::fs;
use std::path::Path;

const POST: &str = "Verbes/Verbe POST.yml";

fn path(path: &str) -> RelPath {
    RelPath(path.to_owned())
}

/// Un secret sur la requête, un sur son dossier, un sur un environnement, un sur une voisine.
fn with_secrets(bench: &Bench) -> Collection {
    let collection = bench.open_fixture("boutique");
    let docs = [POST, "Verbes", "environments/Recette.yml", "Accueil.yml"];
    for (rank, path) in docs.into_iter().enumerate() {
        let doc = bench.doc(&collection, path);
        bench.save_own_secret(&doc, "jeton", &format!("sentinelle-{rank}"));
        bench.shell.doc_close(doc.id).unwrap();
    }
    collection
}

/// Portée et valeur de chaque secret, par ordre de portée.
fn secrets(bench: &Bench, collection: &Collection) -> Vec<(String, String)> {
    let kept = bench.kept(collection).into_iter();
    let mut found: Vec<_> = kept
        .map(|(scope, name)| {
            let value = bench.secret(collection, &scope, &name).unwrap();
            (scope, value)
        })
        .collect();
    found.sort();
    found
}

fn expected(scopes: [&str; 4]) -> Vec<(String, String)> {
    let scopes = scopes.into_iter().enumerate();
    let mut all: Vec<_> = scopes
        .map(|(rank, scope)| (scope.to_owned(), format!("sentinelle-{rank}")))
        .collect();
    all.sort();
    all
}

#[test]
fn a_path_is_followed_only_inside_what_moved() {
    let to = |path| rerouted(path, "a/b", "c");
    assert_eq!(to("a/b").as_deref(), Some("c"));
    assert_eq!(to("a/b/d.yml").as_deref(), Some("c/d.yml"));
    for other in ["a/bc", "a/bc/d", "a", "x/a/b", ""] {
        assert_eq!(to(other), None, "{other}");
    }
}

#[test]
fn secrets_follow_their_request_their_folder_and_their_environment() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let id = || collection.id.clone();
    let rename = |from: &str, name: &str| {
        let renamed = bench.shell.item_rename(id(), path(from), name.to_owned());
        renamed.unwrap()
    };
    rename(POST, "Créer");
    rename("Verbes", "Gestes");
    let moved = (bench.shell).item_move(id(), path("Gestes"), path("Étage 1"), None);
    assert_eq!(moved.unwrap().0, "Étage 1/Gestes");
    rename("environments/Recette.yml", "Recette: EU");
    let scopes = [
        "request/Étage 1/Gestes/Créer.yml",
        "folder/Étage 1/Gestes",
        "environment/Recette- EU",
        "request/Accueil.yml",
    ];
    assert_eq!(secrets(&bench, &collection), expected(scopes));
    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    bench.doc(&collection, "Accueil.yml");
    bench.until(|| {
        bench
            .shell
            .space(&collection.id)
            .unwrap()
            .lock()
            .owner
            .is_some()
    });
    assert_eq!(secrets(&bench, &collection), expected(scopes));
}

/// La copie vise souvent un autre serveur : elle n'a que des secrets sans valeur.
#[test]
fn a_copy_has_no_secret() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let before = secrets(&bench, &collection);
    for from in ["Verbes", "environments/Recette.yml"] {
        let id = collection.id.clone();
        bench.shell.item_duplicate(id, path(from)).unwrap();
    }
    assert_eq!(secrets(&bench, &collection), before);
}

#[test]
fn a_trashed_folder_keeps_its_secrets_unless_told_otherwise() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let before = secrets(&bench, &collection);
    let trash = |from: &str, forget| {
        let id = collection.id.clone();
        bench.shell.item_trash(id, path(from), forget).unwrap();
    };
    trash("Accueil.yml", false);
    assert_eq!(
        secrets(&bench, &collection),
        before,
        "il revient avec son fichier"
    );
    trash("Verbes", true);
    let left = secrets(&bench, &collection);
    let left: Vec<_> = left.iter().map(|(scope, _)| scope.as_str()).collect();
    assert_eq!(left, ["environment/Recette", "request/Accueil.yml"]);
}

/// Le geste réussit sans le coffre : ses secrets l'attendent à leur ancienne portée, notés, et le rejoignent quand il s'ouvre,
/// même après un redémarrage, même après deux gestes.
#[test]
fn with_a_locked_vault_secrets_follow_once_it_opens() {
    let bench = Bench::with(Ring::absent());
    let unlock = |bench: &Bench| bench.shell.vault_unlock("phrase".to_owned()).unwrap();
    // Un coffre neuf ne demande sa clé qu'au premier secret.
    bench.shell.try_vault().unwrap_err();
    unlock(&bench);
    let collection = with_secrets(&bench);
    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    let id = || collection.id.clone();
    let rename = |bench: &Bench, from: &str, name: &str| {
        let renamed = bench.shell.item_rename(id(), path(from), name.to_owned());
        renamed.unwrap()
    };
    rename(&bench, "Verbes", "Gestes");
    rename(&bench, "Gestes/Verbe POST.yml", "Créer");
    rename(&bench, "environments/Recette.yml", "Essai");
    // Une nouvelle venue prend l'ancien nom : ces secrets ne sont pas les siens.
    let (kind, name) = (NewItem::Folder, "Verbes".to_owned());
    bench
        .shell
        .item_create(id(), path(""), None, kind, name)
        .unwrap();
    bench
        .shell
        .item_trash(id(), path("Accueil.yml"), true)
        .unwrap();

    let bench = bench.restarted();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    unlock(&bench);
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| {
        let inside = space.lock();
        inside.owner.is_some() && bench.is_settled()
    });
    let mut left = expected([
        "request/Gestes/Créer.yml",
        "folder/Gestes",
        "environment/Essai",
        "oublié",
    ]);
    left.retain(|(scope, _)| scope != "oublié");
    assert_eq!(secrets(&bench, &collection), left);
}

/// Une valeur saisie au nouvel endroit avant que l'ancienne n'y arrive serait remplacée : l'ancienne passe d'abord.
#[test]
fn a_waiting_secret_goes_before_a_new_one() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let question = bench.ring.question();
    {
        // Coffre occupé : le geste n'attend pas.
        let _asking = question.lock().unwrap();
        let _busy = bench.shell.safe.lock().unwrap();
        let id = collection.id.clone();
        bench
            .shell
            .item_rename(id, path("Accueil.yml"), "Seuil".to_owned())
            .unwrap();
        assert!(!bench.is_settled());
    }
    let doc = bench.doc(&collection, "Seuil.yml");
    bench.save_own_secret(&doc, "jeton", "sentinelle-neuve");
    let now = bench.secret(&collection, "request/Seuil.yml", "jeton");
    assert_eq!(now.as_deref(), Some("sentinelle-neuve"));
    assert_eq!(
        bench.secret(&collection, "request/Accueil.yml", "jeton"),
        None
    );
    assert!(bench.is_settled());
}

/// Le secret est arrivé, mais son trajet n'est pas encore rayé : refait après un arrêt, il emporterait ce qu'une autre requête a
/// reçu là depuis.
#[test]
fn no_secret_is_kept_while_the_last_route_is_still_noted() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let id = || collection.id.clone();
    {
        let _busy = bench.shell.safe.lock().unwrap();
        let renamed = (bench.shell).item_rename(id(), path("Accueil.yml"), "Seuil".to_owned());
        renamed.unwrap();
    }
    refuse(&bench.sqlite(), &TABLES);
    bench.shell.settle().unwrap_err();
    assert!(bench.is_settled(), "il est arrivé");
    let name = "Accueil".to_owned();
    let created = (bench.shell).item_create(id(), path(""), None, NewItem::Request, name);
    assert_eq!(created.unwrap().0, "Accueil.yml");
    let doc = bench.doc(&collection, "Accueil.yml");
    let (own, name, value) = (VariableTarget(None), "jeton", "sentinelle-neuve");
    let kept = (bench.shell).variable_save(doc.id, own, name.into(), value.into(), true, None);
    assert_eq!(kept.unwrap_err().code, "ui.draft_storage");
    let bench = bench.killed();
    bench.wait_collection(|heard| heard.state == CollectionState::Ready);
    bench.until(|| bench.is_settled());
    let secret = |scope| bench.secret(&collection, scope, "jeton");
    assert_eq!(secret("request/Seuil.yml").as_deref(), Some("sentinelle-3"));
    assert_eq!(secret("request/Accueil.yml"), None);
}

/// Coupé entre la recopie et l'effacement, ou juste avant d'effacer la note : recommencer finit le travail.
#[test]
fn an_interrupted_move_of_secrets_can_be_done_again() {
    let bench = Bench::new();
    let collection = with_secrets(&bench);
    let space = bench.shell.space(&collection.id).unwrap();
    let owner = space.lock().owner.clone().unwrap();
    let id = collection.id.clone();
    let busy = bench.shell.safe.lock().unwrap();
    bench
        .shell
        .item_rename(id, path("Verbes"), "Gestes".to_owned())
        .unwrap();
    drop(busy);
    let half = Secret::new("sentinelle-0");
    let copied = bench
        .shell
        .vault(|vault| vault.set(&owner, "request/Gestes/Verbe POST.yml", "jeton", half));
    copied.unwrap();
    let routes = bench.shell.routes.lock().unwrap().clone();
    bench.shell.settle().unwrap();
    let scopes = [
        "request/Gestes/Verbe POST.yml",
        "folder/Gestes",
        "environment/Recette",
        "request/Accueil.yml",
    ];
    assert_eq!(secrets(&bench, &collection), expected(scopes));
    *bench.shell.routes.lock().unwrap() = routes;
    bench.shell.settle().unwrap();
    assert_eq!(secrets(&bench, &collection), expected(scopes));
}

/// Sans coffre, rien à suivre : la base n'en garde pas la trace, et personne ne demande de trousseau.
#[test]
fn without_a_vault_nothing_waits() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let id = collection.id.clone();
    bench
        .shell
        .item_rename(id, path("Bonjour.yml"), "Salut".to_owned())
        .unwrap();
    assert!(bench.is_settled());
    assert!(!fs::exists(bench.data().join("coffre.bin")).unwrap());
}

/// Rôle joué pour `app/scripts/essai-gestes`, sur le trousseau jetable de son affichage virtuel : range une valeur au coffre
/// d'un dossier de données, puis montre ce que ce coffre tient. Sans ces variables, il ne fait rien.
#[test]
fn keeper() {
    let given = |name: &str| std::env::var(format!("IAMAPI_ESSAI_{name}")).ok();
    let (Some(data), Some(root)) = (given("DONNEES"), given("COLLECTION")) else {
        return;
    };
    let id = Store::open(Path::new(&root)).unwrap().ensure_id().unwrap();
    let file = Path::new(&data).join("coffre.bin");
    let mut vault = CoreVault::open(&file, Box::<SystemKeyring>::default()).unwrap();
    let found = vault.attach(id, Path::new(&root), |old| store::holds(old, id));
    // `Renewed` : les siens, sous sa nouvelle identité, et non ceux d'avant.
    let (Attachment::Known(owner) | Attachment::New(owner) | Attachment::Renewed { owner, .. }) =
        found.unwrap()
    else {
        panic!("une question");
    };
    if let (Some(scope), Some(value)) = (given("PORTEE"), given("VALEUR")) {
        let kept = vault.set(&owner, &scope, "jeton", Secret::new(value));
        kept.unwrap();
    }
    for (scope, name) in vault.names(&owner).unwrap() {
        let value = vault.get(&owner, &scope, &name).unwrap().unwrap();
        println!("secret {scope} = {}", value.expose());
    }
}
