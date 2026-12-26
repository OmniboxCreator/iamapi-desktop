use super::server::{KV1, KV2};
use super::*;
use crate::net::tests::servers::{answering, next, secure, serve};
use crate::request::{ManualProxy, ProxyKind, ProxyMethod};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

const LOOK_UP: &str = "GET /v1/auth/token/lookup-self";
const LOG_IN: &str = "POST /v1/auth/approle/login";

/// Un seul appel par chemin, tel que la collection l'écrit. OpenBao ne dit pas d'où vient une réponse sans version : il faut
/// lui demander si c'est bien d'un moteur KV.
#[tokio::test]
async fn both_engines_are_read_with_one_call_for_each_path() {
    for mut vault in Vault::both().await {
        let station = Station::with_token(&vault);
        assert_eq!(station.read("secret/data/boutique").await.unwrap(), KV2);
        assert_eq!(
            vault.lines(),
            [LOOK_UP, "GET /v1/secret/data/boutique"],
            "le jeton une fois, puis le chemin"
        );
        assert_eq!(station.read("kv1/boutique").await.unwrap(), KV1);
        let mut expected = vec!["GET /v1/kv1/boutique"];
        if vault.is_openbao {
            expected.push("GET /v1/sys/internal/ui/mounts/kv1/boutique");
        }
        assert_eq!(vault.lines(), expected);
        // Nombres et objets tels que le serveur les écrit.
        let numbers = station.read("secret/data/nombres").await.unwrap();
        let expected =
            r#"{"grand":123456789012345680000,"objet":{"a":[1,true,null]},"texte":"é\"x"}"#;
        assert_eq!(numbers, expected);
        // KV 1 rend tout ce qu'il garde, même au format de KV 2 : Bruno n'y lit que `data`. Un bail n'y change rien.
        let whole = station.read("kv1/avec-data").await.unwrap();
        assert_eq!(whole, r#"{"autre":"a","data":{"cle":"valeur-dedans"}}"#);
        let leased = station.read("bail/boutique").await.unwrap();
        assert_eq!(leased, r#"{"cle":"valeur-bail"}"#);
    }
}

/// Bruno colle le chemin à l'adresse du serveur : ces écritures y mènent au même secret.
#[tokio::test]
async fn a_path_may_start_with_a_slash_be_encoded_or_choose_a_version() {
    let mut vault = Vault::new().await;
    let station = Station::with_token(&vault);
    for (location, value, line) in [
        ("/secret/data/boutique", KV2, "secret/data/boutique"),
        (" secret/data/boutique ", KV2, "secret/data/boutique"),
        ("secret/data/avec espace", KV2, "secret/data/avec%20espace"),
        (
            "secret/data/avec%20espace",
            KV2,
            "secret/data/avec%20espace",
        ),
        (
            "secret/data/versions?version=1",
            r#"{"cle":"valeur-v1"}"#,
            "secret/data/versions?version=1",
        ),
    ] {
        station.reader.forget();
        assert_eq!(station.read(location).await.unwrap(), value, "{location}");
        assert_eq!(vault.lines()[1..], [format!("GET /v1/{line}")]);
    }
}

#[tokio::test]
async fn a_path_copied_without_its_data_part_is_completed() {
    for (location, completed) in [
        ("secret/boutique", "GET /v1/secret/data/boutique"),
        ("equipe/kv/boutique", "GET /v1/equipe/kv/data/boutique"),
        (
            "secret/app/data/config",
            "GET /v1/secret/data/app/data/config",
        ),
    ] {
        for is_limited in [false, true] {
            for mut vault in Vault::both().await {
                if is_limited {
                    vault.limit();
                }
                let station = Station::with_token(&vault);
                assert_eq!(station.read(location).await.unwrap(), KV2, "{location}");
                assert_eq!(vault.lines().last().unwrap(), completed);
            }
        }
    }
}

/// Un jeton qui ne lit que ses secrets : ni lui-même, ni les autres moteurs du serveur.
#[tokio::test]
async fn a_token_with_the_fewest_rights_is_enough() {
    for vault in Vault::both().await {
        vault.restrict();
        let station = Station::with_token(&vault);
        assert_eq!(station.read("secret/data/boutique").await.unwrap(), KV2);
        assert_eq!(station.read("kv1/boutique").await.unwrap(), KV1);
        assert_eq!(station.read("secret/boutique").await.unwrap(), KV2);
        let denied = station.read("secret/data/interdit").await;
        assert_eq!(denied, Err("external.denied".to_owned()));
    }
}

#[tokio::test]
async fn each_refusal_has_its_own_cause() {
    for vault in Vault::both().await {
        let station = Station::with_token(&vault);
        for (location, expected) in [
            ("secret/data/absent", "external.missing"),
            ("secret/data/efface", "external.missing"),
            ("nulle/part", "external.missing"),
            ("secret/data/interdit", "external.denied"),
        ] {
            let read = station.read(location).await;
            assert_eq!(read, Err(expected.to_owned()), "{location}");
        }
        let station = Station::new(account("atelier", &vault.address, Login::Token), SENTINEL);
        let unknown = station.read("secret/data/boutique").await;
        assert_eq!(unknown, Err("external.token".to_owned()));
        vault.seal();
        let station = Station::with_token(&vault);
        let sealed = station.read("secret/data/boutique").await;
        assert_eq!(sealed, Err("external.sealed".to_owned()));
    }
}

/// `auth/token/lookup-self` rend le jeton de l'utilisateur : une collection hostile l'enverrait où elle veut.
#[tokio::test]
async fn only_a_kv_engine_is_read() {
    for mut vault in Vault::both().await {
        let station = Station::with_token(&vault);
        station.read("secret/data/boutique").await.unwrap();
        vault.lines();
        for (location, expected) in [
            ("auth/token/lookup-self", "external.engine"),
            ("sys/health", "external.engine"),
            ("identity/oidc/token/r", "external.engine"),
            ("cubbyhole/x", "external.engine"),
            ("secret/../auth/token/lookup-self", "external.location"),
            ("/auth/token/lookup-self", "external.engine"),
            ("%61uth/token/lookup-self", "external.engine"),
            ("secret/%2e%2e/auth/token/lookup-self", "external.location"),
            ("secret%2F..%2Fauth/token/lookup-self", "external.location"),
            ("//secret/data/x", "external.location"),
            ("secret/data/x?list=true", "external.location"),
            ("secret/data/x?version=1&list=true", "external.location"),
            ("secret/data/x?version=", "external.location"),
            ("secret/data/%FF", "external.location"),
            ("secret/./x", "external.location"),
            ("secret//x", "external.location"),
            ("", "external.location"),
        ] {
            let read = station.read(location).await;
            assert_eq!(read, Err(expected.to_owned()), "{location}");
        }
        assert_eq!(vault.lines(), [""; 0], "rien n'est demandé");
        // Le même, par un espace de noms écrit dans le chemin ; puis un autre moteur.
        for location in [
            "equipe2/auth/token/lookup-self",
            "transit/export/encryption-key/k",
        ] {
            let read = station.read(location).await;
            assert_eq!(read, Err("external.engine".to_owned()), "{location}");
        }
        // Même quand le serveur ne dit pas de quel moteur il s'agit.
        vault.restrict();
        let own = station.read("equipe2/auth/token/lookup-self").await;
        assert_eq!(own, Err("external.engine".to_owned()));
        // Vault garde les espaces de noms pour sa version payante : rien n'y répond.
        let mounts = station.read("equipe2/sys/internal/ui/mounts").await;
        let expected = match vault.is_openbao {
            true => "external.engine",
            false => "external.missing",
        };
        assert_eq!(mounts, Err(expected.to_owned()));
    }
}

/// Ce qui changerait l'adresse n'est qu'un nom.
#[tokio::test]
async fn a_path_cannot_reach_another_address() {
    let mut vault = Vault::new().await;
    let station = Station::with_token(&vault);
    let location = "secret/data/a%3Flist=true#b/%252e%252e/c d/é/100%";
    let absent = station.read(location).await;
    assert_eq!(absent, Err("external.missing".to_owned()));
    let expected = "GET /v1/secret/data/a%3Flist%3Dtrue%23b/%252e%252e/c%20d/%C3%A9/100%25";
    assert_eq!(vault.lines()[1], expected);
}

fn user(mount: Option<&str>, username: &str) -> Login {
    Login::UserPass {
        mount: mount.map(str::to_owned),
        username: username.to_owned(),
    }
}

/// Un caractère de contrôle invalide aussi les identifiants qui voyageraient dans le corps JSON.
#[tokio::test]
async fn control_characters_stop_login_before_any_contact() {
    let mut vault = Vault::new().await;
    let ldap = Login::Ldap {
        mount: None,
        username: "ada".to_owned(),
    };
    for (login, control) in [
        (Login::Token, '\n'),
        (app_role(), '\r'),
        (user(None, "ada"), '\t'),
        (ldap, '\u{85}'),
    ] {
        let account = account("atelier", &vault.address, login);
        let station = Station::new(account, &format!("{SENTINEL}{control}suite"));
        let refused = station.read("secret/data/boutique").await;
        assert_eq!(refused, Err("external.credential".to_owned()));
        assert!(vault.lines().is_empty());
    }
}

#[tokio::test]
async fn each_login_sends_its_own_secret_once() {
    for mut vault in Vault::both().await {
        for (login, secret, line, body) in [
            (
                app_role(),
                SECRET_ID,
                LOG_IN,
                r#"{"role_id":"role-id","secret_id":"secret-id-de-ce-poste"}"#,
            ),
            (
                user(None, "ada"),
                PASSWORD,
                "POST /v1/auth/userpass/login/ada",
                r#"{"password":"mot-de-passe-de-ce-poste"}"#,
            ),
            (
                user(Some("userpass/"), "ATELIER\\ada/../x"),
                PASSWORD,
                "POST /v1/auth/userpass/login/ATELIER%5Cada%2F..%2Fx",
                r#"{"password":"mot-de-passe-de-ce-poste"}"#,
            ),
        ] {
            let mut station = Station::new(account("atelier", &vault.address, login), secret);
            station.server().namespace = Some("equipe".to_owned());
            assert_eq!(station.read("secret/data/boutique").await.unwrap(), KV2);
            station.read("secret/data/nombres").await.unwrap();
            let asked = vault.asked();
            let lines: Vec<_> = asked.iter().map(|asked| &*asked.line).collect();
            assert_eq!(
                lines,
                [
                    line,
                    "GET /v1/secret/data/boutique",
                    "GET /v1/secret/data/nombres"
                ]
            );
            assert_eq!(asked[0].body, body);
            assert_eq!(asked[0].header("X-Vault-Token"), None);
            for one in &asked {
                assert_eq!(one.header("X-Vault-Request"), Some("true"));
                assert_eq!(one.header("X-Vault-Namespace"), Some("equipe"));
            }
            assert!(
                asked[1]
                    .header("X-Vault-Token")
                    .unwrap()
                    .starts_with("hvs.session-")
            );
        }
    }
}

/// LDAP n'est pas monté sur ce serveur : même API, son refus vaut celui d'un mot de passe.
#[tokio::test]
async fn a_refused_login_stops_before_any_secret() {
    for mut vault in Vault::both().await {
        let ldap = Login::Ldap {
            mount: None,
            username: "ada".to_owned(),
        };
        for login in [app_role(), user(None, "ada"), ldap] {
            let station = Station::new(account("atelier", &vault.address, login), SENTINEL);
            let refused = station.read("secret/data/boutique").await;
            assert_eq!(refused, Err("external.login".to_owned()));
            assert_eq!(vault.lines().len(), 1);
        }
    }
}

/// Le serveur ne prévient pas : c'est la lecture suivante qui est refusée.
#[tokio::test]
async fn a_session_that_expires_is_opened_again_once() {
    for mut vault in Vault::both().await {
        let station = Station::new(account("atelier", &vault.address, app_role()), SECRET_ID);
        station.read("secret/data/boutique").await.unwrap();
        vault.expire_all();
        vault.lines();
        assert_eq!(station.read("kv1/boutique").await.unwrap(), KV1);
        let lines = vault.lines();
        let expected = ["GET /v1/kv1/boutique", LOG_IN, "GET /v1/kv1/boutique"];
        assert_eq!(lines[..3], expected);

        // Un jeton n'a rien pour être redemandé : il est relu une fois, car l'utilisateur a pu le changer, puis refusé.
        let station = Station::with_token(&Vault::new().await);
        let mut other = Vault::new().await;
        let mut station = Station {
            accounts: vec![(
                account("atelier", &other.address, Login::Token),
                Some(Secret::new(TOKEN)),
            )],
            ..station
        };
        station.read("secret/data/boutique").await.unwrap();
        other.expire_all();
        other.lines();
        let expired = station.read("kv1/boutique").await;
        assert_eq!(expired, Err("external.token".to_owned()));
        assert_eq!(other.lines(), ["GET /v1/kv1/boutique", LOOK_UP]);
        station.accounts[0].1 = None;
        let forgotten = station.read("kv1/boutique").await;
        assert_eq!(forgotten, Err("external.credential".to_owned()));
    }
}

#[tokio::test]
async fn a_renewable_token_is_renewed_when_half_of_its_life_is_gone() {
    let renew = "POST /v1/auth/token/renew-self";
    for mut vault in Vault::both().await {
        for (own, is_renewed) in [
            (&[("ttl", "20"), ("creation_ttl", "60")][..], true),
            (&[("ttl", "40"), ("creation_ttl", "60")], false),
            (
                &[
                    ("ttl", "20"),
                    ("creation_ttl", "60"),
                    ("renewable", "false"),
                ],
                false,
            ),
            // Dans sa dernière seconde.
            (&[("ttl", "0"), ("creation_ttl", "60")], true),
            // Sans fin.
            (
                &[
                    ("ttl", "0"),
                    ("creation_ttl", "60"),
                    ("expire_time", "null"),
                ],
                false,
            ),
        ] {
            vault.describe_token(own);
            let station = Station::with_token(&vault);
            assert_eq!(station.read("secret/data/boutique").await.unwrap(), KV2);
            let lines = vault.lines();
            assert_eq!(lines[0], LOOK_UP);
            assert_eq!(lines[1] == renew, is_renewed, "{own:?} : {lines:?}");
        }
    }
}

/// Un nœud en attente renvoie vers le nœud actif, qui a une autre adresse.
#[tokio::test]
async fn the_token_only_follows_a_redirection_to_a_known_node() {
    for login in [Login::Token, app_role()] {
        let secret = match login {
            Login::Token => TOKEN,
            _ => SECRET_ID,
        };
        let (mut standby, mut active) = (Vault::new().await, Vault::new().await);
        standby.stand_by(&active.address);
        let mut station = Station::new(account("atelier", &standby.address, login), secret);

        let refused = station.read("secret/data/boutique").await;
        assert_eq!(refused, Err("external.redirect".to_owned()));
        assert_eq!(active.lines(), [""; 0], "ni jeton, ni mot de passe");
        assert_eq!(standby.lines().len(), 1);

        station.server().nodes = vec![active.address.clone()];
        assert_eq!(station.read("secret/data/boutique").await.unwrap(), KV2);
        assert_eq!((standby.lines().len(), active.lines().len()), (2, 2));
    }
    // Le serveur écrit cette adresse : il y mettrait ce qu'il vient de recevoir.
    let vault = Vault::new().await;
    vault.stand_by(&format!("http://{TOKEN}.pirate.test"));
    let refused = Station::with_token(&vault)
        .read("secret/data/boutique")
        .await;
    assert_eq!(refused, Err("external.redirect".to_owned()));
    // Vers lui-même, mais sans fin.
    let mut vault = Vault::new().await;
    vault.stand_by(&vault.address);
    let endless = Station::with_token(&vault)
        .read("secret/data/boutique")
        .await;
    assert_eq!(endless, Err("net.redirect_limit max=3".to_owned()));
    assert_eq!(vault.lines().len(), 4);
}

/// De `https` à `http` sur le même hôte, le jeton partirait en clair.
#[tokio::test]
async fn another_scheme_is_another_server() {
    let vault = Vault::new().await;
    vault.stand_by(&vault.address.replace("http://", "https://"));
    let refused = Station::with_token(&vault)
        .read("secret/data/boutique")
        .await;
    assert_eq!(refused, Err("external.redirect".to_owned()));
}

/// Même avec `--insecure`, ou un certificat accepté pour la requête.
#[tokio::test]
async fn the_certificate_of_the_vault_is_always_checked() {
    let stranger = crate::net::tests::pki::Authority::new("Une autre");
    let (port, mut received) = secure(stranger.identity(&["vault.test"])).await;
    let address = format!("https://vault.test:{port}");
    let mut station = Station::new(account("atelier", &address, Login::Token), TOKEN);
    let refused = station.read("secret/data/boutique").await.unwrap_err();
    assert!(refused.starts_with("net.tls_"), "{refused}");
    assert!(received.try_recv().is_err(), "le jeton est parti");

    // Signé par l'autorité que l'application connaît, il est accepté ; ce serveur-là n'est pas un coffre.
    let own = station.bench.authority.identity(&["vault.test"]);
    let (port, mut received) = secure(own).await;
    station.server().address = format!("https://vault.test:{port}/prefixe/");
    let answered = station.read("secret/data/boutique").await;
    assert_eq!(answered, Err("external.answer".to_owned()));
    let asked = String::from_utf8(next(&mut received).await).unwrap();
    assert!(asked.starts_with("GET /prefixe/v1/auth/token/lookup-self HTTP/1.1\r\n"));
}

#[tokio::test]
async fn the_vault_is_reached_through_the_proxy_of_the_settings() {
    let (port, mut received) =
        answering(|_| b"HTTP/1.1 502 Statut\r\nContent-Length: 0\r\n\r\n".into()).await;
    let mut station = Station::new(account("atelier", "http://vault.test", Login::Token), TOKEN);
    station.defaults.proxy = Proxy::Manual(ManualProxy {
        kind: ProxyKind::Http,
        host: "proxy.test".to_owned(),
        port,
        credentials: None,
        method: ProxyMethod::Basic,
        is_host_secret: false,
        bypass: Vec::new(),
    });
    let read = station.read("secret/data/boutique").await;
    assert_eq!(read, Err("external.status status=502".to_owned()));
    let asked = String::from_utf8(next(&mut received).await).unwrap();
    assert!(asked.starts_with("GET http://vault.test/v1/auth/token/lookup-self HTTP/1.1\r\n"));
}

#[tokio::test]
async fn an_address_that_is_not_one_is_refused_before_any_contact() {
    for address in [
        "",
        "vault.test:8200",
        "ftp://vault.test",
        "http://ada:mdp@vault.test",
        "http://vault.test/?a=b",
        "http://vault.test/#a",
    ] {
        let mut station = Station::new(account("atelier", address, Login::Token), TOKEN);
        let refused = Err("external.address".to_owned());
        assert_eq!(station.read("secret/data/a").await, refused, "{address}");
        station.server().address = "http://vault.test".to_owned();
        station.server().nodes = vec![address.to_owned()];
        assert_eq!(station.read("secret/data/a").await, refused, "{address}");
    }
}

/// Abandonner la lecture ferme la connexion : le serveur le voit.
#[tokio::test]
async fn giving_up_closes_the_connection() {
    let (sender, mut closed) = mpsc::unbounded_channel();
    let (reached, mut is_reached) = mpsc::unbounded_channel();
    let port = serve(move |mut stream| {
        let (sender, reached) = (sender.clone(), reached.clone());
        async move {
            let mut start = [0];
            stream.read_exact(&mut start).await.unwrap();
            reached.send(()).unwrap();
            let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
            let _ = sender.send(());
        }
    })
    .await;
    let address = format!("http://vault.test:{port}");
    let station = Arc::new(Station::new(
        account("atelier", &address, Login::Token),
        TOKEN,
    ));
    let reading = tokio::spawn({
        let station = station.clone();
        async move { station.read("secret/data/boutique").await }
    });
    next(&mut is_reached).await;
    let asked = Instant::now();
    reading.abort();
    assert!(reading.await.unwrap_err().is_cancelled());
    next(&mut closed).await;
    println!("connexion fermée en {:?}", asked.elapsed());
}
