//! Ce que les scripts envoient et reçoivent, à l'octet près : corps binaires, autres jeux de caractères, formulaires.

use super::*;
use crate::bench::Shown;

const IMAGE: &[u8] = &[0, 1, 2, 255, 254, 128];

fn answer(request: &[u8]) -> Vec<u8> {
    let line = request.split(|byte| *byte == b' ').nth(1);
    let (headers, body): (&str, &[u8]) = match line.unwrap() {
        b"/image" => ("Content-Type: image/png\r\n", IMAGE),
        b"/latin" => (
            "Content-Type: text/plain; charset=iso-8859-1\r\n",
            b"\xe9t\xe9",
        ),
        b"/objet" => ("Content-Type: application/json\r\n", b"{}"),
        _ => ("", b"ok"),
    };
    reply(headers, body)(request)
}

fn play(scripts: &str, address: &str) -> (Shown, Vec<Vec<u8>>) {
    let (port, received) = serve(answer);
    let bench = Bench::new();
    let base = format!("http://127.0.0.1:{port}");
    let scripts = scripts.replace("BASE", &base);
    bench.request("r.yml", "GET", &format!("{base}{address}"), &scripts);
    let shown = bench.run(&["r.yml", "--scripts"]);
    (shown, received.try_iter().collect())
}

#[test]
fn scripts_receive_the_exact_bytes() {
    let (shown, _) = play(
        r#"runtime:
  scripts:
    - type: before-request
      code: |
        const fetch = require('node-fetch')
        const axios = require('axios')
        const image = [0, 1, 2, 255, 254, 128]
        const asked = await bru.sendRequest({ url: 'BASE/image', responseType: 'arraybuffer' })
        expect([...asked.data]).to.eql(image)
        expect([...(await axios.get('BASE/image', { responseType: 'arraybuffer' })).data]).to.eql(image)
        const answer = await fetch('BASE/image')
        expect([...await answer.clone().buffer()]).to.eql(image)
        expect([...new Uint8Array(await answer.arrayBuffer())]).to.eql(image)
        expect((await bru.sendRequest('BASE/latin')).data).to.equal('été')
        expect((await bru.sendRequest({ url: 'BASE/objet', responseType: 'text' })).data).to.equal('{}')
        console.log('avant fini')
    - type: tests
      code: |
        test('lue', () => {
          expect(res.getBody()).to.equal('été')
          expect([...res.getDataBuffer()]).to.eql([0xe9, 0x74, 0xe9])
          expect(res.getSize().body).to.equal(3)
          res.setBody({ z: 1 })
          expect(res.getDataBuffer().toString()).to.equal('{"z":1}')
          expect(res.getSize().body).to.equal(7)
        })
"#,
        "/latin",
    );
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(shown.errors.contains("avant fini") && shown.errors.contains("✓ lue"));
    assert_eq!(shown.output, b"\xe9t\xe9");
}

/// Une demande de jeton écrite comme dans la documentation d'axios, et des octets quelconques.
#[test]
fn scripts_send_forms_and_exact_bytes() {
    let (shown, received) = play(
        r#"runtime:
  scripts:
    - type: before-request
      code: |
        const form = new URLSearchParams({ grant_type: 'client_credentials', scope: 'a b' })
        await require('axios').post('BASE/jeton', form)
        const image = Buffer.from([0, 1, 2, 255, 254, 128])
        await bru.sendRequest({ url: 'BASE/image', method: 'PUT', data: image, headers: { 'Content-Type': 'image/png' } })
        await require('node-fetch')('BASE/image', { method: 'POST', body: new Uint8Array(image).buffer })
        await bru.sendRequest({ url: 'BASE/vide', method: 'POST', data: Buffer.alloc(0) })
"#,
        "/fin",
    );
    assert_eq!(shown.code, 0, "{}", shown.errors);
    let head = |rank: usize| String::from_utf8_lossy(&received[rank]).to_lowercase();
    assert!(received[0].ends_with(b"\r\n\r\ngrant_type=client_credentials&scope=a+b"));
    assert!(head(0).contains("\r\ncontent-type: application/x-www-form-urlencoded\r\n"));
    for rank in [1, 2] {
        assert!(
            received[rank].ends_with(&[b"\r\n\r\n", IMAGE].concat()),
            "{}",
            head(rank)
        );
        assert!(head(rank).contains("\r\ncontent-length: 6\r\n"));
    }
    assert!(head(1).contains("\r\ncontent-type: image/png\r\n"));
    assert!(head(3).contains("\r\ncontent-length: 0\r\n"));
    assert_eq!(received.len(), 5);
}

/// Un objet donné pour corps à une requête qui n'en a pas part en JSON, comme avec axios ; un texte reste un texte.
#[test]
fn a_new_body_says_what_it_is() {
    for (body, kind, expected) in [
        ("{ a: 1, b: 'é' }", "application/json", r#"{"a":1,"b":"é"}"#),
        ("'é'", "text/plain", "é"),
        (
            "new URLSearchParams({ a: '1', b: 'c d' })",
            "text/plain",
            "a=1&b=c+d",
        ),
    ] {
        let scripts = format!(
            "runtime:\n  scripts:\n    - type: before-request\n      code: |\n        req.setMethod('POST'); req.setBody({body})\n"
        );
        let (shown, received) = play(&scripts, "/fin");
        assert_eq!(shown.code, 0, "{}", shown.errors);
        let sent = String::from_utf8(received[0].clone()).unwrap();
        assert!(sent.contains(&format!("Content-Type: {kind}")), "{sent}");
        assert!(sent.ends_with(&format!("\r\n\r\n{expected}")), "{sent}");
    }
}

/// Bruno envoie d'un `Buffer` sa description en JSON. Ici, ses octets, et la longueur annoncée est la leur.
#[test]
fn a_script_gives_bytes_as_the_body() {
    let image = "Buffer.from([0, 1, 2, 255, 254, 128])";
    for (code, kind) in [
        (format!("req.setBody({image})"), "application/octet-stream"),
        (
            format!(
                "req.setHeader('content-type', 'image/png'); req.body = new Uint8Array({image}).buffer"
            ),
            "image/png",
        ),
        (
            format!(
                "req.setBody('avant'); req.setBody({image}); expect([...req.getBody()]).to.eql([0, 1, 2, 255, 254, 128])"
            ),
            "application/octet-stream",
        ),
    ] {
        let scripts = format!(
            "runtime:\n  scripts:\n    - type: before-request\n      code: |\n        req.setMethod('POST'); {code}\n"
        );
        let (shown, received) = play(&scripts, "/fin");
        assert_eq!(shown.code, 0, "{}", shown.errors);
        let sent = String::from_utf8_lossy(&received[0]).to_lowercase();
        assert!(
            sent.contains(&format!("content-type: {kind}\r\n")),
            "{sent}"
        );
        assert!(sent.contains("content-length: 6\r\n"), "{sent}");
        assert!(
            received[0].ends_with(&[b"\r\n\r\n", IMAGE].concat()),
            "{sent}"
        );
    }
    // Remplacé par le script suivant.
    let scripts = format!(
        "runtime:\n  scripts:\n    - type: before-request\n      code: req.setMethod('POST'); req.setBody({image})\n    - type: before-request\n      code: req.setBody('texte')\n"
    );
    let (shown, received) = play(&scripts, "/fin");
    assert_eq!(shown.code, 0, "{}", shown.errors);
    assert!(received[0].ends_with(b"\r\n\r\ntexte"));
}

/// Le plus grand corps remis à un script se lit sous toutes ses formes.
#[test]
fn the_largest_body_is_read_as_bytes() {
    const SIZE: usize = 16 << 20;
    let read = format!(
        "runtime:
  scripts:
    - type: before-request
      code: |
        const asked = await bru.sendRequest({{ url: 'BASE/', responseType: 'arraybuffer' }})
        expect(asked.data.length).to.equal({SIZE})
    - type: before-request
      code: |
        expect((await (await require('node-fetch')('BASE/')).buffer()).length).to.equal({SIZE})
    - type: after-response
      code: |
        const bytes = res.getDataBuffer()
        expect(bytes.length).to.equal({SIZE})
        expect(bytes.at(-1)).to.equal(98)
    - type: after-response
      code: |
        expect(res.getBody({{ raw: true }}).length).to.equal({SIZE})
"
    );
    // Un texte, puis un octet illisible en UTF-8 : relu, le corps dépasse seize Mio, que le serveur n'a pas envoyés.
    for first in [b'a', 0xe9] {
        let mut body = vec![b'b'; SIZE];
        body[0] = first;
        let (port, _) = serve(reply("Content-Type: application/octet-stream\r\n", &body));
        let base = format!("http://127.0.0.1:{port}/");
        let bench = Bench::new();
        bench.request("r.yml", "GET", &base, &read.replace("BASE/", &base));
        let shown = bench.run(&["r.yml", "--scripts"]);
        assert_eq!(shown.code, 0, "{first} {}", shown.errors);
    }
}
