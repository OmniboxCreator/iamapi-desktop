//! Adresse d'une requête : son schéma, ses identifiants, ses paramètres. Rien de ce qui part ne doit changer.

use super::*;

/// Requête `r` de cette adresse, texte ou objet.
fn of(url: Value) -> Plan {
    planned(&with_items(
        json!([{ "name": "r", "request": { "url": url } }]),
    ))
}

fn secrets(plan: &Plan) -> Vec<(&str, &str)> {
    let secrets = plan.secrets.iter();
    let secrets = secrets.map(|(place, secret)| (place.name.as_str(), secret.expose()));
    secrets.collect()
}

/// Le `://` d'un paramètre n'annonce ni un schéma, ni des identifiants.
#[test]
fn an_address_inside_a_parameter_changes_nothing() {
    for url in [
        "{{base}}/invite?callback=http://app.test&email=ada@example.com",
        "http://a.test/invite?callback=http://app.test&email=ada@example.com",
        "a.test/login?redirect=http://a.test/home",
        "a.test:8080/a?next=http://b.test&email=ada@b.test",
        "{{base}}?next=ws://b.test/",
        "{{hote@recette}}/a",
        "{{proto}}://a.test/",
    ] {
        let plan = of(url.into());
        let request = file(&plan, "r.yml");
        assert_eq!(request["http"]["url"], url);
        assert_eq!(request["http"]["auth"], "inherit", "{url}");
        assert_eq!(line(&plan, "r"), (Converted, vec![]), "{url}");
        assert!(plan.secrets.is_empty(), "{url}");
    }
    assert_eq!(
        line(&of("ws://a.test/?next=http://b.test/".into()), "r").1,
        ["import.protocol type=ws"]
    );
}

/// Adresse lue, adresse écrite, authentification, secrets.
type Read = (
    &'static str,
    &'static str,
    Value,
    &'static [(&'static str, &'static str)],
);

fn addresses() -> [Read; 7] {
    let basic =
        |name: &str| json!({ "type": "basic", "username": name, "password": "{{password}}" });
    [
        (
            "admin:m%C3%A9t@localhost:8080/api",
            "localhost:8080/api",
            basic("admin"),
            &[("password", "mét")],
        ),
        (
            "ada:mot@a.test/a?next=http://b.test/",
            "a.test/a?next=http://b.test/",
            basic("ada"),
            &[("password", "mot")],
        ),
        (
            "{{proto}}://ada:mot@{{hote@recette}}/a",
            "{{proto}}://{{hote@recette}}/a",
            basic("ada"),
            &[("password", "mot")],
        ),
        (
            "{{nom:x}}:mot@a.test",
            "a.test",
            basic("{{nom:x}}"),
            &[("password", "mot")],
        ),
        (
            "a.test/?cb=https://alice:mot@b.test/&x=1",
            "a.test/?cb=https://alice:{{password}}@b.test/&x=1",
            "inherit".into(),
            &[("password", "mot")],
        ),
        (
            "a.test/cb?token=abc&next=http://b.test/y",
            "a.test/cb?token={{token}}&next=http://b.test/y",
            "inherit".into(),
            &[("token", "abc")],
        ),
        // Le nom d'une variable ne reprend pas le début de l'adresse, ni son mot de passe.
        (
            "a.test/?cb=https://ada:mot@b.test/token=abc",
            "a.test/?cb=https://ada:{{password}}@b.test/token={{token}}",
            "inherit".into(),
            &[("password", "mot"), ("token", "abc")],
        ),
    ]
}

#[test]
fn credentials_leave_the_address_with_or_without_a_scheme() {
    for (url, written, auth, expected) in addresses() {
        let plan = of(url.into());
        let request = file(&plan, "r.yml");
        assert_eq!(request["http"]["url"], written);
        assert_eq!(request["http"]["auth"], auth, "{url}");
        assert_eq!(secrets(&plan), expected, "{url}");
        assert_eq!(line(&plan, "r"), (Converted, vec![]), "{url}");
    }
}

/// Postman montre l'adresse telle qu'on l'écrit, blancs compris.
#[test]
fn a_secret_with_blanks_is_hidden_to_its_end() {
    let plan = of("http://a.test/p;jsessionid=abc?mon token=de passe en clair&x=1#fin".into());
    assert_eq!(
        file(&plan, "r.yml")["http"]["url"],
        "http://a.test/p;jsessionid={{jsessionid}}?mon token={{mon_token}}&x=1#fin"
    );
    assert_eq!(
        secrets(&plan),
        [("jsessionid", "abc"), ("mon_token", "de passe en clair")]
    );
}

/// Une phrase qui commence par une adresse n'en est pas une.
#[test]
fn a_description_keeps_its_words() {
    let docs = "https://wiki.test puis écrire à ada@b.test";
    let request = json!({ "url": "http://a.test/", "description": docs });
    let plan = planned(&with_items(json!([{ "name": "r", "request": request }])));
    assert_eq!(file(&plan, "r.yml")["docs"], docs);
}

/// Une requête porte souvent le nom de son adresse, même celle qui n'a pas pu être lue.
#[test]
fn a_name_shows_no_end_of_a_secret() {
    let name = "http://a.test/?password=mot de passe&x=1";
    let plan = planned(&with_items(json!([
        { "name": name, "request": null },
        { "name": format!("Voir {name}"), "request": name },
    ])));
    assert_eq!(plan.lines[0].source, "http://a.test/?password=•••&x=1");
    assert_eq!(plan.lines[1].source, "Voir http://a.test/?password=•••&x=1");
}

/// Le SDK de Postman range à part les identifiants d'une adresse, tels qu'elle les écrit.
#[test]
fn credentials_kept_apart_from_the_address_are_taken() {
    let url = |raw: Option<&str>, auth: Value| {
        let mut url =
            json!({ "protocol": "http", "host": ["a", "test"], "path": ["p"], "auth": auth });
        if let Some(raw) = raw {
            url["raw"] = raw.into();
        }
        of(url)
    };
    let ada = |password: &str| json!({ "user": "ada", "password": password });
    let basic = json!({ "type": "basic", "username": "ada", "password": "{{password}}" });
    // Un `/` ou un `@` ne coupe rien : le mot de passe n'est pas remis dans l'adresse.
    for (raw, auth, password) in [
        (Some("http://ada:mot@a.test/p"), ada("mot"), "mot"),
        (Some("http://ada:m%40t@a.test/p"), ada("m%40t"), "m@t"),
        (Some("http://ada:mot@a.test/p"), Value::Null, "mot"),
        (None, ada("mot"), "mot"),
        (None, ada("m%40t/x@y?z"), "m@t/x@y?z"),
    ] {
        let plan = url(raw, auth.clone());
        let request = file(&plan, "r.yml");
        assert_eq!(request["http"]["url"], "http://a.test/p", "{auth}");
        assert_eq!(request["http"]["auth"], basic, "{auth}");
        assert_eq!(secrets(&plan), [("password", password)]);
        assert_eq!(line(&plan, "r"), (Converted, vec![]), "{auth}");
    }
    // `raw` fait foi ; ce qui en diffère se dit.
    for raw in ["http://ada:mot@a.test/p", "http://a.test/p"] {
        let plan = url(Some(raw), ada("autre"));
        assert_eq!(line(&plan, "r").1, ["import.address"], "{raw}");
        assert!(secrets(&plan).iter().all(|(_, secret)| *secret == "mot"));
    }
    let plan = url(None, "ada".into());
    assert_eq!(line(&plan, "r").1, ["import.unreadable name=auth"]);
    for auth in [json!({}), json!({ "user": "", "password": "" })] {
        let plan = url(None, auth);
        assert_eq!(file(&plan, "r.yml")["http"]["auth"], "inherit");
        assert_eq!(line(&plan, "r"), (Converted, vec![]));
    }
}

/// Dans une adresse, un blanc peut suivre la valeur d'un autre paramètre.
#[test]
fn a_pair_after_a_blank_is_hidden_in_an_address() {
    for (url, written) in [
        (
            "http://a.test/?x=1 password =mot",
            "http://a.test/?x=1 password ={{password}}",
        ),
        (
            "http://a.test/?x=token=mot",
            "http://a.test/?x=token={{token}}",
        ),
    ] {
        let plan = of(url.into());
        assert_eq!(file(&plan, "r.yml")["http"]["url"], written);
        assert_eq!(secrets(&plan)[0].1, "mot");
    }
}

/// Les anciennes collections nomment une variable par son `id`.
#[test]
fn a_path_parameter_may_be_named_by_its_id() {
    let plan = of(json!({
        "raw": "http://a.test/:v/:w",
        "variable": [{ "id": "v", "value": "9" }, { "id": "un-uuid", "key": "w", "value": "7" }, { "value": "perdue" }],
    }));
    assert_eq!(
        file(&plan, "r.yml")["http"]["params"],
        json!([{ "name": "v", "value": "9", "type": "path" }, { "name": "w", "value": "7", "type": "path" }])
    );
    assert_eq!(
        line(&plan, "r"),
        (Degraded, vec!["import.unreadable name=variable".to_owned()])
    );
}
