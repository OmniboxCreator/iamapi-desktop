//! L'envoi, une fois tout figé.

use super::*;
use std::sync::Mutex;

#[tokio::test]
async fn a_prepared_request_is_sent_and_its_events_are_reported() {
    let (port, received) = serve(ok);
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("cle")]))
        .file(
            "environments/local.yml",
            environment(&[plain("port", &port.to_string())]),
        )
        .with_secret("collection", "cle", "s3cr3t");
    let mut request = get("127.0.0.1:{{port}}/a?b={{cle}}");
    request["http"]["method"] = "delete".into();
    let context = source.load("r.yml", "local", &request);
    // Changer un fichier maintenant n'y touche plus.
    drop(source);
    let (client, _folder) = client();
    let events = Mutex::new(Vec::new());

    let exchange = prepared(&context)
        .send(&client, None, &|event| events.lock().unwrap().push(event))
        .await
        .unwrap();

    assert_eq!(exchange.response.head.status, 200);
    assert_eq!(std::fs::read(&exchange.response.body.path).unwrap(), b"ok");
    let sent = received.recv_timeout(PATIENCE).unwrap();
    assert!(sent.starts_with(b"DELETE /a?b=s3cr3t HTTP/1.1\r\n"));
    let events = events.into_inner().unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::Response { status: 200, .. }))
    );
}

/// Un secret manquant fait échouer l'envoi en le nommant, jamais partir un texte vide.
#[tokio::test]
async fn missing_variables_are_named_before_any_contact() {
    let (port, received) = serve(ok);
    let long = "x".repeat(100);
    let mut request = get(&format!("http://127.0.0.1:{port}/{{{{cle}}}}/{{{{ b }}}}"));
    request["runtime"] = json!({"variables": [hidden("cle")]});
    request["http"]["body"] = json!({"type": "text", "data": format!("{{{{a\n{long}}}}}")});
    let context = Memory::default().load("r.yml", "", &request);
    let (client, _folder) = client();
    let events = Mutex::new(0);

    let count = |_| *events.lock().unwrap() += 1;
    let sent = prepared(&context).send(&client, None, &count).await;
    let error = sent.err().expect("envoi permis");

    assert_eq!(error.code, Code::RequestMissingVariables);
    let short = &long[..58];
    assert_eq!(error.params["names"], format!("cle,  b , a {short}…"));
    assert_eq!(*events.lock().unwrap(), 0);
    assert!(received.try_recv().is_err());
}

#[test]
fn only_the_first_of_many_missing_names_are_cited() {
    let missing: String = (0..1_000).map(|n| format!("{{{{v{n}}}}}")).collect();
    let context = Memory::default().load("r.yml", "", &get(&format!("http://h/{missing}")));
    let names = request::names(&prepared(&context).resolved.missing);
    assert!(
        names.starts_with("v0, v1, ") && names.ends_with(", v19, …"),
        "{names}"
    );
}

#[tokio::test]
async fn an_empty_address_is_shown_but_never_sent() {
    let context = Memory::default().load("", "", &get(""));
    let prepared = prepared(&context);
    assert_eq!(prepared.resolved.url, "");
    let (client, _folder) = client();
    let refused = prepared.send(&client, None, &|_| {}).await.err().unwrap();
    assert_eq!(refused.code, Code::RequestUrlHost);
}

/// L'hôte peut venir du coffre, seul ou dans une adresse entière, et l'erreur du réseau le cite.
#[tokio::test]
async fn an_error_does_not_name_a_secret_host() {
    let port = closed_port();
    let (client, _folder) = client();
    for (secret, url) in [
        ("127.0.0.1".to_owned(), format!("http://{{{{s}}}}:{port}/")),
        (format!("127.0.0.1:{port}"), "http://{{s}}/".to_owned()),
        (format!("http://127.0.0.1:{port}/api"), "{{s}}/x".to_owned()),
    ] {
        let source = Memory::default()
            .file("opencollection.yml", declaring(&[hidden("s")]))
            .with_secret("collection", "s", &secret);
        let context = source.load("r.yml", "", &get(&url));

        let sent = prepared(&context).send(&client, None, &|_| {}).await;

        let error = sent.err().unwrap();
        assert_eq!(error.code, Code::NetRefused);
        assert_eq!(error.params["host"], "•••", "{url}");
    }
}

/// Le proxy d'une collection qui demande la session : `net` ne cite pas l'hôte qu'il a joint, même à qui envoie sans [`Prepared::send`].
#[tokio::test]
async fn an_agreement_does_not_name_a_secret_proxy() {
    let (client, _folder) = client();
    let config = json!({"hostname": "{{s}}", "port": 3128, "auth": {"username": "negotiate:"}});
    let mut manifest = declaring(&[hidden("s")]);
    manifest["config"] = json!({"proxy": {"inherit": false, "config": config}});
    for secret in ["Relais.Interne.test", "2001:DB8::1"] {
        let source = Memory::default()
            .file("opencollection.yml", manifest.clone())
            .with_secret("collection", "s", secret);
        let context = source.load("r.yml", "", &get("http://h.test/"));
        let prepared = prepared(&context);

        let direct = client.send(&prepared.resolved, None, &|_| {}).await;
        let masked = prepared.send(&client, None, &|_| {}).await;

        for sent in [direct, masked] {
            let error = sent.err().unwrap().to_string();
            assert_eq!(error, "login.session_unconfirmed host=••• scheme=http");
        }
    }
}

/// `net` cite le vrai chemin, liens et détours suivis, que le secret n'écrit pas ainsi.
#[tokio::test]
async fn an_error_does_not_name_a_secret_file() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sous")).unwrap();
    let file = root.path().join("sous/S3cret-nom.txt");
    let (port, _) = serve(ok);
    let (client, _folder) = client();
    for written in [
        "sous/S3cret-nom.txt",
        "./sous/S3cret-nom.txt",
        "x/../sous\\S3cret-nom.txt",
    ] {
        std::fs::write(&file, "abc").unwrap();
        let source = Memory::default()
            .file("opencollection.yml", declaring(&[hidden("s")]))
            .with_secret("collection", "s", written);
        let mut request = get(&format!("http://127.0.0.1:{port}/"));
        request["http"]["body"] =
            json!({"type": "file", "data": [{"filePath": "{{s}}", "selected": true}]});
        let context = source.load("r.yml", "", &request);
        let prepared = context.prepare(&defaults(root.path())).ok().unwrap();
        std::fs::write(&file, "plus long").unwrap();

        let error = prepared.send(&client, None, &|_| {}).await.err().unwrap();

        assert_eq!(error.code, Code::NetFileChanged);
        assert!(!error.to_string().contains("S3cret"), "{error}");
    }
}

/// Un serveur qui répond en ISO-8859-1 : l'accent ne coupe pas le secret en deux.
#[tokio::test]
async fn a_secret_repeated_in_another_charset_is_hidden() {
    const SECRET: &str = "motdepass\u{e9}-S3cret";
    let (port, _) = serve(|_| {
        // Les deux écritures dans la même valeur.
        let latin: Vec<u8> = SECRET.chars().map(|c| u8::try_from(c).unwrap()).collect();
        let end = format!(" {SECRET}\r\nContent-Length: 0\r\n\r\n");
        [
            b"HTTP/1.1 200 OK\r\nX-Latin: a ",
            &latin[..],
            end.as_bytes(),
        ]
        .concat()
    });
    let source = Memory::default()
        .file("opencollection.yml", declaring(&[hidden("s")]))
        .with_secret("collection", "s", SECRET);
    let mut request = get(&format!("http://127.0.0.1:{port}/"));
    request["http"]["headers"] = json!([plain("X-S", "{{s}}")]);
    let prepared = prepared(&source.load("r.yml", "", &request));
    let (client, _folder) = client();
    let received = Mutex::new(Vec::new());
    let keep = |event: Event| {
        if let Event::Response { headers, .. } = event {
            received.lock().unwrap().extend(headers);
        }
    };

    prepared.send(&client, None, &keep).await.unwrap();

    let headers = received.into_inner().unwrap();
    let (_, latin) = headers.iter().find(|(name, _)| name == "x-latin").unwrap();
    let shown = prepared
        .redactor()
        .redact(latin.as_deref().unwrap())
        .into_owned();
    assert_eq!(shown, "a ••• •••");
}

/// D-SEC-07, de bout en bout : la clé vient du coffre par un en-tête ordinaire.
#[tokio::test]
async fn a_secret_does_not_follow_a_redirection_to_another_origin() {
    let (other, at_other) = serve(ok);
    let (port, at_first) = serve(move |_| {
        let to = format!("Location: http://127.0.0.1:{other}/suite");
        format!("HTTP/1.1 302 Found\r\n{to}\r\nContent-Length: 0\r\n\r\n").into_bytes()
    });
    let source = Memory::default()
        .file(
            "opencollection.yml",
            json!({"request": {
                "auth": {"type": "bearer", "token": "{{cle}}"},
                "headers": [
                    plain("X-Cle", "{{cle}}"),
                    plain("X-{{cle}}", "1"),
                    plain("X-Client", "atelier"),
                ],
                "variables": [hidden("cle")],
            }}),
        )
        .with_secret("collection", "cle", "s3cr3t");
    let mut request = get(&format!("http://127.0.0.1:{port}/"));
    request["http"]["auth"] = "inherit".into();
    let context = source.load("r.yml", "", &request);
    let (client, _folder) = client();

    let exchange = prepared(&context)
        .send(&client, None, &|_| {})
        .await
        .unwrap();

    let seen = |received: Receiver<Vec<u8>>| {
        String::from_utf8(received.recv_timeout(PATIENCE).unwrap()).unwrap()
    };
    assert_eq!(seen(at_first).matches("s3cr3t").count(), 3);
    let second = seen(at_other);
    assert!(
        !second.contains("s3cr3t") && second.contains("X-Client: atelier"),
        "{second}"
    );
    assert_eq!(exchange.hops.len(), 2);
}
