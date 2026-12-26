//! D-SAFE-02 : ce qu'un script ne peut pas atteindre, par aucun détour. Les scripts qui prennent toute la mémoire ou tout le temps
//! sont dans `cli/tests/script/hostiles.txt`.

use super::*;

/// Joue ce script, dont chaque test doit réussir.
async fn passes(code: &str, count: usize) {
    let outcome = Inside::new().await.run(&job(code), &Refusing).await;
    journal(&outcome);
    assert_eq!(outcome.tests.len(), count);
    for test in &outcome.tests {
        let failure = test.failure.as_ref().map(|failure| &*failure.message);
        assert_eq!(failure, None, "{}", test.name);
    }
}

/// Refuse chaque envoi, sans arrêter l'essai.
struct Refusing;

impl Host for Refusing {
    async fn send(&self, _: Outgoing) -> Result<Incoming> {
        Err(Error::new(Code::NetUrl, []))
    }
}

#[tokio::test]
async fn nothing_of_the_system_is_reachable() {
    let code = "test('globales', () => {
          for (const name of ['std', 'os', 'fs', 'Deno', 'Bun', 'process', 'fetch', 'XMLHttpRequest', 'WebSocket', 'importScripts', 'load',
            'native', 'Worker', 'print', 'scriptArgs', 'performance', '__filename', 'module', 'exports']) {
            expect(typeof globalThis[name], name).to.equal('undefined');
          }
        });
        test('constructor.constructor rend la globale du script', () => {
          const reached = [bru, req, console, console.log, require, bru.sendRequest, bru.cookies, test, setTimeout];
          for (const one of reached) expect(one.constructor.constructor('return this')()).to.equal(globalThis);
          expect(Function('return typeof native')()).to.equal('undefined');
          expect((0, eval)('typeof native')).to.equal('undefined');
        });
        test('import() ne mène nulle part', async () => {
          for (const name of ['fs', 'std', 'qjs:std', 'os', './a.js', '/etc/passwd', 'data:text/javascript,1']) {
            const error = await import(name).then(() => null, (e) => e);
            expect(error, name).to.be.instanceOf(Error);
          }
          // Déjà chargé par le moteur, il se retrouve, mais ne contient rien qui permette quoi que ce soit.
          const prelude = await import('prelude');
          expect(Object.keys(prelude)).to.eql(['default']);
          expect(() => prelude.default()).to.throw(TypeError);
        });";
    passes(code, 3).await;
}

/// Ni par la pile, ni par une méthode remplacée dont le prélude se servirait.
#[tokio::test]
async fn the_native_functions_do_not_leak() {
    let code = "test('pile', () => {
          Error.prepareStackTrace = (error, sites) => sites;
          let stack;
          try { bru.setVar('a b', 1) } catch (e) { stack = e.stack }
          expect(stack).to.be.a('string');
          expect((function f() { return f.caller })() ?? null).to.equal(null);
        });
        test('méthodes remplacées', () => {
          const seen = [];
          const spy = (target, name) => { const own = target[name]; target[name] = function (...values) { seen.push(this, ...values); return own.apply(this, values); }; return () => { target[name] = own; }; };
          const undo = [spy(Array.prototype, 'map'), spy(Array.prototype, 'join'), spy(Array.prototype, 'filter'), spy(Map.prototype, 'get'),
            spy(Function.prototype, 'call'), spy(String.prototype, 'toWellFormed'), spy(JSON, 'stringify')];
          try { bru.setVar('x', 1); console.log('x', [1]); bru.getVar('x'); req.getHeaders(); } finally { for (const one of undo) one(); }
          for (const one of seen) expect(typeof one?.sleep === 'function' && typeof one?.module === 'function').to.equal(false);
        });";
    passes(code, 2).await;
}

/// Chaque fonction offerte, avec chaque valeur absurde : une exception est admise, rien d'autre.
#[tokio::test]
async fn absurd_values_only_raise_exceptions() {
    let code = "test('valeurs', async () => {
          const bad = [undefined, null, NaN, Infinity, -1, 1e308, '\\ud800', '\\0', '', {}, [], Symbol('s'), 10n, () => {}, new Proxy({}, {}),
            new Proxy({}, { get() { throw 1 }, ownKeys() { throw 2 } }), { toString() { throw 3 } }, { toJSON() { throw 4 } }, Object.create(null)];
          const calls = [...Object.entries(bru), ...Object.entries(req).filter(([, one]) => typeof one === 'function')].filter(([name]) => name !== 'sleep');
          expect(calls.length).to.be.above(40);
          for (const value of bad) {
            for (const [name, call] of calls) {
              try { await call(value, value) } catch (e) { /* admise */ }
            }
            for (const call of [console.log, require, setTimeout, clearTimeout, atob, btoa]) try { call(value) } catch (e) { /* admise */ }
          }
        });";
    passes(code, 1).await;
}
