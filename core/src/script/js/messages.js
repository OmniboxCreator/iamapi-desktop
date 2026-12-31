// Suite de prelude.js : `req`, `res` et leurs listes.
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
  const matched = (item) => all().some(one => matches(one, item));
  // Une liste d'en-têtes, ou leur texte, un par ligne.
  const listed = (items) => {
    if (typeof items !== 'string') return [...(typeof items?.all === 'function' ? items.all() : items)];
    const lines = items.split(/\r?\n/).filter(line => line.includes(':'));
    return lines.map(line => ({ key: line.slice(0, line.indexOf(':')).trim(), value: line.slice(line.indexOf(':') + 1).trim() }));
  };
  // Un objet, `(nom, valeur)`, ou le texte `Nom: valeur`.
  const named = (item, value) => {
    const one = typeof item !== 'string' ? item : value === undefined ? listed(item)[0] : { key: item, value };
    if (!one?.key) throw new TypeError('Expected a header');
    return one;
  };
  // Désactivé, un en-tête ne part pas.
  const upsert = (item, value) => {
    const target = writable();
    const one = named(item, value);
    if (one.disabled) target.deleteHeader(one.key);
    else target.setHeader(one.key, one.value ?? '');
  };
  return {
    ...propertyList(all, matches),
    upsert,
    add(item, value) {
      const target = writable();
      const one = named(item, value);
      if (!one.disabled) target.setHeader(one.key, one.value ?? '');
    },
    remove(target, context) {
      const gone = typeof target === 'function' ? all().filter(target, context) : [target?.key === undefined ? { key: target } : target];
      for (const { key } of gone) writable().deleteHeader(key);
    },
    clear: () => writable().deleteHeaders(Object.keys(read())),
    populate: (items) => listed(items).filter(item => !matched(item)).forEach(item => upsert(item)),
    repopulate(items) {
      const next = listed(items);
      this.clear();
      next.forEach(item => upsert(item));
    },
    assimilate(source, prune) {
      const next = listed(source);
      if (prune) this.remove(item => !next.some(one => matches(item, one)));
      next.forEach(item => upsert(item));
    },
    toString: () => all().map(({ key, value }) => `${key}: ${value}\n`).join(''),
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
    // Une copie. `req.headers`, elle, écrit dans la requête.
    getHeaders: () => ({ ...now.headers }),
    setHeader: (wanted, value) => { now.headers[find(wanted) ?? wanted] = value; },
    setHeaders: (values) => {
      const next = { ...values };
      for (const one of Object.keys(now.headers)) delete now.headers[one];
      Object.assign(now.headers, next);
    },
    deleteHeader: (wanted) => {
      const known = find(wanted);
      // Absent, il peut être un en-tête automatique, ajouté plus tard.
      removed.add(known ?? String(wanted));
      if (known !== undefined) delete now.headers[known];
    },
    deleteHeaders: (names) => { for (const one of names) req.deleteHeader(one); },
    getBody: read,
    // Bruno envoie d'un `Buffer` sa description en JSON. Ici, ses octets.
    setBody: (value, { raw = false } = {}) => {
      const sent = bytesOf(value) ?? (isObject(value) && isForm(value) ? String(value) : value);
      now.body = !raw && isObject(sent) && !bytesOf(sent) && isJson() ? stringify(sent) : sent;
      isBodySet = true;
    },
    getTimeout: () => now.timeout,
    setTimeout: (value) => { now.timeout = count(value, 'req.setTimeout'); },
    setMaxRedirects: (value) => { maxRedirects = count(value, 'req.setMaxRedirects'); },
  };
  const written = new Proxy(now.headers, {
    get: (all, key) => all[typeof key === 'string' ? find(key) ?? key : key],
    set: (_, key, value) => { req.setHeader(key, value); return true; },
    deleteProperty: (_, key) => { req.deleteHeader(key); return true; },
  });
  // Bruno : ces propriétés gardent les valeurs du début du script, et `req.url = …` ou `req.headers.X = …` ne changent rien, sans le dire.
  req.headerList = headerList(req.getHeaders, req);
  live(req, {
    name: () => name, url: () => now.url, method: () => now.method, headers: () => written, timeout: () => now.timeout, body: () => read(),
    pathParams: () => req.getPathParams(),
  }, { url: req.setUrl, method: req.setMethod, headers: req.setHeaders, timeout: req.setTimeout, body: (value) => req.setBody(value) });
  const changes = () => {
    const before = Object.fromEntries(headers);
    const changed = Object.entries(now.headers).filter(([key, value]) => !Object.hasOwn(before, key) || before[key] !== value);
    const gone = [...Object.keys(before), ...removed].filter((key) => find(key) === undefined);
    return {
      ...(now.method !== method && { method: now.method }),
      ...(now.url !== url && { url: now.url }),
      ...(isBodySet && (bytesOf(now.body) ? { bytes: now.body.toString('base64') } : { body: pack(now.body) })),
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
  const written = () => {
    if (isSet) return typeof body === 'string' ? body : stringify(body) ?? '';
    if (isTooLarge) native.tooLarge();
    return unmarked(given.body);
  };
  const res = (path, ...filters) => query(read(), path, filters);
  Object.assign(res, {
    headerList: headerList(() => headers),
    getDataBuffer() {
      if (isSet) return bytesFrom({ body: written() }, native);
      if (isTooLarge) native.tooLarge();
      return bytesFrom(given, native);
    },
    getStatus: () => given.status,
    getStatusText: () => given.reason,
    getHeader: (name) => (typeof name === 'string' ? headers[name.toLowerCase()] : null),
    // En plus de Bruno, `{ raw: true }` : chaque en-tête sous le nom qu'a écrit le serveur, et le corps en texte, jamais lu comme du JSON.
    getHeaders: ({ raw: isRaw = false } = {}) => (isRaw ? given.headers.map(([key, value]) => ({ key, value })) : headers),
    getBody: ({ raw: isRaw = false } = {}) => (isRaw ? written() : read()),
    setBody: (value) => {
      body = parse(pack(value));
      isRead = isSet = true;
    },
    getResponseTime: () => given.duration,
    getUrl: () => given.url,
    getSize() {
      const size = isSet ? this.getDataBuffer().length : given.body_size;
      return { header: given.head_size, body: size, total: given.head_size + size };
    },
  });
  live(res, {
    status: () => given.status, statusText: () => given.reason, headers: () => headers, body: read, responseTime: () => given.duration, url: () => given.url,
  }, { body: res.setBody });
  return { res, changes: () => (isSet ? { body: pack(body) } : {}) };
}

/** Bruno : `res('a..b')` interroge le corps. */
function query(value, path, filters) {
  if (typeof path !== 'string') throw new TypeError('Expected a response path');
  const own = (item, key) => item != null && Object.hasOwn(item, key) ? item[key] : undefined;
  const collect = (items) => items.filter(item => item !== undefined).flat();
  const recursive = (item, key, found) => {
    if (!isObject(item)) return;
    if (Object.hasOwn(item, key)) found.push(item[key]);
    for (const child of Object.values(item)) recursive(child, key, found);
  };
  const select = (item, filter) => {
    if (typeof filter === 'function') return filter(item);
    if (!isObject(filter)) throw new TypeError('Expected a response filter');
    return Object.entries(filter).every(([key, target]) => own(item, key) === target);
  };
  // Un chemin est une suite de clés et d'indices. Le comparateur éventuel
  // accepte seulement une clé et une constante JSON.
  const part = /(\.{1,2})([\p{L}\p{N}_$-]+)|\[(\d+|\*|\?)\]|\["([^"\\]+)"\]|\['([^'\\]+)'\]|\[\?\(@\.([\p{L}\p{N}_$-]+)\s*(==|!=|>=|<=|>|<)\s*([^\]]+)\)\]/uy;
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
      const filter = filters.shift();
      const kept = value == null ? [] : [value].flat().flatMap(item => {
        const result = select(item, filter);
        return result === true ? [item] : result === false || result == null ? [] : [result];
      });
      value = Array.isArray(value) ? (kept.length ? kept : undefined) : kept[0];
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
