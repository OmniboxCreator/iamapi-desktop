//! Un secret entre, et ne ressort nulle part (D-SEC-01, D-SEC-02).

use super::bench::*;
use crate::api::*;
use iamapi_core::error::Code;
use iamapi_core::sensitive;
use serde_json::{Value, json};
use std::fs;
use std::sync::Arc;

fn target(path: &str) -> VariableTarget {
    VariableTarget(Some(RelPath(path.to_owned())))
}

fn vault_state(bench: &Bench) -> Vault {
    bench.wait(|event| match event {
        AppEvent::VaultChanged { vault } => Some(vault.clone()),
        _ => None,
    })
}

#[test]
fn a_saved_secret_goes_to_the_vault_and_its_declaration_to_the_file() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let save = |to: VariableTarget, name: &str, value: &str, secret| {
        bench.shell.variable_save(
            doc.id.clone(),
            to,
            name.to_owned(),
            value.to_owned(),
            secret,
            None,
        )
    };
    let recette = "environments/Développement.yml";
    let file = bench.path("boutique").join(recette);
    let before = fs::read_to_string(&file).unwrap();
    save(target(recette), "neuf", "sentinelle-neuf", true).unwrap();
    let after = fs::read_to_string(&file).unwrap();
    assert_eq!(after, format!("{before}  - secret: true\n    name: neuf\n"));
    // Déjà déclarée secrète : le coffre s'impose, quoi que dise la webview.
    save(target(recette), "jeton", "sentinelle-jeton", false).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), after);

    save(target(recette), "id", "43", false).unwrap();
    save(target(""), "public", "oui", false).unwrap();
    save(target("Verbes"), "dossier", "a: b", false).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("type: number\n      data: \"43\""), "{text}");
    let folder = fs::read_to_string(bench.path("boutique/Verbes/folder.yml")).unwrap();
    assert!(
        folder.contains("variables:\n    - name: dossier\n      value: \"a: b\"\n"),
        "{folder}"
    );
    assert!(
        bench.holding("sentinelle").is_empty(),
        "{:?}",
        bench.holding("sentinelle")
    );
    assert!(bench.shell.holds_secret("x sentinelle-jeton y"));
}

/// `secret: "true"`, écrit à la main : le modèle et le masquage le tiennent pour secret, l'enregistrement aussi.
#[test]
fn a_name_declared_secret_in_any_way_goes_to_the_vault() {
    let bench = Bench::new();
    copy(&fixture("minimale"), &bench.path("minimale"));
    let file = bench.path("minimale/environments/local.yml");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let text = "name: local\nvariables:\n  - name: jeton\n    secret: \"true\"\n";
    fs::write(&file, text).unwrap();
    let collection = bench.open(&bench.path("minimale"));
    let doc = bench.doc(&collection, "environments/local.yml");
    let (name, value) = ("jeton".to_owned(), "sentinelle-77".to_owned());
    let saved = (bench.shell).variable_save(doc.id, VariableTarget(None), name, value, false, None);
    saved.unwrap();
    assert!(bench.shell.holds_secret("sentinelle-77"));
    let doc = bench.doc(&collection, "Bonjour.yml");
    let environment = collection.environments[0].path.clone();
    bench
        .shell
        .environment_select(collection.id.clone(), Some(environment))
        .unwrap();
    let (name, value) = ("jeton".to_owned(), "sentinelle-78".to_owned());
    let to = target("environments/local.yml");
    bench
        .shell
        .variable_save(doc.id, to, name, value, false, None)
        .unwrap();
    assert!(
        bench.holding("sentinelle").is_empty(),
        "{:?}",
        bench.holding("sentinelle")
    );
}

/// Renommer un en-tête, décocher « secret » : la valeur que le fichier portait en clair reste cachée.
#[test]
fn a_hidden_value_is_never_written_down_when_its_field_changes() {
    let bench = Bench::new();
    copy(&fixture("minimale"), &bench.path("minimale"));
    let write = |name: &str, text: &str| {
        let file = bench.path("minimale").join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "A.yml",
        "info: {name: A, type: http}\nhttp:\n  headers:\n    - name: Authorization\n      value: Bearer sentinelle-9f3\n",
    );
    write(
        "environments/e.yml",
        "name: e\nvariables:\n  - name: j\n    value: sentinelle-9f3\n    secret: true\n",
    );
    let collection = bench.open(&bench.path("minimale"));
    let header = bench.doc(&collection, "A.yml");
    bench.edit(&header, |value| {
        value["http"]["headers"][0]["name"] = "X-Authorization".into()
    });
    let variable = bench.doc(&collection, "environments/e.yml");
    bench.edit(&variable, |value| {
        value["variables"][0]["secret"] = false.into()
    });
    for id in [header.id, variable.id] {
        let shown = bench.shell.doc_read(id).unwrap();
        assert_eq!(shown.issues[0].code, "ui.secret_lost");
        assert!(
            !serde_json::to_string(&shown)
                .unwrap()
                .contains("sentinelle")
        );
    }
    let mut holding = bench.holding("sentinelle");
    holding.retain(|file| file.starts_with(bench.data()));
    assert!(holding.is_empty(), "{holding:?}");
}

/// Le trousseau du système demande son mot de passe : l'utilisateur continue de taper, et rien ne s'en perd.
#[test]
fn typing_goes_on_while_the_keyring_waits_for_its_owner() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    assert_eq!(vault_state(&bench), Vault::Ready);
    let question = bench.ring.question();
    let asking = question.lock().unwrap();
    std::thread::scope(|scope| {
        let saved = scope.spawn(|| bench.save_secret(&doc, "j", "sentinelle-j"));
        // Ce verrou se crée juste avant que le coffre ne demande sa clé.
        bench.until(|| bench.data().join("coffre.bin.lock").exists());
        let typed = scope.spawn(|| bench.edit(&doc, |value| value["http"]["url"] = "/x".into()));
        bench.until(|| typed.is_finished() || saved.is_finished());
        assert!(typed.is_finished() && !saved.is_finished());
        drop(asking);
        saved.join().unwrap().unwrap();
    });
    assert!(bench.shell.holds_secret("sentinelle-j"));
}

/// La phrase de passe devient la clé du coffre : la webview ne peut pas la choisir à la place du trousseau.
#[test]
fn a_passphrase_never_replaces_a_keyring_that_answers() {
    let home = Home::new();
    let bench = Bench::on(home, Ring::new());
    // Avant tout appel au trousseau : aucune valeur n'a encore été rangée.
    bench
        .shell
        .vault_unlock("choisie par la page".to_owned())
        .unwrap();
    let password = Some("sentinelle-proxy".to_owned());
    bench
        .shell
        .settings_save(Settings::default(), password)
        .unwrap();
    let bench = bench.restarted();
    assert_eq!(vault_state(&bench), Vault::Ready, "ouvert par le trousseau");

    // Un coffre abîmé n'est ni ouvert, ni remplacé.
    let file = bench.data().join("coffre.bin");
    let bench = bench.restarted_after(|| fs::write(&file, "abîmé").unwrap());
    assert!(matches!(
        vault_state(&bench),
        Vault::Unavailable {
            can_create: false,
            ..
        }
    ));
    let refused = bench.shell.vault_unlock("autre".to_owned()).unwrap_err();
    assert_eq!(refused.code, "secrets.damaged");
    assert_eq!(fs::read_to_string(&file).unwrap(), "abîmé");
    // Même s'il disparaît ensuite, trousseau en panne ou non : la question n'a jamais été posée.
    fs::remove_file(&file).unwrap();
    bench.ring.fails(true);
    assert!(bench.shell.vault_unlock("autre".to_owned()).is_err());
    bench.ring.fails(false);
    bench.shell.vault_unlock("autre".to_owned()).unwrap();
    let password = Some("sentinelle-proxy".to_owned());
    let settings = Settings::default();
    bench.shell.settings_save(settings, password).unwrap();
    let state = vault_state(&bench.restarted());
    assert_eq!(state, Vault::Ready, "toujours la clé du trousseau");
}

#[test]
fn a_forgotten_secret_leaves_the_vault_and_only_related_documents_are_targets() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Verbes/Verbe POST.yml");
    let recette = "environments/Développement.yml";
    let save = |to: VariableTarget, name: &str, value: &str, secret| {
        bench.shell.variable_save(
            doc.id.clone(),
            to,
            name.to_owned(),
            value.to_owned(),
            secret,
            None,
        )
    };
    save(target(recette), "jeton", "sentinelle-jeton", true).unwrap();
    save(target(recette), "neuf", "sentinelle-neuf", true).unwrap();
    bench
        .shell
        .secret_forget(doc.id.clone(), target(recette), "jeton".to_owned())
        .unwrap();
    assert!(!bench.shell.holds_secret("x sentinelle-jeton y"));
    assert!(bench.shell.holds_secret("x sentinelle-neuf y"));
    // Ni un voisin, ni un environnement que cette requête n'emploie pas.
    for path in [
        "Accueil.yml",
        "Authentifications",
        "environments/Production été.yml",
    ] {
        assert_eq!(
            save(target(path), "x", "y", true).unwrap_err().code,
            "ui.internal",
            "{path}"
        );
    }
}

/// `Recette` hérite de `Développement` : une variable déclarée chez le parent se remplit chez lui.
#[test]
fn the_parent_of_the_active_environment_is_a_target() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let recette = RelPath("environments/Recette.yml".to_owned());
    bench
        .shell
        .environment_select(collection.id.clone(), Some(recette))
        .unwrap();
    let doc = bench.doc(&collection, "Accueil.yml");
    let save = |to| {
        bench.shell.variable_save(
            doc.id.clone(),
            to,
            "a".to_owned(),
            "b".to_owned(),
            false,
            None,
        )
    };
    save(target("environments/Développement.yml")).unwrap();
    save(target("environments/Recette.yml")).unwrap();
}

/// Un environnement hérite de la collection, pas du dossier où il est rangé.
#[test]
fn an_environment_can_fill_a_variable_of_the_collection() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "environments/Recette.yml");
    let (to, name, value) = (target(""), "auteur".to_owned(), "Neuf".to_owned());
    bench
        .shell
        .variable_save(doc.id.clone(), to, name, value, false, None)
        .unwrap();
    let file = fs::read_to_string(bench.path("boutique/opencollection.yml")).unwrap();
    assert!(
        file.contains("- name: auteur\n      value: Neuf\n"),
        "{file}"
    );
    // Son propre secret prend sa portée, pas celle d'une requête.
    let secret = |to| {
        bench.shell.variable_save(
            doc.id.clone(),
            to,
            "code".to_owned(),
            "sentinelle-code".to_owned(),
            true,
            None,
        )
    };
    secret(VariableTarget(None)).unwrap();
    let expected = ("environment/Recette".to_owned(), "code".to_owned());
    assert_eq!(bench.kept(&collection), [expected]);
}

#[test]
fn a_target_with_a_draft_must_be_saved_first() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Accueil.yml");
    let parent = bench.doc(&collection, "");
    let (revision, _) = bench.edit(&parent, |value| value["docs"] = "neuf".into());
    let save = || {
        bench.shell.variable_save(
            doc.id.clone(),
            target(""),
            "x".to_owned(),
            "sentinelle-x".to_owned(),
            true,
            None,
        )
    };
    assert_eq!(save().unwrap_err().code, "ui.doc_draft_open");
    assert!(!bench.shell.holds_secret("sentinelle-x"));
    let identity = bench.path("boutique/iamapi.json");
    assert!(!identity.exists(), "un refus n'ajoute rien au dépôt");

    bench.save(&parent, revision).unwrap();
    save().unwrap();
    // Le document ouvert suit : sans cela, sa frappe suivante effacerait la déclaration.
    let now = bench.wait_doc(&parent.id);
    let Content::Value { value } = &now.content else {
        panic!()
    };
    let names: Vec<_> = value["request"]["variables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].clone())
        .collect();
    assert!(names.contains(&json!("x")), "{names:?}");
    assert_ne!(now.base, parent.base);
}

/// Le fichier ne s'écrit plus : le coffre rend ce qu'il venait de recevoir, sinon une valeur y resterait sans déclaration.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_written_gives_the_vault_its_state_back() {
    use std::os::unix::fs::PermissionsExt;
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "a", "sentinelle-a").unwrap();
    let folder = bench.path("minimale");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    // L'utilisateur root passe outre les droits : rien à vérifier alors.
    if fs::write(folder.join("essai"), "").is_err() {
        bench.save_secret(&doc, "b", "sentinelle-b").unwrap_err();
        assert!(!bench.shell.holds_secret("sentinelle-b"));
        assert!(bench.shell.holds_secret("sentinelle-a"));
    }
    allow(0o700);
}

/// Oublier un secret qui n'a jamais existé ne donne pas d'identité à la collection.
#[test]
fn forgetting_nothing_changes_nothing() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let forget = || {
        let (id, name) = (doc.id.clone(), "jeton".to_owned());
        bench.shell.secret_forget(id, target(""), name)
    };
    forget().unwrap();
    assert!(!bench.path("minimale/iamapi.json").exists());
    bench.save_secret(&doc, "jeton", "sentinelle-j").unwrap();
    forget().unwrap();
    assert_eq!(bench.kept(&collection), []);
}

/// Avec la cible absente, seul le coffre change. Un champ sensible l'impose même si la webview l'oublie.
#[test]
fn a_sensitive_field_imposes_the_vault() {
    let bench = Bench::new();
    let collection = bench.open_fixture("boutique");
    let doc = bench.doc(&collection, "Authentifications/Basic.yml");
    let save = |name: &str, value: &str, field: &str| {
        let field = Some(field.to_owned());
        bench.shell.variable_save(
            doc.id.clone(),
            VariableTarget(None),
            name.to_owned(),
            value.to_owned(),
            false,
            field,
        )
    };
    save("mdp", "sentinelle-mdp", "/http/auth/password").unwrap();
    save("adresse", "sentinelle-publique", "/http/url").unwrap();
    assert!(bench.shell.holds_secret("sentinelle-mdp"));
    let expected = (
        "request/Authentifications/Basic.yml".to_owned(),
        "mdp".to_owned(),
    );
    assert_eq!(bench.kept(&collection), [expected]);
    assert!(!bench.shell.holds_secret("sentinelle-publique"));
}

#[test]
fn the_secrets_of_a_request_never_saved_leave_with_it() {
    let bench = Bench::new();
    let doc = bench.shell.doc_new(None).unwrap();
    let save = bench.shell.variable_save(
        doc.id.clone(),
        VariableTarget(None),
        "j".to_owned(),
        "sentinelle-j".to_owned(),
        true,
        None,
    );
    save.unwrap();
    assert!(bench.shell.holds_secret("sentinelle-j"));
    bench.shell.doc_close(doc.id).unwrap();
    assert!(!bench.shell.holds_secret("sentinelle-j"));
}

/// Poste sans trousseau : rien n'est enregistré tant que l'utilisateur ne donne pas une phrase de passe.
#[test]
fn without_a_keyring_a_passphrase_protects_the_vault() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    let save = |bench: &Bench| {
        bench.shell.variable_save(
            doc.id.clone(),
            target(""),
            "j".to_owned(),
            "sentinelle-j".to_owned(),
            true,
            None,
        )
    };
    assert_eq!(
        vault_state(&bench),
        Vault::Ready,
        "rien à ouvrir, rien à demander"
    );
    let before = fs::read(bench.path("minimale/opencollection.yml")).unwrap();
    assert_eq!(save(&bench).unwrap_err().code, "secrets.no_key");
    assert_eq!(
        fs::read(bench.path("minimale/opencollection.yml")).unwrap(),
        before
    );
    let identity = bench.path("minimale/iamapi.json");
    assert!(!identity.exists(), "un refus n'ajoute rien au dépôt");
    let Vault::Unavailable {
        failure,
        can_create,
    } = vault_state(&bench)
    else {
        panic!()
    };
    assert_eq!(
        (failure.code.as_str(), can_create),
        ("secrets.no_key", true)
    );
    // Une tâche de fond qui demande le coffre ne fait pas oublier le refus : la phrase de passe serait ignorée.
    let asked = bench.shell.vault(|_| Ok(()));
    assert_eq!(asked.unwrap_err().code, "secrets.no_key");

    assert_eq!(
        bench.shell.vault_unlock(String::new()).unwrap_err().code,
        "secrets.no_key"
    );
    bench
        .shell
        .vault_unlock("phrase de passe".to_owned())
        .unwrap();
    assert_eq!(vault_state(&bench), Vault::Ready);
    save(&bench).unwrap();
    assert!(identity.exists());
}

#[test]
fn a_locked_vault_waits_for_its_passphrase() {
    let bench = Bench::with(Ring::absent());
    let collection = bench.open_fixture("minimale");
    let save = |bench: &Bench| {
        let doc = bench.doc(&collection, "Bonjour.yml");
        bench.save_secret(&doc, "j", "sentinelle-j")
    };
    // Le premier refus fait proposer la phrase de passe.
    save(&bench).unwrap_err();
    bench
        .shell
        .vault_unlock("phrase de passe".to_owned())
        .unwrap();
    save(&bench).unwrap();

    let bench = bench.restarted();
    assert_eq!(vault_state(&bench), Vault::Locked);
    assert_eq!(
        save(&bench).unwrap_err().code,
        "secrets.passphrase_required"
    );
    assert!(
        bench.shell.holds_secret("n'importe quoi"),
        "dans le doute, oui"
    );
    assert_eq!(
        bench
            .shell
            .vault_unlock("autre".to_owned())
            .unwrap_err()
            .code,
        "secrets.passphrase_wrong"
    );
    bench
        .shell
        .vault_unlock("phrase de passe".to_owned())
        .unwrap();
    bench.wait(|event| matches!(event, AppEvent::VariablesChanged { .. }).then_some(()));
    assert!(bench.shell.holds_secret("sentinelle-j"));
    assert!(bench.holding("sentinelle").is_empty());
}

/// Le trousseau était en panne, et l'utilisateur vient de le déverrouiller : « Réessayer » l'interroge, au lieu de redire l'échec.
#[test]
fn a_keyring_that_answers_again_opens_the_vault_on_request() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let doc = bench.doc(&collection, "Bonjour.yml");
    bench.save_secret(&doc, "j", "sentinelle-j").unwrap();
    bench.ring.fails(true);
    let bench = bench.restarted();
    let Vault::Unavailable { can_create, .. } = vault_state(&bench) else {
        panic!()
    };
    assert!(!can_create, "une phrase de passe n'ouvrirait pas ce coffre");
    let retry = || bench.shell.vault_unlock(String::new());
    assert_eq!(retry().unwrap_err().code, "secrets.keyring");
    // La collection a fini de se charger, et n'a pas su à qui elle est.
    let space = bench.shell.space(&collection.id).unwrap();
    bench.until(|| space.lock().store.is_some() && Arc::strong_count(&space) == 2);
    assert!(space.lock().owner.is_none());
    bench.ring.fails(false);
    retry().unwrap();
    assert_eq!(vault_state(&bench), Vault::Ready);
    let known = bench.secret(&collection, "collection", "j");
    assert_eq!(known.as_deref(), Some("sentinelle-j"));
}

#[test]
fn the_proxy_password_goes_to_the_vault() {
    let bench = Bench::new();
    let saved = bench
        .shell
        .settings_save(Settings::default(), Some("sentinelle-proxy".to_owned()))
        .unwrap();
    assert!(saved.proxy.has_password);
    assert!(
        bench
            .shell
            .settings_save(Settings::default(), None)
            .unwrap()
            .proxy
            .has_password,
        "inchangé"
    );
    assert!(bench.shell.holds_secret("sentinelle-proxy"));
    assert!(bench.holding("sentinelle").is_empty());
    assert!(
        !bench
            .shell
            .settings_save(Settings::default(), Some(String::new()))
            .unwrap()
            .proxy
            .has_password
    );
    assert!(!bench.shell.holds_secret("sentinelle-proxy"));

    let bench = Bench::with(Ring::absent());
    let refused = bench
        .shell
        .settings_save(Settings::default(), Some("x".to_owned()))
        .unwrap_err();
    assert_eq!(refused.code, Code::SecretsNoKey.as_str());
    assert!(
        !bench.data().join("reglages.json").exists(),
        "rien n'est changé à moitié"
    );
}

/// Un exemplaire de chaque champ sensible d'une requête, chacun avec sa sentinelle.
fn requests() -> Vec<Value> {
    let auths = [
        json!({ "type": "basic", "username": "u", "password": "sentinelle-basic" }),
        json!({ "type": "bearer", "token": "sentinelle-bearer" }),
        json!({ "type": "apikey", "key": "k", "value": "sentinelle-apikey" }),
        json!({ "type": "digest", "password": "sentinelle-digest" }),
        json!({ "type": "wsse", "password": "sentinelle-wsse" }),
        json!({ "type": "ntlm", "password": "sentinelle-ntlm" }),
        json!({ "type": "awsv4", "secretAccessKey": "sentinelle-aws", "sessionToken": "sentinelle-aws2" }),
        json!({ "type": "oauth1", "consumerSecret": "sentinelle-o1", "accessToken": "sentinelle-o2",
            "accessTokenSecret": "sentinelle-o3", "privateKey": { "type": "text", "value": "sentinelle-o4" } }),
        json!({ "type": "oauth2", "credentials": { "clientSecret": "sentinelle-oa" },
            "resourceOwner": { "password": "sentinelle-ob" } }),
        json!({ "type": "maison", "cle": "sentinelle-inconnu" }),
    ];
    let auths = auths
        .map(|auth| json!({ "info": { "type": "http" }, "http": { "url": "/", "auth": auth } }));
    let headers = json!([
        { "name": "Authorization", "value": "sentinelle-h1" },
        { "name": "Proxy-Authorization", "value": "sentinelle-h2" },
        { "name": "Cookie", "value": "a=sentinelle-h3" },
    ]);
    let variables = json!([{ "name": "v", "secret": true, "value": "sentinelle-v1" }]);
    let headers = json!({ "info": { "type": "http" }, "http": { "headers": headers }, "runtime": { "variables": variables } });
    auths.into_iter().chain([headers]).collect()
}

/// Même chose pour la collection et un environnement.
fn parents() -> [(&'static str, Value); 2] {
    let secret = |value: &str| json!([{ "name": "v", "secret": true, "value": value }]);
    let certificate = |value: &str| json!([{ "domain": "x", "passphrase": value }]);
    let proxy = json!({ "config": { "auth": { "password": "sentinelle-proxy" } } });
    let request = json!({ "auth": { "type": "bearer", "token": "sentinelle-col" }, "variables": secret("sentinelle-v2") });
    let config = json!({ "proxy": proxy, "clientCertificates": certificate("sentinelle-cert") });
    let environment = json!({ "variables": secret("sentinelle-v3"), "clientCertificates": certificate("sentinelle-cert2") });
    [
        ("", json!({ "config": config, "request": request })),
        ("environments/Recette.yml", environment),
    ]
}

/// Tape chaque exemplaire dans un document de la collection, et vérifie que l'enregistrer est refusé.
fn type_everything(bench: &Bench) -> usize {
    let collection = bench.open_fixture("boutique");
    let tree = bench.shell.collection_tree(collection.id.clone()).unwrap();
    let paths = tree
        .iter()
        .filter(|node| node.kind == NodeKind::Http)
        .map(|node| node.path.0.as_str());
    let requests = requests().into_iter();
    let everything = paths.zip(requests).chain(parents()).collect::<Vec<_>>();
    let mut fields = 0;
    for (path, content) in everything {
        let clear = sensitive::in_clear(&content);
        assert!(!clear.is_empty(), "{content}");
        fields += clear.len();
        let doc = bench.doc(&collection, path);
        let (revision, draft) = bench.confide(&doc, Content::Value { value: content });
        assert_eq!(
            draft.state,
            DocState::Draft,
            "un brouillon n'est jamais refusé"
        );
        let refused = bench.save(&doc, revision).unwrap_err();
        let expected = ("ui.secret_in_clear", Some(clear[0].clone()));
        assert_eq!((refused.code.as_str(), refused.field), expected, "{path}");
        let shown = bench.shell.doc_read(doc.id.clone()).unwrap();
        let shown = serde_json::to_string(&shown).unwrap();
        assert!(!shown.contains("sentinelle"), "{shown}");
    }
    fields
}

/// Le critère de D-SEC-01 : une sentinelle tapée dans chaque champ sensible n'est écrite nulle part.
#[test]
fn a_sentinel_typed_in_every_sensitive_field_is_written_nowhere() {
    let bench = Bench::new();
    assert_eq!(type_everything(&bench), 25);
    // Une erreur JavaScript peut citer ce que l'utilisateur vient de taper.
    let message = "TypeError: sentinelle-bearer, sentinelle-v2 et a=sentinelle-h3";
    bench.shell.error_log(message.to_owned()).unwrap();
    let journal = fs::read_to_string(bench.data().join("journal.txt")).unwrap();
    assert!(journal.contains("TypeError: •••"), "{journal}");
    assert!(
        bench.holding("sentinelle").is_empty(),
        "{:?}",
        bench.holding("sentinelle")
    );
}

/// Ni au coffre, ni dans un fichier : l'utilisateur le sait avant de fermer, et doit ressaisir ensuite.
#[test]
fn values_kept_in_memory_only_are_never_lost_silently() {
    let bench = Bench::new();
    assert!(bench.shell.may_close());
    type_everything(&bench);
    assert!(!bench.shell.may_close());
    assert_eq!(bench.desk.questions.lock().unwrap().len(), 1);
    *bench.desk.accepts.lock().unwrap() = true;
    assert!(bench.shell.may_close());

    let bench = bench.restarted();
    assert_eq!(bench.startup.session.tabs.len(), 13);
    for tab in &bench.startup.session.tabs {
        let doc = bench.shell.doc_read(tab.doc.clone()).unwrap();
        assert_eq!(doc.issues[0].code, "ui.secret_lost", "{:?}", doc.path);
        let refused = bench.save(&doc, doc.revision).unwrap_err();
        assert_eq!(refused, doc.issues[0]);
    }
    assert!(bench.shell.may_close(), "plus rien à perdre");
}

/// `clipboard_write` n'interdit l'historique que pour un secret, ou si la webview le demande.
#[test]
fn a_copied_secret_stays_out_of_the_history() {
    let bench = Bench::new();
    let collection = bench.open_fixture("minimale");
    let file = bench.path("minimale/Bonjour.yml");
    let text = fs::read_to_string(&file).unwrap();
    let clear = "\n  headers:\n    - name: Authorization\n      value: Bearer ecrit-en-clair\n    - name: Cookie\n      \
        value: session=biscuit-4c1; lang=fr\n\nsettings";
    fs::write(&file, text.replace("\n\nsettings", clear)).unwrap();
    bench.doc(&collection, "Bonjour.yml");
    // Le jeton ou le cookie, choisis seuls dans la vue de conflit.
    bench
        .shell
        .error_log("TypeError: seul ecrit-en-clair".to_owned())
        .unwrap();
    let journal = fs::read_to_string(bench.data().join("journal.txt")).unwrap();
    assert!(journal.contains("seul •••"), "{journal}");
    for (text, sensitive) in [
        ("banal", false),
        ("banal", true),
        ("Bearer ecrit-en-clair", false),
        ("ecrit-en-clair", false),
        ("biscuit-4c1", false),
        ("fr", false),
    ] {
        bench
            .shell
            .clipboard_write(text.to_owned(), sensitive)
            .unwrap();
    }
    let hidden: Vec<_> = bench
        .desk
        .copied
        .lock()
        .unwrap()
        .iter()
        .map(|(_, hidden)| *hidden)
        .collect();
    assert_eq!(hidden, [false, true, true, true, true, false]);
}

/// Tapé pour un proxy, son mot de passe ne part pas chez un autre : une fenêtre compromise changerait l'hôte sans le connaître.
#[test]
fn the_proxy_password_does_not_follow_a_new_address() {
    let at = |host: &str, username: &str| Settings {
        proxy: ProxySettings {
            mode: ProxyMode::Manual,
            host: host.to_owned(),
            username: username.to_owned(),
            ..ProxySettings::default()
        },
        ..Settings::default()
    };
    let bench = Bench::new();
    let save = |settings, password: Option<&str>| {
        let saved = bench
            .shell
            .settings_save(settings, password.map(str::to_owned));
        saved.unwrap().proxy.has_password
    };
    assert!(save(at("proxy.test", "ada"), Some("sentinelle-proxy")));
    assert!(save(at("PROXY.test ", "bob"), None), "le même proxy");
    assert!(!save(at("pirate.test", "bob"), None));
    assert!(!bench.shell.holds_secret("sentinelle-proxy"));
    assert!(!save(at("proxy.test", "ada"), None), "revenu, il se retape");
}
