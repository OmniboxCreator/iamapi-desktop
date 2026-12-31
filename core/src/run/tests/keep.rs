//! `bru.setSecretVar` pendant un envoi : le coffre change, et la suite de l'envoi lit la valeur neuve.

use super::called::{Bench, text};
use super::scripts::scripted;
use super::*;

const NEW: &str = "bru.setSecretVar('cle', 'jeton-tout-neuf')";

/// Collection dont le secret `cle` vaut `ancienne-valeur`, et qui joue `me.yml` puis ce que ses scripts ont dit.
async fn played(files: &[(&str, Value)]) -> ((Bench, tempfile::TempDir), Played, Vec<String>) {
    let mut source = Memory::default()
        .file(
            "opencollection.yml",
            declaring(&[hidden("cle"), hidden("vide")]),
        )
        .with_secret("collection", "cle", "ancienne-valeur");
    for (path, file) in files {
        source = source.file(path, file.clone());
    }
    let (bench, folder) = Bench::new(source);
    let played = bench.send("me.yml", Session::default()).await;
    let told = bench.told();
    ((bench, folder), played, told)
}

fn kept(bench: &Bench, scope: &str, name: &str) -> Option<String> {
    let source = bench.source.lock().unwrap();
    let place = (scope.to_owned(), name.to_owned());
    source.secrets.get(&place).cloned()
}

/// Le jeton renouvelé par un script sert à la ligne suivante, à la requête, au script d'après et à l'envoi suivant.
#[tokio::test]
async fn a_secret_written_by_a_script_serves_at_once_and_stays() {
    let (port, received) = serve(ok);
    let before = format!(
        "console.log(bru.getSecretVar('cle') === 'ancienne-valeur', bru.getSecretVar('vide'));
        await {NEW};
        await bru.setSecretVar('vide', {{ a: 1 }});
        console.log(bru.getSecretVar('cle') === 'jeton-tout-neuf', bru.getCollectionVar('cle').length, bru.interpolate('<{{{{cle}}}}>').length);
        console.log(bru.getSecretVar('cle'), bru.getSecretVar('vide'));"
    );
    let after =
        "console.log(req.getHeader('X-Cle') === 'jeton-tout-neuf', bru.getSecretVar('cle').length);
        await bru.deleteSecretVar('vide'); console.log(bru.getSecretVar('vide'));";
    let mut request = scripted(
        &format!("http://127.0.0.1:{port}/"),
        &[("before-request", &*before), ("after-response", after)],
    );
    request["http"]["headers"] = json!([{"name": "X-Cle", "value": "{{cle}}"}]);
    let ((bench, _folder), played, told) = played(&[("me.yml", request)]).await;
    let expected = [
        "true undefined",
        "true 15 17",
        "••• •••",
        "true 15",
        "undefined",
    ];
    assert_eq!(told, expected);
    let sent = text(received.recv().unwrap()).to_lowercase();
    assert!(sent.contains("\r\nx-cle: jeton-tout-neuf\r\n"), "{sent}");
    assert_eq!(
        kept(&bench, "collection", "cle").as_deref(),
        Some("jeton-tout-neuf")
    );
    assert_eq!(kept(&bench, "collection", "vide"), None);
    // Rien dans la session des scripts : elle cacherait ce que l'utilisateur saisirait ensuite.
    let source = &mut *bench.source.lock().unwrap();
    let place = ("collection".to_owned(), "cle".to_owned());
    source.secrets.insert(place, "saisie-ensuite".to_owned());
    let mut context = source.load("z.yml", "", &get("http://h/{{cle}}"));
    context.resume(&played.session);
    let next = prepared(&context);
    assert_eq!(next.resolved.url, "http://h/saisie-ensuite");
    // Toujours un secret de la collection, avec ses propres serveurs, et non une valeur des scripts.
    let deliveries = context.deliveries(&next);
    assert_eq!(
        (&*deliveries[0].scope, &*deliveries[0].name),
        ("collection", "cle")
    );
}

/// Ce qu'un script avait mis à la place du secret, dans cet envoi ou un autre, s'efface devant ce que le coffre reçoit.
#[tokio::test]
async fn the_vault_wins_over_what_a_script_had_put_there() {
    let (port, _received) = serve(ok);
    let code = format!(
        "bru.setCollectionVar('cle', 'de-passage'); await {NEW}; console.log(bru.getCollectionVar('cle').length);"
    );
    let at = format!("http://127.0.0.1:{port}/");
    let request = scripted(&at, &[("before-request", &*code)]);
    let ((bench, _folder), sent, told) = played(&[("me.yml", request)]).await;
    assert_eq!(told, ["15"]);
    assert!(sent.answer.is_ok());
    assert!(sent.session.is_empty());

    // Posé par un envoi d'avant : la session de l'application le portait encore.
    let before = scripted(
        &at,
        &[(
            "before-request",
            "bru.setCollectionVar('cle', 'de-passage')",
        )],
    );
    bench.replace("avant.yml", before);
    let session = bench.send("avant.yml", Session::default()).await.session;
    assert!(!session.is_empty());
    let after = bench.send("me.yml", session).await.session;
    let next = bench.next("http://h/{{cle}}", &after);
    assert_eq!(next.resolved.url, "http://h/jeton-tout-neuf");
}

/// Une requête appelée change un secret de son dossier et un de la collection : celle qui l'appelle relit le sien, pas l'autre.
#[tokio::test]
async fn a_called_request_hands_over_the_secrets_it_changed() {
    let (port, received) = serve(ok);
    let at = format!("http://127.0.0.1:{port}/");
    let folder = json!({"request": {"variables": [hidden("cle")]}});
    let login = format!("await {NEW}; await bru.setSecretVar('vide', 'remplie-ici');");
    let caller = "await bru.runRequest('auth/login');
        console.log(bru.getSecretVar('cle') === 'ancienne-valeur', bru.getSecretVar('vide') === 'remplie-ici');";
    let files = [
        ("auth/folder.yml", folder),
        (
            "auth/login.yml",
            scripted(&at, &[("before-request", &*login)]),
        ),
        (
            "me.yml",
            scripted(&format!("{at}{{{{vide}}}}"), &[("before-request", caller)]),
        ),
    ];
    let ((bench, _folder), _, told) = played(&files).await;
    assert_eq!(told, ["true true"]);
    received.recv().unwrap();
    let sent = text(received.recv().unwrap());
    assert!(sent.starts_with("GET /remplie-ici "), "{sent}");
    assert_eq!(
        kept(&bench, "folder/auth", "cle").as_deref(),
        Some("jeton-tout-neuf")
    );
    assert_eq!(
        kept(&bench, "collection", "cle").as_deref(),
        Some("ancienne-valeur")
    );
}

/// Un nom que la collection ne dit pas secret, une valeur absente ou démesurée, un refus : rien ne change, et le script le sait.
#[tokio::test]
async fn what_cannot_be_kept_is_an_error_and_changes_nothing() {
    let (port, _received) = serve(ok);
    let code = "const says = (error) => console.log(error.message.slice(0, 40));
        await bru.setSecretVar('inconnu', 'x').catch(says);
        for (const wrong of [undefined, null, () => 1, { toJSON: () => undefined }]) await bru.setSecretVar('cle', wrong).catch(says);
        await bru.setSecretVar('cle', 'x'.repeat(70000)).catch(says);
        await bru.setSecretVar('cle', 'refusee').catch(says);
        console.log(bru.getSecretVar('cle') === 'ancienne-valeur');";
    let request = scripted(
        &format!("http://127.0.0.1:{port}/"),
        &[("before-request", code)],
    );
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .file("me.yml", request)
        .with_secret("collection", "cle", "ancienne-valeur");
    let (mut bench, _folder) = Bench::new(source);
    bench.refused = Some("cle".into());
    bench.send("me.yml", Session::default()).await;
    let told = bench.told();
    let expected = [
        "« inconnu » n'est pas un secret que cett",
        "Expected a secret value",
        "Expected a secret value",
        "Expected a secret value",
        "Expected a secret value",
        "Le script a écrit plus de 64 Kio dans de",
        "Un script veut changer le secret « cle »",
        "true",
    ];
    assert_eq!(told, expected);
    assert_eq!(
        kept(&bench, "collection", "cle").as_deref(),
        Some("ancienne-valeur")
    );
}

/// Déclaré dans l'environnement parent, il garde cette place, donc les serveurs acceptés pour elle.
#[tokio::test]
async fn a_secret_of_a_parent_environment_keeps_its_place() {
    let parent = environment(&[hidden("cle")]);
    let child = json!({"extends": "base", "variables": []});
    let request = scripted("http://ailleurs.test/{{cle}}", &[("before-request", NEW)]);
    let source = Memory::default()
        .file("environments/base.yml", parent)
        .file("environments/essai.yml", child)
        .with_secret("environment/base", "cle", "ancienne-valeur");
    let mut context = source.scripted("me.yml", "essai", &request);
    let (bench, _folder) = Bench::new(source);
    let mut hooks = context.hooks(crate::i18n::Lang::Fr).unwrap().unwrap();
    let (session, runs) = (std::sync::Mutex::default(), Runs::default());
    let outside = bench.outside(&session, &runs);
    let runner = crate::script::Runner::with_program(PathBuf::new());
    assert!(
        hooks
            .before(&mut context, runner, &outside, |_| ())
            .await
            .unwrap()
    );
    let next = prepared(&context);
    assert_eq!(next.resolved.url, "http://ailleurs.test/jeton-tout-neuf");
    let deliveries = context.deliveries(&next);
    assert_eq!(deliveries[0].scope, "environment/base");
}

/// Sous le même nom, un secret externe plus proche est celui que le script lit : il ne s'écrit pas, et rien ne change dans son dos.
#[tokio::test]
async fn an_external_secret_of_the_same_name_is_never_written() {
    let external = json!({"type": "hashicorp-vault-server", "variables": [{"name": "cle", "path": "secret/data/a"}]});
    let mut outside = environment(&[]);
    outside["externalSecrets"] = external;
    let code = format!("await {NEW}.catch((error) => console.log(error.message.slice(0, 12)));");
    let request = scripted("http://ailleurs.test/", &[("before-request", &*code)]);
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .file("environments/essai.yml", outside)
        .with_secret("collection", "cle", "ancienne-valeur");
    let mut context = source.scripted("me.yml", "essai", &request);
    let (bench, _folder) = Bench::new(source);
    let mut hooks = context.hooks(crate::i18n::Lang::Fr).unwrap().unwrap();
    let (session, runs) = (std::sync::Mutex::default(), Runs::default());
    let outside = bench.outside(&session, &runs);
    let runner = crate::script::Runner::with_program(PathBuf::new());
    let told = std::cell::RefCell::new(Vec::new());
    let note = |outcome: &crate::script::Outcome| {
        let lines = outcome.journal.iter().map(|line| line.text.clone());
        told.borrow_mut().extend(lines);
    };
    let done = hooks.before(&mut context, runner, &outside, note).await;
    assert!(done.unwrap());
    assert_eq!(told.into_inner(), ["« cle » n'es"]);
    assert_eq!(
        kept(&bench, "collection", "cle").as_deref(),
        Some("ancienne-valeur")
    );
}
