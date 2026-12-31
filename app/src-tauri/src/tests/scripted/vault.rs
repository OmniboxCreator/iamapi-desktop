//! `pm.vault` : un script importé range un jeton au coffre de ce poste. La question porte sur le secret, puis sur ses serveurs.

use super::*;

const TOKEN: &str = "vault_token";

fn imported(proxy: &Server) -> (Bench, Collection) {
    let bench = Bench::new();
    through(&bench, proxy);
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/postman/vault.json");
    let plan = bench.pick_file(&file, None, "");
    let imported = bench.apply(&plan).unwrap().unwrap();
    let collection = bench.collection(&imported.collection);
    let doc = bench.doc(&collection, "Comptes.yml");
    bench.fill(&doc, "", "vault_client_secret", "S3cret-du-client");
    trust(&bench, &collection);
    (bench, collection)
}

#[test]
fn a_token_kept_by_a_script_is_asked_once_and_serves_the_next_sends() {
    let proxy = Server::new(openam);
    let (bench, collection) = imported(&proxy);
    let exchange = play(&bench, &collection, "Comptes.yml").unwrap();
    assert!(exchange.checks.iter().all(|one| one.failure.is_none()));
    assert!(proxy.next().ends_with("client_secret=S3cret-du-client"));
    let sent = proxy.next();
    assert!(sent.contains("Bearer jeton-de-recette"), "{sent}");
    let asked = questions(&bench);
    assert_eq!(asked.len(), 3, "{asked:#?}");
    for (question, named) in asked
        .iter()
        .zip(["http://openam.test", TOKEN, "http://api.test"])
    {
        assert!(question.contains(named), "{named} : {question}");
        assert!(!question.contains("jeton-de-recette"), "{question}");
    }
    let kept = || bench.secret(&collection, "collection", TOKEN);
    assert_eq!(kept().as_deref(), Some("jeton-de-recette"));

    // Rangé, il sert sans rien demander, et le script n'a plus rien à faire.
    play(&bench, &collection, "Comptes.yml").unwrap();
    assert!(proxy.next().starts_with("GET http://api.test/comptes "));
    assert!(proxy.got_nothing() && questions(&bench).is_empty());

    // L'utilisateur donne sa propre valeur : c'est elle qui part, rien de ce qu'un script a écrit ne la cache.
    let doc = bench.doc(&collection, "Comptes.yml");
    bench.fill(&doc, "", TOKEN, "jeton-de-ma-main");
    while !proxy.got_nothing() {
        proxy.next();
    }
    let _ = play(&bench, &collection, "Comptes.yml");
    let sent = proxy.next();
    assert!(sent.contains("Bearer jeton-de-ma-main"), "{sent}");
}

#[test]
fn a_renewed_token_goes_only_where_scripts_may_talk() {
    let proxy = Server::new(openam);
    let (bench, collection) = imported(&proxy);
    play(&bench, &collection, "Comptes.yml").unwrap();
    questions(&bench);

    // Effacé puis renouvelé : son serveur est accepté pour les scripts, rien n'est à redemander.
    play(&bench, &collection, "Oublier.yml").unwrap();
    assert_eq!(bench.secret(&collection, "collection", TOKEN), None);
    play(&bench, &collection, "Comptes.yml").unwrap();
    assert!(questions(&bench).is_empty());

    // Retiré des serveurs des scripts, il se redemande à la prochaine valeur qu'un script range : elle peut venir d'un autre secret.
    let id = collection.id.clone();
    let rows = bench.shell.secret_servers(id.clone()).unwrap();
    let is_ours = |one: &AllowedServer| one.scope == "scripts" && one.server == "http://api.test";
    let rank = rows.iter().position(is_ours).unwrap();
    let revoked = bench
        .shell
        .server_revoke(id, rank.try_into().unwrap(), rows[rank].clone());
    revoked.unwrap();
    play(&bench, &collection, "Oublier.yml").unwrap();
    play(&bench, &collection, "Comptes.yml").unwrap();
    let asked = questions(&bench);
    assert!(
        asked.len() == 1 && asked[0].contains("http://api.test"),
        "{asked:#?}"
    );
    // La question valait pour tous les scripts : leur liste a retrouvé ce serveur.
    let rows = bench.shell.secret_servers(collection.id.clone()).unwrap();
    assert!(rows.iter().any(is_ours));
}

#[test]
fn a_refused_secret_stops_the_send_and_changes_nothing() {
    let proxy = Server::new(openam);
    let (bench, collection) = imported(&proxy);
    // Le serveur du jeton est déjà accepté : le refus porte sur le secret.
    let space = bench.shell.space(&collection.id).unwrap();
    let server = "http://openam.test";
    assert!(
        bench
            .shell
            .agree_script_server(&space, "ui.scripts.server_question", server)
            .unwrap()
    );
    questions(&bench);
    accept(&bench, false);
    let refused = play(&bench, &collection, "Comptes.yml").unwrap_err();
    assert_eq!(refused.code, "ui.scripts.secret_refused", "{refused:?}");
    assert_eq!(refused.params["secret"], TOKEN);
    assert_eq!(questions(&bench).len(), 1);
    assert!(proxy.next().starts_with("POST http://openam.test/"));
    assert!(proxy.got_nothing());
    assert_eq!(bench.secret(&collection, "collection", TOKEN), None);
}

/// Tu par le script qui l'appelle, le refus arrête quand même tout l'envoi.
#[test]
fn a_secret_refused_to_a_called_request_stops_the_caller() {
    let proxy = Server::new(openam);
    let writes = script("before-request", "await bru.setSecretVar('jeton', 'neuf')");
    let calls = script(
        "before-request",
        "try { await bru.runRequest('ecrit') } catch {}",
    );
    let files = [
        ("me.yml", &*request("GET", "http://api.test/me", &calls)),
        (
            "ecrit.yml",
            &*request("GET", "http://api.test/ecrit", &writes),
        ),
    ];
    let (bench, collection) = opened(&proxy, &files);
    trust(&bench, &collection);
    accept(&bench, false);
    let refused = play(&bench, &collection, "me.yml").unwrap_err();
    assert_eq!(refused.code, "ui.scripts.secret_refused", "{refused:?}");
    assert!(proxy.got_nothing());
    let kept = bench.secret(&collection, "collection", "jeton");
    assert_eq!(kept.as_deref(), Some(SECRET));
}

/// Renommée dans un brouillon, la variable garde sa place au coffre jusqu'à l'enregistrement : c'est là que le script écrit.
#[test]
fn a_secret_renamed_in_a_draft_is_written_at_its_place() {
    let proxy = Server::new(openam);
    let own = "  variables:\n    - name: cle\n      secret: true\n";
    let code = "await bru.setSecretVar('cle_neuve', 'jeton-de-recette')";
    let me = script("before-request", code).replace("runtime:\n", &format!("runtime:\n{own}"));
    let me = request("GET", "http://api.test/{{cle_neuve}}", &me);
    let (bench, collection) = opened(&proxy, &[("me.yml", &*me)]);
    trust(&bench, &collection);
    let doc = bench.doc(&collection, "me.yml");
    bench.save_own_secret(&doc, "cle", "ancienne");
    let doc = bench.shell.doc_read(doc.id).unwrap();
    bench.edit(&doc, |value| {
        value["runtime"]["variables"][0]["name"] = "cle_neuve".into();
    });
    play(&bench, &collection, "me.yml").unwrap();
    assert!(
        proxy
            .next()
            .starts_with("GET http://api.test/jeton-de-recette ")
    );
    let kept = |name: &str| bench.secret(&collection, "request/me.yml", name);
    assert_eq!(kept("cle").as_deref(), Some("jeton-de-recette"));
    assert_eq!(kept("cle_neuve"), None);
}
