//! F-SCRIPT-16 : une erreur dit où elle est, dans le code tel qu'il est écrit.

use super::*;

async fn failure(code: &str) -> Failure {
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    outcome.failure.expect("devait échouer")
}

/// Première position : ligne et colonne.
fn at(failure: &Failure) -> Option<(u32, u32)> {
    let first = failure.trace.first()?;
    assert_eq!(first.file.as_str(), "dossier/requête (1).yml");
    Some((first.line, first.column))
}

#[tokio::test]
async fn an_exception_is_placed_in_the_script_as_written() {
    let cases = [
        (
            "null.x",
            (1, 1),
            "TypeError: cannot read property 'x' of null",
        ),
        (
            "// é€😀\nconst a = {};\n  a.b.c();",
            (3, 3),
            "TypeError: cannot read property 'c' of undefined",
        ),
        (
            "'é€😀'; rien",
            (1, 8),
            "ReferenceError: rien is not defined",
        ),
        (
            "\r\n  throw new RangeError('oups')",
            (2, 13),
            "RangeError: oups",
        ),
        (
            "function f() {\n  return rien;\n}\nf();",
            (2, 10),
            "ReferenceError: rien is not defined",
        ),
        (
            "await bru.sleep(1);\nrien;",
            (2, 1),
            "ReferenceError: rien is not defined",
        ),
        (
            "let a = 1;\nlet b = ;",
            (2, 9),
            "SyntaxError: unexpected token in expression: ';'",
        ),
    ];
    let mut found = Vec::new();
    for (code, ..) in cases {
        let failure = failure(code).await;
        assert_eq!(failure.error.to_string(), "script.exception");
        assert_eq!(failure.origin, Origin::Request);
        found.push((at(&failure), failure.message));
    }
    let expected = cases.map(|(_, place, message)| (Some(place), message.to_owned()));
    assert_eq!(found, expected);
}

/// Fins de ligne d'un vieux Mac, dont une dans un commentaire, et « UTF-8 avec BOM » du Bloc-notes.
#[tokio::test]
async fn every_way_to_end_a_line_counts_and_a_byte_order_mark_does_not() {
    for (code, place) in [
        ("/* un\rdeux */\r// trois\r\n  rien;\r", (4, 3)),
        ("\u{feff}rien;", (1, 1)),
    ] {
        let failure = failure(code).await;
        assert_eq!(at(&failure), Some(place), "{code:?}");
        assert_eq!(failure.message, "ReferenceError: rien is not defined");
    }
}

/// Rien à lire ne veut pas dire que le moteur n'a plus de mémoire.
#[tokio::test]
async fn an_error_without_name_nor_message_is_placed() {
    let failure = failure("const e = new Error();\ne.name = '';\nthrow e;").await;
    assert_eq!(failure.error.to_string(), "script.exception");
    assert_eq!((at(&failure), &*failure.message), (Some((1, 15)), ""));
}

/// Le script a fini de compter pour lui-même : l'utilisateur n'attend pas ses minuteries pour lire l'erreur, mais ses tests vont au bout.
#[tokio::test]
async fn an_error_is_told_without_waiting_for_the_rest() {
    let code = "setTimeout(() => {}, 86400000); test('fini', () => bru.sleep(20)); throw new Error('tout de suite')";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    assert_eq!(outcome.failure.unwrap().message, "Error: tout de suite");
    assert!(outcome.tests[0].failure.is_none());
}

#[tokio::test]
async fn the_trace_goes_from_the_error_to_the_caller() {
    let failure =
        failure("const f = () => { throw new Error('ici') };\nconst g = () => f();\n\ng();").await;
    let lines: Vec<_> = failure.trace.iter().map(|frame| frame.line).collect();
    assert_eq!(lines, [1, 2, 4]);
}

#[tokio::test]
async fn literal_private_keys_stay_out_of_diagnostics() {
    for key in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
        let code = format!(
            "const pem = `-----BEGIN {key}-----\nSENTINELLE\n-----END {key}-----`;\nconsole.log(pem);\nthrow Error(pem);"
        );
        let outcome = Inside::new().await.run(&job(&code), &Nobody).await;
        let failure = outcome.failure.expect("devait échouer");
        assert_eq!(at(&failure).map(|pos| pos.0), Some(5));
        assert_eq!(failure.message, "•••");
        assert_eq!(outcome.journal[0].text, "•••");
        assert!(failure.excerpt.is_empty());
    }
}

#[tokio::test]
async fn the_excerpt_shows_the_lines_around() {
    let code = format!("un;\r\ndeux\ntrois\nquatre\n{}\nsix\nsept", "x".repeat(300));
    let code = format!("const un = 1, deux = 2, trois = 3, quatre = 4;{code}");
    let failure = failure(&code).await;
    let lines: Vec<_> = failure
        .excerpt
        .iter()
        .map(|(rank, line)| (*rank, &**line))
        .collect();
    let long = format!("{}…", "x".repeat(200));
    assert_eq!(
        lines,
        [
            (2, "deux"),
            (3, "trois"),
            (4, "quatre"),
            (5, &*long),
            (6, "six")
        ]
    );
}

#[tokio::test]
async fn the_excerpt_shows_neither_line_ends_nor_a_byte_order_mark() {
    let failure = failure("\u{feff}const a = 1;\r\n// deux\rrien;\r\n").await;
    let expected = [
        (1, "const a = 1;".to_owned()),
        (2, "// deux".to_owned()),
        (3, "rien;".to_owned()),
        (4, String::new()),
    ];
    assert_eq!(failure.excerpt, expected);
}

/// Une accolade de trop ferme l'enveloppe : la faute est à la fin du script, jamais dans nos lignes.
#[tokio::test]
async fn a_brace_too_many_or_too_few_stays_in_the_script() {
    for code in ["if (true) {\n  bru.sleep(1);", "bru.sleep(1);\n}"] {
        let failure = failure(code).await;
        assert!(
            failure.message.starts_with("SyntaxError"),
            "{}",
            failure.message
        );
        assert_eq!(at(&failure).map(|(line, _)| line), Some(2), "{code}");
    }
}

#[tokio::test]
async fn any_thrown_value_is_shown() {
    for (code, message) in [
        ("throw 'texte'", "texte"),
        ("throw 5", "5"),
        ("throw undefined", "undefined"),
        ("throw { toString() { return 'objet' } }", "objet"),
        ("throw Object.create(null)", ""),
        (
            "throw { get message() { throw 1 }, toString() { throw 2 } }",
            "",
        ),
        (
            "throw Object.assign(new Error('m'), { name: 'Mien' })",
            "Mien: m",
        ),
        (
            "const e = new Error('m'); Object.defineProperty(e, 'stack', { get() { throw 3 } }); throw e",
            "Error: m",
        ),
    ] {
        assert_eq!(failure(code).await.message, message, "{code}");
    }
}

/// Un `await` oublié : l'erreur se perdrait.
#[tokio::test]
async fn a_forgotten_rejection_is_reported_without_stopping_the_script() {
    let code = "(async () => {\n  rien;\n})();\nconst p = Promise.reject(new Error('attrapée plus tard')); await bru.sleep(1); p.catch(() => {});
        setTimeout(() => { throw new Error('minuterie') }, 1); console.log('suite');";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    assert_eq!(journal(&outcome), "suite");
    let rejections: Vec<_> = outcome
        .rejections
        .iter()
        .map(|one| (at(one).unwrap().0, &*one.message))
        .collect();
    let expected = [
        (2, "ReferenceError: rien is not defined"),
        (5, "Error: minuterie"),
    ];
    assert_eq!(rejections, expected);
    let outcome = Inside::new()
        .await
        .run(&job("Promise.reject(null)"), &Nobody)
        .await;
    assert_eq!(outcome.rejections[0].message, "null");
    // L'échec du script lui-même n'est pas compté deux fois.
    let outcome = Inside::new()
        .await
        .run(&job("await Promise.reject(new Error('dite'))"), &Nobody)
        .await;
    assert_eq!(outcome.failure.unwrap().message, "Error: dite");
    assert!(outcome.rejections.is_empty());
}

#[tokio::test]
async fn what_was_done_before_the_error_remains() {
    let code = "bru.setVar('a', 1); req.setMethod('PUT'); test('bon', () => {}); console.log('avant'); throw new Error('fin')";
    let outcome = Inside::new().await.run(&job(code), &Nobody).await;
    assert_eq!(outcome.failure.unwrap().message, "Error: fin");
    assert_eq!(
        (
            outcome.variables.len(),
            outcome.tests.len(),
            outcome.journal.len()
        ),
        (1, 1, 1)
    );
    assert_eq!(outcome.request.method.as_deref(), Some("PUT"));
}

#[tokio::test]
async fn a_promise_nothing_can_keep_stops_the_script_at_once() {
    let failure = failure("await new Promise(() => {})").await;
    assert_eq!(failure.error.to_string(), "script.stalled");
}

#[tokio::test]
async fn engine_limits_have_their_own_code() {
    assert_eq!(
        failure("function f() { return f() + 1 } f()")
            .await
            .error
            .to_string(),
        "script.stack"
    );
    assert_eq!(
        failure("const a = []; for (;;) a.push(new Array(1000).fill(1))")
            .await
            .error
            .to_string(),
        "script.memory"
    );
    let pending = failure("for (;;) bru.sleep(60000)").await;
    assert_eq!(
        pending.message,
        "Error: Plus de 256 envois et minuteries en attente."
    );
}

/// D-SEC-04 : console, message d'erreur, extrait, nom et message de test, promesse oubliée.
#[tokio::test]
async fn no_secret_comes_out() {
    const SECRET: &str = "S3nt\"in elle&é";
    let code = r#"const s = bru.getEnvVar('s'), autre = bru.getEnvVar('autre'); // S3nt"in elle&é
        console.log(s, { s }, encodeURIComponent(s), btoa(encodeURIComponent(s)), autre.mdp, 'en plus : cookie-123');
        test('nom ' + s, () => { throw new Error(s) }); (async () => { throw new Error('perdue ' + s) })();
        throw new Error('fin ' + s)"#;
    let variable = |name: &str, value| Variable {
        scope: Scope::Environment,
        name: name.to_owned(),
        value,
    };
    let object = Content::Secret(
        Secret::new(r#"{"mdp":"mot de passe"}"#),
        Some(crate::model::ValueType::Object),
    );
    let job = Job {
        variables: vec![
            variable("s", Content::Secret(Secret::new(SECRET), None)),
            variable("autre", object),
        ],
        secrets: vec![Secret::new("cookie-123")],
        ..job(code)
    };
    let outcome = Inside::new().await.run(&job, &Nobody).await;
    let mut shown: Vec<_> = outcome
        .journal
        .iter()
        .map(|line| line.text.clone())
        .collect();
    let failure = outcome.failure.unwrap();
    let test = &outcome.tests[0];
    shown.extend([
        test.name.clone(),
        test.failure.as_ref().unwrap().message.clone(),
    ]);
    shown.extend([
        outcome.rejections[0].message.clone(),
        failure.message.clone(),
    ]);
    shown.push(format!("{:?}", failure.excerpt));
    let shown = shown.join("\n");
    for part in ["S3nt", "UzNudC", "mot de passe", "cookie-123"] {
        assert!(!shown.contains(part), "{part} dans {shown}");
    }
    assert!(shown.matches("•••").count() >= 9, "{shown}");
}

fn secret(name: &str, value: &str, kind: Option<crate::model::ValueType>) -> Variable {
    Variable {
        scope: Scope::Environment,
        name: name.to_owned(),
        value: Content::Secret(Secret::new(value), kind),
    }
}

/// chai coupe ce qu'il cite à 40 caractères et y échappe l'apostrophe ; QuickJS et nos erreurs s'en tiennent aussi à une longueur. Coupé, le
/// secret n'y serait plus reconnu.
#[tokio::test]
async fn a_secret_is_quoted_whole_or_not_at_all() {
    const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    let long = TOKEN.repeat(20);
    // Plus long que les messages de QuickJS.
    let word = format!("{}-fin", "motdepasse".repeat(30));
    let code = "const token = bru.getEnvVar('token'), quoted = bru.getEnvVar('quoted'), long = bru.getEnvVar('long');
        const basic = 'Basic ' + btoa('moi:' + quoted);
        const all = [token, quoted, long, basic, [token], [1, quoted], { a: 1, token }, { quoted }, new Error(token), new Map([['k', token]]), { a: { quoted } }];
        const calls = all.flatMap((one) => [() => expect('x').to.equal(one), () => expect(one).to.be.null, () => expect([1]).to.include(one),
          () => expect({ a: 1 }).to.have.property('a', one), () => assert.strictEqual(1, one), () => expect('x').to.satisfy(() => false, one)]);
        calls.push(() => expect({}).to.have.property(token), () => expect({}).to.have.nested.property(token), () => expect('x').to.match(new RegExp(quoted)),
          () => expect({}).to.have.keys(token), () => expect(() => { throw new Error(token) }).to.throw('autre'), () => expect(1, quoted).to.equal(2),
          () => JSON.parse(token), () => JSON.parse(quoted), () => JSON.parse(bru.getEnvVar('word')), () => bru.setVar(token + '/', 1), () => require(token), () => require('./' + token),
          () => bru.interpolate(`{{$${token}}}`), () => bru.setVar(long + '/', 1),
          () => undefined[token], () => { null[token] = 1 }, () => { 'use strict'; Object.freeze({ [token]: 1 })[token] = 2 }, () => import(long));
        for (const call of calls) try { await call(); console.log('RIEN') } catch (e) { console.log(e.message) }";
    let job = Job {
        variables: vec![
            secret("token", TOKEN, None),
            secret("quoted", "p'ass-word-1234", None),
            secret("long", &long, None),
            secret("word", &word, None),
        ],
        ..job(code)
    };
    let shown = shown(&job).await;
    assert_eq!(shown.lines().count(), 84, "{shown}");
    let basic = "bW9pOnAn"; // Début de « moi:p' » en base64.
    for part in ["eyJ", "ass-w", "motde", "RIEN", &basic[6..]] {
        assert!(!shown.contains(part), "{part} dans {shown}");
    }
    assert!(shown.contains("expected 'x' to equal '•••'"), "{shown}");
}

/// Troisième correctif de `vendor/rquickjs-sys` : ce qui ne tient pas dans un message du moteur est remplacé, jamais coupé.
#[tokio::test]
async fn the_engine_never_cuts_what_it_quotes() {
    let code = "const calls = (name) => [() => undefined[name], () => { 'use strict'; Object.freeze({ [name]: 1 })[name] = 2 }, () => import(name)];
        for (const [letter, length] of [['a', 63], ['a', 64], ['é', 31], ['é', 32], ['a', 300]])
          for (const call of calls(letter.repeat(length))) try { await call() } catch (e) { console.log(e.message) }";
    let mut expected = Vec::new();
    for (letter, length, is_name, is_message) in [
        ("a", 63, true, true),
        ("a", 64, false, true),
        ("é", 31, true, true),
        ("é", 32, false, true),
        ("a", 300, false, false),
    ] {
        let whole = letter.repeat(length);
        let name = if is_name { &whole } else { "…" };
        expected.push(format!("cannot read property '{name}' of undefined"));
        expected.push(format!("'{name}' is read-only"));
        expected.push(match is_message {
            true => format!("could not load module '{whole}'"),
            false => "could not load module '…".to_owned(),
        });
    }
    assert_eq!(shown(&job(code)).await, expected.join("\n"));
}

/// Ce que chai coupe sans danger, ou ne coupe pas, s'écrit comme chez Bruno.
#[tokio::test]
async fn a_message_of_chai_stays_the_one_of_bruno() {
    let code = "const s = 'abcdefghijklmnopqrstuvwxyz'; class Chien {};
        for (const one of [s, 'a\\nb', 5, null, [1, 2, 3], { a: 1, b: s, c: s }, { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8, i: 9 }, Promise.resolve(1),
          Array(50).fill(1), Chien, 's'.repeat(41), \"d'accord\", 's'.repeat(5000)]) {
          try { expect(one).to.be.undefined } catch (e) { console.log(e.message.slice(9, -16)) }
        }";
    assert_eq!(
        shown(&job(code)).await,
        [
            "'abcdefghijklmnopqrstuvwxyz'",
            "'a\\nb'",
            "5",
            "null",
            "[ 1, 2, 3 ]",
            "{ a: 1, …(2) }",
            "{ a: 1, b: 2, c: 3, d: 4, e: 5, …(4) }",
            "Promise{…}",
            "[ 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, …(40) ]",
            "[Function Chien]",
            &format!("'{}'", "s".repeat(41)),
            "'d'accord'",
            "…(5002)",
        ]
        .join("\n")
    );
}

/// JSON.parse cite le mot où il s'arrête. Entier ou d'un seul caractère, il ne trahit rien.
#[tokio::test]
async fn a_text_that_is_not_json_is_still_explained() {
    let code = "for (const text of ['undefined', '<html>', 'Bad Gateway', '{\"a\":é}', '']) try { JSON.parse(text) } catch (e) { console.log(e.name, e.message) }
        console.log(JSON.parse('[1,2]', (key, value) => (key === '0' ? 5 : value)).join(), JSON.parse.length);";
    assert_eq!(
        shown(&job(code)).await,
        "SyntaxError unexpected token: 'undefined'\nSyntaxError unexpected token: '<'\nSyntaxError unexpected token: 'B…'\nSyntaxError Unexpected token '\\u00e9' in JSON\nSyntaxError Unexpected end of JSON input\n5,2 2"
    );
}

/// Le script reçoit un nombre, et l'écrit comme JavaScript.
#[tokio::test]
async fn a_secret_number_is_masked_as_a_script_writes_it() {
    let numbers = [
        "1e5",
        "1e16",
        "12345678901234567890123",
        "1.0",
        "12345678901234567890",
        "9007199254740993",
        "0.10",
        "1e21",
        "2.5e-7",
        "-3e2",
        "0.000001",
        "123",
    ];
    let variables = numbers.iter().enumerate().map(|(rank, number)| {
        secret(
            &format!("n{rank}"),
            number,
            Some(crate::model::ValueType::Number),
        )
    });
    let object = r#"{"pin":4e3}"#;
    let object = secret("o", object, Some(crate::model::ValueType::Object));
    let job = Job {
        variables: variables.chain([object]).collect(),
        ..job("for (const name of Object.keys(bru.getAllEnvVars()).filter((one) => one !== 'o')) console.log(bru.getEnvVar(name));
            console.log(bru.getEnvVar('o').pin);")
    };
    assert_eq!(shown(&job).await, ["•••"; 13].join("\n"));
}

/// Le masquage d'un très gros secret coûterait trop : mieux vaut ne rien montrer.
#[tokio::test]
async fn too_much_secret_text_hides_everything_the_script_says() {
    let code = "bru.setEnvVar('jeton', 'x'.repeat(65 * 1024)); console.log(bru.getEnvVar('jeton')); test('t', () => { throw new Error('m') });";
    let job = Job {
        variables: vec![Variable {
            scope: Scope::Environment,
            name: "jeton".to_owned(),
            value: Content::Missing,
        }],
        ..job(code)
    };
    let outcome = Inside::new().await.run(&job, &Nobody).await;
    assert_eq!(journal(&outcome), "•••");
    let test = &outcome.tests[0];
    let failure = test.failure.as_ref().unwrap();
    assert_eq!([&*test.name, &*failure.message], ["•••"; 2]);
    assert!(failure.excerpt.iter().all(|(_, line)| line == "•••"));
    assert_eq!(outcome.notices[0].to_string(), "script.secrets kib=64");
    assert!(outcome.variables[0].secret);
}

/// Dix mille tests en échec dans un gros fichier : situer chacun ne relit pas tout le fichier.
#[tokio::test]
async fn placing_thousands_of_failures_stays_quick() {
    let padding = "// remplissage\n".repeat(100_000);
    let code = format!(
        "{padding}for (let i = 0; i < 9000; i++) await test('t', () => {{ throw new Error('m') }});"
    );
    let started = std::time::Instant::now();
    let outcome = Inside::new().await.run(&job(&code), &Nobody).await;
    assert_eq!(outcome.tests.len(), 9000);
    let last = outcome.tests[8999].failure.as_ref().unwrap();
    assert_eq!(last.trace[0].line, 100_001);
    // Une borne très large : relire le fichier à chaque fois prendrait plusieurs minutes.
    assert!(started.elapsed() < PATIENCE, "{:?}", started.elapsed());
}
