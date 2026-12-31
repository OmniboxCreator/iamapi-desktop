// Écrit releve-assertions.json : le verdict de Bruno 4.4.0 sur chaque ligne de assertions.json, par son propre moteur, celui de `bru run`.
// `null` si la vérification réussit, sinon son message. Se lance comme releve.mjs. `cli/tests/hooks/assertions.rs` compare. Le
// quatrième champ d'un cas dit pourquoi IamApi s'en écarte exprès.
import { createRequire } from 'node:module';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const require = createRequire(join(resolve(process.argv[2]), 'x.js'));
const { AssertRuntime, ScriptRuntime } = require('@usebruno/js');
// Le moteur se charge avec le premier script ; les vérifications n'attendent pas.
await new ScriptRuntime({ runtime: 'quickjs' }).runRequestScript('1', { headers: {} }, {}, {}, here, () => {}, {}, {});
const { corps, cas } = JSON.parse(readFileSync(join(here, 'assertions.json'), 'utf8'));
const lines = cas.map(([name, operator, value]) => ({ name, value: value === null ? operator : `${operator} ${value}`, enabled: true }));
const response = { status: 200, statusText: 'OK', headers: { 'content-type': 'application/json' }, data: corps, responseTime: 12 };
const request = { method: 'GET', url: 'http://127.0.0.1:1/x', headers: {} };
const found = new AssertRuntime({ runtime: 'quickjs' }).runAssertions(lines, request, response, {}, { cinq: '5', nom: 'Ada' }, {});
writeFileSync(join(here, 'releve-assertions.json'), `${JSON.stringify(found.map(({ error }) => error ?? null), null, 1)}\n`);
