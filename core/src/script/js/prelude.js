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
  bru: ['cookies', 'cwd', 'clearVisualizations', 'getAssertionResults', 'getOauth2CredentialVar', 'getProcessEnv', 'getSecretVar',
    'getTestResults', 'grpc', 'resetOauth2Credential', 'runRequest', 'runner', 'setNextRequest', 'utils', 'visualize'],
  req: ['disableParsingResponseJson', 'getAuthMode', 'getExecutionMode', 'getTags', 'headerList', 'onFail', 'tags'],
  res: ['getDataBuffer', 'headerList'],
  global: ['Ajv', 'Buffer', 'addFormats', 'axios', 'crypto', 'jwt', 'moment', 'nanoid', 'path', 'tv4', 'uuid'],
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
  const require = makeRequire(native, absent);
  define(globalThis, 'require', require);
  lazy(globalThis, 'expect', () => require('chai').expect);
  lazy(globalThis, 'assert', () => require('chai').assert);

  const bru = makeBru(native, later, input, absent);
  missing(bru, 'bru.', ABSENT.bru);
  const request = makeRequest(input.request, parse(input.body));
  missing(request.req, 'req.', ABSENT.req);
  define(globalThis, 'bru', bru);
  define(globalThis, 'req', request.req);
  const response = input.response && makeResponse(native, input.response, input.is_body_too_large);
  if (response) {
    missing(response.res, 'res.', ABSENT.res);
    define(globalThis, 'res', response.res);
  }
  const play = async (id, body) => {
    try {
      await body();
      native.testEnd(id);
    } catch (error) {
      native.testEnd(id, error);
    }
  };
  // Commencé hors de la promesse : un test refusé arrête le script, même sans `await`.
  define(globalThis, 'test', (name, body) => play(native.testStart(String(name).toWellFormed()), body));

  return {
    /** Appelée par Rust à chaque réponse ou échéance. */
    settle(id, text, code) {
      const { resolve, reject } = pending.get(id);
      pending.delete(id);
      if (code === undefined) resolve(text);
      else reject(Object.assign(new Error(text), { code }));
    },
    /** Ce que le script a changé. Un corps y est un texte JSON, voir `as_text` en Rust. */
    finish: () => pack({ request: request.changes(), ...response?.changes() }),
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

function makeRequire(native, absent) {
  const own = { atob: () => atob, btoa: () => btoa };
  const libraries = new Map();
  const files = new Map();
  // Chemin réel de ce qui a déjà été demandé : chaque question au parent relit le fichier.
  const asked = new Map();
  const library = (name) => {
    if (!libraries.has(name)) {
      const exports = Object.hasOwn(own, name) ? own[name]() : native.library(name);
      if (name === 'chai') adapt(exports, absent);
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
    return /^(\.|\/|\\|[a-z]:)/i.test(name) ? file(directory, name) : library(name.replace(/^node:/, ''));
  };
  return from('');
}

/** Longueur au-delà de laquelle une valeur que chai aurait coupée n'est pas montrée. */
const SHOWN = 1000;
/** Texte coupé, ou apostrophe échappée. Une liste abrégée, `…(3)`, ou une promesse ne coupent aucun texte. */
const ALTERED = /…(?!\}|\(\d+\))|\\'/;

/** Ce que Bruno ajoute à chai, et des messages d'échec où le masquage du parent reconnaît un secret : chai coupe un texte à 40 caractères. */
function adapt(chai, absent) {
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
    for (const name of ['jsonBody', 'jsonSchema']) Assertion.addMethod(name, absent(`expect(…).${name}`));
  });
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
    isSafeMode: () => true,
    sleep: (ms) => later(native.sleep(Number(ms))),
    interpolate: (value) => {
      if (typeof value === 'string') return native.interpolate(value);
      return isObject(value) ? parse(stringify(value), (_, one) => (typeof one === 'string' ? native.interpolate(one) : one)) : value;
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

/** Mêmes règles qu'axios 1, qu'emploie Bruno. */
async function send(native, later, options, absent) {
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
  let answer;
  try {
    answer = parse(await later(native.send(pack({ method, url, headers: headers.map(([name, value]) => [name, String(value)]), body, timeout }))));
  } catch (error) {
    if (error.code) error.code = nodeCode(error.code);
    throw located(error, site);
  }
  const duration = Date.now() - started;
  const response = {
    status: answer.status, statusText: answer.reason, headers: joined(answer.headers), data: parsed(answer.body), duration, responseTime: duration,
  };
  for (const name of ['config', 'request']) define(response, name, absent(`bru.sendRequest(…).${name}`));
  if (answer.status >= 200 && answer.status < 300) return response;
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

function makeRequest(given, body) {
  const { name, method, url, timeout, headers, path_params: params } = given;
  const now = { method, url, body, timeout: timeout ?? undefined, headers: Object.fromEntries(headers) };
  const removed = new Set();
  let isBodySet = false;
  let maxRedirects;
  // Bruno : la casse compte, et `setHeader` peut donner deux fois le même en-tête.
  const find = (wanted) => {
    const names = Object.keys(now.headers);
    return names.find((one) => one === wanted) ?? names.find((one) => one.toLowerCase() === String(wanted).toLowerCase());
  };
  const isJson = () => /^[^;]*json/i.test(String(now.headers[find('content-type')] ?? ''));
  const read = ({ raw = false } = {}) => (!raw && isJson() && typeof now.body === 'string' ? parsed(now.body) : now.body ?? undefined);
  const address = () => /^(?:[^/?#]*:\/\/)?(?:[^/?#]*@)?([^/?#]*)([^?#]*)(?:\?([^#]*))?/.exec(now.url);
  const count = (value, what) => {
    const number = Number(value);
    if (!Number.isFinite(number) || number < 0) throw new TypeError(`${what}: a positive number is expected`);
    return Math.min(Math.ceil(number), 2 ** 32 - 1);
  };
  const req = {
    getName: () => name,
    getUrl: () => now.url,
    setUrl: (value) => { now.url = String(value); },
    getHost: () => address()[1],
    getPath: () => address()[2].split('/').map((part) => params.find(([key, value]) => part === `:${key}` && value.trim())?.[1] ?? part).join('/') || '/',
    getQueryString: () => address()[3] ?? '',
    getPathParams: () => params.map(([key, value]) => ({ name: key, value, type: 'path' })),
    getMethod: () => now.method,
    setMethod: (value) => { now.method = String(value); },
    getHeader: (wanted) => now.headers[find(wanted)],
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
      ...(maxRedirects !== undefined && { maxRedirects }),
      headers: [
        ...changed.map(([key, value]) => [key, value === undefined || value === null ? null : String(value)]),
        ...[...new Set(gone)].map((key) => [key, null]),
      ],
    };
  };
  return { req, changes };
}

function makeResponse(native, given, isTooLarge) {
  const headers = joined(given.headers);
  const cookies = given.headers.filter(([name]) => name.toLowerCase() === 'set-cookie');
  if (cookies.length) headers['set-cookie'] = cookies.map(([, value]) => value);
  let body;
  let isRead = false;
  let isSet = false;
  const read = () => {
    if (!isRead) {
      if (isTooLarge) native.tooLarge();
      body = parsed(unmarked(given.body));
      isRead = true;
    }
    return body;
  };
  const res = absentCall(native);
  Object.assign(res, {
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
const absentCall = (native) => () => native.absent('res(…)');
