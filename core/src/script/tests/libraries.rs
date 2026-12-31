//! Les bibliothèques que le moteur embarque, et ce qui leur manque.

use super::api::{Record, response};
use super::*;

#[tokio::test]
async fn safe_libraries_handle_dates_and_response_schemas() {
    let code = r#"
        expect(require('moment')).to.equal(moment);
        expect(moment.utc('2024-01-31').add(1, 'month').format('YYYY-MM-DD')).to.equal('2024-02-29');
        expect(moment.parseZone('2025-01-01T01:00:00+02:00').utc().hour()).to.equal(23);
        expect(moment('2025-02-29', 'YYYY-MM-DD', true).isValid()).to.equal(false);
        expect(require('tv4')).to.equal(tv4);
        const schema = {type:'object', required:['id'], properties:{id:{type:'integer'}}};
        expect(tv4.validate(res.getBody(), schema)).to.equal(true);
        expect(tv4.validate({id:'42'}, schema)).to.equal(false);
        expect(tv4.error.dataPath).to.equal('/id');
        expect(tv4.validateMultiple({}, schema).errors).to.have.lengthOf(1);
        tv4.addSchema('urn:example', schema);
        moment.now = () => 1;
    "#;
    let mut child = Inside::new().await;
    let request = Job {
        response: Some(response(r#"{"id":42}"#)),
        ..job(code)
    };
    journal(&child.run(&request, &Nobody).await);
    let next = "expect(tv4.getSchema('urn:example')).to.equal(undefined); expect(moment.now()).not.to.equal(1);";
    journal(&child.run(&job(next), &Nobody).await);
}

#[tokio::test]
async fn safe_libraries_generate_bounded_identifiers() {
    let code = r#"
        const { v4 } = require('uuid');
        const { nanoid: id } = require('nanoid');
        const first = v4();
        expect(first).to.match(/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/);
        expect(uuid.v4()).not.to.equal(first);
        expect(id()).to.match(/^[A-Za-z0-9_-]{21}$/);
        expect(nanoid(64)).to.have.lengthOf(64);
        expect(id(0)).to.equal('');
        for (const n of [-1, 1.5, Infinity, NaN, 1e9]) expect(() => id(n)).to.throw();
    "#;
    shown(&job(code)).await;
}

#[tokio::test]
async fn safe_libraries_use_the_same_host_for_axios() {
    let host = Record::default();
    let code = r#"
        const http = require('axios');
        expect(http).to.equal(axios);
        const api = http.create({baseURL: 'http://h/api/', headers: {'X-Test': 'a'}});
        const found = await api.get('/value', {params: {q:'a b'}});
        expect(found.data.n).to.equal(1);
        await api.post('send', {n: 2}, {headers:{'x-test':'b'}});
        await axios('http://h/404').then(() => { throw Error('success'); }, e => {
          expect(http.isAxiosError(e)).to.equal(true);
          expect(e.response.status).to.equal(404);
        });
        expect((await api.get('404',{validateStatus: status=>status===404})).status).to.equal(404);
        await axios.get('http://h/', {adapter:'unsafe'}).then(()=>{throw Error('accepted')},()=>{});
    "#;
    journal(&Inside::new().await.run(&job(code), &host).await);
    let lines = host.0.lock().unwrap();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[0],
        r#"GET http://h/api/value?q=a+b ["X-Test=a"] None None"#
    );
    assert!(lines[1].contains("x-test=b") && !lines[1].contains("X-Test=a"));
    assert!(lines[1].starts_with("POST http://h/api/send "));
}

#[tokio::test]
async fn crypto_js_uses_system_randomness() {
    let code = r#"
        const C = require('crypto-js');
        expect(C).to.equal(require('crypto-js'));
        expect(C.SHA256('abc').toString()).to.equal('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
        expect(C.HmacSHA256('The quick brown fox jumps over the lazy dog', 'key').toString())
            .to.equal('f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8');
        const seal = () => C.AES.encrypt('message é', 'phrase').toString();
        const sealed = seal();
        expect(seal()).not.to.equal(sealed);
        expect(C.AES.decrypt(sealed, 'phrase').toString(C.enc.Utf8)).to.equal('message é');
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn jwt_checks_signatures_and_claims() {
    let code = r#"
        expect(jwt).to.equal(require('jsonwebtoken'));
        const token = jwt.sign({name:'Élodie'}, 'secret', {issuer:'iamapi',expiresIn:'1h'});
        expect(jwt.verify(token, 'secret', {issuer:'iamapi'}).name).to.equal('Élodie');
        expect(jwt.decode(token, {complete:true}).header).to.eql({alg:'HS256',typ:'JWT'});
        expect(() => jwt.verify(token, 'other')).to.throw('invalid signature');
        expect(() => jwt.verify(token, 'secret', {issuer:'other'})).to.throw('issuer');
        expect(() => jwt.verify(token, 'secret', {algorithms:['RS256']})).to.throw('invalid algorithm');
        expect(() => jwt.verify(jwt.sign({}, 'secret', {expiresIn:-10}), 'secret')).to.throw('jwt expired');
        expect(() => jwt.sign({}, '-----BEGIN PUBLIC KEY-----')).to.throw();
        expect(() => jwt.sign({}, '', {algorithm:'none'})).to.throw();
        expect(() => jwt.verify('eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJhIjoxfQ.', undefined, {algorithms:['none']})).to.throw('invalid signature');
        const binary = Buffer.from('//79AQ==', 'base64');
        expect(jwt.sign({a:1}, binary, {noTimestamp:true})).to.equal('eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhIjoxfQ.SSiFt9eJQT7iYXyrkPkX1okZSlJ3fP2oneL1qh91IOM');
        expect(jwt.verify(jwt.sign({a:1}, binary), binary).a).to.equal(1);
        expect(() => jwt.verify(jwt.sign({a:1}, binary), Buffer.from([255]))).to.throw('invalid signature');
        expect(jwt.decode(jwt.sign({}, 'secret', {keyid:'clé'}), {complete:true}).header.kid).to.equal('clé');
        expect(jwt.decode('malformed')).to.equal(null);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn ajv_compiles_response_schemas_with_formats() {
    let code = r##"
        expect(require('ajv')).to.equal(Ajv);
        expect(require('ajv-formats')).to.equal(addFormats);
        const ajv = addFormats(new Ajv({allErrors:true}));
        const validate = ajv.compile({
            type:'object', required:['mail','date'],
            $defs:{mail:{type:'string',format:'email'}},
            properties:{mail:{$ref:'#/$defs/mail'}, date:{type:'string',format:'date',formatMinimum:'2024-01-01'}}
        });
        expect(validate(res.getBody())).to.equal(true);
        expect(validate({mail:'bad', date:'2023-12-31'})).to.equal(false);
        expect(validate.errors.map(e => e.keyword).sort()).to.eql(['format','formatMinimum']);
        expect(() => ajv.compile({$ref:'https://example.invalid/missing'})).to.throw();
        Ajv.changed = true;
    "##;
    let mut child = Inside::new().await;
    let request = Job {
        response: Some(response(r#"{"mail":"a@b.fr","date":"2024-02-29"}"#)),
        ..job(code)
    };
    journal(&child.run(&request, &Nobody).await);
    journal(
        &child
            .run(&job("expect(Ajv.changed).to.equal(undefined)"), &Nobody)
            .await,
    );
}

#[tokio::test]
async fn lodash_handles_nested_data() {
    let code = r#"
        const _ = require('lodash');
        expect(_).to.equal(require('lodash'));
        const data = {items:[{id:2},{id:1}]};
        const copy = _.cloneDeep(data);
        copy.items.reverse();
        expect(_.get(data, 'items[0].id')).to.equal(2);
        expect(_.chain(data.items).sortBy('id').map('id').value()).to.eql([1,2]);
        expect(_.template('Bonjour <%= nom %>')({nom:'Zoé'})).to.equal('Bonjour Zoé');
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn cheerio_selects_html_and_xml() {
    let code = r#"
        const cheerio = require('cheerio');
        expect(cheerio).to.equal(require('cheerio'));
        expect(cheerio.fromURL).to.equal(undefined);
        const link = baseURI => cheerio.load('<a href="../page">x</a>', {baseURI})('a');
        expect(link('https://example.org/a/b').prop('href')).to.equal('https://example.org/page');
        expect(link().prop('href')).to.equal('../page');
        expect(() => link('invalid').prop('href')).to.throw(TypeError);
        const $ = cheerio.load('<ul><li>Un<li>Deux &amp; é</ul>');
        expect($('ul > li').last().text()).to.equal('Deux & é');
        $('li').first().addClass('item');
        expect($.html('li.item')).to.equal('<li class="item">Un</li>');
        const xml = cheerio.load('<r><Item id="42"/></r>', {xml:true});
        expect(xml('Item').attr('id')).to.equal('42');
        expect(xml('item').length).to.equal(0);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn xml2js_reads_writes_and_reports_errors() {
    let code = r#"
        const xml = require('xml2js');
        expect(xml).to.equal(require('xml2js'));
        const data = await xml.parseStringPromise('<r a="1"><i>é</i><i>&amp;</i></r>');
        expect(data).to.eql({r:{$:{a:'1'},i:['é','&']}});
        const asyncData = await xml.parseStringPromise('<r><p>ok</p></r>', {async:true, explicitArray:false});
        expect(asyncData.r.p).to.equal('ok');
        const text = new xml.Builder({headless:true}).buildObject(data);
        const copy = await new Promise((resolve, reject) => {
            xml.parseString(text, {async:true, chunkSize:5}, (e, value) => e ? reject(e) : resolve(value));
        });
        expect(copy).to.eql(data);
        const error = await xml.parseStringPromise('<r>').catch(e => e);
        expect(error.message).to.match(/Unclosed root tag/);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn buffer_is_shared_with_modules() {
    let code = r#"
        expect(require('node:buffer').Buffer).to.equal(Buffer);
        expect(Buffer.from('é').toString('base64')).to.equal('w6k=');
        expect(Buffer.isEncoding('BASE64URL')).to.equal(true);
        expect(Buffer.from('-_8', 'base64url').toString('hex')).to.equal('fbff');
        expect(Buffer.byteLength('-_8', 'base64url')).to.equal(2);
        expect(Buffer.byteLength('Y Q==', 'base64url')).to.equal(2);
        const dst = Buffer.alloc(4);
        expect(dst.write('-_8', 0, undefined, 'base64url')).to.equal(2);
        expect(dst.write('-_8', 1, 2, 'base64url')).to.equal(2);
        expect(dst.toString('base64url', 1, 3)).to.equal('-_8');
        expect(Buffer.concat([Buffer.from('ff','hex'),Buffer.alloc(1)]).toString('hex')).to.equal('ff00');
        expect(require('lodash').isBuffer(Buffer.from('a'))).to.equal(true);
        const key = Buffer.from('secret');
        expect(jwt.verify(jwt.sign({n:1},key),key).n).to.equal(1);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn url_and_params_stay_in_sync() {
    let code = r#"
        const query = new URLSearchParams({a:'b c'});
        expect(query.toString()).to.equal('a=b+c');
        const url = new URL('../b?x=1&x=2#f','https://é.example:8443/a/c');
        expect(url.href).to.equal('https://xn--9ca.example:8443/b?x=1&x=2#f');
        expect(url.searchParams.getAll('x')).to.eql(['1','2']);
        url.searchParams.append('q','é &');
        expect(url.search).to.equal('?x=1&x=2&q=%C3%A9+%26');
        expect(require('node:url').URL).to.equal(URL);
        expect(require('url').URLSearchParams).to.equal(URLSearchParams);
        expect(() => new URL('non')).to.throw(TypeError);
    "#;
    journal(&Inside::new().await.run(&job(code), &Nobody).await);
}

#[tokio::test]
async fn fetch_preserves_text_and_resolves_http_errors() {
    let host = Record::default();
    let code = r#"
        const fetch = require('node-fetch');
        expect(fetch.default).to.equal(fetch);
        expect(() => new fetch.Headers([['x']])).to.throw(TypeError);
        expect(() => new fetch.Headers({'Bad Name':'a'})).to.throw(TypeError);
        expect(await new fetch.Response(null).text()).to.equal('');
        const cookies = new fetch.Response('', {headers:[['Set-Cookie','a=1'],['Set-Cookie','b=2']]});
        expect(cookies.clone().headers.raw()['set-cookie']).to.eql(['a=1','b=2']);
        const headers = new fetch.Headers([['X-A','a']]);
        headers.append('x-A','b');
        expect(() => headers.set('x-a','a\r\nb')).to.throw(TypeError);
        expect(headers.get('X-A')).to.equal('a, b');
        const res = await fetch(new URL('http://h/404#local'), {
            method:'post', headers, body:new URLSearchParams({a:'é b'})
        });
        expect(res.ok).to.equal(false);
        expect(res.status).to.equal(404);
        expect(res.headers.get('X-A')).to.equal('b');
        expect(await res.clone().json()).to.eql({n:1});
        expect(await res.text()).to.equal('{"n":1}');
        expect(res.bodyUsed).to.equal(true);
        expect(await res.json().catch(e=>e)).to.be.instanceOf(TypeError);
        expect(() => res.clone()).to.throw(TypeError);
        for (const opts of [{body:'x'}, {agent:{}}, {redirect:'manual'}])
            await fetch('http://h/',opts).then(()=>{throw Error('accepted')},()=>{});
        await fetch('file:///etc/hosts').then(()=>{throw Error('accepted')},()=>{});
    "#;
    journal(&Inside::new().await.run(&job(code), &host).await);
    let lines = host.0.lock().unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("POST http://h/404 "));
    assert!(lines[0].contains("x-a=a, b") && lines[0].contains("a=%C3%A9+b"));
}

#[tokio::test]
async fn chai_checks_json_bodies_and_schemas() {
    let code = r#"
        const body = {people:[{'e.mail':'test@example.org'}]};
        expect(body).to.have.jsonBody();
        expect(body).to.have.jsonBody(JSON.parse(JSON.stringify(body)));
        expect(body).to.have.jsonBody('people[0]["e.mail"]', 'test@example.org');
        expect(body).not.to.have.jsonBody('people[0].constructor');
        expect(body).not.to.have.jsonBody('people[0]', null);
        expect(() => expect(body).to.have.jsonBody('people[1]')).to.throw();
        const schema = {type:'string', format:'email'};
        expect('test@example.org').to.have.jsonSchema(schema);
        expect('invalid').not.to.have.jsonSchema(schema);
        expect(() => expect('invalid').to.have.jsonSchema(schema)).to.throw(/email/);
        expect(() => expect({}).to.have.jsonSchema({type:'wrong'})).to.throw();
        expect(() => expect({}).to.have.jsonSchema({$async:true})).to.throw();
    "#;
    shown(&job(code)).await;
}

/// Appel, et le nom que son refus doit citer.
const ABSENT: [(&str, &str); 15] = [
    ("bru.utils.x()", "bru.utils"),
    (
        "bru.getOauth2CredentialVar('a')",
        "bru.getOauth2CredentialVar",
    ),
    ("bru.grpc.x()", "bru.grpc"),
    (
        "bru.resetOauth2Credential('a')",
        "bru.resetOauth2Credential",
    ),
    ("req.onFail(() => 0)", "req.onFail"),
    ("crypto.randomUUID()", "crypto"),
    ("path.join('a')", "path"),
    ("uuid.v1()", "uuid.v1"),
    ("require('uuid').parse('a')", "uuid.parse"),
    (
        "require('nanoid').customAlphabet('ab')",
        "nanoid.customAlphabet",
    ),
    ("axios.defaults.timeout", "axios.defaults"),
    ("axios.interceptors.request", "axios.interceptors"),
    (
        "new (require('node-fetch').Request)('http://h/')",
        "node-fetch.Request",
    ),
    (
        "new (require('node-fetch').Response)('').blob()",
        "node-fetch.Response.blob",
    ),
    (
        "await bru.sendRequest({ url: 'http://h/', responseType: 'stream' })",
        "bru.sendRequest({ responseType: 'stream' })",
    ),
];

/// Une fonction de Bruno ou d'une bibliothèque que nous n'avons pas se refuse par son nom, jamais par « not a function ».
#[tokio::test]
async fn what_is_missing_is_refused_by_name() {
    let mut child = Inside::new().await;
    for (call, name) in ABSENT {
        let outcome = child.run(&job(call), &Nobody).await;
        let failure = outcome
            .failure
            .unwrap_or_else(|| panic!("{call} est passé"));
        assert!(
            failure.message.contains(name),
            "{call} : {}",
            failure.message
        );
    }
    let code = r"
        expect(uuid.validate(uuid.v4())).to.equal(true);
        expect(uuid.validate('a')).to.equal(false);
        expect(nanoid.nanoid(5)).to.have.lengthOf(5);
        expect(nanoid(6)).to.have.lengthOf(6);
        const sum = axios.spread((a, b) => a + b)(await axios.all([1, Promise.resolve(2)]));
        expect(sum).to.equal(3);
        jwt.sign({ a: 1 }, 'clef', (error, token) => expect(jwt.verify(token, 'clef').a).to.equal(1));
    ";
    journal(&child.run(&job(code), &Nobody).await);
}

/// QuickJS n'a pas `Intl` : « 1 234,5 » s'écrit « 1,234.5 », sans erreur.
#[tokio::test]
async fn a_language_without_effect_is_reported() {
    let mut child = Inside::new().await;
    let asked = child.run(&job("console.log((1234.5).toLocaleString('fr-FR'), new Date(0).toLocaleDateString('fr-FR'))"), &Nobody).await;
    let notices: Vec<_> = asked.notices.iter().map(Error::to_string).collect();
    assert_eq!(notices, ["script.locale name=toLocaleString"]);
    let plain = child
        .run(
            &job("(1234.5).toLocaleString(); 'a'.localeCompare('b')"),
            &Nobody,
        )
        .await;
    assert!(plain.notices.is_empty());
}
