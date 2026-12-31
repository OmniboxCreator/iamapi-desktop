//! `pm.request.url.query`, traduit, puis joué : l'adresse qui part, et ce que le script a lu.

use super::scripts::{Echo, POST, PRE, job, translated, written};
use super::*;
use crate::script::Runner;

/// Joue `code` sur cette adresse. Rend celle qu'il laisse, et la variable `vu`.
async fn played(listen: &str, url: &str, code: &str) -> (String, Value) {
    let (code, reasons) = translated(listen, code);
    assert!(reasons.is_empty(), "{reasons:?}\n{code}");
    let mut job = job(&code, listen == POST);
    job.request.url = url.to_owned();
    let mut runner = Runner::with_program(Default::default());
    let outcome = runner.run(&job, &Echo).await.unwrap();
    if let Some(failure) = &outcome.failure {
        panic!("{}\n{code}", failure.message);
    }
    let seen = written(&outcome, "vu").unwrap_or_default();
    (outcome.request.url.unwrap_or_else(|| url.to_owned()), seen)
}

const FROM: &str = "{{base}}/a?q=un&n=1&q=deux&vide&page={{page}}#fin";

/// Ce que chaque écriture laisse après `{{base}}/a`.
const WRITES: &[(&str, &str)] = &[
    (
        "query.add('x=1&')",
        "?q=un&n=1&q=deux&vide&page={{page}}&x=1%26#fin",
    ),
    (
        "query.add({ key: 'x', value: 5 })",
        "?q=un&n=1&q=deux&vide&page={{page}}&x=5#fin",
    ),
    (
        "query.add({ key: 'a=b', value: 'c&d#{{e}}=f' })",
        "?q=un&n=1&q=deux&vide&page={{page}}&a%3Db=c%26d%23{{e}}=f#fin",
    ),
    (
        "query.add({ key: 'x', value: '1', disabled: true })",
        "?q=un&n=1&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.prepend('x=1')",
        "?x=1&q=un&n=1&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.insert({ key: 'x', value: '1' }, 'n')",
        "?q=un&x=1&n=1&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.insertAfter({ key: 'x' }, 'n')",
        "?q=un&n=1&x&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.upsert({ key: 'n', value: '2' })",
        "?q=un&n=2&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.upsert({ key: 'm', value: '2' })",
        "?q=un&n=1&q=deux&vide&page={{page}}&m=2#fin",
    ),
    ("query.remove('q')", "?n=1&vide&page={{page}}#fin"),
    (
        "query.remove((one) => one.value === 'un')",
        "?n=1&q=deux&vide&page={{page}}#fin",
    ),
    ("query.clear()", "#fin"),
    (
        "query.repopulate([{ key: 'z', value: 'é è' }])",
        "?z=é è#fin",
    ),
    (
        "query.assimilate([{ key: 'n', value: '3' }, { key: 'y', value: '4' }], true)",
        "?n=3&y=4#fin",
    ),
    (
        "query.each((one) => { if (one.key === 'n') one.value = '9'; })",
        "?q=un&n=9&q=deux&vide&page={{page}}#fin",
    ),
    (
        "query.one('n').disabled = true",
        "?q=un&q=deux&vide&page={{page}}#fin",
    ),
    (
        "addQueryParams('x=1&y=2')",
        "?q=un&n=1&q=deux&vide&page={{page}}&x=1&y=2#fin",
    ),
    (
        "addQueryParams([{ key: 'x', value: '1' }])",
        "?q=un&n=1&q=deux&vide&page={{page}}&x=1#fin",
    ),
    (
        "removeQueryParams(['q', { key: 'n' }])",
        "?vide&page={{page}}#fin",
    ),
    (
        "removeQueryParams('vide')",
        "?q=un&n=1&q=deux&page={{page}}#fin",
    ),
];

#[tokio::test]
async fn a_changed_parameter_changes_the_address_and_nothing_else() {
    for (call, expected) in WRITES {
        let (url, _) = played(PRE, FROM, &format!("pm.request.url.{call};")).await;
        assert_eq!(url, format!("{{{{base}}}}/a{expected}"), "{call}");
    }
    let add = "pm.request.url.query.add('x=1')";
    for (from, expected) in [
        ("https://a.test", "https://a.test?x=1"),
        ("https://a.test/?", "https://a.test/?x=1"),
        ("https://a.test/#a?b", "https://a.test/?x=1#a?b"),
        ("https://a.test/{{?Nom}}", "https://a.test/{{?Nom}}?x=1"),
    ] {
        assert_eq!(played(PRE, from, add).await.0, expected);
    }
}

#[tokio::test]
async fn parameters_are_read_as_in_postman() {
    let code = "const q = pm.request.url.query;
pm.environment.set('vu', [q.get('q'), q.get('vide'), q.get('absent') === undefined, q.get('page'), q.has('n'), q.has('q', 'un'), q.has('n', '2'),
  q.count(), q.idx(1).value, q.indexOf('n'), q.map('key').length, q.filter({ key: 'q' }).length, q.find((one) => one.key === 'n').value,
  q.reduce((all, one) => all + one.key, ''), q.toObject(), q.toString(), q.all()[3]]);";
    let (url, seen) = played(PRE, FROM, code).await;
    assert_eq!(url, FROM);
    assert_eq!(
        seen,
        json!([
            "deux", "", true, "{{page}}", true, true, false, 5, "1", 1, 5, 2, "1", "qnqvidepage",
            {"q": ["un", "deux"], "n": "1", "vide": "", "page": "{{page}}"},
            "q=un&n=1&q=deux&vide&page={{page}}",
            {"key": "vide", "value": null}
        ])
    );
}

/// Une liste gardée suit l'adresse, et un paramètre retiré ne la change plus.
#[tokio::test]
async fn a_kept_list_follows_the_address() {
    let code = "const q = pm.request.url.query, n = q.one('n');
n.value = '2'; q.remove('n'); n.value = '3';
pm.request.url += '&z=1';
pm.environment.set('vu', [q.count(), q.has('z'), q.has('n')]);
q.add('fin=oui');";
    let (url, seen) = played(PRE, "https://a.test/?n=1&m=1", code).await;
    assert_eq!(url, "https://a.test/?m=1&z=1&fin=oui");
    assert_eq!(seen, json!([2, true, false]));
}

/// Après l'envoi, l'adresse est encodée ; Postman montre la valeur comme elle a été écrite.
#[tokio::test]
async fn a_sent_parameter_reads_as_it_was_written() {
    let url = "https://a.test/?nom=%C3%A9t%C3%A9%20%7B1%7D&url=a%2Fb%26c&seul=100%25&coupe=%E9";
    let code = "pm.test('nom', () => pm.expect(pm.request.url.query.get('nom')).to.eql('été {1}'));
pm.environment.set('vu', pm.request.url.query.toObject());";
    let (_, seen) = played(POST, url, code).await;
    assert_eq!(
        seen,
        json!({"nom": "été {1}", "url": "a%2Fb%26c", "seul": "100%25", "coupe": "%E9"})
    );
}
