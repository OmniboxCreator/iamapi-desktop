// Ce que voit un script. Écrit pour IamApi d'après la documentation de Bruno 4.4.0 et ce que `bru run` fait réellement ; les écarts
// voulus sont signalés par « Bruno : ».
//
// `native` ne contient que des fonctions Rust. Il reste dans cette fermeture. La frontière n'est pourtant pas cette dissimulation, mais ces
// fonctions, qui valident tout, et le parent, qui ne croit personne. `import('prelude')` rend ce module, qui ne peut rien sans `native`.

const { parse, stringify } = JSON;
const define = (target, name, value) =>
  Object.defineProperty(target, name, { value, writable: true, configurable: true, enumerable: false });
/** Calculé au premier accès : la plupart des scripts n'en ont pas besoin. */
const lazy = (target, name, get) =>
  Object.defineProperty(target, name, {
    configurable: true, enumerable: false,
    get() { const value = get(); define(target, name, value); return value; },
    set(value) { define(target, name, value); },
  });
const live = (target, properties, setters = {}) => {
  for (const [name, get] of Object.entries(properties)) {
    Object.defineProperty(target, name, { get, set: setters[name], enumerable: true, configurable: true });
  }
};
/** JSON lisible en Rust, qui n'a pas de demi-caractère (`'\ud800'`). */
const pack = (value) => {
  const json = stringify(value) ?? 'null';
  return /\\ud[89a-f]/i.test(json) ? stringify(value, (_, one) => (typeof one === 'string' ? one.toWellFormed() : one)) : json;
};
const isObject = (value) => value !== null && typeof value === 'object';
const parsed = (text) => { try { return parse(text); } catch { return text; } };
/** Sans la marque d'ordre des octets : elle n'est pas du JSON. */
const unmarked = (text) => text.replace(/^\ufeff/, '');

const ABSENT = {
  bru: ['getOauth2CredentialVar', 'grpc', 'resetOauth2Credential', 'utils'],
  req: ['onFail'],
  global: ['crypto', 'path'],
};

export default function install(native) {
  const pending = new Map();
  const later = (id) => new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  const cancel = (id) => { pending.delete(id); native.cancel(id); };

  /** Partie de Bruno pas encore écrite : l'employer lève une erreur qui la nomme. La citer, comme dans `typeof`, ne fait rien. */
  const absent = (name) => {
    const refuse = () => native.absent(name);
    const get = (target, key) => (typeof key === 'symbol' || key in target ? target[key] : key === 'then' || key === 'toJSON' ? undefined : refuse());
    return new Proxy(function () {}, { get, apply: refuse, construct: refuse });
  };
  const missing = (target, prefix, names) => { for (const name of names) define(target, name, absent(prefix + name)); };

  installConsole(native);
  installTimers(native, later, cancel);
  installLocale(native);
  installText();
  // Rendrait les fonctions de la pile, dont celles de `native`.
  Object.defineProperty(Error, 'prepareStackTrace', { value: undefined, writable: false, configurable: false });
  // Plus fine que la milliseconde, une horloge ne sert qu'à mesurer ce qui ne regarde pas un script.
  delete globalThis.performance;
  missing(globalThis, '', ABSENT.global);

  const input = parse(native.input());
  const require = makeRequire(native, absent, later);
  define(globalThis, 'require', require);
  lazy(globalThis, 'Ajv', () => require('ajv'));
  lazy(globalThis, 'addFormats', () => require('ajv-formats'));
  for (const name of ['URL', 'URLSearchParams']) lazy(globalThis, name, () => require('url')[name]);
  lazy(globalThis, 'Buffer', () => require('buffer').Buffer);
  lazy(globalThis, 'jwt', () => require('jsonwebtoken'));
  lazy(globalThis, 'uuid', () => require('uuid'));
  // Une fonction chez Postman, un objet qui la contient chez Bruno.
  lazy(globalThis, 'nanoid', () => Object.assign(size => require('nanoid').nanoid(size), require('nanoid')));
  for (const name of ['axios', 'moment', 'tv4']) lazy(globalThis, name, () => require(name));
  lazy(globalThis, 'expect', () => require('chai').expect);
  lazy(globalThis, 'assert', () => require('chai').assert);

  const bru = makeBru(native, later, input, absent);
  const runnerChanges = installRunner(bru, input);
  const showVisuals = installVisuals(bru, native);
  missing(bru, 'bru.', ABSENT.bru);
  const request = makeRequest(input.request, parse(input.body));
  bru.cookies = cookieList(request.req, native, Boolean(input.response));
  missing(request.req, 'req.', ABSENT.req);
  define(globalThis, 'bru', bru);
  define(globalThis, 'req', request.req);
  const response = input.response && makeResponse(native, input.response, input.is_body_too_large, input.request.raw_response);
  if (response) {
    define(globalThis, 'res', response.res);
  }
  const tests = [];
  const report = results => {
    const total = results.length;
    const passed = results.filter(r => r.status === 'pass').length;
    return { summary: { total, passed, failed: total - passed, skipped: 0 }, results: results.map(r => ({ ...r })) };
  };
  // Un test réussi n'entre dans la liste qu'une fois sa promesse tenue : laisser passer celles qui le sont déjà.
  const { setTimeout } = globalThis;
  bru.getTestResults = async () => {
    await new Promise(resolve => setTimeout(resolve, 0));
    return report(tests);
  };
  bru.getAssertionResults = async () => report(input.request.assertion_results);
  const play = async (id, description, body) => {
    try {
      await body();
      native.testEnd(id);
      tests.push({ description, status: 'pass' });
    } catch (error) {
      native.testEnd(id, error);
      const result = { description, status: 'fail' };
      tests.push(result);
      try {
        result.error = error?.message;
        result.actual = error?.actual;
        result.expected = error?.expected;
      } catch { /* L'exception peut avoir des accesseurs en erreur. */ }
    }
  };
  // Commencé hors de la promesse : un test refusé arrête le script, même sans `await`.
  define(globalThis, 'test', (name, body) => {
    const description = String(name).toWellFormed();
    return play(native.testStart(description), description, body);
  });

  return {
    /** Appelée par Rust à chaque réponse ou échéance. */
    settle(id, text, code) {
      const { resolve, reject } = pending.get(id);
      pending.delete(id);
      if (code === undefined) resolve(text);
      else reject(Object.assign(new Error(text), { code }));
    },
    /** Ce que le script a changé. Un corps y est un texte JSON, voir `as_text` en Rust. */
    finish() {
      const page = showVisuals();
      return pack({ request: { ...request.changes(), ...runnerChanges() }, ...response?.changes(), page });
    },
  };
}

function inspect(value) {
  if (typeof value === 'string') return value;
  try {
    if (value instanceof Error) return `${value.name}: ${value.message}`;
    if (value instanceof Map || value instanceof Set) return `${value.constructor.name} ${inspect([...value])}`;
    return stringify(value) ?? String(value);
  } catch {
    // Boucle, BigInt…
    try { return String(value); } catch { return Object.prototype.toString.call(value); }
  }
}

/** Page de `bru.visualize('html')`, contrôlée comme par `pm.visualizer.set`. Son modèle n'est rendu que dans sa fenêtre. */
function writtenPage({ content, template, data, options }) {
  // Déjà prête, comme Bruno la prend aussi.
  if (template === undefined && typeof content === 'string') return writtenPage({ template: '{{{content}}}', data: { content } });
  const wrong = (name, type, value) => { throw new TypeError(`Invalid ${name.toLowerCase()}. ${name} must be ${type}, found ${typeof value}`); };
  if (typeof template !== 'string') wrong('Template', 'of type string', template);
  if (data && typeof data !== 'object') wrong('Data', 'an object', data);
  if (options && typeof options !== 'object') wrong('Options', 'an object', options);
  const page = { template: template.toWellFormed(), data: pack(data || {}), options: pack(options || {}) };
  if (page.template.length + page.data.length + page.options.length > 4 * 1024 ** 2) throw new RangeError('Too large a page');
  return page;
}

// Tableau de texte, sans rendu ni appel aux fonctions des colonnes, ou page.
function installVisuals(bru, native) {
  const tables = [];
  let size = 0;
  let page;
  bru.clearVisualizations = () => {
    tables.length = size = 0;
    page = { template: '' };
  };
  bru.visualize = (type, config = {}) => {
    if (type === 'html') {
      writtenPage(config);
      // Comme dans Postman, ses données se lisent à la fin : une réponse attendue peut encore les compléter.
      page = config;
      return;
    }
    const { name, provider, props } = config;
    if (type !== 'table' || !['ag-grid', 'react-table'].includes(provider))
      throw new TypeError('Expected a page, or an ag-grid or react-table table');
    const { rowData, columnDefinitions } = props ?? {};
    if (typeof name !== 'string' || !name || !Array.isArray(rowData) ||
        !Array.isArray(columnDefinitions) || !columnDefinitions.length)
      throw new TypeError('Expected name, rowData and columnDefinitions');
    if (tables.length >= 100 || rowData.length > 1000 || columnDefinitions.length > 64)
      throw new RangeError('Too many tables, rows or columns');
    const columns = columnDefinitions.map(column => {
      const key = provider === 'ag-grid' ? column.field : column.accessorKey ?? column.id;
      const title = column.headerName ?? column.header ?? key;
      if (typeof key !== 'string' || typeof title !== 'string') throw new TypeError('Invalid column');
      return { key, title };
    });
    let text = name + '\n' + columns.map(c => c.title).join(' | ');
    for (const row of rowData) {
      if (!isObject(row)) throw new TypeError('Invalid row');
      for (const [i, { key }] of columns.entries()) {
        text += (i ? ' | ' : '\n') + (Object.hasOwn(row, key) ? inspect(row[key]) : '');
        if (size + text.length > 262144) throw new RangeError('Table too large');
      }
    }
    if (size + text.length > 262144) throw new RangeError('Table too large');
    size += text.length;
    tables.push(text.toWellFormed());
  };
  return () => {
    for (const text of tables) native.log('table', text);
    try {
      return page && writtenPage(page);
    } catch (error) {
      native.log('error', inspect(error).toWellFormed());
    }
  };
}

function installConsole(native) {
  const console = {};
  for (const level of ['log', 'info', 'debug', 'warn', 'error']) {
    console[level] = (...values) => native.log(level, values.map(inspect).join(' ').toWellFormed());
  }
  define(globalThis, 'console', console);
}

// Bruno : `setTimeout` seul, sans moyen de l'annuler.
function installTimers(native, later, cancel) {
  // Minuterie, et l'attente en cours : le script ne finit pas avant elle.
  const active = new Map();
  let last = 0;
  const start = (callback, delay, repeats, values) => {
    if (typeof callback !== 'function') throw new TypeError('callback is not a function');
    const id = ++last;
    const arm = () => {
      const wait = native.sleep(Math.max(Number(delay) || 0, repeats ? 1 : 0));
      active.set(id, wait);
      later(wait).then(() => {
        if (repeats) arm();
        else active.delete(id);
        callback(...values);
      });
    };
    arm();
    return id;
  };
  const stop = (id) => {
    if (active.has(id)) cancel(active.get(id));
    active.delete(id);
  };
  define(globalThis, 'setTimeout', (callback, delay, ...values) => start(callback, delay, false, values));
  define(globalThis, 'setInterval', (callback, delay, ...values) => start(callback, delay, true, values));
  define(globalThis, 'clearTimeout', stop);
  define(globalThis, 'clearInterval', stop);
}

/** QuickJS n'a pas `Intl` : une langue ou un fuseau demandés n'ont aucun effet. Le dire, puisque rien d'autre ne le montre. */
function installLocale(native) {
  const dated = ['toLocaleString', 'toLocaleDateString', 'toLocaleTimeString'].map((name) => [Date.prototype, name, 0]);
  for (const [target, name, from] of [...dated, [Number.prototype, 'toLocaleString', 0], [String.prototype, 'localeCompare', 1]]) {
    const own = target[name];
    define(target, name, function (...values) {
      if (values.slice(from).some((value) => value !== undefined)) native.locale(name);
      return own.apply(this, values);
    });
  }
}

function installText() {
  // QuickJS cite le mot où il s'arrête. Un morceau de secret ne serait pas reconnu par le masquage du parent : ce mot n'est montré que s'il
  // est tout le texte.
  define(JSON, 'parse', (text, reviver) => {
    try {
      return parse(text, reviver);
    } catch (error) {
      const [, word] = /^unexpected token: '(.*)'$/s.exec(error?.message) ?? [];
      const [first, ...rest] = word ?? '';
      if (rest.length && word !== String(text).trim()) error.message = `unexpected token: '${first}…'`;
      throw error;
    }
  });
  // Comme chez Bruno : l'alphabet des jetons (`-` et `_`) est admis, `=` finit le texte, et ce qui n'est pas du base64 est ignoré.
  const decode = atob;
  define(globalThis, 'atob', (text) => {
    if (typeof text !== 'string') throw new TypeError('atob: a string is expected');
    const digits = text.replace(/=.*/s, '').replace(/-/g, '+').replace(/_/g, '/').replace(/[^A-Za-z0-9+/]/g, '');
    return decode(digits.length % 4 === 1 ? digits.slice(0, -1) : digits);
  });
}

// Le paquet buffer accepte déjà les deux alphabets à la lecture.
function addBase64Url(Buffer) {
  const url = encoding => typeof encoding === 'string' && encoding.toLowerCase() === 'base64url';
  const { isEncoding, byteLength } = Buffer;
  const { toString, write } = Buffer.prototype;
  Buffer.isEncoding = encoding => url(encoding) || isEncoding(encoding);
  Buffer.byteLength = (text, encoding) => {
    if (typeof text !== 'string' || !url(encoding)) return byteLength(text, encoding);
    // Node estime la taille sans décoder, même si le texte contient des espaces.
    const length = text.length - (text.endsWith('==') ? 2 : text.endsWith('=') ? 1 : 0);
    return Math.floor(length * 3 / 4);
  };
  Buffer.prototype.write = function (text, offset, length, encoding) {
    if (url(offset)) return write.call(this, text, 'base64');
    if (url(length)) return write.call(this, text, offset, 'base64');
    if (offset !== undefined && length === undefined && url(encoding)) return write.call(this, text, offset, 'base64');
    return write.call(this, text, offset, length, url(encoding) ? 'base64' : encoding);
  };
  Buffer.prototype.toString = Buffer.prototype.toLocaleString = function (encoding, start, end) {
    if (!url(encoding)) return toString.call(this, encoding, start, end);
    return toString.call(this, 'base64', start, end).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  };
}

function makeRequire(native, absent, later) {
  // Ce qu'une bibliothèque a de plus que nous lève une erreur qui le nomme.
  const named = (library, exports, others) => {
    for (const name of others) define(exports, name, absent(`${library}.${name}`));
    return exports;
  };
  let schemas;
  const schemaLibraries = () => schemas ??= native.library('ajv');
  const own = {
    ajv: () => schemaLibraries().Ajv,
    'ajv-formats': () => schemaLibraries().addFormats,
    atob: () => atob,
    btoa: () => btoa,
    url: () => {
      // core-js installe les deux constructeurs ensemble. Retirer les accesseurs avant sa détection.
      delete globalThis.URL;
      delete globalThis.URLSearchParams;
      return native.library('url');
    },
    cheerio: () => native.library('cheerio')(library('url').URL),
    jsonwebtoken: () => native.library('jsonwebtoken')(native, library('buffer').Buffer),
    'crypto-js': () => native.library('crypto-js')(native.randomWord),
    'node-fetch': () => makeFetch(native, later, absent),
    axios: () => makeAxios(native, later, absent),
    uuid: () => named('uuid', {
      v4: () => native.uuid(),
      validate: text => typeof text === 'string' && /^(?:[\da-f]{8}-[\da-f]{4}-[1-8][\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}|0{8}-(?:0{4}-){3}0{12}|f{8}-(?:f{4}-){3}f{12})$/i.test(text),
    }, ['NIL', 'MAX', 'parse', 'stringify', 'v1', 'v1ToV6', 'v3', 'v5', 'v6', 'v6ToV1', 'v7', 'version']),
    nanoid: () => named('nanoid', { nanoid: (size = 21) => native.nanoid(size) }, ['customAlphabet', 'customRandom', 'random', 'urlAlphabet']),
  };
  const libraries = new Map();
  const files = new Map();
  // Chemin réel de ce qui a déjà été demandé : chaque question au parent relit le fichier.
  const asked = new Map();
  const library = (name, allowPackage = false) => {
    if (!libraries.has(name)) {
      const exports = Object.hasOwn(own, name) ? own[name]() : native.library(name, allowPackage);
      if (exports === undefined) return;
      if (name === 'buffer') addBase64Url(exports.Buffer);
      if (name === 'chai') adapt(exports, library);
      libraries.set(name, exports);
    }
    return libraries.get(name);
  };
  const file = (directory, name) => {
    const question = `${directory}\0${name}`;
    const seen = files.get(asked.get(question));
    if (seen) return seen.exports;
    const { path, text } = parse(native.module(directory, name));
    asked.set(question, path);
    const known = files.get(path);
    if (known) return known.exports;
    const module = { exports: {} };
    // Avant de l'exécuter : deux modules peuvent se citer l'un l'autre, comme dans Node.
    files.set(path, module);
    try {
      if (path.endsWith('.json')) module.exports = JSON.parse(unmarked(text));
      else {
        const parent = path.slice(0, Math.max(path.lastIndexOf('/'), 0));
        native.compile(path, text).call(module.exports, module.exports, from(parent), module, path, parent);
      }
    } catch (error) {
      files.delete(path);
      throw error;
    }
    return module.exports;
  };
  const from = (directory) => (name) => {
    if (typeof name !== 'string') throw new TypeError('require: a string is expected');
    if (/^(\.|\/|\\|[a-z]:)/i.test(name)) return file(directory, name);
    return library(name.replace(/^node:/, ''), !name.startsWith('node:')) ?? file(directory, name);
  };
  return from('');
}

/** Longueur au-delà de laquelle une valeur que chai aurait coupée n'est pas montrée. */
const SHOWN = 1000;
/** Texte coupé, ou apostrophe échappée. Une liste abrégée, `…(3)`, ou une promesse ne coupent aucun texte. */
const ALTERED = /…(?!\}|\(\d+\))|\\'/;

function installRunner(bru, input) {
  const changes = {};
  const data = Object.assign(Object.create(null), parse(input.request.iteration_data ?? '{}'));
  const [iterationIndex, totalIterations] = input.request.iteration ?? [];
  const isSeries = iterationIndex !== undefined;
  let isChanged = false;
  const setNextRequest = name => {
    if (name === null) changes.nextRequest = 'end';
    else if (typeof name === 'string') changes.nextRequest = { request: name };
    else throw new TypeError('setNextRequest: expected a name or null');
  };
  bru.setNextRequest = setNextRequest;
  bru.runner = {
    setNextRequest,
    skipRequest() { if (!input.response) changes.skipRequest = true; },
    stopExecution() { changes.stopExecution = true; },
    iterationIndex,
    totalIterations,
    iterationData: {
      get(key) {
        const value = key === undefined ? data : data[key];
        return value === undefined ? undefined : parse(pack(value));
      },
      has: key => Object.hasOwn(data, key),
      // Dans une série, `{{colonne}}` suit, comme dans Bruno.
      set(key, value) {
        if (isSeries) bru.setVar(key, value);
        data[key] = parse(pack(value));
        isChanged = true;
      },
      unset(key) {
        if (isSeries) bru.deleteVar(key);
        delete data[key];
        isChanged = true;
      },
      stringify: () => pack(data),
    },
  };
  return () => ({ ...changes, iterationData: isChanged ? pack(data) : undefined });
}

function makeBru(native, later, input, absent) {
  const read = (scope, name) => {
    const json = native.read(scope, String(name));
    return json === undefined ? undefined : parse(json);
  };
  // Bruno : la valeur lue est substituée de nouveau, même écrite par un script. Ici, elle est rendue telle quelle.
  const bru = {
    getFolderVar: (name) => read('Folder', name),
    getRequestVar: (name) => read('Request', name),
    getEnvName: () => input.environment ?? undefined,
    getCollectionName: () => input.collection,
    cwd: () => '.',
    getProcessEnv(name) {
      const value = read('Runtime', 'process.env.' + String(name));
      return typeof value === 'string' ? value : undefined;
    },
    getSecretVar(name) {
      const text = native.secret(String(name));
      return text === undefined ? undefined : parse(text);
    },
    // Bruno n'a que la lecture. Rangé au coffre de ce poste, pour les envois suivants aussi. Une promesse : l'utilisateur peut avoir à répondre.
    async setSecretVar(name, value) {
      const text = typeof value === 'string' ? value : stringify(value ?? undefined);
      if (text === undefined) throw new TypeError('Expected a secret value');
      native.keep(String(name), text);
    },
    async deleteSecretVar(name) { native.keep(String(name)); },
    isSafeMode: () => true,
    sleep: (ms) => later(native.sleep(Number(ms))),
    interpolate: (value) => {
      if (typeof value === 'string') return native.interpolate(value);
      return isObject(value) ? parse(stringify(value), (_, one) => (typeof one === 'string' ? native.interpolate(one) : one)) : value;
    },
    async runRequest(path) {
      const site = new Error();
      const started = Date.now();
      const answer = await exchange(native, later, String(path), site);
      // Sautée par son propre script, un jeton encore bon par exemple : la même forme que Bruno.
      if (!answer) {
        const statusText = 'request skipped via pre-request script';
        return { status: 'skipped', statusText, headers: {}, data: null, duration: 0, responseTime: 0, size: 0 };
      }
      const response = received(answer, Date.now() - started, absent, READ.json(answer));
      response.size = bytesFrom(answer, native).length;
      response.url = answer.moved_to ?? undefined;
      // Tel que reçu, ce que `data` ne dit plus d'un JSON.
      define(response, 'text', answer.body);
      return response;
    },
    async sendRequest(options, callback) {
      if (typeof callback !== 'function') return send(native, later, options, absent);
      let response;
      try {
        response = await send(native, later, options, absent);
      } catch (error) {
        await callback(error, null);
        return undefined;
      }
      await callback(null, response);
      return response;
    },
  };
  for (const [scope, word] of [['Runtime', 'Var'], ['Environment', 'EnvVar'], ['Global', 'GlobalEnvVar'], ['Collection', 'CollectionVar']]) {
    bru[`get${word}`] = (name) => read(scope, name);
    bru[`set${word}`] = (name, value) => native.write(scope, String(name ?? ''), pack(value));
    bru[`has${word}`] = (name) => native.has(scope, String(name));
    bru[`delete${word}`] = (name) => native.remove(scope, String(name));
    bru[`getAll${word}s`] = () => parse(native.all(scope));
    bru[`deleteAll${word}s`] = () => native.clear(scope);
  }
  return bru;
}

/** Codes que Bruno, donc Node, donne à ces pannes : un script de reprise les compare. Les autres gardent le nôtre. */
const CODES = { 'net.refused': 'ECONNREFUSED', 'net.dns': 'ENOTFOUND' };
const nodeCode = (code) => (code?.startsWith('net.timeout_') ? 'ECONNABORTED' : CODES[code] ?? code);

const SENT = ['url', 'method', 'headers', 'data', 'params', 'timeout', 'responseType'];
const FORM = 'application/x-www-form-urlencoded';
