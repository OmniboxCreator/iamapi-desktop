//! `pm.cookies` et son bocal, traduits, puis joués sur un vrai bocal.

use super::scripts::{POST, PRE, job, translated, written};
use super::*;
use crate::cookies::Jar;
use crate::script::{self, Answered, CookieCall, Host, Incoming, Outcome, Outgoing, Ran, Runner};
use url::Url;

struct Kitchen(Jar);

impl Kitchen {
    fn answer(&self, call: CookieCall) -> crate::error::Result<Vec<script::Cookie>> {
        let at = |url: &str| {
            let whole = if url.contains("://") {
                url.to_owned()
            } else {
                format!("https://{url}")
            };
            Url::parse(&whole).unwrap()
        };
        let forget = |url: &str, name: Option<&str>| {
            let gone = self.0.aimed(&at(url), name).into_iter();
            self.0.delete(&gone.map(|one| one.key).collect::<Vec<_>>());
        };
        match call {
            CookieCall::List { url } => {
                return Ok(self
                    .0
                    .sent_to(&at(&url))
                    .iter()
                    .map(script::Cookie::from)
                    .collect());
            }
            CookieCall::Save { url, cookies } => {
                let saved = cookies.into_iter().map(|one| {
                    let one = one.at(&at(&url))?;
                    let shown = script::Cookie::from(&one);
                    self.0.save(one, None).map(|()| shown)
                });
                return saved.collect();
            }
            CookieCall::Remove { url, name } => forget(&url, Some(&name)),
            CookieCall::Empty { url } => forget(&url, None),
            CookieCall::Clear {} => self.0.clear(),
        }
        Ok(Vec::new())
    }
}

impl Host for Kitchen {
    async fn send(&self, _: Outgoing) -> crate::error::Result<Incoming> {
        panic!("envoi imprévu")
    }

    async fn cookies(&self, call: CookieCall) -> Ran {
        Ran {
            answer: self.answer(call).map(Answered::Cookies),
            changes: Vec::new(),
            secrets: Vec::new(),
        }
    }
}

async fn played(listen: &str, code: &str) -> Outcome {
    let (code, reasons) = translated(listen, code);
    assert!(reasons.is_empty(), "{reasons:?}\n{code}");
    let jar = Jar::default();
    let from = Url::parse("https://a.test:81/").unwrap();
    for set_cookie in ["JSESSIONID=abc123; Path=/; HttpOnly; Secure", "langue=fr"] {
        jar.receive(&from, set_cookie.as_bytes());
    }
    let mut runner = Runner::with_program(Default::default());
    let outcome = runner.run(&job(&code, listen == POST), &Kitchen(jar)).await;
    let outcome = outcome.unwrap();
    if let Some(failure) = &outcome.failure {
        panic!("{}\n{code}", failure.message);
    }
    outcome
}

#[tokio::test]
async fn the_cookies_of_the_request_are_read_as_in_postman() {
    let code = "pm.test('session', () => pm.expect(pm.cookies.has('JSESSIONID')).to.be.true);
pm.environment.set('vu', [pm.cookies.get('JSESSIONID'), pm.cookies.count(), pm.cookies.toObject().langue, pm.cookies.one('langue').name,
  pm.cookies.map((one) => one.name), pm.cookies.filter((one) => one.httpOnly).length, pm.cookies.idx(1).value, pm.cookies.all().length]);
pm.cookies.each((one) => pm.environment.set('dernier', one.name));
pm.environment.set('ancien', [responseCookies.length, responseCookies[0].name, postman.getResponseCookie('langue').value]);";
    let outcome = played(POST, code).await;
    assert!(outcome.tests[0].failure.is_none());
    assert_eq!(
        written(&outcome, "vu"),
        Some(json!([
            "abc123",
            2,
            "fr",
            "langue",
            ["JSESSIONID", "langue"],
            1,
            "fr",
            2
        ]))
    );
    assert_eq!(written(&outcome, "dernier"), Some(json!("langue")));
    assert_eq!(
        written(&outcome, "ancien"),
        Some(json!([2, "JSESSIONID", "fr"]))
    );
}

/// Les extraits de la documentation de Postman : avec un rappel, puis avec `await`.
#[tokio::test]
async fn the_jar_of_postman_keeps_its_own_ways() {
    let code = "const jar = pm.cookies.jar();
const note = (name) => (error, value) => pm.environment.set(name, [error, value]);
jar.set('b.test', 'session', 'un', note('pose'));
jar.get('b.test', 'session', note('lu'));
jar.get('b.test', 'absent', note('absent'));
await jar.set('https://b.test/v1/x', { name: 'objet', value: 'deux', httpOnly: true });
await jar.set('https://b.test/', 'ligne=a=b; Path=/; Max-Age=60; Secure; SameSite=Lax');
const all = await jar.getAll('https://b.test/v1/');
pm.environment.set('tous', [all.count(), all.get('ligne'), all.has('objet'), all.map((one) => one.name)]);
pm.environment.set('visibles', (await jar.getAll('http://b.test/v1/', { http: false, secure: true })).map((one) => one.name));
await jar.unset('https://b.test/', 'session');
jar.getAll('https://b.test/', (error, left) => pm.environment.set('reste', left.toObject()));
await jar.clear('https://b.test/v1/');
pm.environment.set('fin', [(await jar.getAll('https://b.test/v1/')).count(), pm.cookies.count()]);
try { await jar.set('https://b.test/', 'sans-valeur'); } catch (error) { pm.environment.set('refus', error.name); }";
    let outcome = played(PRE, code).await;
    let set = written(&outcome, "pose").unwrap();
    assert_eq!(set[0], Value::Null);
    assert_eq!(
        [
            &set[1]["name"],
            &set[1]["value"],
            &set[1]["domain"],
            &set[1]["path"]
        ],
        ["session", "un", "b.test", "/"]
    );
    for (name, expected) in [
        ("lu", json!([null, "un"])),
        ("absent", json!([null, null])),
        (
            "tous",
            json!([3, "a=b", true, ["objet", "session", "ligne"]]),
        ),
        ("visibles", json!(["session", "ligne"])),
        ("reste", json!({"ligne": "a=b"})),
        ("fin", json!([0, 2])),
        ("refus", json!("TypeError")),
    ] {
        assert_eq!(written(&outcome, name), Some(expected), "{name}");
    }
}

/// Un rappel qui n'en est pas un ne se refuse que là où Postman le refuse, et avant de toucher au bocal. Une date d'en-tête se lit.
#[tokio::test]
async fn a_callback_is_only_required_to_read() {
    let code = "const jar = pm.cookies.jar();
jar.set('https://b.test/', 'a', 'b', null);
const refused = [];
for (const read of [() => jar.get('https://b.test/', 'a', null), () => jar.getAll('https://b.test/', {}, 'x')])
  try { read(); } catch (error) { refused.push(error.message); }
pm.environment.set('refus', refused);
await jar.set('https://b.test/', 'date=1; Path=/; Expires=Wed, 21 Oct 2099 07:28:00 GMT');
pm.environment.set('bocal', (await jar.getAll('https://b.test/')).map((one) => [one.name, one.expires]));";
    let outcome = played(PRE, code).await;
    let refusal = "callback needs to be a function";
    assert_eq!(written(&outcome, "refus"), Some(json!([refusal, refusal])));
    assert_eq!(
        written(&outcome, "bocal"),
        Some(json!([
            ["a", "Infinity"],
            ["date", "2099-10-21T07:28:00.000Z"]
        ]))
    );
}
