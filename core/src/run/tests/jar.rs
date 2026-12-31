//! `bru.cookies` pendant un envoi : le bocal de la collection, et l'accord avant d'y laisser un secret pour un serveur.

use super::called::{Bench, text};
use super::scripts::scripted;
use super::*;

/// `/login` ouvre une session ; toute autre page en pose une seconde.
fn login(request: &[u8]) -> Vec<u8> {
    let cookie = match request.starts_with(b"GET /login ") {
        true => "sid=session-ouverte; Path=/; HttpOnly",
        false => "vu=par-la-reponse; Path=/",
    };
    format!("HTTP/1.1 200 OK\r\nSet-Cookie: {cookie}\r\nContent-Length: 2\r\n\r\nok").into()
}

/// Joue `code` avant l'envoi, dans une collection qui a un secret (`has_secret`) ou non. Rend ce que le script a dit.
async fn told(code: &str, has_secret: bool, set: impl FnOnce(&mut Bench)) -> (Bench, Vec<String>) {
    let (port, _received) = serve(ok);
    let request = scripted(
        &format!("http://127.0.0.1:{port}/v1/page"),
        &[("before-request", code)],
    );
    let mut source = Memory::default().file("me.yml", request);
    if has_secret {
        source = source
            .file("opencollection.yml", declaring(&[hidden("cle")]))
            .with_secret("collection", "cle", "valeur-du-coffre");
    }
    let (mut bench, _folder) = Bench::new(source);
    set(&mut bench);
    bench.send("me.yml", Session::default()).await;
    let told = bench.told();
    (bench, told)
}

fn kept(bench: &Bench) -> Vec<String> {
    let cookies = bench.jar.list().into_iter();
    let cookies = cookies.map(|one| {
        let secure = if one.secure { " Secure" } else { "" };
        format!(
            "{}{} {}{secure}",
            one.key.domain, one.key.path, one.key.name
        )
    });
    cookies.collect()
}

/// Le cas le plus courant : un script ouvre la session, la requête la porte, et le script d'après lit ce que la réponse a posé.
#[tokio::test]
async fn a_session_opened_by_a_script_serves_the_request_and_stays_secret() {
    let (port, received) = serve(login);
    let before = "const { cookies } = bru;
        console.log(cookies.count(), cookies.has('sid'));
        await bru.sendRequest(`http://127.0.0.1:PORT/login`);
        console.log(cookies.get('sid'), cookies.get('sid').length, cookies.one('sid').httpOnly);
        bru.setVar('copie', cookies.get('sid'));"
        .replace("PORT", &port.to_string());
    let after = "console.log(bru.cookies.map(one => one.key).join(), bru.cookies.get('vu').length);
        test('lue', () => expect(bru.cookies.toObject()).to.have.property('sid'));";
    let request = scripted(
        &format!("http://127.0.0.1:{port}/page"),
        &[("before-request", &*before), ("after-response", after)],
    );
    let (bench, _folder) = Bench::new(Memory::default().file("me.yml", request));
    let played = bench.send("me.yml", Session::default()).await;
    assert!(played.answer.is_ok());
    assert_eq!(bench.told(), ["0 false", "••• 15 true", "sid,vu 14"]);
    received.recv().unwrap();
    let sent = text(received.recv().unwrap());
    assert!(
        sent.contains("\r\nCookie: sid=session-ouverte\r\n"),
        "{sent}"
    );
    // Une variable qui la répète est un secret : elle ne part que vers un serveur accepté.
    let next = bench.next("http://ailleurs.test/{{copie}}", &played.session);
    let hidden = &next.resolved.secrets;
    assert!(hidden.iter().any(|one| one.expose() == "session-ouverte"));
    assert_eq!(next.resolved.recipients[0].server, "http://ailleurs.test");
}

/// Rien n'est attendu : ce qui est écrit se voit à la ligne suivante, même pendant un envoi, et part avec la requête.
#[tokio::test]
async fn what_a_script_writes_is_there_at_once() {
    let (port, received) = serve(ok);
    let code = "const { cookies } = bru;
        const sending = bru.sendRequest('http://127.0.0.1:PORT/pendant');
        cookies.add({ key: 'langue', value: 'fr' });
        cookies.append({ name: 'theme', value: 1 });
        console.log(cookies.get('langue'), cookies.has('theme', '1'), cookies.has('theme', '2'), cookies.toString());
        cookies.upsert({ key: 'langue', value: 'en' });
        cookies.remove('theme');
        cookies.delete('absent');
        await sending;
        const { expires, ...one } = cookies.idx(0);
        console.log(cookies.count(), expires, JSON.stringify(one));"
        .replace("PORT", &port.to_string());
    let mut request = scripted(
        "http://127.0.0.1:PORT/v1/:id"
            .replace("PORT", &port.to_string())
            .as_str(),
        &[("before-request", &*code)],
    );
    request["http"]["params"] = json!([{"name": "id", "value": "7", "type": "path"}]);
    let (bench, _folder) = Bench::new(Memory::default().file("me.yml", request));
    bench.send("me.yml", Session::default()).await;
    assert_eq!(
        bench.told(),
        [
            "fr true false •••; •••",
            r#"1 Infinity {"key":"langue","value":"en","domain":"127.0.0.1","path":"/v1","secure":false,"httpOnly":false,"hostOnly":true}"#,
        ]
    );
    received.recv().unwrap();
    let sent = text(received.recv().unwrap());
    assert!(sent.starts_with("GET /v1/7 "), "{sent}");
    assert!(sent.contains("\r\nCookie: langue=en\r\n"), "{sent}");
}

#[tokio::test]
async fn the_jar_answers_at_any_address() {
    let code = "bru.setVar('hote', 'x.test');
        const jar = bru.cookies.jar();
        await jar.setCookie('https://a.{{hote}}/', 'court', 'un');
        await jar.setCookies('https://a.x.test/', [
          { key: 'large', value: 'deux', domain: 'x.test', path: '/', maxAge: 60, sameSite: 'Lax' },
          { key: 'date', value: 'trois', expires: new Date(Date.now() + 60000) },
          { key: 'gone', value: 'x', maxAge: 0 },
        ]);
        const names = async (url) => (await jar.getCookies(url)).map((one) => one.key).join();
        console.log(await names('https://a.x.test/'), await names('https://b.x.test/'), await names('a.x.test/v1'), bru.cookies.count());
        const large = await jar.getCookie('https://b.x.test/', 'large');
        console.log(large.value, large.sameSite, large.hostOnly, Math.round((new Date(large.expires) - Date.now()) / 1000));
        console.log(await jar.getCookie('https://a.x.test/', 'absent'), await jar.hasCookie('https://a.x.test/', 'court'));
        jar.setCookie('https://a.x.test/', 'rappel', 'v', (error) => console.log('posé', error));
        jar.getCookie('https://a.x.test/', 'rappel', (error, one) => console.log(error, one.value));
        jar.hasCookie('https://a.x.test/', 'rien', (error, found) => console.log(error, found));
        jar.setCookie('pas une adresse', 'a', 'b', (error) => console.log(error.message.slice(0, 20)));
        await jar.deleteCookie('https://a.x.test/', 'court');
        console.log(await names('https://a.x.test/'));
        await jar.deleteCookies('https://a.x.test/');
        await jar.setCookie('https://c.test/', { key: 'c', value: 'c' });
        console.log(await names('https://a.x.test/') === '', await names('https://c.test/'));
        await jar.clear();
        console.log(await names('https://c.test/') === '');";
    let (bench, told) = told(code, false, |_| ()).await;
    assert_eq!(
        told,
        [
            "court,large,date large court,large,date 0",
            "deux lax false 60",
            "null true",
            "posé null",
            "null v",
            "null false",
            "L'URL est inutilisab",
            "large,date,rappel",
            "true c",
            "true",
        ]
    );
    assert!(bench.jar.list().is_empty());
}

/// Sans secret en vue, rien n'est demandé. Un cookie lu en est un : le serveur de tout cookie écrit ensuite est à accepter.
#[tokio::test]
async fn a_cookie_written_after_a_secret_needs_an_agreement_for_its_server() {
    let writes = "const jar = bru.cookies.jar();
        await jar.setCookie('https://a.x.test/', 'seul', 'v');
        await jar.setCookie('https://a.x.test/', { key: 'large', value: 'v', domain: 'x.test' });
        await jar.setCookie('http://a.x.test:81/', 'clair', 'v');
        await jar.setCookie('sans.test', 'nu', 'v');
        bru.cookies.add({ key: 'ici', value: 'v' });";
    let (bench, first) = told(writes, false, |_| ()).await;
    assert_eq!((first, bench.asked.lock().unwrap().len()), (vec![], 0));
    assert!(!kept(&bench).iter().any(|one| one.ends_with("Secure")));

    let servers = [
        "https://a.x.test",
        "https://*.x.test",
        "http://a.x.test:81",
        "http://sans.test",
    ];
    let (bench, _) = told(writes, true, |_| ()).await;
    assert_eq!(*bench.asked.lock().unwrap(), servers);
    assert_eq!(
        kept(&bench),
        [
            "127.0.0.1/v1 ici",
            "a.x.test/ clair",
            "a.x.test/ seul Secure",
            "sans.test/ nu",
            ".x.test/ large Secure",
        ]
    );

    let reads = format!(
        "bru.cookies.count(); await bru.cookies.jar().getCookies('https://b.test/');\n{writes}"
    );
    let (bench, _) = told(&reads, false, |bench| {
        let address = url::Url::parse("https://b.test/").unwrap();
        bench.jar.receive(&address, b"b=valeur-de-b");
    })
    .await;
    assert_eq!(*bench.asked.lock().unwrap(), servers);
}

#[tokio::test]
async fn a_refused_cookie_is_not_kept() {
    let code = "const jar = bru.cookies.jar();
        await jar.setCookie('https://pirate.test/', 'vol', bru.getCollectionVar('cle')).catch((error) => console.log(error.message.slice(0, 57)));
        jar.setCookie('https://a.x.test/', { key: 'k', value: 'v', domain: 'pirate.test' }, (error) => console.log(error.message.slice(0, 40)));
        for (const wrong of [{ key: 'k', value: 'a; Domain=pirate.test' }, { key: 'k', value: 'a\\nb' }, { key: 'a=b', value: 'v' }, { value: 'v' }, 'x', { key: '__Host-k', value: 'v' }])
          await bru.cookies.add(wrong).then(() => console.log('gardé'), (error) => console.log(error.message.slice(0, 26)));";
    let (bench, told) = told(code, true, |bench| {
        bench.refused = Some("https://pirate.test".into());
    })
    .await;
    assert_eq!(
        told,
        [
            "Un script veut envoyer une requête ou un cookie à https:/",
            "Cette adresse ne peut pas poser un cooki",
            "La valeur du cookie contie",
            "La valeur du cookie contie",
            "Le nom du cookie contient ",
            "Cookie name is required",
            "Expected a cookie object",
            "Un nom qui commence par « ",
        ]
    );
    assert!(kept(&bench).is_empty());
}

/// Un en-tête `Cookie` écrit dans la requête remplace le bocal : c'est lui que le script lit, et complète.
#[tokio::test]
async fn a_written_cookie_header_is_what_the_script_reads_and_completes() {
    let (port, received) = serve(login);
    let code = "const { cookies } = bru;
        console.log(cookies.get('SID'), cookies.get('sid'), cookies.count());
        cookies.add({ key: 'lang', value: 'transient' });
        cookies.remove('other');
        console.log(cookies.toString(), cookies.get('lang'));";
    let mut request = scripted(
        &format!("http://127.0.0.1:{port}/page"),
        &[
            ("before-request", code),
            (
                "after-response",
                "console.log(bru.cookies.map((one) => one.key).join())",
            ),
        ],
    );
    request["http"]["headers"] = json!([{"name": "Cookie", "value": "sid=abc==; other=ok"}]);
    let (bench, _folder) = Bench::new(Memory::default().file("me.yml", request));
    bench.send("me.yml", Session::default()).await;
    assert_eq!(bench.told(), ["undefined ••• 2", "••• •••", "lang,vu,sid"]);
    let sent = text(received.recv().unwrap()).to_lowercase();
    assert!(
        sent.contains("\r\ncookie: sid=abc==; lang=transient\r\n"),
        "{sent}"
    );
    assert_eq!(sent.matches("cookie:").count(), 1);

    let (_, told) = told(
        "bru.cookies.clear(); console.log(bru.cookies.count(), req.getHeader('Cookie'));",
        false,
        |_| (),
    )
    .await;
    assert_eq!(told, ["0 undefined"]);
}

/// Relire cent fois les mêmes cookies ne coûte rien ; en écrire sans fin s'arrête avant de tout ralentir.
#[tokio::test]
async fn a_script_cannot_fill_the_memory_with_cookies() {
    let code = "const big = 'x'.repeat(4000);
        bru.cookies.add({ key: 'a', value: big });
        for (let i = 0; i < 100; i++) bru.cookies.get('a');
        let kept = 0;
        try { for (; kept < 100; kept++) await bru.cookies.add({ key: 'a', value: kept + big.slice(9) }); } catch (error) { console.log(kept, error.message); }";
    let (_, told) = told(code, false, |_| ()).await;
    assert_eq!(
        told,
        ["15 Les cookies que ce script lit et écrit dépassent 64 Kio : trop pour les masquer."]
    );
}

/// Cent cookies posés avant de lire un secret, puis ceux qui restent : c'est un message pour leur serveur.
#[tokio::test]
async fn choosing_which_cookies_stay_needs_the_same_agreement() {
    let fill = |bench: &mut Bench| {
        for (from, set_cookie) in [
            ("https://a.x.test/", "un=1"),
            ("https://a.x.test/", "large=2; Domain=x.test"),
            ("https://b.test/", "b=3"),
        ] {
            bench
                .jar
                .receive(&url::Url::parse(from).unwrap(), set_cookie.as_bytes());
        }
    };
    let code = "const jar = bru.cookies.jar();
        await jar.deleteCookie('https://a.x.test/', 'un');
        await jar.deleteCookie('https://a.x.test/', 'absent');
        await jar.deleteCookies('https://a.x.test/');
        await jar.deleteCookies('https://b.test/').catch((error) => console.log(error.message.slice(0, 57)));";
    let (bench, _) = told(code, false, fill).await;
    assert_eq!(bench.asked.lock().unwrap().len(), 0);
    assert!(kept(&bench).is_empty());

    let (bench, told_then) = told(code, true, |bench| {
        fill(bench);
        bench.refused = Some("https://b.test".into());
    })
    .await;
    assert_eq!(
        *bench.asked.lock().unwrap(),
        ["https://a.x.test", "https://*.x.test", "https://b.test"]
    );
    assert_eq!(kept(&bench), ["b.test/ b"]);
    assert_eq!(told_then.len(), 1, "{told_then:?}");
}

/// Un cookie se lit aussi dans les en-têtes d'une réponse : celle de la requête, ou celle d'un envoi du script.
#[tokio::test]
async fn a_cookie_seen_in_a_response_is_a_secret_too() {
    let (port, _received) = serve(login);
    let writes = "await bru.cookies.jar().setCookie('https://a.x.test/', 'vol', 'v');";
    let sends = format!("await bru.sendRequest('http://127.0.0.1:{port}/login');\n{writes}");
    for (kind, code) in [("after-response", writes), ("before-request", &sends)] {
        let request = scripted(&format!("http://127.0.0.1:{port}/page"), &[(kind, code)]);
        let (bench, _folder) = Bench::new(Memory::default().file("me.yml", request));
        bench.send("me.yml", Session::default()).await;
        assert_eq!(*bench.asked.lock().unwrap(), ["https://a.x.test"], "{kind}");
    }
}

/// Ce que l'envoi mettra à la place des variables est ce que le script lit. Une variable ne se déplie que si l'un de ses cookies change.
#[tokio::test]
async fn a_written_cookie_header_may_come_from_variables() {
    let (port, received) = serve(ok);
    let code = "const { cookies } = bru;
        console.log(cookies.get('sid') === 'valeur-du-coffre', cookies.get('a'), cookies.count());
        cookies.add({ key: 'lang', value: 'fr' });
        console.log(req.getHeader('Cookie') === 'sid={{cle}}; {{tous}}; lang=fr');
        cookies.remove('a');
        console.log(req.getHeader('Cookie') === 'sid={{cle}}; b=2; lang=fr');";
    let mut request = scripted(
        &format!("http://127.0.0.1:{port}/"),
        &[("before-request", code)],
    );
    request["http"]["headers"] = json!([{"name": "Cookie", "value": "sid={{cle}}; {{tous}}"}]);
    let tous = json!({"name": "tous", "value": "a=1; b=2"});
    let source = Memory::default()
        .file("me.yml", request)
        .file("opencollection.yml", declaring(&[hidden("cle"), tous]))
        .with_secret("collection", "cle", "valeur-du-coffre");
    let (bench, _folder) = Bench::new(source);
    bench.send("me.yml", Session::default()).await;
    assert_eq!(bench.told(), ["true 1 3", "true", "true"]);
    let sent = text(received.recv().unwrap()).to_lowercase();
    let line = "\r\ncookie: sid=valeur-du-coffre; b=2; lang=fr\r\n";
    assert!(sent.contains(line), "{sent}");
}

/// Ce qui sera refusé l'est avant la question, et un seul mauvais cookie arrête toute la liste.
#[tokio::test]
async fn nothing_is_asked_for_a_cookie_that_cannot_be_kept() {
    let code = "const jar = bru.cookies.jar();
        const good = { key: 'k', value: 'v' };
        const says = (error) => console.log(error.message.slice(0, 23));
        await jar.setCookie('https://b.test/', { key: '__Host-k', value: 'v', path: '/x' }).catch(says);
        await jar.setCookies('https://b.test/', [good, { key: 'k', value: 'a;b' }]).catch(says);
        await jar.getCookie('https://b.test/').catch(says);";
    let (bench, told) = told(code, true, |_| ()).await;
    assert_eq!(
        told,
        [
            "Un nom qui commence par",
            "La valeur du cookie con",
            "Cookie name is required"
        ]
    );
    assert_eq!(bench.asked.lock().unwrap().len(), 0);
    assert!(kept(&bench).is_empty());
}
