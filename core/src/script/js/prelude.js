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
const live = (target, properties) => {
  for (const [name, get] of Object.entries(properties)) Object.defineProperty(target, name, { get, enumerable: true, configurable: true });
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
  lazy(globalThis, 'nanoid', () => require('nanoid').nanoid);
  for (const name of ['axios', 'moment', 'tv4']) lazy(globalThis, name, () => require(name));
  lazy(globalThis, 'expect', () => require('chai').expect);
  lazy(globalThis, 'assert', () => require('chai').assert);

  const bru = makeBru(native, later, input, absent);
  const runnerChanges = installRunner(bru, input);
  const showTables = installTables(bru, native);
  missing(bru, 'bru.', ABSENT.bru);
  const request = makeRequest(input.request, parse(input.body));
  bru.cookies = cookieList(request.req, absent, native);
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
  bru.getTestResults = async () => report(tests);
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
      showTables();
      return pack({ request: { ...request.changes(), ...runnerChanges() }, ...response?.changes() });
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

// Tableau de texte uniquement. Aucun rendu HTML ni appel aux fonctions des colonnes.
function installTables(bru, native) {
  const tables = [];
  let size = 0;
  bru.clearVisualizations = () => { tables.length = size = 0; };
  bru.visualize = (type, { name, provider, props } = {}) => {
    if (type !== 'table' || !['ag-grid', 'react-table'].includes(provider))
      throw new TypeError('Expected an ag-grid or react-table table');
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
  return () => { for (const text of tables) native.log('table', text); };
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
    uuid: () => ({ v4: () => native.uuid() }),
    nanoid: () => ({ nanoid: (size = 21) => native.nanoid(size) }),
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

/** Ce que Bruno ajoute à chai, et des messages d'échec où le masquage du parent reconnaît un secret : chai coupe un texte à 40 caractères. */
function adapt(chai, library) {
  chai.use(({ Assertion }, utils) => {
    const { flag, getActual } = utils;
    const whole = (show) => (value) => {
      const text = show(value);
      if (!ALTERED.test(text)) return text;
      const all = typeof value === 'string' ? `'${value}'` : inspect(value);
      return all.length > SHOWN ? `…(${all.length})` : all;
    };
    utils.inspect = whole(utils.inspect);
    utils.objDisplay = whole(utils.objDisplay);
    // La sienne garde son propre `objDisplay`.
    utils.getMessage = (assertion, args) => {
      const written = args[flag(assertion, 'negate') ? 2 : 1] ?? '';
      const values = { this: flag(assertion, 'object'), act: getActual(assertion, args), exp: args[3] };
      const text = typeof written === 'function' ? written() : written;
      const message = text.replace(/#\{(this|act|exp)\}/g, (_, name) => utils.objDisplay(values[name]));
      const own = flag(assertion, 'message');
      return own ? `${own}: ${message}` : message;
    };
    Assertion.addProperty('json', function () {
      const value = this._obj;
      const isJson = isObject(value) && (Array.isArray(value) || Object.prototype.toString.call(value) === '[object Object]');
      this.assert(isJson, 'expected #{this} to be JSON', 'expected #{this} not to be JSON');
    });
    Assertion.addMethod('jsonSchema', function (schema, options) {
      const Ajv = library('ajv');
      const ajv = library('ajv-formats')(new Ajv({ allErrors: true, ...options }));
      const validate = ajv.compile(schema);
      if (validate.$async) throw new TypeError('jsonSchema expects a synchronous schema');
      const valid = validate(this._obj);
      this.assert(valid, 'expected #{this} to match JSON schema: ' + ajv.errorsText(validate.errors),
        'expected #{this} not to match JSON schema');
    });
    Assertion.addMethod('jsonBody', function (...args) {
      const [path, expected] = args;
      let value = this._obj;
      if (!args.length) {
        this.assert(isObject(value), 'expected a JSON body', 'expected no JSON body');
      } else if (args.length === 1 && isObject(path)) {
        this.assert(utils.eql(value, path), 'expected #{this} to equal #{exp}', 'expected #{this} not to equal #{exp}', path);
      } else {
        for (const key of library('lodash').toPath(String(path))) {
          if (value == null || !Object.hasOwn(value, key)) {
            this.assert(false, 'missing property #{exp}', '', path);
            return;
          }
          value = value[key];
        }
        this.assert(args.length === 1 || utils.eql(value, expected),
          'unexpected value for #{exp}', 'unexpected match for #{exp}', path);
      }
    });
  });
}

function installRunner(bru, input) {
  const changes = {};
  const data = Object.assign(Object.create(null), parse(input.request.iteration_data ?? '{}'));
  const setNextRequest = name => {
    if (name === null) changes.stopExecution = true;
    else if (typeof name === 'string') changes.nextRequest = name;
    else throw new TypeError('setNextRequest: expected a name or null');
  };
  bru.setNextRequest = setNextRequest;
  bru.runner = {
    setNextRequest,
    skipRequest() { if (!input.response) changes.skipRequest = true; },
    stopExecution() { changes.stopExecution = true; },
    iterationIndex: undefined,
    totalIterations: undefined,
    iterationData: {
      get(key) {
        const value = key === undefined ? data : data[key];
        return value === undefined ? undefined : parse(pack(value));
      },
      has: key => Object.hasOwn(data, key),
      set(key, value) { data[key] = parse(pack(value)); },
      unset(key) { delete data[key]; },
      stringify: () => pack(data),
    },
  };
  return () => ({ ...changes, iterationData: Object.keys(data).length ? pack(data) : undefined });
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
      const response = received(answer, Date.now() - started, absent);
      response.size = Buffer.byteLength(answer.body);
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

const SENT = ['url', 'method', 'headers', 'data', 'params', 'timeout'];
const FORM = 'application/x-www-form-urlencoded';

/** Sous-ensemble d'axios. L'hôte garde le contrôle de chaque envoi. */
function makeAxios(native, later, absent, defaults = {}) {
  const merge = (config) => {
    const headers = new Map();
    for (const source of [defaults.headers, config.headers]) {
      for (const [name, value] of Object.entries(source ?? {})) {
        headers.set(name.toLowerCase(), [name, value]);
      }
    }
    return { ...defaults, ...config, headers: Object.fromEntries(headers.values()) };
  };
  const request = async (input, config = {}) => {
    const options = typeof input === 'string' ? { ...config, url: input } : input;
    if (!options?.url) throw new TypeError('axios: missing URL');
    const { baseURL, validateStatus, ...wanted } = merge(options);
    for (const name of Object.keys(wanted)) if (!SENT.includes(name)) absent(`axios({ ${name} })`)();
    if (validateStatus != null && typeof validateStatus !== 'function') throw new TypeError('axios: invalid validateStatus');
    if (baseURL && !/^([a-z][a-z\d+.-]*:)?\/\//i.test(wanted.url)) {
      wanted.url = String(baseURL).replace(/\/+$/, '') + '/' + String(wanted.url).replace(/^\/+/, '');
    }
    try {
      return await send(native, later, wanted, absent, validateStatus);
    } catch (error) {
      if (error.code) Object.assign(error, { isAxiosError: true, name: 'AxiosError' });
      throw error;
    }
  };
  for (const method of ['get', 'delete', 'head', 'options']) {
    request[method] = (url, config) => request({ ...config, url, method });
  }
  for (const method of ['post', 'put', 'patch']) {
    request[method] = (url, data, config) => request({ ...config, url, data, method });
  }
  request.create = (config = {}) => makeAxios(native, later, absent, merge(config));
  request.isAxiosError = error => error?.isAxiosError === true;
  request.request = request.default = request;
  return request;
}

async function exchange(native, later, request, site) {
  try {
    return parse(await later(typeof request === 'string' ? native.runRequest(request) : native.send(pack(request))));
  } catch (error) {
    if (error.code) error.code = nodeCode(error.code);
    throw located(error, site);
  }
}

/** node-fetch sur le même relais que bru.sendRequest. Le parent remet du texte UTF-8 masqué. */
function makeFetch(native, later, absent) {
  class Headers {
    #values = new Map();
    constructor(init = {}) {
      if (init instanceof Headers) {
        for (const [key, values] of init.#values) this.#values.set(key, [...values]);
        return;
      }
      for (const pair of init[Symbol.iterator] ? init : Object.entries(init)) {
        const parts = [...pair];
        if (parts.length !== 2) throw new TypeError('Expected a header pair');
        this.append(...parts);
      }
    }
    append(name, value) {
      const key = String(name).toLowerCase();
      if (!this.#values.has(key)) this.#values.set(key, []);
      this.#values.get(key).push(String(value));
    }
    set(name, value) { this.delete(name); this.append(name, value); }
    delete(name) { this.#values.delete(String(name).toLowerCase()); }
    get(name) { return this.#values.get(String(name).toLowerCase())?.join(', ') ?? null; }
    has(name) { return this.#values.has(String(name).toLowerCase()); }
    raw() { return Object.fromEntries([...this.#values].map(([key, values]) => [key, [...values]])); }
    *keys() { yield* [...this.#values.keys()].sort(); }
    *values() { for (const key of this.keys()) yield this.get(key); }
    *entries() { for (const key of this.keys()) yield [key, this.get(key)]; }
    [Symbol.iterator]() { return this.entries(); }
    forEach(fn, ctx) { for (const [k,v] of this) fn.call(ctx, v, k, this); }
  }
  class Response {
    #text;
    #used = false;
    constructor(text = '', { status = 200, statusText = '', headers, url = '' } = {}) {
      this.#text = String(text ?? '');
      Object.assign(this, { status, statusText, url, headers: new Headers(headers) });
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    get bodyUsed() { return this.#used; }
    clone() {
      if (this.#used) throw new TypeError('Body already used');
      return new Response(this.#text, this);
    }
    async text() {
      if (this.#used) throw new TypeError('Body already used');
      this.#used = true;
      return this.#text;
    }
    async json() { return JSON.parse(await this.text()); }
    async buffer() { return Buffer.from(await this.text()); }
    async arrayBuffer() { return (await this.buffer()).buffer; }
  }
  async function fetch(input, options = {}) {
    for (const key of Object.keys(options)) {
      if (!['method','headers','body','timeout'].includes(key)) absent(`node-fetch({ ${key} })`)();
    }
    const address = new URL(input);
    if (!['http:', 'https:'].includes(address.protocol) || address.username || address.password)
      throw new TypeError('Expected HTTP(S) URL without credentials');
    address.hash = '';
    const method = String(options.method ?? 'GET').toUpperCase();
    const headers = new Headers(options.headers);
    if (!headers.has('accept')) headers.set('accept', '*/*');
    let body = options.body ?? null;
    if (body !== null) {
      if (method === 'GET' || method === 'HEAD') throw new TypeError('GET/HEAD cannot have a body');
      const form = body instanceof URLSearchParams;
      if (!form && typeof body !== 'string') throw new TypeError('Expected text or URLSearchParams');
      if (!headers.has('content-type')) headers.set('content-type', (form ? FORM : 'text/plain') + ';charset=UTF-8');
      body = String(body);
    }
    const url = address.href;
    const timeout = options.timeout > 0 ? Math.ceil(options.timeout) : null;
    const reply = await exchange(native, later, { method, url, headers: [...headers], body, timeout }, new Error());
    return new Response(reply.body, { ...reply, url, statusText: reply.reason });
  }
  return Object.assign(fetch, { default: fetch, Headers, Response });
}

/** Mêmes règles qu'axios 1, qu'emploie Bruno. */
function received(answer, duration, absent) {
  const response = {
    status: answer.status, statusText: answer.reason, headers: joined(answer.headers), data: parsed(answer.body), duration, responseTime: duration,
  };
  for (const name of ['config', 'request']) define(response, name, absent(`bru.sendRequest(…).${name}`));
  return response;
}

async function send(native, later, options, absent, accepts = status => status >= 200 && status < 300) {
  const wanted = typeof options === 'string' ? { url: options } : options ?? {};
  // Le relais ne rapporte pas la pile du script : elle est relevée ici.
  const site = new Error();
  for (const name of Object.keys(wanted)) if (!SENT.includes(name)) absent(`bru.sendRequest({ ${name} })`)();
  const method = String(wanted.method ?? 'GET').toUpperCase();
  const headers = Object.entries(wanted.headers ?? {}).filter(([, value]) => value !== undefined && value !== null && value !== false);
  const type = (name) => headers.find(([key]) => key.toLowerCase() === name)?.[1];
  const given = String(type('content-type') ?? '');
  const { data } = wanted;
  let body = null;
  if (data !== undefined && data !== null) {
    body = !isObject(data) ? String(data) : given.includes(FORM) ? encode(data) : stringify(data);
    if (isObject(data) && !given) headers.push(['Content-Type', 'application/json']);
    else if (!given && ['POST', 'PUT', 'PATCH'].includes(method)) headers.push(['Content-Type', FORM]);
  }
  if (type('accept') === undefined) headers.push(['Accept', 'application/json, text/plain, */*']);
  const params = encode(wanted.params ?? {});
  const address = String(wanted.url ?? '');
  const url = params ? address.replace(/#.*/s, '') + (address.includes('?') ? '&' : '?') + params : address;
  const timeout = Number(wanted.timeout) > 0 ? Math.ceil(Number(wanted.timeout)) : null;
  const started = Date.now();
  const answer = await exchange(native, later, {
    method, url, headers: headers.map(([name, value]) => [name, String(value)]), body, timeout,
  }, site);
  const response = received(answer, Date.now() - started, absent);
  if (accepts === null || accepts(answer.status)) return response;
  const error = new Error(`Request failed with status code ${answer.status}`);
  const code = answer.status >= 400 && answer.status < 500 ? 'ERR_BAD_REQUEST' : 'ERR_BAD_RESPONSE';
  throw located(Object.assign(error, { name: 'AxiosError', code, status: answer.status, response }), site);
}

const located = (error, site) => define(error, 'stack', site.stack);

/** Comme axios : `a[]=1&a[]=2` pour une liste de valeurs simples, sinon `b[c][0]=2`. Rien pour `null`. */
function encode(data) {
  const written = (text) => encodeURIComponent(text).replace(/%20/g, '+');
  const pairs = (value, name, depth) => {
    if (value === undefined || value === null) return [];
    if (!isObject(value) || value instanceof Date) return [`${written(name)}=${written(value instanceof Date ? value.toISOString() : String(value))}`];
    const isPlain = depth === 1 && Array.isArray(value) && !value.some(isObject);
    const inner = (key) => (depth === 0 ? key : isPlain ? `${name.replace(/\[\]$/, '')}[]` : `${name}[${key}]`);
    return Object.entries(value).flatMap(([key, one]) => pairs(one, inner(key), depth + 1));
  };
  return pairs(data, '', 0).join('&');
}

/** Un en-tête répété n'a qu'une valeur. */
function joined(headers) {
  const all = {};
  for (const [name, value] of headers) {
    const key = name.toLowerCase();
    all[key] = Object.hasOwn(all, key) ? `${all[key]}, ${value}` : value;
  }
  return all;
}

function propertyList(all, matches) {
  const one = name => all().find(item => matches(item, name));
  return {
    all, one, get: name => one(name)?.value,
    idx: i => all()[i], count: () => all().length,
    indexOf: name => all().findIndex(item => matches(item, name) && (typeof name === 'string' || name?.value === item.value)),
    has: (name, value) => all().some(item => matches(item, name) && (value === undefined || item.value === value)),
    find: (...args) => all().find(...args), filter: (...args) => all().filter(...args),
    each: (...args) => all().forEach(...args), map: (...args) => all().map(...args),
    reduce: (...args) => all().reduce(...args),
    toJSON: all, toObject: () => Object.fromEntries(all().map(({ key, value }) => [key, value])),
    [Symbol.iterator]: () => all()[Symbol.iterator](),
  };
}

function headerList(read, request) {
  const all = () => Object.entries(read()).map(([key, value]) => ({ key, value: Array.isArray(value) ? [...value] : value }));
  const matches = (entry, name) => entry.key.toLowerCase() === String(name?.key ?? name).toLowerCase();
  const writable = () => {
    if (!request) throw new Error('HeaderList is read-only');
    return request;
  };
  const upsert = (item, value) => {
    const target = writable();
    if (typeof item === 'string') item = { key: item, value };
    if (!item?.key || item.disabled) throw new TypeError('Expected an enabled header');
    target.setHeader(item.key, item.value);
  };
  return {
    ...propertyList(all, matches),
    upsert,
    add(item, value) {
      if (typeof item === 'string' && value === undefined) {
        const colon = item.indexOf(':');
        if (colon < 1) throw new TypeError('Expected a header');
        upsert(item.slice(0, colon).trim(), item.slice(colon + 1).trim());
      } else upsert(item, value);
    },
    remove: name => writable().deleteHeader(name?.key ?? name),
    clear: () => writable().deleteHeaders(Object.keys(read())),
  };
}

// Seul l'en-tête explicite de la requête est accessible, jamais le bocal de la collection.
function cookieList(req, absent, native) {
  const all = () => String(req.getHeader('Cookie') ?? '').split(';').flatMap(pair => {
    const i = pair.indexOf('=');
    const key = pair.slice(0, i).trim();
    return i > 0 && key ? [{ key, value: pair.slice(i + 1).trim() }] : [];
  });
  const render = items => items.map(({ key, value }) => key + '=' + value).join('; ');
  const write = (items, cb) => {
    if (items.length) req.setHeader('Cookie', render(items));
    else req.deleteHeader('Cookie');
    return cb ? cb(null) : Promise.resolve();
  };
  const remove = (name, cb) => write(all().filter(item => item.key !== name), cb);
  const upsert = (cookie, cb) => {
    const { key, value, ...options } = cookie;
    if (typeof key !== 'string' || !/^[!#$%&'*+.^_\x60|~0-9A-Za-z-]+$/.test(key) ||
        typeof value !== 'string' || /[;\x00-\x1f\x7f]/.test(value) || Object.keys(options).length) {
      throw new TypeError('Expected a cookie with only key and value');
    }
    native.cookie(value);
    const items = all().filter(item => item.key !== key);
    return write([...items, { key, value }], cb);
  };
  return {
    ...propertyList(all, (item, name) => item.key === (name?.key ?? name)),
    toString: () => render(all()),
    add: upsert, append: upsert, upsert, remove, delete: remove,
    clear: cb => write([], cb),
    jar: absent('bru.cookies.jar'),
  };
}

function makeRequest(given, body) {
  const { name, method, url, timeout, headers, path_params: params } = given;
  const now = { method, url, body, timeout: timeout ?? undefined, headers: Object.fromEntries(headers) };
  const removed = new Set();
  let isBodySet = false;
  let maxRedirects;
  let rawResponse = false;
  // Bruno : la casse compte, et `setHeader` peut donner deux fois le même en-tête.
  const find = (wanted) => {
    const names = Object.keys(now.headers);
    return names.find((one) => one === wanted) ?? names.find((one) => one.toLowerCase() === String(wanted).toLowerCase());
  };
  const header = (wanted) => {
    const key = find(wanted);
    return key === undefined ? undefined : now.headers[key];
  };
  const isJson = () => /^[^;]*json/i.test(String(header('content-type') ?? ''));
  const read = ({ raw = false } = {}) => (!raw && isJson() && typeof now.body === 'string' ? parsed(now.body) : now.body ?? undefined);
  const address = () => /^(?:[^/?#]*:\/\/)?(?:[^/?#]*@)?([^/?#]*)([^?#]*)(?:\?([^#]*))?/.exec(now.url);
  const count = (value, what) => {
    const number = Number(value);
    if (!Number.isFinite(number) || number < 0) throw new TypeError(`${what}: a positive number is expected`);
    return Math.min(Math.ceil(number), 2 ** 32 - 1);
  };
  const req = {
    disableParsingResponseJson: () => { rawResponse = true; },
    getName: () => name,
    tags: [...given.tags],
    getTags: () => [...given.tags],
    getExecutionMode: () => given.execution_mode,
    getAuthMode: () => {
      if (given.auth_mode && given.auth_mode !== 'none') return given.auth_mode;
      const authorization = header('authorization');
      if (/^Bearer(?: |$)/i.test(authorization)) return 'bearer';
      if (/^Basic(?: |$)/i.test(authorization)) return 'basic';
      return header('x-wsse') ? 'wsse' : 'none';
    },
    getUrl: () => now.url,
    setUrl: (value) => { now.url = String(value); },
    getHost: () => address()[1],
    getPath: () => address()[2].split('/').map((part) => params.find(([key, value]) => part === `:${key}` && value.trim())?.[1] ?? part).join('/') || '/',
    getQueryString: () => address()[3] ?? '',
    getPathParams: () => params.map(([key, value]) => ({ name: key, value, type: 'path' })),
    getMethod: () => now.method,
    setMethod: (value) => { now.method = String(value); },
    getHeader: header,
    // Une copie, comme chez Bruno : seul `setHeader` change ce qui part.
    getHeaders: () => ({ ...now.headers }),
    setHeader: (wanted, value) => { now.headers[find(wanted) ?? wanted] = value; },
    setHeaders: (values) => { now.headers = { ...values }; },
    deleteHeader: (wanted) => {
      const known = find(wanted);
      // Absent, il peut être un en-tête automatique, ajouté plus tard.
      removed.add(known ?? String(wanted));
      if (known !== undefined) delete now.headers[known];
    },
    deleteHeaders: (names) => { for (const one of names) req.deleteHeader(one); },
    getBody: read,
    setBody: (value, { raw = false } = {}) => {
      now.body = !raw && isObject(value) && isJson() ? stringify(value) : value;
      isBodySet = true;
    },
    getTimeout: () => now.timeout,
    setTimeout: (value) => { now.timeout = count(value, 'req.setTimeout'); },
    setMaxRedirects: (value) => { maxRedirects = count(value, 'req.setMaxRedirects'); },
  };
  // Bruno : ces propriétés gardent les valeurs du début du script.
  req.headerList = headerList(req.getHeaders, req);
  live(req, {
    name: () => name, url: () => now.url, method: () => now.method, headers: () => req.getHeaders(), timeout: () => now.timeout, body: () => read(),
    pathParams: () => req.getPathParams(),
  });
  const changes = () => {
    const before = Object.fromEntries(headers);
    const changed = Object.entries(now.headers).filter(([key, value]) => !Object.hasOwn(before, key) || before[key] !== value);
    const gone = [...Object.keys(before), ...removed].filter((key) => find(key) === undefined);
    return {
      ...(now.method !== method && { method: now.method }),
      ...(now.url !== url && { url: now.url }),
      ...(isBodySet && { body: pack(now.body) }),
      ...(now.timeout !== (timeout ?? undefined) && { timeout: now.timeout }),
      ...(rawResponse && { rawResponse }),
      ...(maxRedirects !== undefined && { maxRedirects }),
      headers: [
        ...changed.map(([key, value]) => [key, value === undefined || value === null ? null : String(value)]),
        ...[...new Set(gone)].map((key) => [key, null]),
      ],
    };
  };
  return { req, changes };
}

function makeResponse(native, given, isTooLarge, raw) {
  const headers = joined(given.headers);
  const cookies = given.headers.filter(([name]) => name.toLowerCase() === 'set-cookie');
  if (cookies.length) headers['set-cookie'] = cookies.map(([, value]) => value);
  let body;
  let isRead = false;
  let isSet = false;
  const read = () => {
    if (!isRead) {
      if (isTooLarge) native.tooLarge();
      body = raw ? given.body : parsed(unmarked(given.body));
      isRead = true;
    }
    return body;
  };
  const res = (path, filter) => query(read(), path, filter);
  Object.assign(res, {
    headerList: headerList(() => headers),
    getDataBuffer() {
      if (isTooLarge) native.tooLarge();
      return Buffer.from(given.body);
    },
    getStatus: () => given.status,
    getStatusText: () => given.reason,
    getHeader: (name) => (typeof name === 'string' ? headers[name.toLowerCase()] : null),
    getHeaders: () => headers,
    getBody: read,
    setBody: (value) => {
      body = parse(pack(value));
      isRead = isSet = true;
    },
    getResponseTime: () => given.duration,
    getUrl: () => given.url,
    getSize: () => ({ header: given.head_size, body: given.body_size, total: given.head_size + given.body_size }),
  });
  live(res, {
    status: () => given.status, statusText: () => given.reason, headers: () => headers, body: read, responseTime: () => given.duration, url: () => given.url,
  });
  return { res, changes: () => (isSet ? { body: pack(body) } : {}) };
}

/** Bruno : `res('a..b')` interroge le corps. */
function query(value, path, filter) {
  if (typeof path !== 'string') throw new TypeError('Expected a response path');
  const own = (item, key) => item != null && Object.hasOwn(item, key) ? item[key] : undefined;
  const collect = (items) => items.filter(item => item !== undefined).flat();
  const recursive = (item, key, found) => {
    if (!isObject(item)) return;
    if (Object.hasOwn(item, key)) found.push(item[key]);
    for (const child of Object.values(item)) recursive(child, key, found);
  };
  const select = (item) => {
    if (typeof filter === 'function') return filter(item);
    if (!isObject(filter)) throw new TypeError('Expected a response filter');
    return Object.entries(filter).every(([key, target]) => own(item, key) === target);
  };
  // Un chemin est une suite de clés et d'indices. Le comparateur éventuel
  // accepte seulement une clé et une constante JSON.
  const part = /(\.{1,2})([\w$-]+)|\[(\d+|\*|\?)\]|\["([^"\\]+)"\]|\['([^'\\]+)'\]|\[\?\(@\.([\w$-]+)\s*(==|!=|>=|<=|>|<)\s*([^\]]+)\)\]/y;
  const source = /^[.\[]/.test(path) ? path : '.' + path;
  for (let offset = 0; offset < source.length;) {
    part.lastIndex = offset;
    const token = part.exec(source);
    if (!token) throw new Error('Invalid response path');
    offset = part.lastIndex;
    const [, dots, name, index, quoted, single, field, op, written] = token;
    const key = name ?? quoted ?? single;
    if (dots === '..') {
      const found = [];
      recursive(value, key, found);
      value = found.length ? found.flat() : undefined;
    } else if (field) {
      const target = parse(written);
      value = value?.filter(item => {
        const one = own(item, field);
        switch (op) {
          case '==': return one === target;
          case '!=': return one !== target;
          case '>': return one > target;
          case '<': return one < target;
          case '>=': return one >= target;
          case '<=': return one <= target;
        }
      });
    } else if (index === '?') {
      value = value?.flatMap(item => {
        const result = select(item);
        if (typeof result === 'boolean') return result ? [item] : [];
        return [result];
      });
    }
    else if (index === '*') value = value == null ? undefined : Object.values(value);
    else if (index !== undefined) value = own(value, index);
    else if (Array.isArray(value) && !Object.hasOwn(value, key)) {
      const items = collect(value.map(item => own(item, key)));
      value = items.length ? items : undefined;
    } else value = own(value, key);
  }
  return value;
}
