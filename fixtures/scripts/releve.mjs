// Écrit releve.json : ce que Bruno 4.4.0 fait de chaque script de ce dossier, joué par son propre moteur en mode sûr, celui de `bru run`.
//
//   npm install --ignore-scripts @usebruno/cli@4.4.0        (dans un dossier vide)
//   node releve.mjs <ce dossier>
//
// `avant-*.js` : avant la requête ; `apres-*.js` : après la réponse. Les données communes sont dans contexte.json, que
// cli/tests/script/examples.rs lit aussi.
import { createRequire } from 'node:module';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';

const here = import.meta.dirname;
const require = createRequire(join(resolve(process.argv[2]), 'x.js'));
const { ScriptRuntime } = require('@usebruno/js');
const read = (name) => readFileSync(join(here, name), 'utf8');

// Sans corps, une adresse rend le type et le corps reçus.
const server = createServer(async (request, response) => {
  const { status, headers, body } = JSON.parse(read('contexte.json')).serveur[request.url];
  const received = (await request.toArray()).join('');
  response.writeHead(status, headers).end(body ?? `${request.headers['content-type']} ${received}`);
});
await new Promise((ready) => server.listen(0, '127.0.0.1', ready));
const address = `http://127.0.0.1:${server.address().port}`;

// Même écriture que `inspect`, dans core/src/script/js/prelude.js.
const shown = (value) => (typeof value === 'string' ? value : JSON.stringify(value) ?? String(value));

const found = {};
for (const file of readdirSync(here).filter((name) => /^(avant|apres)-.*\.js$/.test(name)).sort()) {
  const { variables, request, response, corps, environment, collection } = JSON.parse(read('contexte.json'));
  response.body = corps[file] ?? response.body;
  variables.Global.serveur = address;
  const asked = {
    name: request.name, method: request.method, url: request.url, timeout: request.timeout, data: request.body,
    headers: Object.fromEntries(request.headers),
    pathParams: request.path_params.map(([name, value]) => ({ name, value, type: 'path' })),
    collectionVariables: variables.Collection, folderVariables: variables.Folder, requestVariables: variables.Request,
    globalEnvironmentVariables: variables.Global,
  };
  const headers = {};
  for (const [name, value] of response.headers) name === 'set-cookie' ? (headers[name] ??= []).push(value) : (headers[name] = value);
  const { protocol, host, pathname } = new URL(response.url);
  const answered = {
    status: response.status, statusText: response.reason, headers, data: JSON.parse(response.body), responseTime: response.duration,
    request: { protocol, host, path: pathname },
  };
  const console = [];
  const log = (level, values) => console.push([level, values.map(shown).join(' ')]);
  const env = { ...variables.Environment, __name__: environment };
  const runtime = new ScriptRuntime({ runtime: 'quickjs' });
  const rest = [env, variables.Runtime, here, log, {}, {}, undefined, {}, undefined, collection];
  const done = file.startsWith('avant')
    ? await runtime.runRequestScript(read(file), asked, ...rest)
    : await runtime.runResponseScript(read(file), asked, answered, ...rest);
  delete env.__name__;
  delete variables.Global.serveur;
  found[file] = {
    console,
    tests: done.results.map(({ description, status, error }) => [description, status === 'pass' ? null : error]),
    variables: { Runtime: variables.Runtime, Environment: env, Collection: variables.Collection, Global: variables.Global },
    request: {
      method: asked.method, url: asked.url, headers: asked.headers, body: asked.data, timeout: asked.timeout,
      maxRedirects: asked.maxRedirects ?? null,
    },
    body: answered.data,
  };
}
server.close();
writeFileSync(join(here, 'releve.json'), `${JSON.stringify(found, null, 1).replaceAll(address, 'http://serveur')}\n`);
