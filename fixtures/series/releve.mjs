// Écrit releve.json : ce que `bru run` 4.4.0 fait de chaque scénario, réduit comme notre bilan (voir `reduced`, dans corpus.rs).
//
//   npm install --ignore-scripts @usebruno/cli@4.4.0        (dans un dossier vide)
//   node releve.mjs <ce dossier>
//
// L'essai `series::corpus` du cœur compare : là où Bruno s'écarte de l'attendu, `gaps` dit pourquoi dans scenarios.json.
import { spawn } from 'node:child_process';
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const bru = join(resolve(process.argv[2]), 'node_modules/@usebruno/cli/bin/bru.js');
const read = (name) => JSON.parse(readFileSync(join(here, name), 'utf8'));
const routes = read('serveur.json');

const server = createServer(async (request, response) => {
  const text = [...request.rawHeaders, ...(await request.toArray())].join('\n');
  const asked = `${request.method} ${request.url}`;
  const route = routes.find((one) => one.request === asked && (one.contains ?? []).every((part) => text.includes(part)));
  for (const header of route?.headers ?? []) response.setHeader(...header.split(': '));
  response.writeHead(route?.status ?? 404).end(route?.body ?? '');
});
await new Promise((ready) => server.listen(0, '127.0.0.1', ready));

/** Nos noms d'options, ceux de `series::Plan` et `series::Filter`, dans ceux de Bruno. */
function options({ roots = [], deep, tags, without, testedOnly, iterations, data, bail, lanes }) {
  const list = [
    [deep === true, '-r'], [tags, '--tags', tags?.join()], [without, '--exclude-tags', without?.join()], [testedOnly, '--tests-only'],
    [iterations, '--iteration-count', iterations], [data?.endsWith('.csv'), '--csv-file-path', join(here, data ?? '')],
    [data?.endsWith('.json'), '--json-file-path', join(here, data ?? '')], [bail, '--bail'], [lanes > 1, '--parallel'],
  ];
  return [...roots, ...list.filter(([is]) => is).flatMap(([, ...words]) => words)];
}

const isPassed = ({ status }) => status === 'pass';

function entry(result, iteration) {
  const tests = [...result.preRequestTestResults, ...result.postResponseTestResults, ...result.testResults];
  const checks = Object.fromEntries([
    ...result.assertionResults.map((one) => [`${one.lhsExpr} ${one.operator}`, isPassed(one)]),
    ...tests.map((one) => [one.description, isPassed(one)]),
  ]);
  const hasFailed = result.error || Object.values(checks).includes(false);
  const outcome = result.skipReason ? 'notRun' : result.skipped ? 'skipped' : hasFailed ? 'failed' : 'passed';
  const status = Number.isInteger(result.response.status) ? result.response.status : null;
  return [result.test.filename, iteration, outcome, status, checks];
}

const found = {};
const folder = mkdtempSync(join(tmpdir(), 'serie-'));
try {
  const collection = join(folder, 'collection');
  cpSync(join(here, 'collection'), collection, { recursive: true });
  const environment = join(collection, 'environments/Essai.yml');
  const address = `http://127.0.0.1:${server.address().port}`;
  writeFileSync(environment, readFileSync(environment, 'utf8').replace('http://serveur', address));
  for (const { name, options: asked = {} } of read('scenarios.json')) {
    const report = join(folder, `${name}.json`);
    const words = [bru, 'run', ...options(asked), '--env', 'Essai', '--noproxy', '--reporter-json', report];
    const child = spawn(process.execPath, words, { cwd: collection, stdio: ['ignore', 'pipe', 'pipe'] });
    const said = [];
    child.stdout.on('data', (text) => said.push(text));
    child.stderr.on('data', (text) => said.push(text));
    const code = await new Promise((done) => child.on('close', done));
    if (process.env.VERBEUX) console.log(`== ${name}\n${said.join('')}`);
    if (!existsSync(report)) throw new Error(`${name} : code ${code}\n${said.join('')}`);
    if (said.join('').includes('Skipping invalid file')) throw new Error(`${name} : fichier écarté\n${said.join('')}`);
    const iterations = JSON.parse(readFileSync(report, 'utf8'));
    const entries = iterations.flatMap(({ results, iterationIndex }) => results.map((one) => entry(one, iterationIndex)));
    found[name] = { success: code === 0, entries };
  }
} finally {
  server.close();
  rmSync(folder, { recursive: true, force: true });
}
/** Une requête par ligne. */
const lines = ({ success, entries }) => `{ "success": ${success}, "entries": [${entries.map((one) => `\n  ${JSON.stringify(one)}`).join()}\n] }`;
const text = Object.entries(found).map(([name, one]) => `${JSON.stringify(name)}: ${lines(one)}`);
writeFileSync(join(here, 'releve.json'), `{\n${text.join(',\n')}\n}\n`);
