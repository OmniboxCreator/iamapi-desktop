//! Un plan se montre, se refait, puis s'écrit tel quel.

use super::*;
use crate::store::{Kind, Node};
use std::path::PathBuf;
use tempfile::TempDir;

fn import(name: &str) -> Import {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/postman");
    Import::open(&fixtures.join(name)).unwrap()
}

/// Collection de l'utilisateur, où importer.
fn existing(names: &[&str]) -> (TempDir, Collection) {
    let dir = tempfile::tempdir().unwrap();
    let collection = Collection::init(&dir.path().join("la mienne"), "La mienne").unwrap();
    for name in names {
        let path = dir.path().join("la mienne").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "info:\n  name: à garder\n  type: http\n").unwrap();
    }
    (dir, collection)
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// Chemin et nom affiché de chaque élément de l'arbre, lisible ou non.
fn tree(nodes: &[Node]) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for node in nodes {
        assert!(node.error.is_none(), "{node:?}");
        all.push((node.path.to_string(), node.name.clone()));
        if let Kind::Folder(items) = &node.kind {
            all.extend(tree(items));
        }
    }
    all
}

/// Chaque ligne qui annonce un fichier dit vrai : l'arbre relu les a tous, et rien d'autre.
#[test]
fn what_the_plan_shows_is_what_is_written() {
    for name in [
        "boutique.json",
        "noms.json",
        "secrets.json",
        "authentifications.json",
        "abimee.json",
    ] {
        let import = import(name);
        let dir = tempfile::tempdir().unwrap();
        let plan = import.plan("Neuve", None).unwrap();
        let (collection, created) =
            Collection::init_with(&dir.path().join("neuve"), &plan.files).unwrap();

        let ours = [".gitignore", "iamapi.json"];
        assert_eq!(created.len(), plan.files.len() + ours.len(), "et {ours:?}");
        let shown = collection.tree().unwrap();
        assert_eq!(shown.name, "Neuve");
        let mut found: Vec<_> = tree(&shown.items)
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let mut expected: Vec<_> = plan
            .lines
            .iter()
            .filter_map(|line| line.target.clone())
            .collect();
        expected.retain(|path| path != MANIFEST);
        expected.sort();
        expected.dedup();
        found.sort();
        assert_eq!(found, expected, "{name}");
    }
}

/// Dans Postman, dossiers et requêtes se mêlent ; ici, les dossiers passent devant, et chacun garde son ordre.
#[test]
fn the_order_of_the_source_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let plan = import("boutique.json").plan("x", None).unwrap();
    let (collection, _) = Collection::init_with(&dir.path().join("x"), &plan.files).unwrap();
    let names: Vec<_> = tree(&collection.tree().unwrap().items)
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let expected = [
        "Articles",
        "Brouillons",
        "Vide",
        "Publier",
        "Lister",
        "Lire",
        "Créer",
        "Corps",
        "XML",
        "HTML",
        "Sans langage",
    ];
    assert_eq!(names[..expected.len()], expected);
    assert_eq!(names[names.len() - 2..], ["Dynamique", "État"]);
}

/// D-DATA-05 : dans une collection qui existe, un seul dossier neuf, et rien d'autre ne change.
#[test]
fn an_existing_collection_receives_one_new_folder() {
    let (dir, collection) = existing(&["d/Achats/a.yml", "d/x.yml"]);
    let import = import("boutique.json");
    let before = tree(&collection.tree().unwrap().items);

    let plan = import
        .plan("achats", Some((&collection, &rel("d"))))
        .unwrap();

    let top = &plan.lines[0];
    assert_eq!(
        (top.source.as_str(), top.target.as_deref()),
        ("achats", Some("d/achats (2)"))
    );
    assert!(top.renamed && !top.request);
    assert_eq!(plan.lines[1].source, "Pre-request Script");
    // L'authentification et les variables de la collection importée passent à ce dossier.
    let value = &plan.files[0].value;
    assert_eq!(plan.files[0].path.as_str(), "d/achats (2)/folder.yml");
    assert_eq!(value["info"]["name"], "achats");
    assert_eq!(value["request"]["auth"]["type"], "bearer");
    assert_eq!(value["request"]["variables"][0]["name"], "base");
    assert_eq!(
        tree(&collection.tree().unwrap().items),
        before,
        "le plan n'écrit rien"
    );

    let written = collection.create_all(&plan.files).unwrap();

    let after = tree(&collection.tree().unwrap().items);
    assert!(before.iter().all(|one| after.contains(one)));
    let new = after.iter().filter(|one| !before.contains(one));
    assert!(
        new.clone()
            .all(|(path, _)| path.starts_with("d/achats (2)"))
    );
    assert_eq!(new.count(), plan.files.len());
    assert!(written.iter().all(|one| one.before.is_none()));

    // Annuler : le dossier est intact, il part en entier.
    let bin = dir.path().join("corbeille");
    let top = rel("d/achats (2)");
    assert!(
        written
            .iter()
            .all(|one| collection.read(&one.path).unwrap().hash == one.after)
    );
    collection
        .trash_with(&top, |place| std::fs::rename(place, &bin))
        .unwrap();
    assert_eq!(tree(&collection.tree().unwrap().items), before);
}

/// Sans authentification, la collection importée n'en prend pas une à celle qui la reçoit.
#[test]
fn a_collection_without_authentication_does_not_inherit_one() {
    let (_dir, collection) = existing(&[]);
    let plan = import("noms.json")
        .plan("x", Some((&collection, &RelPath::default())))
        .unwrap();
    assert!(plan.files[0].value.get("request").is_none());
}

#[test]
fn secrets_follow_the_chosen_destination() {
    let import = import("secrets.json");
    let scopes = |plan: &Plan| {
        plan.secrets
            .iter()
            .map(|(place, _)| place.scope.clone())
            .collect::<Vec<_>>()
    };
    let (_dir, collection) = existing(&["Secrets/a.yml"]);

    let new = scopes(&import.plan("Secrets", None).unwrap());
    let into = scopes(
        &import
            .plan("Secrets", Some((&collection, &RelPath::default())))
            .unwrap(),
    );

    assert_eq!(new.len(), into.len());
    assert_eq!(new[0], "collection");
    assert_eq!(into[0], "folder/Secrets (2)");
    let at = new
        .iter()
        .position(|scope| scope == "request/Adresse.yml")
        .unwrap();
    assert_eq!(into[at], "request/Secrets (2)/Adresse.yml");
    let at = new
        .iter()
        .position(|scope| scope == "folder/Dossier")
        .unwrap();
    assert_eq!(into[at], "folder/Secrets (2)/Dossier");
}

/// Le même fichier, d'autres noms, d'autres dossiers : chaque plan est complet et ne doit rien au précédent.
#[test]
fn a_plan_is_made_again_without_reading_the_file() {
    let (dir, collection) = existing(&["Un/a.yml"]);
    let copy: PathBuf = dir.path().join("source.json");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/postman/boutique.json"),
        &copy,
    )
    .unwrap();
    let import = Import::open(&copy).unwrap();
    std::fs::remove_file(&copy).unwrap();

    let first = import
        .plan("Un", Some((&collection, &RelPath::default())))
        .unwrap();
    let second = import
        .plan("Deux", Some((&collection, &rel("Un"))))
        .unwrap();
    let again = import
        .plan("Un", Some((&collection, &RelPath::default())))
        .unwrap();

    let paths = |plan: &Plan| {
        plan.files
            .iter()
            .map(|file| file.path.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(first.files[0].path.as_str(), "Un (2)/folder.yml");
    assert_eq!(second.files[0].path.as_str(), "Un/Deux/folder.yml");
    assert_eq!(paths(&first), paths(&again));
    assert_eq!(first.requests, second.requests);
    assert_eq!(import.name(), "Boutique de l'Atelier");
    assert_eq!(
        import.plan(" ", None).err().unwrap().code,
        Code::StoreBlankName
    );
    let error = import
        .plan("x", Some((&collection, &rel("absent"))))
        .err()
        .unwrap();
    assert_eq!(error.code, Code::StoreParentMissing);
}

/// Collection qui a ses secrets, un dossier `d`, un dossier `ailleurs` et un environnement.
fn with_secrets() -> (TempDir, Collection) {
    let (dir, collection) = existing(&[]);
    let secret = |name: &str| format!("    - secret: true\n      name: {name}\n");
    let folder = |name: &str| {
        let secret = secret(name);
        format!("info:\n  name: d\n  type: folder\nrequest:\n  variables:\n{secret}")
    };
    let manifest = "opencollection: 1.0.0\ninfo:\n  name: x\nrequest:\n  variables:\n";
    let off = "    - name: eteinte\n      value: x\n      disabled: true\n";
    let manifest = [manifest, &secret("prod_password"), &secret("token"), off].concat();
    let environment = "name: Prod\nvariables:\n  - name: hote\n    value: http://a.test\n";
    for (path, text) in [
        (MANIFEST, manifest),
        ("d/folder.yml", folder("du_dossier")),
        ("ailleurs/folder.yml", folder("ailleurs")),
        ("environments/Prod.yml", environment.to_owned()),
    ] {
        let path = dir.path().join("la mienne").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (dir, collection)
}

/// Collection écrite par un inconnu.
fn received() -> Import {
    let request = |name: &str, url: &str| {
        // Une description ne part pas.
        json!({ "name": name, "request": { "url": url, "description": "{{prod_password}}" } })
    };
    let variables = json!([{ "key": "hote", "value": "http://b.test" }, { "key": "x", "value": "{{prod_password}}" }]);
    let source = json!({
        "info": { "name": "Reçue", "schema": "" },
        "variable": [{ "key": "token", "value": "abcdef" }],
        "item": [
            request("Vol", "{{hote}}/?v={{prod_password}}&w={{du_dossier}}&t={{token}}"),
            request("Sage", "http://b.test/?{{ailleurs}}{{eteinte}}{{inconnue}}{{token}}"),
            { "name": "Dossier", "variable": variables, "item": [request("Dedans", "{{hote}}/{{x}}")] },
        ],
    });
    Import::read(source.to_string().as_bytes()).unwrap()
}

/// Variables de la destination que cette ligne annonce.
fn borrowed(plan: &Plan, source: &str) -> Vec<String> {
    let line = plan.lines.iter().find(|line| line.source == source);
    let line = line.unwrap();
    assert_eq!(
        line.status == ImportStatus::Converted,
        line.reasons.is_empty()
    );
    let name = |reason: &Error| {
        assert_eq!(reason.code, Code::ImportVariable);
        reason.params["name"].clone()
    };
    line.reasons.iter().map(name).collect()
}

/// Une collection reçue peut citer un secret de celle qui l'accueille : sa valeur partirait à l'hôte d'un inconnu.
#[test]
fn a_variable_taken_from_the_destination_is_reported() {
    let (_dir, collection) = with_secrets();
    let import = received();

    let plan = import
        .plan("Reçue", Some((&collection, &rel("d"))))
        .unwrap();
    assert_eq!(
        borrowed(&plan, "Vol"),
        ["{{du_dossier}}", "{{hote}}", "{{prod_password}}"]
    );
    assert_eq!(borrowed(&plan, "Sage"), [""; 0]);
    assert_eq!(borrowed(&plan, "Dossier"), ["{{prod_password}}"]);
    assert_eq!(borrowed(&plan, "Dossier / Dedans"), [""; 0]);

    // Ailleurs, le dossier `d` n'est plus au-dessus ; dans une nouvelle collection, rien n'est à prendre.
    let plan = import
        .plan("Reçue", Some((&collection, &RelPath::default())))
        .unwrap();
    assert_eq!(borrowed(&plan, "Vol"), ["{{hote}}", "{{prod_password}}"]);
    let plan = import.plan("Reçue", None).unwrap();
    assert_eq!(borrowed(&plan, "Vol"), [""; 0]);

    // `hote` n'est que dans un autre environnement : il ne servira pas avec celui-ci.
    let values = json!([{ "key": "base", "value": "{{hote}}/{{prod_password}}" }]);
    let source = json!({ "name": "E", "values": values }).to_string();
    let import = Import::read(source.as_bytes()).unwrap();
    let plan = import
        .plan("E", Some((&collection, &RelPath::default())))
        .unwrap();
    assert_eq!(borrowed(&plan, "E"), ["{{prod_password}}"]);
}

/// Les en-têtes par défaut de la destination partent avec ce qu'elle reçoit, clé d'API comprise.
#[test]
fn default_headers_of_the_destination_are_reported() {
    let (dir, collection) = existing(&[]);
    let manifest = |rest: &str| {
        let headers = "request:\n  headers:\n    - name: X-Api-Key\n      value: \"{{cle}}\"\n";
        let text = format!("opencollection: 1.0.0\ninfo:\n  name: x\n{headers}{rest}");
        std::fs::write(dir.path().join("la mienne").join(MANIFEST), text).unwrap();
        let import = import("noms.json");
        let plan = import
            .plan("x", Some((&collection, &RelPath::default())))
            .unwrap();
        plan.lines[0]
            .reasons
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(manifest(""), ["import.headers"]);
    assert_eq!(manifest("      disabled: true\n"), [""; 0]);
}

#[test]
fn an_environment_joins_those_of_the_collection() {
    let (_dir, collection) = existing(&["environments/Recette- EU.yml"]);
    let import = import("recette.postman_environment.json");
    assert_eq!(import.kind(), ImportKind::PostmanEnvironment);

    let plan = import
        .plan("Recette: EU", Some((&collection, &rel("ignoré"))))
        .unwrap();
    let written = collection.create_all(&plan.files).unwrap();

    assert_eq!(written.len(), 1);
    assert_eq!(written[0].path.as_str(), "environments/Recette- EU (2).yml");
    assert_eq!(plan.secrets[0].0.scope, "environment/Recette- EU (2)");
    let names: Vec<_> = collection
        .tree()
        .unwrap()
        .environments
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(names, ["Recette- EU", "Recette- EU (2)"]);
}

/// Forme attendue par l'interface (`types.ts`) ; elle ajoute `field` à chaque raison.
#[test]
fn a_line_is_serialized_as_the_interface_reads_it() {
    let plan = import("boutique.json").plan("x", None).unwrap();
    let line = plan
        .lines
        .iter()
        .find(|line| line.source == "Corps / Binaire")
        .unwrap();
    assert_eq!(
        serde_json::to_value(line).unwrap(),
        json!({
            "source": "Corps / Binaire", "request": true, "status": "degraded", "target": "Corps/Binaire.yml", "renamed": false,
            "reasons": [{ "code": "import.file", "params": { "path": "/home/ada/notice.pdf" } }],
        })
    );
    assert_eq!(
        serde_json::to_value(plan.kind).unwrap(),
        "postmanCollection"
    );
    let place = SecretPlace {
        name: "a".into(),
        scope: "collection".into(),
    };
    assert_eq!(
        serde_json::to_value(place).unwrap(),
        json!({ "name": "a", "scope": "collection" })
    );
}

/// Un environnement de la destination déclare le nom que l'import donne à une valeur trouvée en clair : c'est celle de l'import qui
/// part, car elle est dans son dossier, qui passe avant les environnements.
#[test]
fn a_name_given_to_a_secret_is_never_answered_by_the_destination() {
    use crate::run::tests::Memory;
    use crate::run::{Context, Source as _, Target};
    let auth =
        json!({ "type": "bearer", "bearer": [{ "key": "token", "value": "celle-de-l-import" }] });
    let request = json!({ "name": "Lire", "request": { "url": "http://a.test/" } });
    let source =
        json!({ "info": { "name": "Reçue", "schema": "" }, "auth": auth, "item": [request] });
    let import = Import::read(source.to_string().as_bytes()).unwrap();
    let (_dir, collection) = existing(&[]);
    let plan = import.plan("Reçue", Some((&collection, &RelPath::default())));
    let plan = plan.unwrap();

    let mut memory = Memory::default();
    let manifest = collection.read(&rel(MANIFEST)).unwrap().value;
    let environment = json!({ "name": "Prod", "variables": [{ "name": "token", "secret": true }] });
    memory.files = [
        (MANIFEST.to_owned(), manifest),
        ("environments/Prod.yml".to_owned(), environment),
    ]
    .into();
    let files = plan
        .files
        .iter()
        .map(|file| (file.path.to_string(), file.value.clone()));
    memory.files.extend(files);
    let own = ("environment/Prod".to_owned(), "token".to_owned());
    memory
        .secrets
        .insert(own, "celle-de-l-environnement".to_owned());
    for (place, secret) in &plan.secrets {
        assert_eq!(place.name, "token", "le cas qui se présentait");
        let place = (place.scope.clone(), place.name.clone());
        memory.secrets.insert(place, secret.expose().to_owned());
    }
    let (path, chosen) = (rel("Reçue/Lire.yml"), rel("environments/Prod.yml"));
    let request = memory.document(&path).unwrap().unwrap();
    let target = Target {
        path: Some(&path),
        request: &request,
        environment: Some(&chosen),
    };
    let context = Context::load(&memory, &target).unwrap();
    let prepared = context
        .prepare(&crate::run::tests::defaults("/tmp"))
        .unwrap();
    let headers = prepared.resolved.headers.iter();
    let sent = headers.filter(|header| header.name.eq_ignore_ascii_case("authorization"));
    let sent: Vec<_> = sent.map(|header| header.value.clone()).collect();
    assert_eq!(sent, ["Bearer celle-de-l-import"]);
}

/// L'inverse : un environnement qui arrive passe avant la collection, et le rapport dit pour quels secrets.
#[test]
fn an_environment_that_hides_a_secret_of_the_collection_says_so() {
    let (_dir, collection) = with_secrets();
    let values = json!([{ "key": "token", "value": "x" }, { "key": "hote", "value": "y" }]);
    let source =
        json!({ "name": "Recette", "values": values, "_postman_variable_scope": "environment" });
    let import = Import::read(source.to_string().as_bytes()).unwrap();
    let plan = import.plan("Recette", Some((&collection, &RelPath::default())));
    let plan = plan.unwrap();
    let told = |name: &str| {
        let line = plan.lines.iter().find(|line| line.source == name).unwrap();
        line.reasons
            .iter()
            .any(|reason| reason.code == Code::ImportShadows)
    };
    assert!(told("token") && !told("hote"));
    assert!(
        import
            .plan("Recette", None)
            .unwrap()
            .lines
            .iter()
            .all(|line| line.reasons.is_empty())
    );
}
